//! Responsive video card grid widget with asynchronous terminal thumbnails
//! (Kitty / Sixel / iTerm2 / Alacritty Sextant `2×3` / Quadrant / Half-block),
//! AI & LIVE & Offline badges, watched progress bars, and mouse hitboxes.
use super::{HitAction, HitMap};
use crate::core::ai_detect::{self, AiStatus};
use crate::core::api::types::VideoItem;
use crate::core::offline;
use crate::core::store;
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

/// Computes responsive grid geometry `(columns, card_width, card_height)` for `area`.
pub fn grid_geometry(area: Rect, configured_columns: u32) -> (usize, u16, u16) {
    let cols = if configured_columns > 0 {
        (configured_columns as usize).clamp(1, 6)
    } else if area.width >= 145 {
        4
    } else if area.width >= 102 {
        3
    } else if area.width >= 64 {
        2
    } else {
        1
    };
    let gap = 1u16;
    let total_gaps = gap.saturating_mul(cols.saturating_sub(1) as u16);
    let card_w = area.width.saturating_sub(total_gaps) / (cols as u16).max(1);
    let thumb_h = ((card_w.saturating_sub(2)) * 9 / 32).clamp(5, 11);
    // Border (2) + Thumbnail (thumb_h) + Title (2) + Channel & Meta (2) = thumb_h + 6
    let card_h = thumb_h + 6;
    (cols, card_w.max(16), card_h)
}

