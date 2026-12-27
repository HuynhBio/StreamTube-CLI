//! Vertical YouTube Shorts player inside the Terminal (`Route::Shorts`).
//!
//! Features:
//! - Centered 9:16 vertical viewport (supports `EmbeddedWid` 4K60, `PipWindow`,
//!   `InlineTerminal` Sextant `2×3` with bilingual subtitles, and `AudioOnly`)
//! - RAM preloading of up to **5 upcoming Shorts** via `core::player::shorts_preload`
//! - Auto-advance toggle (`settings.shorts_autoadvance`) + Loop toggle
//! - Preserves **Channel Shorts context** when opened from a channel's Shorts tab
//! - Side-by-side virtualized **Comments** panel (`render_comments_panel`)
//! - Upload date & view count (`show_shorts_date` / `show_shorts_views`), RYD dislikes,
//!   Subscribe button, Shazam v2 Music ID, Copy link, and Open in full WatchPage.
use super::comments::{CommentsState, render_comments_panel};
use super::watch::{format_time, render_bilingual_subtitle_overlay};
use crate::core::api::types::VideoItem;
use crate::core::i18n::t;
use crate::core::player::shorts_preload;
use crate::core::store;
use crate::tui::image_pool::ImagePool;
use crate::tui::player::{PlayerSession, RenderMode};
use crate::tui::sextant::BlockMode;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

/// Interactive actions emitted by [`render_shorts_page`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortsAction {
    PrevShort,
    NextShort,
    TogglePause,
    ToggleAutoAdvance,
    ToggleComments,
    CycleRenderMode,
    ToggleSubTranslate,
    ToggleSubscribe,
    IdentifyMusic,
    OpenInWatch,
    CopyLink,
    ClearChannelContext,
}

/// Output geometry returned by [`render_shorts_page`] for `--wid` overlay sync.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShortsRenderOutput {
    pub embed_rect: Option<Rect>,
    pub comments_visible_rows: usize,
}

/// Per-tab UI state for `Route::Shorts(Option<String>)`.
#[derive(Clone, Debug, Default)]
pub struct ShortsState {
    /// Initial requested Short video ID (if opened directly via link/card).
    pub seed_id: Option<String>,
    /// Optional channel title when opened from a channel's `Shorts` tab (preserves channel feed).
    pub channel_context: Option<String>,
    pub feed: Vec<VideoItem>,
    pub index: usize,
    pub continuation: Option<String>,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    /// Side-by-side virtualized comments panel toggle.
    pub comments_open: bool,
    pub comments: CommentsState,
    /// Tracks which Short ID we last hydrated comments from.
    pub hydrated_comment_id: Option<String>,
    /// Tracks `sess.eof_count` so auto-advance triggers once per completed Short.
    pub last_eof_count: u64,
    pub serial: u64,
}

impl ShortsState {
    pub fn new(seed_id: Option<String>) -> Self {
        Self {
            seed_id,
            ..Default::default()
        }
    }

    /// Creates a Shorts feed pinned to a channel's own Shorts tab items so Up/Down
    /// stays inside that channel's Shorts context (matching Desktop).
    pub fn with_channel_context(
        channel_name: String,
        items: Vec<VideoItem>,
        start_index: usize,
    ) -> Self {
        let index = start_index.min(items.len().saturating_sub(1));
        let seed_id = items.get(index).map(|v| v.id.clone());
        Self {
            seed_id,
            channel_context: Some(channel_name),
            feed: items,
            index,
            ..Default::default()
        }
    }

    pub fn current(&self) -> Option<&VideoItem> {
        self.feed.get(self.index)
    }

    pub fn has_text_input_focused(&self) -> bool {
        self.comments_open && self.comments.composer.is_some()
    }

    /// Appends unique Shorts into `self.feed`.
    pub fn append_unique(&mut self, incoming: Vec<VideoItem>) -> usize {
        let mut added = 0usize;
        for item in incoming {
            if !self.feed.iter().any(|v| v.id == item.id) {
                self.feed.push(item);
                added += 1;
            }
        }
        added
    }

    /// Advances to the next Short (`+1`) or previous Short (`-1`), returning the newly selected video.
    pub fn step(&mut self, delta: isize) -> Option<VideoItem> {
        if self.feed.is_empty() {
            return None;
        }
        let next = (self.index as isize + delta).clamp(0, self.feed.len().saturating_sub(1) as isize)
            as usize;
        if next == self.index {
            return None;
        }
        self.index = next;
        self.hydrated_comment_id = None;
        self.feed.get(self.index).cloned()
    }

