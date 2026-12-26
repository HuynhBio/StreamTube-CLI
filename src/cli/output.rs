//! ANSI table renderer (Unicode-width aware for Vietnamese/CJK/emoji),
//! JSON serializer for `--json`, progress bar formatting, and Unicode half-block QR codes.
use anyhow::{Result, anyhow};
use qrcode::{Color, QrCode};
use serde::Serialize;
use std::io::IsTerminal;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Output formatting configuration derived from CLI flags and TTY detection.
#[derive(Clone, Copy, Debug)]
pub struct OutputConfig {
    pub json: bool,
    pub color: bool,
}

impl OutputConfig {
    pub fn new(json: bool, no_color: bool) -> Self {
        let tty = std::io::stdout().is_terminal();
        let env_no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Self {
            json,
            color: !json && !no_color && !env_no_color && tty,
        }
    }

    pub fn style<'a>(&self, code: &str, text: &'a str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, text: &str) -> String {
        self.style("1", text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.style("2", text)
    }

    pub fn red(&self, text: &str) -> String {
        self.style("31;1", text)
    }

    pub fn green(&self, text: &str) -> String {
        self.style("32;1", text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.style("33;1", text)
    }

    pub fn cyan(&self, text: &str) -> String {
        self.style("36", text)
    }

    pub fn magenta(&self, text: &str) -> String {
        self.style("35;1", text)
    }

    /// Prints `value` as pretty JSON to stdout.
    pub fn print_json<T: Serialize>(&self, value: &T) -> Result<()> {
        println!("{}", serde_json::to_string_pretty(value)?);
        Ok(())
    }
}

/// Strips ANSI escape sequences (`\x1b[...m`) when computing visible terminal column width.
pub fn visible_width(s: &str) -> usize {
    let mut plain = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    UnicodeWidthStr::width(plain.as_str())
}

/// Truncates `text` cleanly at grapheme boundaries so its display width is at most `max_width`.
pub fn truncate_display(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    let clean: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
        .collect();
    if UnicodeWidthStr::width(clean.as_str()) <= max_width {
        return clean;
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let target = max_width - 1;
    let mut out = String::new();
    let mut w = 0usize;
    for g in clean.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if w + gw > target {
            break;
        }
        out.push_str(g);
        w += gw;
    }
    out.push('…');
    out
}

/// Pads `cell` on the right with spaces to reach `width` display columns.
pub fn pad_right(cell: &str, width: usize) -> String {
    let vis = visible_width(cell);
    if vis >= width {
        cell.to_string()
    } else {
        format!("{cell}{}", " ".repeat(width - vis))
    }
}

/// Column definition for [`render_table`].
#[derive(Clone, Debug)]
pub struct Column {
    pub title: String,
    pub max_width: usize,
    pub align_right: bool,
}

impl Column {
    pub fn left(title: impl Into<String>, max_width: usize) -> Self {
        Self {
            title: title.into(),
            max_width,
            align_right: false,
        }
    }

    pub fn right(title: impl Into<String>, max_width: usize) -> Self {
        Self {
            title: title.into(),
            max_width,
            align_right: true,
        }
    }
}

/// Renders a crisp Unicode-aligned terminal table with optional ANSI styling.
pub fn render_table(columns: &[Column], rows: &[Vec<String>], cfg: OutputConfig) -> String {
    if columns.is_empty() {
        return String::new();
    }
    let mut widths: Vec<usize> = columns
        .iter()
        .map(|c| visible_width(&c.title).min(c.max_width))
        .collect();

    let truncated_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            columns
                .iter()
                .enumerate()
                .map(|(i, col)| {
                    let raw = row.get(i).map(String::as_str).unwrap_or("");
                    // If cell already contains ANSI escapes, preserve styling and measure visible width.
                    let cell = if raw.contains('\x1b') {
                        raw.to_string()
                    } else {
                        truncate_display(raw, col.max_width)
                    };
                    let vw = visible_width(&cell).min(col.max_width);
                    if vw > widths[i] {
                        widths[i] = vw;
                    }
                    cell
                })
                .collect()
        })
        .collect();

    let mut out = String::new();
    // Header
    for (i, col) in columns.iter().enumerate() {
        if i > 0 {
            out.push_str("  ");
        }
        let title = truncate_display(&col.title, widths[i]);
        let padded = if col.align_right {
            let pad = widths[i].saturating_sub(visible_width(&title));
            format!("{}{title}", " ".repeat(pad))
        } else {
            pad_right(&title, widths[i])
        };
        out.push_str(&cfg.bold(&padded));
    }
    out.push('\n');

    // Divider
    let total_w: usize = widths.iter().sum::<usize>() + columns.len().saturating_sub(1) * 2;
    let divider = "─".repeat(total_w);
    out.push_str(&cfg.dim(&divider));
    out.push('\n');

    // Rows
    for row in &truncated_rows {
        for (i, col) in columns.iter().enumerate() {
            if i > 0 {
                out.push_str("  ");
            }
            let cell = &row[i];
            let vis = visible_width(cell);
            let pad = widths[i].saturating_sub(vis);
            if col.align_right {
                out.push_str(&" ".repeat(pad));
                out.push_str(cell);
            } else {
                out.push_str(cell);
                if i + 1 < columns.len() {
                    out.push_str(&" ".repeat(pad));
                }
            }
        }
        out.push('\n');
    }
    out
}

