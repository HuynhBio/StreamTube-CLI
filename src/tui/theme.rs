//! TUI color themes (Dark, Light, OLED Black + 7 Desktop accents), ambient border
//! blending, and Unicode/RTL text helpers for Vietnamese, CJK, and Arabic.
use crate::core::i18n::AppLanguage;
use crate::core::store::Settings;
use ratatui::style::{Color, Modifier, Style};
use unicode_bidi::BidiInfo;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// The 7 accent colors shared 1:1 with Stream-Tube-Desktop.
pub const ACCENT_PALETTE: &[(u32, &str)] = &[
    (0xff0033, "Red"),
    (0xf0307e, "Pink"),
    (0xab47bc, "Purple"),
    (0x3ea6ff, "Blue"),
    (0x00bfa5, "Teal"),
    (0x2ba640, "Green"),
    (0xffa000, "Amber"),
];

/// Supported TUI theme presets (Catppuccin Mocha default + Tokyo Night + Light + OLED).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    TokyoNight,
    Light,
    Oled,
}

impl ThemeMode {
    pub const ALL: &[Self] = &[Self::Dark, Self::TokyoNight, Self::Light, Self::Oled];

    pub fn from_setting(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tokyo" | "tokyonight" | "tokyo-night" | "tokyo_night" => Self::TokyoNight,
            "light" => Self::Light,
            "oled" | "black" => Self::Oled,
            "system" => {
                if detect_light_terminal() {
                    Self::Light
                } else {
                    Self::Dark
                }
            }
            _ => Self::Dark,
        }
    }

    pub fn setting_value(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::TokyoNight => "tokyo-night",
            Self::Light => "light",
            Self::Oled => "oled",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Catppuccin Mocha",
            Self::TokyoNight => "Tokyo Night",
            Self::Light => "Light",
            Self::Oled => "OLED",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::TokyoNight,
            Self::TokyoNight => Self::Light,
            Self::Light => Self::Oled,
            Self::Oled => Self::Dark,
        }
    }
}

/// Heuristic check for light terminal backgrounds via `COLORFGBG` (e.g. `0;15`).
fn detect_light_terminal() -> bool {
    let Ok(val) = std::env::var("COLORFGBG") else {
        return false;
    };
    val.rsplit(';')
        .next()
        .and_then(|bg| bg.parse::<u8>().ok())
        .is_some_and(|bg| bg == 7 || bg == 15)
}

#[inline]
pub const fn rgb_color(hex: u32) -> Color {
    Color::Rgb(((hex >> 16) & 0xff) as u8, ((hex >> 8) & 0xff) as u8, (hex & 0xff) as u8)
}

/// Complete resolved TUI palette derived from [`ThemeMode`] and accent color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub mode: ThemeMode,
    pub accent_hex: u32,
    pub bg: Color,
    pub surface: Color,
    pub surface2: Color,
    pub hover: Color,
    pub border: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub accent: Color,
    pub accent_fg: Color,
    pub link: Color,
    pub chip: Color,
    pub chip_active_bg: Color,
    pub chip_active_fg: Color,
    pub members: Color,
    pub live: Color,
    pub incognito: Color,
    pub incognito_border: Color,
    pub ai_badge: Color,
    pub offline_badge: Color,
    pub warning: Color,
    pub error: Color,
    pub scrim: Color,
}

impl Theme {
    pub fn from_settings(settings: &Settings) -> Self {
        Self::new(ThemeMode::from_setting(&settings.theme), settings.accent)
    }

