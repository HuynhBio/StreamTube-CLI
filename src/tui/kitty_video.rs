//! High-FPS Kitty Graphics Protocol inline video renderer (POSIX Shared Memory `t=s`
//! on Linux/Wayland/niri/Hyprland/Sway with automatic direct chunked `t=d` fallback).
//!
//! Renders real HD pixel frames from `libmpv` (`vo=libmpv` BGRA) directly into an exact
//! terminal cell rectangle `(x, y, cols, rows)` without needing X11 `--wid` or cross-process
//! window embedding — working seamlessly on **Kitty**, **Ghostty**, and **WezTerm** under
//! pure Wayland compositors like **niri**.
use super::image_pool::ImageProtocol;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use image::ColorType;
use image::codecs::jpeg::JpegEncoder;
use ratatui::layout::Rect;
use std::io::{self, Write};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Stable Kitty Graphics image ID dedicated to the active inline video frame.
/// Reusing the same ID + placement ID (`i=9001,p=1`) atomically replaces the frame in-place.
pub const KITTY_VIDEO_IMAGE_ID: u32 = 9001;

/// Maximum direct-transfer base64 chunk size per Kitty Graphics Protocol spec.
const DIRECT_CHUNK_BYTES: usize = 4096;

/// Target frame pacing for Kitty Graphics video uploads:
/// - 30 FPS (33ms) for zero-copy `/dev/shm` (`t=s`) on Kitty & Ghostty
/// - 20 FPS (50ms) for direct PTY base64 (`t=d`) on WezTerm / Windows / SSH
const SHM_MIN_FRAME_INTERVAL: Duration = Duration::from_millis(33);
const DIRECT_MIN_FRAME_INTERVAL: Duration = Duration::from_millis(50);

/// Returns `true` when running inside WezTerm (locally or with WezTerm env vars).
pub fn is_wezterm() -> bool {
    std::env::var_os("WEZTERM_EXECUTABLE").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
        || std::env::var("TERM_PROGRAM")
            .unwrap_or_default()
            .eq_ignore_ascii_case("wezterm")
}

/// Returns `true` when zero-copy Linux `/dev/shm` (`t=s`) transport should be used.
pub fn prefers_shm_transport() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("SSH_CONNECTION").is_none()
            && std::env::var_os("TMUX").is_none()
            && !is_wezterm()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Returns safe maximum pixel dimensions `(max_w, max_h)` for the active Kitty transport
/// so video stays crisp without flooding `/dev/shm` or saturating the terminal PTY.
pub fn max_kitty_video_pixels() -> (u32, u32) {
    if prefers_shm_transport() {
        (854, 480)
    } else {
        (480, 270)
    }
}

#[cfg(target_os = "linux")]
static SHM_SEQ: AtomicU64 = AtomicU64::new(1);

/// Converts a `libmpv` `bgr0` (`[B, G, R, _]`) frame buffer into tightly packed 24-bit RGB.
pub fn bgra_to_rgb24(bgra: &[u8], out: &mut Vec<u8>) {
    let pixels = bgra.len() / 4;
    out.clear();
    out.reserve(pixels * 3);
    for px in bgra.as_chunks::<4>().0 {
        out.push(px[2]); // R
        out.push(px[1]); // G
        out.push(px[0]); // B
    }
}

/// Formats the Kitty Graphics Protocol escape sequence to delete the active video image.
pub fn format_delete_sequence(image_id: u32) -> String {
    format!("\x1b_Ga=d,d=i,i={image_id},q=2\x1b\\")
}

/// Formats a Kitty Graphics Protocol POSIX shared-memory (`t=s`) transmit+display sequence
/// positioned at 1-based terminal coordinates `(rect.x + 1, rect.y + 1)` with fixed placement `p=1`.
pub fn format_shm_sequence(
    shm_name: &str,
    pixel_w: u32,
    pixel_h: u32,
    rect: Rect,
    image_id: u32,
) -> String {
    let b64_name = B64.encode(shm_name.as_bytes());
    let row = rect.y.saturating_add(1);
    let col = rect.x.saturating_add(1);
    format!(
        "\x1b7\x1b[{row};{col}H\x1b_Ga=T,f=24,t=s,s={pixel_w},v={pixel_h},c={},r={},i={image_id},p=1,q=2,C=1;{b64_name}\x1b\\\x1b8",
        rect.width, rect.height
    )
}

/// Encodes tightly packed RGB24 pixels into a fast quality-75 JPEG buffer for iTerm2 OSC 1337.
pub fn encode_rgb24_jpeg(rgb24: &[u8], pixel_w: u32, pixel_h: u32, out: &mut Vec<u8>) -> bool {
    out.clear();
    let mut enc = JpegEncoder::new_with_quality(&mut *out, 75);
    enc.encode(rgb24, pixel_w, pixel_h, ColorType::Rgb8.into())
        .is_ok()
}

