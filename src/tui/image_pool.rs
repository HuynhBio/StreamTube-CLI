//! Asynchronous terminal image loader and multi-protocol renderer.
//!
//! Automatically detects the best supported terminal graphics transport:
//! - **Kitty Graphics Protocol** (Kitty, WezTerm, Ghostty) via `ratatui-image`
//! - **Sixel** (Windows Terminal 1.22+, Foot, Konsole, XTerm) via `ratatui-image`
//! - **iTerm2 Inline Images** (iTerm2) via `ratatui-image`
//! - **Unicode 13.0 Sextant (`2×3`)** (Alacritty & TrueColor terminals) via [`super::sextant`]
//! - **Unicode Quadrant (`2×2`)** & **Half-block (`1×2`)** (ConHost / TTY / SSH fallback)
//!
//! Images are fetched on a bounded worker pool using [`crate::core::api::http::get_image_bytes`]
//! so user proxy and IPv4/TLS settings are always honored, decoded into a bounded LRU cache,
//! and announce completion via [`crate::events::request_redraw`] so the idle TUI stays at 0% CPU.
use super::sextant::{BlockMode, CellGrid};
use crate::core::api::http;
use crate::events;
use crossbeam_channel::{Receiver, Sender, bounded};
use image::DynamicImage;
use parking_lot::Mutex;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Block;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::StatefulProtocol;
use ratatui_image::{Resize, StatefulImage};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// Maximum decoded thumbnails kept in RAM (downscaled to ≤320×180 so 48 entries stay under ~8 MB).
const MAX_CACHED_IMAGES: usize = 48;
/// Maximum pre-quantized Sextant/Quadrant/HalfBlock grids kept in cache.
const MAX_CACHED_GRIDS: usize = 96;
/// Maximum native bitmap `StatefulProtocol` entries kept in cache.
const MAX_CACHED_PROTOCOLS: usize = 32;
/// Maximum cached thumbnail dimensions in pixels (sharp for any terminal cell grid while capping RAM).
const MAX_THUMB_W: u32 = 320;
const MAX_THUMB_H: u32 = 180;

/// Active terminal graphics protocol for thumbnails and inline images.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageProtocol {
    Kitty,
    Sixel,
    ITerm2,
    Sextant,
    Quadrant,
    HalfBlock,
}

impl ImageProtocol {
    pub const ALL: &[Self] = &[
        Self::Kitty,
        Self::Sixel,
        Self::ITerm2,
        Self::Sextant,
        Self::Quadrant,
        Self::HalfBlock,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Kitty => "Kitty",
            Self::Sixel => "Sixel",
            Self::ITerm2 => "iTerm2",
            Self::Sextant => "Sextant 2×3",
            Self::Quadrant => "Quadrant 2×2",
            Self::HalfBlock => "Half-block 1×2",
        }
    }

    pub fn is_native_bitmap(self) -> bool {
        matches!(self, Self::Kitty | Self::Sixel | Self::ITerm2)
    }

    pub fn block_mode(self) -> Option<BlockMode> {
        match self {
            Self::Sextant => Some(BlockMode::Sextant),
            Self::Quadrant => Some(BlockMode::Quadrant),
            Self::HalfBlock => Some(BlockMode::HalfBlock),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Kitty => Self::Sixel,
            Self::Sixel => Self::ITerm2,
            Self::ITerm2 => Self::Sextant,
            Self::Sextant => Self::Quadrant,
            Self::Quadrant => Self::HalfBlock,
            Self::HalfBlock => Self::Kitty,
        }
    }

    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "kitty" => Some(Self::Kitty),
            "sixel" => Some(Self::Sixel),
            "iterm" | "iterm2" => Some(Self::ITerm2),
            "sextant" | "2x3" => Some(Self::Sextant),
            "quadrant" | "2x2" => Some(Self::Quadrant),
            "half" | "halfblock" | "1x2" => Some(Self::HalfBlock),
            _ => None,
        }
    }

    /// Returns `true` for pixel-accurate inline HD video protocols (Kitty Graphics & iTerm2 OSC 1337).
    pub fn supports_inline_hd_video(self) -> bool {
        matches!(self, Self::Kitty | Self::ITerm2)
    }
}

