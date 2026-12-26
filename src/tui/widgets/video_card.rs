//! Terminal-native Master–Detail video list with a single high-detail preview pane
//! (Kitty / Sixel / iTerm2 / Sextant `2×3` thumbnail for the selected item only),
//! AI & LIVE & Offline badges, watched progress bars, and keyboard-first readability.
use super::{HitAction, HitMap};
use crate::core::ai_detect::{self, AiStatus};
use crate::core::api::types::VideoItem;
use crate::core::offline;
use crate::core::store;
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

/// Height of one compact item in the Master list (Title line + Channel/Meta line).
const ITEM_ROWS: u16 = 2;

/// Computes list geometry `(columns, item_width, item_height)` for `area`.
/// Always uses 1-column Master–Detail list layout for maximum terminal readability.
pub fn grid_geometry(area: Rect, _configured_columns: u32) -> (usize, u16, u16) {
    let list_w = if area.width >= 84 {
        (area.width * 62) / 100
    } else {
        area.width
    };
    (1, list_w.max(20), ITEM_ROWS)
}

/// Renders a terminal-native Master–Detail list of [`VideoItem`]s into `area`:
/// - Left pane (62% on wide terminals, 100% on narrow): compact 2-line scrollable list.
/// - Right pane (38% on `>= 84` cols): single high-detail thumbnail + metadata preview
///   for the currently selected video.
///
/// Returns `(columns = 1, visible_rows)` for keyboard navigation and scrolling.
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
    if area.width < 18 || area.height < 2 {
        return (1, 1);
    }
    let settings = store::settings_snapshot();
    let show_preview = area.width >= 84 && area.height >= 8;

    let (list_area, preview_area) = if show_preview {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);
        (panes[0], Some(panes[1]))
    } else {
        (area, None)
    };

    let visible_rows = (list_area.height / ITEM_ROWS).max(1) as usize;
    let start_idx = scroll_row;

    for (slot, video) in videos.iter().skip(start_idx).take(visible_rows).enumerate() {
        let abs_idx = start_idx + slot;
        let y = list_area.y + (slot as u16) * ITEM_ROWS;
        if y + ITEM_ROWS > list_area.y + list_area.height {
            break;
        }
        let row_rect = Rect::new(list_area.x, y, list_area.width, ITEM_ROWS);
        let is_selected = abs_idx == selected;

        render_list_row(
            frame,
            row_rect,
            video,
            is_selected && focused,
            is_selected,
            incognito,
            settings.mark_ai_videos,
            settings.hide_view_counts,
            theme,
        );
        hits.push(row_rect, HitAction::OpenCard(abs_idx));
    }

    if let Some(p_area) = preview_area
        && let Some(video) = videos.get(selected).or_else(|| videos.first())
    {
        render_preview_pane(
            frame,
            p_area,
            video,
            incognito,
            settings.mark_ai_videos,
            settings.hide_view_counts,
            images,
            theme,
        );
    }

    (1, visible_rows)
}