/// Formats an ASCII/Unicode progress bar of `width` characters (`0.0..=1.0`).
pub fn format_progress_bar(progress: f32, width: usize) -> String {
    let p = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = (p * width as f32).round() as usize;
    let filled = filled.min(width);
    let empty = width.saturating_sub(filled);
    format!("{}{}", "█".repeat(filled), "░".repeat(empty))
}

/// Renders `data` as a compact Unicode half-block (`█`, `▀`, `▄`, ` `) QR code
/// with a 2-module quiet zone so phone cameras scan reliably on any terminal.
pub fn render_qr_unicode(data: &str) -> Result<String> {
    let code = QrCode::new(data.as_bytes()).map_err(|e| anyhow!("QR encode failed: {e}"))?;
    let width = code.width();
    let quiet = 2usize;
    let full_w = width + quiet * 2;
    let is_dark = |x: usize, y: usize| -> bool {
        if x < quiet || y < quiet || x >= width + quiet || y >= width + quiet {
            return false;
        }
        code[(x - quiet, y - quiet)] == Color::Dark
    };

    let mut out = String::new();
    let mut y = 0usize;
    while y < full_w {
        for x in 0..full_w {
            let top = is_dark(x, y);
            let bottom = if y + 1 < full_w { is_dark(x, y + 1) } else { false };
            // White background = bright block, dark module = empty space on dark terminals
            // (inverted luminance preserves contrast on both dark and light terminal themes
            // because the quiet zone forms a solid bright border around the dark modules).
            let ch = match (top, bottom) {
                (true, true) => ' ',
                (true, false) => '▄',
                (false, true) => '▀',
                (false, false) => '█',
            };
            out.push(ch);
        }
        out.push('\n');
        y += 2;
    }
    Ok(out)
}

/// Parses `"85"`, `"85s"`, `"01:25"`, `"1:02:03"`, or `"1m25s"` into seconds.
pub fn parse_timestamp(input: &str) -> Option<f64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains(':') {
        return crate::core::api::json::parse_duration(s).map(|v| v as f64);
    }
    crate::core::route::parse_link_time(s)
}

/// Formats seconds as `MM:SS` or `H:MM:SS`.
pub fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".to_string();
    }
    crate::core::api::json::format_duration(secs as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_vietnamese_and_cjk_at_grapheme_boundaries() {
        assert_eq!(truncate_display("Tiếng Việt có dấu", 10), "Tiếng Việ…");
        assert_eq!(truncate_display("日本語テスト", 7), "日本語…");
        assert_eq!(truncate_display("short", 10), "short");
        assert_eq!(visible_width("\x1b[31;1mLIVE\x1b[0m"), 4);
    }

    #[test]
    fn renders_aligned_table_without_ansi_when_color_off() {
        let cfg = OutputConfig { json: false, color: false };
        let cols = vec![Column::left("ID", 12), Column::left("Title", 20), Column::right("Len", 8)];
        let rows = vec![
            vec!["abc12345678".into(), "Xin chào thế giới".into(), "10:25".into()],
            vec!["def98765432".into(), "Rust CLI".into(), "4:02".into()],
        ];
        let table = render_table(&cols, &rows, cfg);
        assert!(!table.contains('\x1b'));
        assert!(table.contains("Xin chào thế giới"));
        assert!(table.contains("10:25"));
    }

    #[test]
    fn renders_scannable_unicode_qr_code() {
        let qr = render_qr_unicode("http://192.168.1.10:54321/abcdef").unwrap();
        let lines: Vec<&str> = qr.lines().collect();
        assert!(lines.len() >= 14);
        assert!(qr.contains('█') && (qr.contains('▀') || qr.contains('▄')));
    }

    #[test]
    fn parses_timestamps_and_progress_bars() {
        assert_eq!(parse_timestamp("01:25"), Some(85.0));
        assert_eq!(parse_timestamp("1:02:03"), Some(3723.0));
        assert_eq!(parse_timestamp("1m30s"), Some(90.0));
        assert_eq!(parse_timestamp("42"), Some(42.0));
        assert_eq!(parse_timestamp("bad"), None);
        assert_eq!(format_progress_bar(0.5, 10), "█████░░░░░");
        assert_eq!(format_progress_bar(1.0, 4), "████");
        assert_eq!(format_progress_bar(0.0, 4), "░░░░");
    }
}