    pub fn new(mode: ThemeMode, accent_hex: u32) -> Self {
        let accent_hex = if accent_hex == 0 { 0xff0033 } else { accent_hex & 0x00ff_ffff };
        let accent = rgb_color(accent_hex);
        let accent_fg = contrasting_fg(accent_hex);
        match mode {
            // Catppuccin Mocha (TrueColor 24-bit default)
            ThemeMode::Dark => Self {
                mode,
                accent_hex,
                bg: rgb_color(0x1e1e2e),
                surface: rgb_color(0x181825),
                surface2: rgb_color(0x313244),
                hover: rgb_color(0x45475a),
                border: rgb_color(0x585b70),
                text: rgb_color(0xcdd6f4),
                text2: rgb_color(0xbac2de),
                text3: rgb_color(0x7f849c),
                accent,
                accent_fg,
                link: rgb_color(0x89b4fa),
                chip: rgb_color(0x313244),
                chip_active_bg: rgb_color(0xcdd6f4),
                chip_active_fg: rgb_color(0x1e1e2e),
                members: rgb_color(0xa6e3a1),
                live: rgb_color(0xf38ba8),
                incognito: rgb_color(0xcba6f7),
                incognito_border: rgb_color(0xb4befe),
                ai_badge: rgb_color(0xf9e2af),
                offline_badge: rgb_color(0xa6e3a1),
                warning: rgb_color(0xfab387),
                error: rgb_color(0xf38ba8),
                scrim: rgb_color(0x11111b),
            },
            // Tokyo Night (TrueColor 24-bit)
            ThemeMode::TokyoNight => Self {
                mode,
                accent_hex,
                bg: rgb_color(0x1a1b26),
                surface: rgb_color(0x16161e),
                surface2: rgb_color(0x24283b),
                hover: rgb_color(0x292e42),
                border: rgb_color(0x414868),
                text: rgb_color(0xc0caf5),
                text2: rgb_color(0xa9b1d6),
                text3: rgb_color(0x565f89),
                accent,
                accent_fg,
                link: rgb_color(0x7aa2f7),
                chip: rgb_color(0x24283b),
                chip_active_bg: rgb_color(0xc0caf5),
                chip_active_fg: rgb_color(0x1a1b26),
                members: rgb_color(0x9ece6a),
                live: rgb_color(0xf7768e),
                incognito: rgb_color(0xbb9af7),
                incognito_border: rgb_color(0x9d7cd8),
                ai_badge: rgb_color(0xe0af68),
                offline_badge: rgb_color(0x9ece6a),
                warning: rgb_color(0xff9e64),
                error: rgb_color(0xf7768e),
                scrim: rgb_color(0x101018),
            },
            ThemeMode::Oled => Self {
                mode,
                accent_hex,
                bg: rgb_color(0x000000),
                surface: rgb_color(0x0a0a0a),
                surface2: rgb_color(0x141414),
                hover: rgb_color(0x242424),
                border: rgb_color(0x262626),
                text: rgb_color(0xf5f5f5),
                text2: rgb_color(0xa8a8a8),
                text3: rgb_color(0x6e6e6e),
                accent,
                accent_fg,
                link: rgb_color(0x4cb3ff),
                chip: rgb_color(0x161616),
                chip_active_bg: rgb_color(0xf5f5f5),
                chip_active_fg: rgb_color(0x000000),
                members: rgb_color(0x2ba640),
                live: rgb_color(0xff3333),
                incognito: rgb_color(0xc084fc),
                incognito_border: rgb_color(0x9333ea),
                ai_badge: rgb_color(0xfbbf24),
                offline_badge: rgb_color(0x34d399),
                warning: rgb_color(0xffb300),
                error: rgb_color(0xf87171),
                scrim: rgb_color(0x000000),
            },
            ThemeMode::Light => Self {
                mode,
                accent_hex,
                bg: rgb_color(0xffffff),
                surface: rgb_color(0xf2f2f2),
                surface2: rgb_color(0xe9e9e9),
                hover: rgb_color(0xdcdcdc),
                border: rgb_color(0xd0d0d0),
                text: rgb_color(0x0f0f0f),
                text2: rgb_color(0x606060),
                text3: rgb_color(0x8a8a8a),
                accent,
                accent_fg,
                link: rgb_color(0x065fd4),
                chip: rgb_color(0xebebeb),
                chip_active_bg: rgb_color(0x0f0f0f),
                chip_active_fg: rgb_color(0xffffff),
                members: rgb_color(0x1d8231),
                live: rgb_color(0xcc0000),
                incognito: rgb_color(0x7e22ce),
                incognito_border: rgb_color(0x9333ea),
                ai_badge: rgb_color(0xd97706),
                offline_badge: rgb_color(0x059669),
                warning: rgb_color(0xd97706),
                error: rgb_color(0xdc2626),
                scrim: rgb_color(0xd8d8d8),
            },
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
    }

    pub fn surface_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn muted(&self) -> Style {
        Style::default().fg(self.text2)
    }

    pub fn subtle(&self) -> Style {
        Style::default().fg(self.text3)
    }

    pub fn accent_pill(&self) -> Style {
        Style::default()
            .fg(self.accent_fg)
            .bg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn chip_style(&self, active: bool) -> Style {
        if active {
            Style::default()
                .fg(self.chip_active_fg)
                .bg(self.chip_active_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(self.text).bg(self.chip)
        }
    }

    pub fn tab_style(&self, active: bool, incognito: bool) -> Style {
        match (active, incognito) {
            (true, true) => Style::default()
                .fg(self.incognito)
                .bg(self.surface2)
                .add_modifier(Modifier::BOLD),
            (true, false) => Style::default()
                .fg(self.text)
                .bg(self.surface2)
                .add_modifier(Modifier::BOLD),
            (false, true) => Style::default().fg(self.incognito).bg(self.surface),
            (false, false) => Style::default().fg(self.text2).bg(self.surface),
        }
    }

    pub fn border_style(&self, focused: bool, incognito: bool) -> Style {
        if focused {
            let color = if incognito { self.incognito } else { self.accent };
            Style::default().fg(color)
        } else if incognito {
            Style::default().fg(self.incognito_border)
        } else {
            Style::default().fg(self.border)
        }
    }

    /// Blends an ambient video frame color `(r, g, b)` with the theme border so
    /// player frames subtly glow with the video's dominant color.
    pub fn ambient_border(&self, ambient_rgb: Option<(u8, u8, u8)>) -> Color {
        let Some((ar, ag, ab)) = ambient_rgb else {
            return self.border;
        };
        let (br, bg, bb) = match self.border {
            Color::Rgb(r, g, b) => (r, g, b),
            _ => (0x30, 0x30, 0x30),
        };
        let mix = |a: u8, b: u8| ((a as u16 * 65 + b as u16 * 35) / 100) as u8;
        Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
    }

    pub fn accent_name(&self) -> &'static str {
        ACCENT_PALETTE
            .iter()
            .find(|(hex, _)| *hex == self.accent_hex)
            .map(|(_, name)| *name)
            .unwrap_or("Custom")
    }
}

/// Cycles to the next accent color in [`ACCENT_PALETTE`].
pub fn next_accent(current: u32) -> u32 {
    let idx = ACCENT_PALETTE
        .iter()
        .position(|(hex, _)| *hex == current)
        .unwrap_or(0);
    ACCENT_PALETTE[(idx + 1) % ACCENT_PALETTE.len()].0
}

/// Picks crisp white or dark ink for text drawn on top of `hex`.
fn contrasting_fg(hex: u32) -> Color {
    let r = ((hex >> 16) & 0xff) as f32;
    let g = ((hex >> 8) & 0xff) as f32;
    let b = (hex & 0xff) as f32;
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    if luma > 165.0 {
        rgb_color(0x0f0f0f)
    } else {
        rgb_color(0xffffff)
    }
}

/// Returns true when the active UI language uses right-to-left script (Arabic).
pub fn is_rtl_language(lang: AppLanguage) -> bool {
    matches!(lang, AppLanguage::Arabic)
}

/// Reorders bidirectional text (e.g. Arabic UI strings or mixed RTL/LTR comments)
/// into visual display order for terminals that do not perform full UAX #9 BiDi.
pub fn format_bidi(text: &str, rtl_context: bool) -> String {
    if text.is_ascii() {
        return text.to_string();
    }
    let has_rtl_char = text.chars().any(is_rtl_char);
    if !has_rtl_char && !rtl_context {
        return text.to_string();
    }
    let default_level = if rtl_context {
        Some(unicode_bidi::Level::rtl())
    } else {
        None
    };
    let bidi = BidiInfo::new(text, default_level);
    let mut out = String::with_capacity(text.len());
    for (idx, para) in bidi.paragraphs.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let line = para.range.clone();
        out.push_str(&bidi.reorder_line(para, line));
    }
    out
}

fn is_rtl_char(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF
    )
}

