//! Interactive terminal user interface (`ratatui` + `crossterm`) for StreamTube-CLI.
//!
//! Features:
//! - Event-driven 0% idle CPU loop with panic-safe terminal restoration
//! - Full keyboard (51 customizable shortcuts + optional Vim mode) and mouse support
//! - Browser-style multi-tab bar (pinned tabs, background tab order, incognito tabs)
//! - Adaptive sidebar (expanded / collapsed icon rail / slide-over drawer)
//! - Multi-protocol async thumbnail renderer (Kitty / Sixel / iTerm2 / Alacritty Sextant `2×3` / Quadrant / Half-block)
//! - Dark / Light / OLED themes + 7 Desktop accents + 16 synchronized interface languages
pub mod app;
pub mod clipboard;
pub mod image_pool;
pub mod keymap;
pub mod kitty_video;
pub mod pages;
pub mod player;
pub mod sextant;
pub mod theme;
pub mod video_embed;
pub mod widgets;

use anyhow::Result;

/// Launches the full-screen interactive StreamTube TUI.
pub fn run(initial_incognito: bool) -> Result<()> {
    app::run_tui(initial_incognito)
}