#[allow(clippy::too_many_arguments)]
fn render_list_row(
    frame: &mut Frame<'_>,
    rect: Rect,
    video: &VideoItem,
    highlighted: bool,
    selected: bool,
    incognito: bool,
    mark_ai: bool,
    hide_views: bool,
    theme: &Theme,
) {
    let row_bg = if highlighted {
        theme.surface2
    } else if selected {
        theme.surface
    } else {
        theme.bg
    };
    let bg_style = Style::default().bg(row_bg);
    frame.render_widget(Block::default().style(bg_style), rect);

    let accent_col = if incognito { theme.incognito } else { theme.accent };
    let marker = if highlighted {
        Span::styled(
            "▸ ",
            Style::default()
                .fg(accent_col)
                .bg(row_bg)
                .add_modifier(Modifier::BOLD),
        )
    } else if selected {
        Span::styled("› ", Style::default().fg(theme.text2).bg(row_bg))
    } else {
        Span::styled("  ", bg_style)
    };

    // Right-hand duration / live badge
    let dur_str = if video.is_live {
        " ● LIVE ".to_string()
    } else if let Some(d) = video.duration_text.as_deref().filter(|s| !s.is_empty()) {
        format!(" {d} ")
    } else {
        String::new()
    };
    let dur_w = UnicodeWidthStr::width(dur_str.as_str());

    // Inline badges
    let mut badges: Vec<(&str, ratatui::style::Color)> = Vec::new();
    if offline::info_for(&video.id).is_some() {
        badges.push(("[OFF]", theme.offline_badge));
    }
    if mark_ai
        && let Some(det) = ai_detect::detect_video(video)
    {
        match det.status {
            AiStatus::Ai => badges.push(("[AI]", theme.ai_badge)),
            AiStatus::UsesAi => badges.push(("[AI+]", theme.link)),
            AiStatus::Suspected => badges.push(("[AI?]", theme.warning)),
        }
    }
    let badges_w: usize = badges.iter().map(|(b, _)| b.len() + 1).sum();

    let avail_title = (rect.width as usize)
        .saturating_sub(2 + dur_w + badges_w + 1)
        .max(8);
    let title_text = fit_text(&video.title.replace(['\r', '\n', '\t'], " "), avail_title);
    let title_style = Style::default()
        .fg(theme.text)
        .bg(row_bg)
        .add_modifier(if highlighted {
            Modifier::BOLD
        } else {
            Modifier::empty()
        });

    let mut l1_spans = vec![marker, Span::styled(title_text, title_style)];
    for (b, col) in badges {
        l1_spans.push(Span::styled(" ", bg_style));
        l1_spans.push(Span::styled(
            b,
            Style::default()
                .fg(col)
                .bg(row_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(l1_spans)).style(bg_style),
        Rect::new(rect.x, rect.y, rect.width.saturating_sub(dur_w as u16), 1),
    );
    if dur_w > 0 && (dur_w as u16) < rect.width {
        let dur_style = if video.is_live {
            Style::default()
                .fg(theme.live)
                .bg(row_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text2).bg(row_bg)
        };
        frame.render_widget(
            Paragraph::new(dur_str).style(dur_style),
            Rect::new(rect.x + rect.width - dur_w as u16, rect.y, dur_w as u16, 1),
        );
    }

    // Line 2: Channel • Views • Published • Watched %
    if rect.height >= 2 {
        let mut parts: Vec<String> = Vec::new();
        if !video.channel_name.is_empty() {
            parts.push(video.channel_name.clone());
        }
        if !hide_views
            && let Some(v) = video.views_text.as_deref().filter(|s| !s.is_empty())
        {
            parts.push(v.to_string());
        }
        if let Some(p) = video.published_text.as_deref().filter(|s| !s.is_empty()) {
            parts.push(p.to_string());
        }
        if let Some((pos, dur)) = store::playback_position(&video.id)
            && dur > 1.0
            && pos > 2.0
        {
            let pct = ((pos / dur) * 100.0).clamp(1.0, 100.0) as u32;
            parts.push(format!("▶ {pct}%"));
        }
        let meta = fit_text(&parts.join(" • "), rect.width.saturating_sub(3) as usize);
        let mut l2 = vec![Span::styled("  ", bg_style)];
        if video.is_members_only {
            l2.push(Span::styled("★ ", Style::default().fg(theme.members).bg(row_bg)));
        }
        l2.push(Span::styled(meta, Style::default().fg(theme.text3).bg(row_bg)));
        frame.render_widget(
            Paragraph::new(Line::from(l2)).style(bg_style),
            Rect::new(rect.x, rect.y + 1, rect.width, 1),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_preview_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    video: &VideoItem,
    incognito: bool,
    mark_ai: bool,
    hide_views: bool,
    images: &mut ImagePool,
    theme: &Theme,
) {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(theme.border_style(false, incognito))
        .style(Style::default().bg(theme.bg));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let pad = Rect::new(
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    );
    if pad.width < 12 || pad.height < 6 {
        return;
    }

    // Reserve bottom 7 rows for title + channel + meta + progress + hints
    let thumb_h = ((pad.width * 9) / 32)
        .clamp(6, 14)
        .min(pad.height.saturating_sub(7).max(4));
    let thumb_rect = Rect::new(pad.x, pad.y, pad.width, thumb_h);

    let thumb_url = if video.thumbnail.is_empty() && !video.id.is_empty() {
        format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", video.id)
    } else {
        video.thumbnail.clone()
    };
    images.render_url(&thumb_url, frame, thumb_rect, Style::default().bg(theme.chip));

    let mut y = thumb_rect.y + thumb_rect.height + 1;
    let max_y = pad.y + pad.height;
    let w = pad.width as usize;

    // Wrapped title (2 lines)
    let (l1, l2) = split_two_lines(&video.title, w);
    if y < max_y {
        frame.render_widget(
            Paragraph::new(l1).style(
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
            Rect::new(pad.x, y, pad.width, 1),
        );
        y += 1;
    }
    if !l2.is_empty() && y < max_y {
        frame.render_widget(
            Paragraph::new(l2).style(
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
            Rect::new(pad.x, y, pad.width, 1),
        );
        y += 1;
    }

    // Channel
    if y < max_y {
        frame.render_widget(
            Paragraph::new(fit_text(&video.channel_name, w))
                .style(Style::default().fg(theme.link)),
            Rect::new(pad.x, y, pad.width, 1),
        );
        y += 1;
    }

    // Views / Date / Duration / Badges
    if y < max_y {
        let mut parts: Vec<String> = Vec::new();
        if video.is_live {
            parts.push("● LIVE".into());
        } else if let Some(d) = video.duration_text.as_deref().filter(|s| !s.is_empty()) {
            parts.push(d.into());
        }
        if !hide_views
            && let Some(v) = video.views_text.as_deref().filter(|s| !s.is_empty())
        {
            parts.push(v.into());
        }
        if let Some(p) = video.published_text.as_deref().filter(|s| !s.is_empty()) {
            parts.push(p.into());
        }
        if offline::info_for(&video.id).is_some() {
            parts.push("Offline".into());
        }
        if mark_ai
            && let Some(det) = ai_detect::detect_video(video)
        {
            parts.push(
                match det.status {
                    AiStatus::Ai => "AI",
                    AiStatus::UsesAi => "AI+",
                    AiStatus::Suspected => "AI?",
                }
                .into(),
            );
        }
        frame.render_widget(
            Paragraph::new(fit_text(&parts.join(" • "), w)).style(theme.muted()),
            Rect::new(pad.x, y, pad.width, 1),
        );
        y += 1;
    }

    // Watched progress bar if any
    if y < max_y
        && let Some((pos, dur)) = store::playback_position(&video.id)
        && dur > 1.0
        && pos > 2.0
    {
        let ratio = (pos / dur).clamp(0.0, 1.0);
        let filled = ((pad.width as f64) * ratio).round() as usize;
        let bar = format!(
            "{}{}",
            "━".repeat(filled.min(w)),
            "─".repeat(w.saturating_sub(filled))
        );
        frame.render_widget(
            Paragraph::new(bar).style(Style::default().fg(theme.accent)),
            Rect::new(pad.x, y, pad.width, 1),
        );
    }

    // Bottom quick keybind hint
    if max_y > y + 1 {
        frame.render_widget(
            Paragraph::new(fit_text("Enter:Watch  a:Audio  m:Actions  d:Dl", w))
                .style(Style::default().fg(theme.text3)),
            Rect::new(pad.x, max_y - 1, pad.width, 1),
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