/// Formats an iTerm2 Inline Image (`OSC 1337;File=inline=1`) escape sequence positioned
/// at 1-based terminal coordinates `(rect.x + 1, rect.y + 1)` — supported out-of-the-box
/// by **WezTerm** (default config, Windows/Linux/Wayland/SSH) and **iTerm2**.
pub fn format_iterm2_sequence(image_bytes: &[u8], rect: Rect) -> String {
    let encoded = B64.encode(image_bytes);
    let row = rect.y.saturating_add(1);
    let col = rect.x.saturating_add(1);
    format!(
        "\x1b7\x1b[{row};{col}H\x1b]1337;File=inline=1;size={};width={};height={};preserveAspectRatio=0:{encoded}\x07\x1b8",
        image_bytes.len(),
        rect.width,
        rect.height
    )
}

/// Formats a Kitty Graphics Protocol direct chunked (`t=d`) transmit+display sequence
/// with fixed placement `p=1` (omitted on WezTerm where explicit placement replacement is flaky).
pub fn format_direct_sequence(
    rgb24: &[u8],
    pixel_w: u32,
    pixel_h: u32,
    rect: Rect,
    image_id: u32,
) -> String {
    format_direct_sequence_with_placement(rgb24, pixel_w, pixel_h, rect, image_id, !is_wezterm())
}

fn format_direct_sequence_with_placement(
    rgb24: &[u8],
    pixel_w: u32,
    pixel_h: u32,
    rect: Rect,
    image_id: u32,
    include_placement_id: bool,
) -> String {
    let encoded = B64.encode(rgb24);
    let bytes = encoded.as_bytes();
    let row = rect.y.saturating_add(1);
    let col = rect.x.saturating_add(1);
    let mut out = String::with_capacity(bytes.len() + 128);
    out.push_str(&format!("\x1b7\x1b[{row};{col}H"));

    if bytes.is_empty() {
        out.push_str("\x1b8");
        return out;
    }

    let placement = if include_placement_id { ",p=1" } else { "" };
    let chunks: Vec<&[u8]> = bytes.chunks(DIRECT_CHUNK_BYTES).collect();
    let last_idx = chunks.len().saturating_sub(1);
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let more = u8::from(idx < last_idx);
        let chunk_str = std::str::from_utf8(chunk).unwrap_or("");
        if idx == 0 {
            out.push_str(&format!(
                "\x1b_Ga=T,f=24,t=d,s={pixel_w},v={pixel_h},c={},r={},i={image_id}{placement},q=2,C=1,m={more};{chunk_str}\x1b\\",
                rect.width, rect.height
            ));
        } else {
            out.push_str(&format!("\x1b_Gm={more};{chunk_str}\x1b\\"));
        }
    }
    out.push_str("\x1b8");
    out
}

/// Stateful presenter managing Kitty Graphics & iTerm2 OSC 1337 video frame uploads,
/// FPS pacing, and cleanup.
#[derive(Default)]
pub struct KittyVideoPresenter {
    visible: bool,
    last_was_iterm2: bool,
    last_serial: u64,
    last_rect: Option<Rect>,
    last_present_at: Option<Instant>,
    rgb_scratch: Vec<u8>,
    jpeg_scratch: Vec<u8>,
}