    /// Returns true when the remaining feed ahead is running low and we should fetch more Shorts.
    pub fn should_fetch_more(&self) -> bool {
        self.channel_context.is_none()
            && !self.loading
            && !self.loading_more
            && self.continuation.is_some()
            && self.feed.len().saturating_sub(self.index) <= 4
    }

    /// Updates the global RAM preloader for up to 5 upcoming Shorts starting at `self.index`.
    pub fn sync_preload(&self, quality: u32, audio_only: bool, ready: bool) {
        if self.index < self.feed.len() {
            shorts_preload::update(&self.feed[self.index..], quality, audio_only, ready);
        } else {
            shorts_preload::suspend();
        }
    }
}

/// Computes a centered 9:16 vertical rectangle inside `bounds` (accounting for ~1:2 terminal cell aspect).
pub fn vertical_shorts_rect(bounds: Rect) -> Rect {
    if bounds.width < 12 || bounds.height < 8 {
        return bounds;
    }
    // Terminal cells are ~2x taller than wide, so a 9:16 portrait video has cell ratio ~ (9*2) : 16 = 1.125 * height.
    let ideal_w = ((bounds.height as f32) * 1.125).round() as u16;
    let w = ideal_w.clamp(22, bounds.width);
    let h = bounds.height;
    let x = bounds.x + (bounds.width.saturating_sub(w)) / 2;
    Rect::new(x, bounds.y, w, h)
}