/// Fits `text` cleanly into `max_cols` terminal cells without splitting grapheme
/// clusters (preserving Vietnamese diacritics, emoji, and wide CJK glyphs).
pub fn fit_text(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    let clean = text.replace(['\r', '\n', '\t'], " ");
    let rtl = is_rtl_language(crate::core::i18n::language());
    let visual = format_bidi(&clean, rtl);
    if UnicodeWidthStr::width(visual.as_str()) <= max_cols {
        return visual;
    }
    if max_cols == 1 {
        return "…".into();
    }
    let mut out = String::new();
    let mut used = 0usize;
    let limit = max_cols - 1;
    for grapheme in visual.graphemes(true) {
        let w = UnicodeWidthStr::width(grapheme);
        if used + w > limit {
            break;
        }
        out.push_str(grapheme);
        used += w;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_all_themes_and_seven_accents() {
        assert_eq!(ThemeMode::ALL.len(), 4);
        assert_eq!(ACCENT_PALETTE.len(), 7);
        let dark = Theme::new(ThemeMode::Dark, 0xff0033);
        let tokyo = Theme::new(ThemeMode::TokyoNight, 0x3ea6ff);
        let light = Theme::new(ThemeMode::Light, 0x3ea6ff);
        let oled = Theme::new(ThemeMode::Oled, 0x2ba640);
        assert_eq!(dark.bg, Color::Rgb(0x1e, 0x1e, 0x2e));
        assert_eq!(tokyo.bg, Color::Rgb(0x1a, 0x1b, 0x26));
        assert_eq!(light.bg, Color::Rgb(0xff, 0xff, 0xff));
        assert_eq!(oled.bg, Color::Rgb(0x00, 0x00, 0x00));
        assert_eq!(dark.accent_name(), "Red");
        assert_eq!(tokyo.accent_name(), "Blue");
        assert_eq!(light.accent_name(), "Blue");
        assert_eq!(oled.accent_name(), "Green");
        assert_eq!(next_accent(0xff0033), 0xf0307e);
        assert_eq!(next_accent(0xffa000), 0xff0033);
    }

    #[test]
    fn ambient_border_blends_video_color_with_theme_border() {
        let oled = Theme::new(ThemeMode::Oled, 0xff0033);
        assert_eq!(oled.ambient_border(None), oled.border);
        let blended = oled.ambient_border(Some((200, 100, 50)));
        assert_ne!(blended, oled.border);
        assert!(matches!(blended, Color::Rgb(r, g, b) if r > g && g > b));
    }

    #[test]
    fn fit_text_preserves_vietnamese_cjk_and_handles_arabic_bidi() {
        let vi = "Lập trình Rust hệ thống cực mượt";
        let fitted = fit_text(vi, 12);
        assert!(UnicodeWidthStr::width(fitted.as_str()) <= 12);
        assert!(fitted.ends_with('…'));

        let cjk = "日本語テスト文字列";
        let fitted_cjk = fit_text(cjk, 7);
        assert!(UnicodeWidthStr::width(fitted_cjk.as_str()) <= 7);

        let ar = format_bidi("مرحبا StreamTube", true);
        assert!(!ar.is_empty());
        assert!(is_rtl_language(AppLanguage::Arabic));
        assert!(!is_rtl_language(AppLanguage::Vietnamese));
    }
}