/// Detects the best terminal image protocol from environment variables without
/// blocking on terminal I/O. Used both as a fast heuristic and in tests.
pub fn detect_protocol_from_env() -> ImageProtocol {
    if let Ok(override_proto) = std::env::var("STUBE_IMAGE_PROTOCOL")
        && let Some(proto) = ImageProtocol::from_name(&override_proto)
    {
        return proto;
    }

    let term = std::env::var("TERM").unwrap_or_default().to_ascii_lowercase();
    let term_program = std::env::var("TERM_PROGRAM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let colorterm = std::env::var("COLORTERM")
        .unwrap_or_default()
        .to_ascii_lowercase();

    // Alacritty has no Sixel/Kitty protocol, but renders Unicode 13 Sextants natively via GPU shaders.
    if std::env::var_os("ALACRITTY_WINDOW_ID").is_some()
        || std::env::var_os("ALACRITTY_SOCKET").is_some()
        || std::env::var_os("ALACRITTY_LOG").is_some()
        || term.contains("alacritty")
    {
        return ImageProtocol::Sextant;
    }

    // Kitty Graphics Protocol terminals (Kitty, Ghostty).
    if std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("KITTY_PID").is_some()
        || term.contains("kitty")
        || term_program == "kitty"
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || term.contains("ghostty")
        || term_program == "ghostty"
    {
        return ImageProtocol::Kitty;
    }

    // WezTerm & iTerm2: WezTerm enables iTerm2 OSC 1337 inline images by default
    // (`enable_kitty_graphics` is false by default in WezTerm), working out-of-the-box
    // on Windows, Linux, Wayland, and SSH without any `~/.wezterm.lua` edits.
    if std::env::var_os("WEZTERM_EXECUTABLE").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
        || term_program == "wezterm"
        || term_program == "iterm.app"
        || std::env::var("LC_TERMINAL")
            .unwrap_or_default()
            .eq_ignore_ascii_case("iterm2")
    {
        return ImageProtocol::ITerm2;
    }

    // Sixel terminals (Foot, Konsole, Mintty, mlterm, XTerm-sixel).
    if term.contains("foot") || std::env::var_os("KONSOLE_VERSION").is_some() {
        return ImageProtocol::Sixel;
    }

    // Windows Terminal supports TrueColor + Sextant everywhere, and Sixel on 1.22+
    // (the live Picker::from_query_stdio upgrades WT to Sixel when the terminal replies).
    if std::env::var_os("WT_SESSION").is_some() {
        return ImageProtocol::Sextant;
    }

    // SSH / generic TrueColor terminals default to Sextant if TrueColor, else HalfBlock.
    if colorterm.contains("truecolor") || colorterm.contains("24bit") {
        ImageProtocol::Sextant
    } else {
        ImageProtocol::HalfBlock
    }
}

/// Probes the live terminal (via `ratatui-image::picker::Picker`) and merges the result
/// with our Alacritty-aware [`detect_protocol_from_env`] logic.
pub fn probe_terminal_picker() -> (ImageProtocol, Picker) {
    let env_proto = detect_protocol_from_env();

    // If the user explicitly forced a protocol via env var, honor it immediately without stdio query.
    if std::env::var_os("STUBE_IMAGE_PROTOCOL").is_some() {
        let mut picker = Picker::from_fontsize((8, 16));
        apply_picker_protocol(&mut picker, env_proto);
        return (env_proto, picker);
    }

    // On Alacritty, avoid unnecessary Sixel/Kitty queries and go straight to Sextant 2×3.
    if env_proto == ImageProtocol::Sextant
        && (std::env::var_os("ALACRITTY_WINDOW_ID").is_some()
            || std::env::var_os("ALACRITTY_SOCKET").is_some()
            || std::env::var("TERM")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .contains("alacritty"))
    {
        return (ImageProtocol::Sextant, Picker::from_fontsize((8, 16)));
    }

    // Query live terminal capabilities (font size + Kitty/Sixel/iTerm2 support).
    match Picker::from_query_stdio() {
        Ok(mut picker) => {
            // Never downgrade a known Kitty Graphics terminal (Kitty/Ghostty)
            // to Sixel/iTerm2/Halfblocks if DA1 reports Sixel before Kitty!
            if env_proto == ImageProtocol::Kitty {
                apply_picker_protocol(&mut picker, ImageProtocol::Kitty);
                return (ImageProtocol::Kitty, picker);
            }
            // On WezTerm/iTerm2: upgrade to Kitty if the terminal explicitly answered Kitty
            // (e.g. `config.enable_kitty_graphics = true`), otherwise stick to native iTerm2.
            if env_proto == ImageProtocol::ITerm2 {
                let chosen = match picker.protocol_type() {
                    ProtocolType::Kitty => ImageProtocol::Kitty,
                    _ => ImageProtocol::ITerm2,
                };
                apply_picker_protocol(&mut picker, chosen);
                return (chosen, picker);
            }
            let detected = match picker.protocol_type() {
                ProtocolType::Kitty => ImageProtocol::Kitty,
                ProtocolType::Sixel => ImageProtocol::Sixel,
                ProtocolType::Iterm2 => ImageProtocol::ITerm2,
                ProtocolType::Halfblocks => env_proto,
            };
            (detected, picker)
        }
        Err(_) => {
            let mut picker = Picker::from_fontsize((8, 16));
            apply_picker_protocol(&mut picker, env_proto);
            (env_proto, picker)
        }
    }
}

fn apply_picker_protocol(picker: &mut Picker, proto: ImageProtocol) {
    match proto {
        ImageProtocol::Kitty => picker.set_protocol_type(ProtocolType::Kitty),
        ImageProtocol::Sixel => picker.set_protocol_type(ProtocolType::Sixel),
        ImageProtocol::ITerm2 => picker.set_protocol_type(ProtocolType::Iterm2),
        ImageProtocol::Sextant | ImageProtocol::Quadrant | ImageProtocol::HalfBlock => {
            picker.set_protocol_type(ProtocolType::Halfblocks);
        }
    }
}

struct LoadedImage {
    url: String,
    image: Option<Arc<DynamicImage>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct GridCacheKey {
    url: String,
    width: u16,
    height: u16,
    mode: BlockMode,
}

struct PoolShared {
    images: HashMap<String, Arc<DynamicImage>>,
    image_order: VecDeque<String>,
    failed: HashSet<String>,
    pending: HashSet<String>,
}

/// Asynchronous image fetch/decode pool and per-cell rendering cache for the TUI.
pub struct ImagePool {
    protocol: ImageProtocol,
    picker: Picker,
    shared: Arc<Mutex<PoolShared>>,
    req_tx: Sender<String>,
    res_rx: Receiver<LoadedImage>,
    grid_cache: HashMap<GridCacheKey, CellGrid>,
    grid_order: VecDeque<GridCacheKey>,
    proto_cache: HashMap<String, StatefulProtocol>,
    proto_order: VecDeque<String>,
}

impl ImagePool {
    /// Creates an [`ImagePool`] by probing the active terminal for graphics support.
    pub fn new() -> Self {
        let (protocol, picker) = probe_terminal_picker();
        Self::with_picker(protocol, picker)
    }

    /// Creates a deterministic headless [`ImagePool`] (for unit/snapshot tests) without
    /// querying stdio.
    pub fn new_headless(protocol: ImageProtocol) -> Self {
        let mut picker = Picker::from_fontsize((8, 16));
        apply_picker_protocol(&mut picker, protocol);
        Self::with_picker(protocol, picker)
    }

    fn with_picker(protocol: ImageProtocol, picker: Picker) -> Self {
        let shared = Arc::new(Mutex::new(PoolShared {
            images: HashMap::new(),
            image_order: VecDeque::new(),
            failed: HashSet::new(),
            pending: HashSet::new(),
        }));
        let (req_tx, req_rx) = bounded::<String>(128);
        let (res_tx, res_rx) = bounded::<LoadedImage>(128);

        for idx in 0..4 {
            let rx = req_rx.clone();
            let tx = res_tx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("tui-img-{idx}"))
                .spawn(move || {
                    while let Ok(url) = rx.recv() {
                        let decoded = fetch_and_decode(&url).map(Arc::new);
                        let _ = tx.send(LoadedImage {
                            url,
                            image: decoded,
                        });
                        events::request_redraw();
                    }
                });
        }

        Self {
            protocol,
            picker,
            shared,
            req_tx,
            res_rx,
            grid_cache: HashMap::new(),
            grid_order: VecDeque::new(),
            proto_cache: HashMap::new(),
            proto_order: VecDeque::new(),
        }
    }

    pub fn protocol(&self) -> ImageProtocol {
        self.protocol
    }

    /// Returns the probed `(cell_pixel_width, cell_pixel_height)` of the terminal font.
    pub fn font_size(&self) -> (u16, u16) {
        let (w, h) = self.picker.font_size();
        (w.max(4), h.max(8))
    }

    /// Switches the active image rendering protocol at runtime (clearing cached render outputs
    /// while keeping decoded source images in RAM).
    pub fn set_protocol(&mut self, protocol: ImageProtocol) {
        if self.protocol == protocol {
            return;
        }
        self.protocol = protocol;
        apply_picker_protocol(&mut self.picker, protocol);
        self.grid_cache.clear();
        self.grid_order.clear();
        self.proto_cache.clear();
        self.proto_order.clear();
    }

    /// Inserts a pre-decoded image directly into the cache (useful for tests or offline thumbs).
    pub fn insert_decoded(&mut self, url: impl Into<String>, img: DynamicImage) {
        let url = url.into();
        let mut guard = self.shared.lock();
        guard.pending.remove(&url);
        guard.failed.remove(&url);
        if !guard.images.contains_key(&url) {
            guard.image_order.push_back(url.clone());
            while guard.image_order.len() > MAX_CACHED_IMAGES {
                if let Some(evicted) = guard.image_order.pop_front() {
                    guard.images.remove(&evicted);
                }
            }
        }
        guard.images.insert(url, Arc::new(img));
    }

    /// Drains any background image decode results into the LRU cache. Returns `true` if
    /// at least one new image became ready.
    pub fn drain_ready(&mut self) -> bool {
        let mut any = false;
        while let Ok(done) = self.res_rx.try_recv() {
            let mut guard = self.shared.lock();
            guard.pending.remove(&done.url);
            match done.image {
                Some(img) => {
                    guard.failed.remove(&done.url);
                    if !guard.images.contains_key(&done.url) {
                        guard.image_order.push_back(done.url.clone());
                        while guard.image_order.len() > MAX_CACHED_IMAGES {
                            if let Some(evicted) = guard.image_order.pop_front() {
                                guard.images.remove(&evicted);
                            }
                        }
                    }
                    guard.images.insert(done.url, img);
                    any = true;
                }
                None => {
                    guard.failed.insert(done.url);
                }
            }
        }
        any
    }

    /// Requests asynchronous download of `url` if it is not already cached or in flight.
    pub fn request(&self, url: &str) {
        if url.is_empty() {
            return;
        }
        let mut guard = self.shared.lock();
        if guard.images.contains_key(url)
            || guard.pending.contains(url)
            || guard.failed.contains(url)
        {
            return;
        }
        if self.req_tx.try_send(url.to_string()).is_ok() {
            guard.pending.insert(url.to_string());
        }
    }

    /// Renders the image for `url` into `area` using the active [`ImageProtocol`].
    /// If not yet loaded, queues a background fetch and renders a subtle placeholder block.
    pub fn render_url(
        &mut self,
        url: &str,
        frame: &mut Frame<'_>,
        area: Rect,
        placeholder_style: Style,
    ) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        if url.is_empty() {
            frame.render_widget(Block::default().style(placeholder_style), area);
            return;
        }

        let decoded = {
            let guard = self.shared.lock();
            guard.images.get(url).cloned()
        };

        let Some(img) = decoded else {
            self.request(url);
            frame.render_widget(Block::default().style(placeholder_style), area);
            return;
        };

        if self.protocol.is_native_bitmap() {
            if !self.proto_cache.contains_key(url) {
                let state = self.picker.new_resize_protocol((*img).clone());
                self.proto_order.push_back(url.to_string());
                while self.proto_order.len() > MAX_CACHED_PROTOCOLS {
                    if let Some(evicted) = self.proto_order.pop_front() {
                        self.proto_cache.remove(&evicted);
                    }
                }
                self.proto_cache.insert(url.to_string(), state);
            }
            if let Some(state) = self.proto_cache.get_mut(url) {
                let widget = StatefulImage::default().resize(Resize::Crop(None));
                frame.render_stateful_widget(widget, area, state);
            }
            return;
        }

        let mode = self.protocol.block_mode().unwrap_or(BlockMode::Sextant);
        let key = GridCacheKey {
            url: url.to_string(),
            width: area.width,
            height: area.height,
            mode,
        };
        if !self.grid_cache.contains_key(&key) {
            let grid = CellGrid::from_dynamic_image(&img, area.width, area.height, mode);
            self.grid_order.push_back(key.clone());
            while self.grid_order.len() > MAX_CACHED_GRIDS {
                if let Some(evicted) = self.grid_order.pop_front() {
                    self.grid_cache.remove(&evicted);
                }
            }
            self.grid_cache.insert(key.clone(), grid);
        }
        if let Some(grid) = self.grid_cache.get(&key) {
            frame.render_widget(grid, area);
        }
    }

    pub fn cached_count(&self) -> usize {
        self.shared.lock().images.len()
    }
}