/// Renders the vertical Shorts player + action rail + optional side-by-side virtualized Comments panel.
#[allow(clippy::too_many_arguments)]
pub fn render_shorts_page(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &ShortsState,
    sess: &mut PlayerSession,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> ShortsRenderOutput {
    if area.width < 26 || area.height < 10 {
        return ShortsRenderOutput::default();
    }

    // Split off side-by-side Comments panel when open (and wide enough).
    let (stage_area, comments_area) = if state.comments_open && area.width >= 76 {
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(area);
        (split[0], Some(split[1]))
    } else {
        (area, None)
    };

    // Top context banner (Channel Shorts context + preload counter + position)
    let stage_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(8), Constraint::Length(3)])
        .split(stage_area);

    let header_area = stage_chunks[0];
    let body_area = stage_chunks[1];
    let footer_area = stage_chunks[2];

    let s = store::settings_snapshot();
    let preload_ahead = s.shorts_preload.min(shorts_preload::MAX_AHEAD);
    let pos_lbl = if state.feed.is_empty() {
        "⚡ Shorts".to_string()
    } else {
        format!(
            "⚡ Shorts  {}/{}  •  RAM Preload: {}",
            state.index + 1,
            state.feed.len(),
            preload_ahead
        )
    };
    let header_right = header_area.x.saturating_add(header_area.width);
    let mut hx = header_area.x.saturating_add(1).min(header_right);
    let max_hw = header_right.saturating_sub(hx);
    let hw = (UnicodeWidthStr::width(pos_lbl.as_str()) as u16).min(max_hw);
    if hw > 0 {
        frame.render_widget(
            Paragraph::new(fit_text(&pos_lbl, hw as usize))
                .style(Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
            Rect::new(hx, header_area.y, hw, 1),
        );
    }
    hx = hx.saturating_add(hw).saturating_add(2).min(header_right);

    if let Some(ch_ctx) = &state.channel_context {
        let ctx_lbl = format!(" 👤 {}: {} [×] ", t("Channel Shorts"), fit_text(ch_ctx, 18));
        let cw = (UnicodeWidthStr::width(ctx_lbl.as_str()) as u16)
            .min(header_right.saturating_sub(hx));
        if cw >= 8 {
            let r = Rect::new(hx, header_area.y, cw, 1);
            frame.render_widget(Paragraph::new(ctx_lbl).style(theme.chip_style(true)), r);
            hits.push(r, HitAction::Shorts(ShortsAction::ClearChannelContext));
        }
    }

    // Center portrait viewport + right action rail
    let rail_w = if body_area.width >= 48 { 20u16 } else { 0u16 };
    let video_bounds = Rect::new(
        body_area.x,
        body_area.y,
        body_area.width.saturating_sub(rail_w),
        body_area.height,
    );
    let portrait = vertical_shorts_rect(video_bounds);
    let mut embed_rect = None;

    let is_hd_inline = sess.active_mode == RenderMode::InlineTerminal
        && images.protocol().supports_inline_hd_video();
    let mode_lbl = if is_hd_inline {
        if images.protocol() == crate::tui::image_pool::ImageProtocol::Kitty {
            "Inline (Kitty HD)"
        } else {
            "Inline (HD)"
        }
    } else {
        sess.active_mode.label()
    };
    let ambient_col = theme.ambient_border(sess.ambient_rgb.map(|c| c.to_tuple()));
    let block = Block::default()
        .title(format!(
            " {} [{mode_lbl}] ",
            if sess.paused { "⏸" } else { "▶" },
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ambient_col))
        .style(if is_hd_inline {
            Style::default().bg(Color::Reset)
        } else {
            Style::default().bg(Color::Rgb(0, 0, 0))
        });
    let inner = block.inner(portrait);
    frame.render_widget(block, portrait);

    let block_mode = images
        .protocol()
        .block_mode()
        .unwrap_or(BlockMode::Sextant);

    if state.loading && state.feed.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(" ◌ {}… ", t("Loading Shorts"))).style(theme.muted()),
            inner,
        );
    } else if let Some(err) = &state.error
        && state.feed.is_empty()
    {
        frame.render_widget(
            Paragraph::new(fit_text(err, inner.width as usize))
                .style(Style::default().fg(theme.error)),
            inner,
        );
    } else if state.feed.is_empty() {
        frame.render_widget(
            Paragraph::new(" ◌ No Shorts loaded — press Ctrl+R to retry ").style(theme.muted()),
            inner,
        );
    } else if let Some(err) = &sess.error {
        let msg = format!("⚠ {err}\n\nPress [↓] Next Short or [v] Switch mode");
        frame.render_widget(
            Paragraph::new(msg)
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(theme.error)),
            inner,
        );
    } else {
        match sess.active_mode {
            RenderMode::EmbeddedWid => {
                embed_rect = Some(inner);
                let hint = format!("⚡ 9:16 4K60 ({}×{})", inner.width, inner.height);
                frame.render_widget(
                    Paragraph::new(fit_text(&hint, inner.width as usize))
                        .style(Style::default().fg(theme.text3).bg(Color::Rgb(0, 0, 0))),
                    Rect::new(inner.x, inner.y + inner.height / 2, inner.width, 1),
                );
            }
            RenderMode::InlineTerminal => {
                if images.protocol().supports_inline_hd_video() {
                    let sub_h: u16 = if sess.captions_enabled && inner.height >= 8 { 2 } else { 0 };
                    let vid_rect = Rect::new(
                        inner.x,
                        inner.y,
                        inner.width,
                        inner.height.saturating_sub(sub_h).max(2),
                    );
                    let (cw, ch) = images.font_size();
                    sess.update_inline_frame_kitty(vid_rect.width, vid_rect.height, cw, ch);
                    embed_rect = Some(vid_rect);
                    if sess.latest_kitty_frame.is_none() {
                        let cy = vid_rect.y + vid_rect.height / 2;
                        frame.render_widget(
                            Paragraph::new(fit_text(" ◌ Loading Short… ", vid_rect.width as usize))
                                .style(theme.muted()),
                            Rect::new(vid_rect.x, cy, vid_rect.width, 1),
                        );
                    }
                    if sub_h > 0 {
                        let sub_rect = Rect::new(
                            inner.x,
                            vid_rect.y + vid_rect.height,
                            inner.width,
                            sub_h,
                        );
                        render_bilingual_subtitle_overlay(frame, sub_rect, sess, theme);
                    }
                } else {
                    sess.update_inline_frame(inner.width, inner.height, block_mode);
                    if let Some(grid) = &sess.inline_grid {
                        frame.render_widget(grid, inner);
                    } else if let Some(cur) = state.current() {
                        images.render_url(
                            &cur.thumbnail,
                            frame,
                            inner,
                            Style::default().bg(Color::Rgb(0, 0, 0)),
                        );
                    }
                    render_bilingual_subtitle_overlay(frame, inner, sess, theme);
                }
            }
            RenderMode::PipWindow | RenderMode::AudioOnly | RenderMode::Auto => {
                if let Some(cur) = state.current() {
                    images.render_url(
                        &cur.thumbnail,
                        frame,
                        inner,
                        Style::default().bg(theme.surface),
                    );
                }
                render_bilingual_subtitle_overlay(frame, inner, sess, theme);
            }
        }
    }

    // Right vertical action rail beside the portrait frame
    if rail_w > 0 {
        let rail = Rect::new(
            body_area.x + video_bounds.width + 1,
            body_area.y + 1,
            rail_w.saturating_sub(2),
            body_area.height.saturating_sub(2),
        );
        render_shorts_rail(frame, rail, state, sess, theme, hits);
    }

    // Bottom metadata strip: title, channel + Subscribe, views/date, progress bar
    render_shorts_footer(frame, footer_area, state, sess, theme, hits);

    // Optional Side-by-side virtualized Comments panel
    let comments_visible_rows = if let Some(c_area) = comments_area {
        let c_block = Block::default()
            .title(format!(" 💬 {} ({}) ", t("Comments"), state.comments.items.len()))
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(theme.border))
            .style(theme.surface_style());
        let c_inner = c_block.inner(c_area);
        frame.render_widget(c_block, c_area);
        render_comments_panel(frame, c_inner, &state.comments, sess.time, theme, hits)
    } else {
        1
    };

    ShortsRenderOutput {
        embed_rect,
        comments_visible_rows,
    }
}