/// Renders a scrollable grid of [`VideoItem`] cards into `area`.
/// Returns `(columns, visible_rows)` so the caller can drive keyboard navigation and scrolling.
#[allow(clippy::too_many_arguments)]
pub fn render_video_grid(
    frame: &mut Frame<'_>,
    area: Rect,
    videos: &[VideoItem],
    selected: usize,
    scroll_row: usize,
    focused: bool,
    incognito: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> (usize, usize) {
    if area.width < 18 || area.height < 8 {
        return (1, 1);
    }
    let settings = store::settings_snapshot();
    let (cols, card_w, card_h) = grid_geometry(area, settings.grid_columns);
    let visible_rows = ((area.height + 1) / (card_h + 1)).max(1) as usize;

    let start_idx = scroll_row.saturating_mul(cols);
    let max_items = visible_rows.saturating_mul(cols);

    for (slot, video) in videos.iter().skip(start_idx).take(max_items).enumerate() {
        let abs_idx = start_idx + slot;
        let row = slot / cols;
        let col = slot % cols;
        let x = area.x + (col as u16) * (card_w + 1);
        let y = area.y + (row as u16) * (card_h + 1);
        if y + card_h > area.y + area.height + 1 {
            break;
        }
        let clipped_h = card_h.min(area.y + area.height - y);
        let card_rect = Rect::new(x, y, card_w.min(area.x + area.width - x), clipped_h);
        let is_selected = abs_idx == selected;

        render_single_card(
            frame,
            card_rect,
            video,
            is_selected && focused,
            is_selected,
            incognito,
            settings.mark_ai_videos,
            settings.hide_view_counts,
            images,
            theme,
        );
        hits.push(card_rect, HitAction::OpenCard(abs_idx));
    }

    (cols, visible_rows)
}

#[allow(clippy::too_many_arguments)]
fn render_single_card(
    frame: &mut Frame<'_>,
    rect: Rect,
    video: &VideoItem,
    highlighted: bool,
    selected: bool,
    incognito: bool,
    mark_ai: bool,
    hide_views: bool,
    images: &mut ImagePool,
    theme: &Theme,
) {
    let border_style = if highlighted {
        theme.border_style(true, incognito)
    } else if selected {
        Style::default().fg(theme.text2)
    } else {
        Style::default().fg(theme.border)
    };
    let bg_style = if highlighted {
        Style::default().bg(theme.surface2)
    } else {
        Style::default().bg(theme.surface)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(border_style)
        .style(bg_style);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.width < 6 || inner.height < 4 {
        return;
    }

    let meta_lines = 4u16.min(inner.height.saturating_sub(2));
    let thumb_h = inner.height.saturating_sub(meta_lines);
    let thumb_rect = Rect::new(inner.x, inner.y, inner.width, thumb_h);

    // ── Thumbnail artwork via ImagePool (Kitty / Sixel / iTerm2 / Sextant 2×3) ──
    let thumb_url = if video.thumbnail.is_empty() && !video.id.is_empty() {
        format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", video.id)
    } else {
        video.thumbnail.clone()
    };
    images.render_url(&thumb_url, frame, thumb_rect, Style::default().bg(theme.chip));

    // ── Overlay corner badges on thumbnail (only if non-bitmap or top/bottom strip) ──
    if !images.protocol().is_native_bitmap() && thumb_rect.height >= 2 {
        // Top-left AI badge (if enabled).
        if mark_ai
            && let Some(det) = ai_detect::detect_video(video)
        {
            let (badge, color) = match det.status {
                AiStatus::Ai => (" AI ", theme.ai_badge),
                AiStatus::UsesAi => (" AI+ ", theme.link),
                AiStatus::Suspected => (" AI? ", theme.warning),
            };
            let bw = UnicodeWidthStr::width(badge) as u16;
            if bw <= thumb_rect.width {
                frame.render_widget(
                    Paragraph::new(badge).style(
                        Style::default()
                            .fg(theme.bg)
                            .bg(color)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Rect::new(thumb_rect.x, thumb_rect.y, bw, 1),
                );
            }
        }

        // Top-right offline / live badge.
        let is_offline = offline::info_for(&video.id).is_some();
        let right_badge = if video.is_live {
            Some((" ● LIVE ", theme.live))
        } else if is_offline {
            Some((" Offline ", theme.offline_badge))
        } else {
            None
        };
        if let Some((text, color)) = right_badge {
            let bw = UnicodeWidthStr::width(text) as u16;
            if bw <= thumb_rect.width {
                frame.render_widget(
                    Paragraph::new(text).style(
                        Style::default()
                            .fg(theme.accent_fg)
                            .bg(color)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Rect::new(thumb_rect.x + thumb_rect.width - bw, thumb_rect.y, bw, 1),
                );
            }
        }

        // Bottom-right duration + watched progress bar.
        let bottom_y = thumb_rect.y + thumb_rect.height - 1;
        if let Some((pos, dur)) = store::playback_position(&video.id)
            && dur > 1.0
            && pos > 2.0
        {
            let ratio = (pos / dur).clamp(0.0, 1.0);
            let filled = ((thumb_rect.width as f64) * ratio).round() as usize;
            let bar = format!(
                "{}{}",
                "━".repeat(filled.min(thumb_rect.width as usize)),
                "─".repeat((thumb_rect.width as usize).saturating_sub(filled))
            );
            frame.render_widget(
                Paragraph::new(bar).style(Style::default().fg(theme.accent).bg(theme.bg)),
                Rect::new(thumb_rect.x, bottom_y, thumb_rect.width, 1),
            );
        }
        if let Some(dur_text) = video.duration_text.as_deref().filter(|s| !s.is_empty())
            && !video.is_live
        {
            let dur = format!(" {dur_text} ");
            let dw = UnicodeWidthStr::width(dur.as_str()) as u16;
            if dw <= thumb_rect.width {
                frame.render_widget(
                    Paragraph::new(dur).style(
                        Style::default()
                            .fg(theme.text)
                            .bg(theme.bg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Rect::new(thumb_rect.x + thumb_rect.width - dw, bottom_y, dw, 1),
                );
            }
        }
    }

    // ── Title (up to 2 wrapped lines) + Channel + Meta ──
    let meta_y = inner.y + thumb_h;
    let w = inner.width as usize;
    let (title_l1, title_l2) = split_two_lines(&video.title, w);
    let title_style = Style::default()
        .fg(theme.text)
        .bg(bg_style.bg.unwrap_or(theme.surface))
        .add_modifier(if highlighted { Modifier::BOLD } else { Modifier::empty() });

    if meta_y < inner.y + inner.height {
        frame.render_widget(
            Paragraph::new(title_l1).style(title_style),
            Rect::new(inner.x, meta_y, inner.width, 1),
        );
    }
    if meta_y + 1 < inner.y + inner.height {
        frame.render_widget(
            Paragraph::new(title_l2).style(title_style),
            Rect::new(inner.x, meta_y + 1, inner.width, 1),
        );
    }
    if meta_y + 2 < inner.y + inner.height {
        let ch = fit_text(&video.channel_name, w);
        frame.render_widget(
            Paragraph::new(ch).style(Style::default().fg(theme.text2).bg(bg_style.bg.unwrap_or(theme.surface))),
            Rect::new(inner.x, meta_y + 2, inner.width, 1),
        );
    }
    if meta_y + 3 < inner.y + inner.height {
        let mut parts: Vec<&str> = Vec::new();
        if !hide_views
            && let Some(v) = video.views_text.as_deref().filter(|s| !s.is_empty())
        {
            parts.push(v);
        }
        if let Some(p) = video.published_text.as_deref().filter(|s| !s.is_empty()) {
            parts.push(p);
        }
        if video.is_live {
            parts.push("LIVE");
        }
        let meta = fit_text(&parts.join(" • "), w);
        let line = if video.is_members_only {
            Line::from(vec![
                Span::styled("★ ", Style::default().fg(theme.members)),
                Span::styled(meta, Style::default().fg(theme.text3)),
            ])
        } else {
            Line::from(Span::styled(meta, Style::default().fg(theme.text3)))
        };
        frame.render_widget(
            Paragraph::new(line).style(bg_style),
            Rect::new(inner.x, meta_y + 3, inner.width, 1),
        );
    }
}

/// Splits a video title cleanly into two grapheme-safe lines fitting `max_cols`.
fn split_two_lines(title: &str, max_cols: usize) -> (String, String) {
    if max_cols == 0 {
        return (String::new(), String::new());
    }
    let clean = title.replace(['\r', '\n', '\t'], " ");
    if UnicodeWidthStr::width(clean.as_str()) <= max_cols {
        return (fit_text(&clean, max_cols), String::new());
    }
    let mut line1 = String::new();
    let mut rest = String::new();
    let mut used = 0usize;
    let mut overflow = false;
    for word in clean.split_whitespace() {
        let ww = UnicodeWidthStr::width(word);
        let sep = if line1.is_empty() { 0 } else { 1 };
        if !overflow && used + sep + ww <= max_cols {
            if sep == 1 {
                line1.push(' ');
                used += 1;
            }
            line1.push_str(word);
            used += ww;
        } else {
            overflow = true;
            if !rest.is_empty() {
                rest.push(' ');
            }
            rest.push_str(word);
        }
    }
    if line1.is_empty() {
        return (fit_text(&clean, max_cols), String::new());
    }
    (fit_text(&line1, max_cols), fit_text(&rest, max_cols))
}