impl Default for ImagePool {
    fn default() -> Self {
        Self::new()
    }
}

fn fetch_and_decode(url: &str) -> Option<DynamicImage> {
    let bytes = http::get_image_bytes(url).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    if img.width() > MAX_THUMB_W || img.height() > MAX_THUMB_H {
        Some(img.thumbnail(MAX_THUMB_W, MAX_THUMB_H))
    } else {
        Some(img)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;

    #[test]
    fn parses_and_cycles_all_image_protocols() {
        assert_eq!(ImageProtocol::from_name("sextant"), Some(ImageProtocol::Sextant));
        assert_eq!(ImageProtocol::from_name("2x3"), Some(ImageProtocol::Sextant));
        assert_eq!(ImageProtocol::from_name("kitty"), Some(ImageProtocol::Kitty));
        assert_eq!(ImageProtocol::from_name("sixel"), Some(ImageProtocol::Sixel));
        assert_eq!(ImageProtocol::from_name("iterm2"), Some(ImageProtocol::ITerm2));
        assert_eq!(ImageProtocol::from_name("quadrant"), Some(ImageProtocol::Quadrant));
        assert_eq!(ImageProtocol::from_name("halfblock"), Some(ImageProtocol::HalfBlock));
        assert_eq!(ImageProtocol::Sextant.next(), ImageProtocol::Quadrant);
        assert_eq!(ImageProtocol::HalfBlock.next(), ImageProtocol::Kitty);
    }

    #[test]
    fn headless_image_pool_renders_cached_thumbnail_in_sextant_mode() {
        let mut pool = ImagePool::new_headless(ImageProtocol::Sextant);
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([220, 40, 60])));
        pool.insert_decoded("https://i.ytimg.com/vi/test/mqdefault.jpg", img);
        assert_eq!(pool.cached_count(), 1);

        let backend = TestBackend::new(20, 6);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 16, 5);
                pool.render_url(
                    "https://i.ytimg.com/vi/test/mqdefault.jpg",
                    frame,
                    area,
                    Style::default().bg(Color::DarkGray),
                );
            })
            .unwrap();

        let cell = &terminal.backend().buffer()[(2, 2)];
        assert_eq!(cell.bg, Color::Rgb(220, 40, 60));
    }
}