fn render_shorts_rail(
    frame: &mut Frame<'_>,
    rail: Rect,
    state: &ShortsState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let s = store::settings_snapshot();
    let likes = sess
        .watch_info
        .as_ref()
        .and_then(|w| w.likes_text.as_deref())
        .unwrap_or("—");
    let dislikes = sess
        .dislike_count
        .map(|d| d.to_string())
        .unwrap_or_else(|| "—".into());

    let mut items: Vec<(String, bool, ShortsAction)> = vec![
        (" ▲ Prev [↑] ".into(), false, ShortsAction::PrevShort),
        (" ▼ Next [↓] ".into(), false, ShortsAction::NextShort),
        (
            if sess.paused {
                " ▶ Play ".into()
            } else {
                " ⏸ Pause ".into()
            },
            !sess.paused,
            ShortsAction::TogglePause,
        ),
        (
            format!(" 💬 {} ", state.comments.items.len()),
            state.comments_open,
            ShortsAction::ToggleComments,
        ),
        (
            format!(" ⏩ Auto:{} ", if s.shorts_autoadvance { "ON" } else { "OFF" }),
            s.shorts_autoadvance,
            ShortsAction::ToggleAutoAdvance,
        ),
        (
            format!(" 🖥 {} ", sess.active_mode.label()),
            false,
            ShortsAction::CycleRenderMode,
        ),
        (
            format!(" 🌐 Sub:{} ", if s.sub_translate { "ON" } else { "OFF" }),
            s.sub_translate,
            ShortsAction::ToggleSubTranslate,
        ),
        (
            if sess.shazam_busy {
                " 🎙 … ".into()
            } else {
                " 🎙 Shazam ".into()
            },
            sess.shazam_result.is_some(),
            ShortsAction::IdentifyMusic,
        ),
        (" ↗ Watch ".into(), false, ShortsAction::OpenInWatch),
        (" 📋 Copy ".into(), false, ShortsAction::CopyLink),
    ];

    let mut y = rail.y;
    // Likes / RYD Dislikes stat badge
    if y < rail.y + rail.height {
        let stat = if s.shorts_show_dislike {
            format!("👍 {likes}  👎 {dislikes}")
        } else {
            format!("👍 {likes}")
        };
        frame.render_widget(
            Paragraph::new(fit_text(&stat, rail.width as usize)).style(theme.muted()),
            Rect::new(rail.x, y, rail.width, 1),
        );
        y += 2;
    }

    for (lbl, active, act) in items.drain(..) {
        if y >= rail.y + rail.height {
            break;
        }
        let r = Rect::new(rail.x, y, rail.width, 1);
        frame.render_widget(
            Paragraph::new(fit_text(&lbl, rail.width as usize)).style(theme.chip_style(active)),
            r,
        );
        hits.push(r, HitAction::Shorts(act));
        y += 2.min((rail.y + rail.height).saturating_sub(y));
    }
}