impl KittyVideoPresenter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Presents `bgra` (`pixel_w × pixel_h`) at `rect` using Kitty Graphics or iTerm2 OSC 1337,
    /// paced at 30 FPS (SHM) / 20 FPS (direct PTY / iTerm2) to prevent flicker & PTY stalls.
    pub fn present(
        &mut self,
        bgra: &[u8],
        pixel_w: u32,
        pixel_h: u32,
        serial: u64,
        rect: Rect,
        protocol: ImageProtocol,
    ) {
        if pixel_w == 0 || pixel_h == 0 || rect.width < 2 || rect.height < 2 {
            self.clear();
            return;
        }
        let use_iterm2 = protocol == ImageProtocol::ITerm2;
        let rect_changed = self.last_rect != Some(rect) || self.last_was_iterm2 != use_iterm2;
        if self.visible && self.last_serial == serial && !rect_changed {
            return;
        }
        let min_interval = if !use_iterm2 && prefers_shm_transport() {
            SHM_MIN_FRAME_INTERVAL
        } else {
            DIRECT_MIN_FRAME_INTERVAL
        };
        if self.visible
            && !rect_changed
            && let Some(prev) = self.last_present_at
            && prev.elapsed() < min_interval
        {
            return;
        }
        let expected = (pixel_w as usize)
            .saturating_mul(pixel_h as usize)
            .saturating_mul(4);
        if bgra.len() < expected {
            return;
        }

        bgra_to_rgb24(&bgra[..expected], &mut self.rgb_scratch);
        let seq = if use_iterm2 {
            if !encode_rgb24_jpeg(&self.rgb_scratch, pixel_w, pixel_h, &mut self.jpeg_scratch) {
                return;
            }
            format_iterm2_sequence(&self.jpeg_scratch, rect)
        } else {
            self.build_transmit_sequence(pixel_w, pixel_h, rect)
        };
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(seq.as_bytes());
        let _ = stdout.flush();

        self.visible = true;
        self.last_was_iterm2 = use_iterm2;
        self.last_serial = serial;
        self.last_rect = Some(rect);
        self.last_present_at = Some(Instant::now());
    }

    /// Erases the displayed inline video image if currently visible.
    pub fn clear(&mut self) {
        if !self.visible {
            return;
        }
        let mut stdout = io::stdout().lock();
        if self.last_was_iterm2 {
            if let Some(rect) = self.last_rect {
                let blank = " ".repeat(rect.width as usize);
                let _ = stdout.write_all(b"\x1b7");
                for dy in 0..rect.height {
                    let row = rect.y.saturating_add(dy).saturating_add(1);
                    let col = rect.x.saturating_add(1);
                    let _ = write!(stdout, "\x1b[{row};{col}H{blank}");
                }
                let _ = stdout.write_all(b"\x1b8");
            }
        } else {
            let seq = format_delete_sequence(KITTY_VIDEO_IMAGE_ID);
            let _ = stdout.write_all(seq.as_bytes());
        }
        let _ = stdout.flush();
        self.visible = false;
        self.last_rect = None;
        self.last_present_at = None;
    }

    fn build_transmit_sequence(&self, pixel_w: u32, pixel_h: u32, rect: Rect) -> String {
        #[cfg(target_os = "linux")]
        {
            if prefers_shm_transport() && let Some(shm_name) = write_linux_shm(&self.rgb_scratch) {
                return format_shm_sequence(
                    &shm_name,
                    pixel_w,
                    pixel_h,
                    rect,
                    KITTY_VIDEO_IMAGE_ID,
                );
            }
        }
        format_direct_sequence(
            &self.rgb_scratch,
            pixel_w,
            pixel_h,
            rect,
            KITTY_VIDEO_IMAGE_ID,
        )
    }
}

impl Drop for KittyVideoPresenter {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Writes RGB24 frame bytes into `/dev/shm` and returns the POSIX shm name `"/stube-vid-..."`.
/// Per Kitty Graphics Protocol, the terminal `shm_open`s and `shm_unlink`s this object.
#[cfg(target_os = "linux")]
fn write_linux_shm(rgb24: &[u8]) -> Option<String> {
    let pid = std::process::id();
    let seq = SHM_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = format!("stube-vid-{pid}-{seq}");
    let path = std::path::Path::new("/dev/shm").join(&file_name);
    std::fs::write(&path, rgb24).ok()?;
    Some(format!("/{file_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bgra_to_rgb24_accurately() {
        // 2 pixels: [B=10, G=20, R=30, A=255] and [B=1, G=2, R=3, A=0]
        let bgra = [10u8, 20, 30, 255, 1, 2, 3, 0];
        let mut rgb = Vec::new();
        bgra_to_rgb24(&bgra, &mut rgb);
        assert_eq!(rgb, vec![30, 20, 10, 3, 2, 1]);
    }

    #[test]
    fn formats_shm_direct_and_delete_kitty_sequences() {
        let rect = Rect::new(4, 2, 80, 24);
        let shm = format_shm_sequence("/stube-vid-1-1", 640, 360, rect, KITTY_VIDEO_IMAGE_ID);
        assert!(shm.starts_with("\x1b7\x1b[3;5H\x1b_Ga=T,f=24,t=s,s=640,v=360,c=80,r=24,i=9001,p=1,q=2,C=1;"));
        assert!(shm.ends_with("\x1b\\\x1b8"));

        let direct = format_direct_sequence_with_placement(
            &[255, 0, 128, 10, 20, 30],
            2,
            1,
            rect,
            KITTY_VIDEO_IMAGE_ID,
            true,
        );
        assert!(direct.contains("t=d,s=2,v=1,c=80,r=24,i=9001,p=1,q=2,C=1,m=0;"));
        assert!(direct.ends_with("\x1b\\\x1b8"));

        let mut jpg = Vec::new();
        assert!(encode_rgb24_jpeg(&[255, 0, 128, 10, 20, 30], 2, 1, &mut jpg));
        assert!(jpg.starts_with(&[0xFF, 0xD8]));
        let iterm2 = format_iterm2_sequence(&jpg, rect);
        assert!(iterm2.starts_with("\x1b7\x1b[3;5H\x1b]1337;File=inline=1;size="));
        assert!(iterm2.contains(";width=80;height=24;preserveAspectRatio=0:"));
        assert!(iterm2.ends_with("\x07\x1b8"));

        let del = format_delete_sequence(KITTY_VIDEO_IMAGE_ID);
        assert_eq!(del, "\x1b_Ga=d,d=i,i=9001,q=2\x1b\\");
    }
}