fn render_shorts_footer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &ShortsState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let s = store::settings_snapshot();
    let cur = state.current();
    let title = sess
        .video
        .as_ref()
        .map(|v| v.title.as_str())
        .filter(|t| !t.is_empty())
        .or_else(|| cur.map(|v| v.title.as_str()))
        .unwrap_or("");
    let channel = sess
        .watch_info
        .as_ref()
        .map(|w| w.channel.name.as_str())
        .filter(|c| !c.is_empty())
        .or_else(|| cur.map(|v| v.channel_name.as_str()))
        .unwrap_or("");
    let channel_id = sess
        .watch_info
        .as_ref()
        .map(|w| w.channel.id.as_str())
        .filter(|c| !c.is_empty())
        .or_else(|| cur.and_then(|v| v.channel_id.as_deref()));

    // Row 0: Title
    frame.render_widget(
        Paragraph::new(fit_text(title, area.width as usize))
            .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(area.x, area.y, area.width, 1),
    );

    // Row 1: Channel + Subscribe + Views/Date
    if area.height >= 2 {
        let mut meta = vec![format!("@{channel}")];
        if s.show_shorts_views
            && let Some(v) = sess
                .watch_info
                .as_ref()
                .map(|w| w.views_text.as_str())
                .filter(|v| !v.is_empty())
                .or_else(|| cur.and_then(|c| c.views_text.as_deref()))
            {
                meta.push(v.to_string());
            }
        if s.show_shorts_date
            && let Some(d) = sess
                .watch_info
                .as_ref()
                .map(|w| w.date_text.as_str())
                .filter(|d| !d.is_empty())
                .or_else(|| cur.and_then(|c| c.published_text.as_deref()))
            {
                meta.push(d.to_string());
            }
        let sub_btn_w = if s.shorts_show_subscribe && channel_id.is_some() {
            15u16
        } else {
            0u16
        };
        let meta_w = area.width.saturating_sub(sub_btn_w + 1);
        frame.render_widget(
            Paragraph::new(fit_text(&meta.join(" • "), meta_w as usize)).style(theme.muted()),
            Rect::new(area.x, area.y + 1, meta_w, 1),
        );
        if sub_btn_w > 0
            && let Some(cid) = channel_id
        {
            let subbed = store::is_subscribed(cid);
            let lbl = if subbed {
                format!(" ✓ {} ", t("Subscribed"))
            } else {
                format!(" + {} ", t("Subscribe"))
            };
            let r = Rect::new(area.x + area.width - sub_btn_w, area.y + 1, sub_btn_w, 1);
            frame.render_widget(
                Paragraph::new(fit_text(&lbl, sub_btn_w as usize)).style(if subbed {
                    theme.chip_style(true)
                } else {
                    theme.accent_pill()
                }),
                r,
            );
            hits.push(r, HitAction::Shorts(ShortsAction::ToggleSubscribe));
        }
    }

    // Row 2: Compact playback progress bar
    if area.height >= 3 {
        let ratio = if sess.duration > 0.0 {
            (sess.time / sess.duration).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t_lbl = format!(" {}/{} ", format_time(sess.time), format_time(sess.duration));
        let tw = UnicodeWidthStr::width(t_lbl.as_str()) as u16;
        let bar_w = area.width.saturating_sub(tw) as usize;
        let filled = ((bar_w as f64) * ratio).round() as usize;
        let bar = format!(
            "{}{}",
            "━".repeat(filled.min(bar_w)),
            "─".repeat(bar_w.saturating_sub(filled))
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(bar, Style::default().fg(theme.accent)),
                Span::styled(t_lbl, theme.subtle()),
            ]))
            .wrap(Wrap { trim: false }),
            Rect::new(area.x, area.y + 2, area.width, 1),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_channel_shorts_context_and_steps_cleanly() {
        let items: Vec<VideoItem> = (0..6)
            .map(|i| VideoItem {
                id: format!("short_{i}"),
                title: format!("Short #{i}"),
                is_short: true,
                ..Default::default()
            })
            .collect();
        let mut st = ShortsState::with_channel_context("RustChannel".into(), items, 2);
        assert_eq!(st.channel_context.as_deref(), Some("RustChannel"));
        assert_eq!(st.current().unwrap().id, "short_2");
        assert!(!st.should_fetch_more());

        let next = st.step(1).unwrap();
        assert_eq!(next.id, "short_3");
        let prev = st.step(-1).unwrap();
        assert_eq!(prev.id, "short_2");

        // Portrait geometry stays centered inside wide stage.
        let r = vertical_shorts_rect(Rect::new(0, 0, 120, 30));
        assert!(r.x > 0 && r.width < 120 && r.height == 30);
    }
}

