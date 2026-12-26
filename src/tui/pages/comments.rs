//! Virtualized Comments panel (>1,000 comments scroll instantaneously in O(visible_rows))
//! and Interactive Description (safe link opening, timestamp seeking, and translation).
//!
//! Features:
//! - Sort modes: **Top**, **Timed** (comments containing video timestamps sorted chronologically
//!   with live highlight near current playback time), and **Newest**
//! - Per-comment free translation (Google / Bing fallback) with original/translated toggle
//! - Expandable replies (`innertube::account_comments`), optimistic Like/Unlike
//!   (`innertube::react_to_comment`), and posting new comments / replies (`post_comment` / `post_reply`)
//! - Interactive video description: extracts safe HTTP(S) / YouTube links (rejecting `javascript:`,
//!   `file:`, etc.), clickable timestamps (`0:45`, `12:34`, `1:05:20`), and description translation.
use crate::core::api::http;
use crate::core::api::types::{Comment, DescriptionLink};
use crate::core::i18n::t;
use crate::core::route::{Route, route_from_link};
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use unicode_width::UnicodeWidthStr;

/// Active sort mode for comments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentSort {
    #[default]
    Top,
    Timed,
    Newest,
}

impl CommentSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Timed => "Timed",
            Self::Newest => "Newest",
        }
    }
}

/// Active inline text composer for posting a top-level comment or replying to one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentComposer {
    NewComment {
        text: String,
    },
    ReplyTo {
        comment_id: String,
        author: String,
        params: String,
        text: String,
    },
}

impl CommentComposer {
    pub fn text(&self) -> &str {
        match self {
            Self::NewComment { text } | Self::ReplyTo { text, .. } => text,
        }
    }

    pub fn text_mut(&mut self) -> &mut String {
        match self {
            Self::NewComment { text } | Self::ReplyTo { text, .. } => text,
        }
    }
}

/// Interactive actions emitted by the Comments panel or Interactive Description.
#[derive(Clone, Debug, PartialEq)]
pub enum CommentAction {
    SetSort(CommentSort),
    Select(usize),
    LoadMore,
    TranslateComment(String),
    ToggleLike(String),
    ToggleReplies(String),
    StartNewComment,
    StartReply(String),
    SubmitComposer,
    CancelComposer,
    JumpTimestamp(f64),
    OpenLink(String),
    TranslateDescription,
}

/// Safe link discovered in a video description (verified against `http::is_safe_remote_url`).
#[derive(Clone, Debug, PartialEq)]
pub struct SafeLink {
    pub label: String,
    pub url: String,
    pub internal_route: Option<Route>,
}

/// Reusable virtualized comments state shared between `WatchPage` and `ShortsPage`.
#[derive(Clone, Debug, Default)]
pub struct CommentsState {
    pub video_id: String,
    pub sort: CommentSort,
    pub sort_top_token: Option<String>,
    pub sort_new_token: Option<String>,
    pub count_text: Option<String>,
    pub items: Vec<Comment>,
    pub continuation: Option<String>,
    pub create_params: Option<String>,
    pub account: Option<Arc<()>>,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    /// Virtualized top index & selected visual index.
    pub scroll: usize,
    pub selected: usize,
    /// Per-comment replies cache & expanded flags.
    pub replies: HashMap<String, Vec<Comment>>,
    pub expanded_replies: HashSet<String>,
    pub loading_replies: HashSet<String>,
    /// Per-comment translations & toggle state.
    pub translations: HashMap<String, String>,
    pub show_original: HashSet<String>,
    pub translating: HashSet<String>,
    /// Active comment / reply composer.
    pub composer: Option<CommentComposer>,
    pub submitting: bool,
    /// Description translation state (used on WatchPage Details view).
    pub desc_translated: Option<String>,
    pub desc_show_translated: bool,
    pub desc_translating: bool,
    pub serial: u64,
}

impl CommentsState {
    pub fn reset_for_video(
        &mut self,
        video_id: String,
        sort_top: Option<String>,
        sort_new: Option<String>,
        count_text: Option<String>,
    ) {
        self.serial += 1;
        self.video_id = video_id;
        self.sort = CommentSort::Top;
        self.sort_top_token = sort_top;
        self.sort_new_token = sort_new;
        self.count_text = count_text;
        self.items.clear();
        self.continuation = None;
        self.create_params = None;
        self.account = None;
        self.loading = false;
        self.loading_more = false;
        self.error = None;
        self.scroll = 0;
        self.selected = 0;
        self.replies.clear();
        self.expanded_replies.clear();
        self.loading_replies.clear();
        self.translations.clear();
        self.show_original.clear();
        self.translating.clear();
        self.composer = None;
        self.submitting = false;
        self.desc_translated = None;
        self.desc_show_translated = false;
        self.desc_translating = false;
    }

    /// Returns ordered indices into `self.items` according to the active [`CommentSort`].
    /// In `Timed` mode, keeps comments that contain at least one timestamp sorted chronologically.
    pub fn visible_indices(&self) -> Vec<(usize, Option<f64>)> {
        match self.sort {
            CommentSort::Top | CommentSort::Newest => self
                .items
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let ts = extract_timestamps(&c.text).first().map(|(_, s)| *s);
                    (i, ts)
                })
                .collect(),
            CommentSort::Timed => {
                let mut timed: Vec<(usize, Option<f64>)> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| {
                        extract_timestamps(&c.text)
                            .first()
                            .map(|(_, s)| (i, Some(*s)))
                    })
                    .collect();
                timed.sort_by(|a, b| {
                    a.1.unwrap_or(0.0)
                        .total_cmp(&b.1.unwrap_or(0.0))
                        .then_with(|| a.0.cmp(&b.0))
                });
                timed
            }
        }
    }

    pub fn move_selection(&mut self, delta: isize, visible_slots: usize) {
        let len = self.visible_indices().len();
        if len == 0 {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        self.selected = next;
        let vis = visible_slots.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + vis {
            self.scroll = self.selected + 1 - vis;
        }
    }

    pub fn selected_comment(&self) -> Option<&Comment> {
        let vis = self.visible_indices();
        let (idx, _) = *vis.get(self.selected)?;
        self.items.get(idx)
    }

    pub fn should_load_more(&self) -> bool {
        !self.loading
            && !self.loading_more
            && self.continuation.is_some()
            && !self.items.is_empty()
            && self.selected + 4 >= self.visible_indices().len()
    }
}

/// Extracts all video timestamps (`MM:SS` or `H:MM:SS`) from free-form comment or description text.
pub fn extract_timestamps(text: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b':') {
                i += 1;
            }
            let token = &text[start..i];
            if token.contains(':')
                && !token.starts_with(':')
                && !token.ends_with(':')
                && let Some(secs) = parse_strict_timestamp(token)
            {
                // Avoid duplicate exact timestamps in the same item.
                if !out.iter().any(|(_, s): &(String, f64)| (*s - secs).abs() < 0.5) {
                    out.push((token.to_string(), secs));
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_strict_timestamp(tok: &str) -> Option<f64> {
    let parts: Vec<&str> = tok.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let nums: Vec<u64> = parts
        .iter()
        .map(|p| {
            if p.is_empty() || p.len() > 2 || !p.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                p.parse::<u64>().ok()
            }
        })
        .collect::<Option<Vec<_>>>()?;
    match nums.as_slice() {
        [m, s] if *s < 60 => Some((*m * 60 + *s) as f64),
        [h, m, s] if *m < 60 && *s < 60 => Some((*h * 3600 + *m * 60 + *s) as f64),
        _ => None,
    }
}

/// Extracts validated HTTP(S) links from YouTube `description_links` + raw description URLs,
/// refusing unsafe schemes (`javascript:`, `file:`, `data:`, etc.).
pub fn extract_safe_links(description: &str, api_links: &[DescriptionLink]) -> Vec<SafeLink> {
    let mut out: Vec<SafeLink> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_url = |label: String, url: String| {
        let trimmed = url
            .trim()
            .trim_end_matches(|c: char| matches!(c, ')' | ']' | ',' | '.' | ';' | '!' | '?'));
        if trimmed.is_empty() || !http::is_safe_remote_url(trimmed, false) {
            return;
        }
        if seen.insert(trimmed.to_string()) {
            let internal_route = route_from_link(trimmed);
            out.push(SafeLink {
                label: if label.trim().is_empty() {
                    trimmed.to_string()
                } else {
                    label
                },
                url: trimmed.to_string(),
                internal_route,
            });
        }
    };

    for link in api_links {
        let label = description
            .get(link.range.clone())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| link.url.clone());
        push_url(label, link.url.clone());
    }

    for token in description.split_whitespace() {
        let clean = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>'));
        if clean.starts_with("https://") || clean.starts_with("http://") {
            push_url(clean.to_string(), clean.to_string());
        }
    }

    out
}

/// Renders the virtualized Comments panel (only painting the rows visible inside `area`).
/// Returns the number of comment cards that fit in one screen (used for virtual scrolling).
#[allow(clippy::too_many_arguments)]
pub fn render_comments_panel(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &CommentsState,
    playback_time: f64,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 16 || area.height < 4 {
        return 1;
    }

    // Header row: Sort chips [Top] [Timed] [Newest] + [+ Comment]
    let header_h = 1u16;
    let composer_h = if state.composer.is_some() { 3u16 } else { 0u16 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_h),
            Constraint::Length(composer_h),
            Constraint::Min(2),
        ])
        .split(area);

    let mut x = chunks[0].x;
    for sort in [CommentSort::Top, CommentSort::Timed, CommentSort::Newest] {
        let lbl = format!(" {} ", t(sort.label()));
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if x + w > chunks[0].x + chunks[0].width {
            break;
        }
        let r = Rect::new(x, chunks[0].y, w, 1);
        frame.render_widget(
            Paragraph::new(lbl).style(theme.chip_style(state.sort == sort)),
            r,
        );
        hits.push(r, HitAction::Comment(CommentAction::SetSort(sort)));
        x += w + 1;
    }

    let post_lbl = format!(" ✍ {} ", t("Comment"));
    let pw = UnicodeWidthStr::width(post_lbl.as_str()) as u16;
    if x + pw <= chunks[0].x + chunks[0].width {
        let r = Rect::new(chunks[0].x + chunks[0].width - pw, chunks[0].y, pw, 1);
        frame.render_widget(Paragraph::new(post_lbl).style(theme.accent_pill()), r);
        hits.push(r, HitAction::Comment(CommentAction::StartNewComment));
    }

    // Optional inline composer box
    if let Some(comp) = &state.composer {
        let title = match comp {
            CommentComposer::NewComment { .. } => format!(" ✍ {} ", t("Write a comment")),
            CommentComposer::ReplyTo { author, .. } => format!(" ↩ {} @{author} ", t("Reply to")),
        };
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.accent))
            .style(Style::default().bg(theme.bg));
        let inner = block.inner(chunks[1]);
        frame.render_widget(block, chunks[1]);
        let prompt = if state.submitting {
            format!(" {}…", t("Posting"))
        } else {
            format!(" {}▏  [Enter:{}] [Esc:{}]", comp.text(), t("Send"), t("Cancel"))
        };
        frame.render_widget(
            Paragraph::new(fit_text(&prompt, inner.width as usize))
                .style(Style::default().fg(theme.text)),
            inner,
        );
    }

    let body = chunks[2];
    if state.loading && state.items.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("◌ {}…", t("Loading comments"))).style(theme.muted()),
            body,
        );
        return 1;
    }
    if let Some(err) = &state.error
        && state.items.is_empty()
    {
        frame.render_widget(
            Paragraph::new(fit_text(err, body.width as usize)).style(Style::default().fg(theme.error)),
            body,
        );
        return 1;
    }

    let visible_indices = state.visible_indices();
    if visible_indices.is_empty() {
        let empty_msg = match state.sort {
            CommentSort::Timed => t("No timestamped comments loaded yet."),
            _ => t("No comments yet."),
        };
        frame.render_widget(Paragraph::new(empty_msg).style(theme.muted()), body);
        return 1;
    }

    // Virtualization: paint ONLY the comments starting at `state.scroll` until vertical space fills!
    let mut y = body.y;
    let max_y = body.y + body.height;
    let mut cards_drawn = 0usize;

    for (vis_pos, &(item_idx, first_ts)) in visible_indices
        .iter()
        .enumerate()
        .skip(state.scroll)
    {
        if y + 3 > max_y {
            break;
        }
        let comment = &state.items[item_idx];
        let is_sel = vis_pos == state.selected;
        let is_near_now = state.sort == CommentSort::Timed
            && first_ts.is_some_and(|ts| (ts - playback_time).abs() <= 15.0);

        let bg = if is_sel {
            theme.hover
        } else if is_near_now {
            theme.surface2
        } else {
            theme.surface
        };
        let row_style = Style::default().fg(theme.text).bg(bg);

        // Row 1: Author + badges + published + timestamp badge
        let mut head_spans = Vec::new();
        if comment.is_pinned {
            head_spans.push(Span::styled("📌 ", Style::default().fg(theme.warning).bg(bg)));
        }
        if comment.is_creator {
            head_spans.push(Span::styled(
                format!(" {} ", comment.author),
                Style::default()
                    .fg(theme.accent_fg)
                    .bg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            head_spans.push(Span::styled(
                comment.author.clone(),
                Style::default()
                    .fg(if is_sel { theme.accent } else { theme.link })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if comment.is_verified {
            head_spans.push(Span::styled(" ✓", Style::default().fg(theme.link).bg(bg)));
        }
        if comment.hearted {
            head_spans.push(Span::styled(" ❤", Style::default().fg(theme.live).bg(bg)));
        }
        head_spans.push(Span::styled(
            format!(" • {}", comment.published),
            Style::default().fg(theme.text3).bg(bg),
        ));
        if let Some(ts) = first_ts {
            head_spans.push(Span::styled(
                format!("  [⏱ {}]", super::watch::format_time(ts)),
                Style::default()
                    .fg(if is_near_now { theme.warning } else { theme.link })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        let head_rect = Rect::new(body.x, y, body.width, 1);
        frame.render_widget(Paragraph::new(Line::from(head_spans)).style(row_style), head_rect);
        hits.push(head_rect, HitAction::Comment(CommentAction::Select(vis_pos)));
        y += 1;

        // Row 2: Comment text (translated if active, otherwise original)
        let showing_trans = state.translations.contains_key(&comment.id)
            && !state.show_original.contains(&comment.id);
        let display_text = if showing_trans {
            state
                .translations
                .get(&comment.id)
                .map(String::as_str)
                .unwrap_or(&comment.text)
        } else {
            &comment.text
        };
        let flat = display_text.replace('\n', " ");
        let prefix = if showing_trans { "🌐 " } else { "" };
        let text_rect = Rect::new(body.x, y, body.width, 1);
        frame.render_widget(
            Paragraph::new(format!(
                "{prefix}{}",
                fit_text(&flat, body.width.saturating_sub(prefix.len() as u16) as usize)
            ))
            .style(row_style),
            text_rect,
        );
        if let Some(ts) = first_ts {
            hits.push(text_rect, HitAction::Comment(CommentAction::JumpTimestamp(ts)));
        } else {
            hits.push(text_rect, HitAction::Comment(CommentAction::Select(vis_pos)));
        }
        y += 1;

        // Row 3: Action buttons ([👍 likes] [🌐 Tr] [↩ Reply] [💬 N replies])
        let mut bx = body.x;
        let like_lbl = format!(
            "{} {}",
            if comment.actions.liked { "👍*" } else { "👍" },
            if comment.likes.is_empty() {
                "0"
            } else {
                &comment.likes
            }
        );
        let tr_lbl = if state.translating.contains(&comment.id) {
            "🌐…".to_string()
        } else if showing_trans {
            format!("🌐 {}", t("Original"))
        } else {
            format!("🌐 {}", t("Translate"))
        };
        let mut buttons: Vec<(String, CommentAction)> = vec![
            (like_lbl, CommentAction::ToggleLike(comment.id.clone())),
            (tr_lbl, CommentAction::TranslateComment(comment.id.clone())),
        ];
        if comment.actions.reply.is_some() {
            buttons.push((
                format!("↩ {}", t("Reply")),
                CommentAction::StartReply(comment.id.clone()),
            ));
        }
        if comment.replies_token.is_some() && !comment.reply_count.is_empty() {
            let expanded = state.expanded_replies.contains(&comment.id);
            let arrow = if expanded { "▾" } else { "▸" };
            buttons.push((
                format!("{arrow} {}", comment.reply_count),
                CommentAction::ToggleReplies(comment.id.clone()),
            ));
        }
        if let Some(ts) = first_ts {
            buttons.push((
                format!("⏱ {}", super::watch::format_time(ts)),
                CommentAction::JumpTimestamp(ts),
            ));
        }

        frame.render_widget(
            Block::default().style(Style::default().bg(bg)),
            Rect::new(body.x, y, body.width, 1),
        );
        for (lbl, act) in buttons {
            let text = format!(" {lbl} ");
            let w = UnicodeWidthStr::width(text.as_str()) as u16;
            if bx + w > body.x + body.width {
                break;
            }
            let r = Rect::new(bx, y, w, 1);
            frame.render_widget(
                Paragraph::new(text).style(Style::default().fg(theme.text2).bg(theme.chip)),
                r,
            );
            hits.push(r, HitAction::Comment(act));
            bx += w + 1;
        }
        y += 1;

        // Expanded replies (up to 4 visible inline to preserve responsiveness)
        if state.expanded_replies.contains(&comment.id) {
            if state.loading_replies.contains(&comment.id) && y < max_y {
                frame.render_widget(
                    Paragraph::new(format!("   ◌ {}…", t("Loading replies"))).style(theme.subtle()),
                    Rect::new(body.x, y, body.width, 1),
                );
                y += 1;
            } else if let Some(reps) = state.replies.get(&comment.id) {
                for rep in reps.iter().take(4) {
                    if y >= max_y {
                        break;
                    }
                    let rep_line = format!(
                        "  ↳ {}: {}",
                        rep.author,
                        rep.text.replace('\n', " ")
                    );
                    frame.render_widget(
                        Paragraph::new(fit_text(&rep_line, body.width as usize))
                            .style(Style::default().fg(theme.text2).bg(theme.surface)),
                        Rect::new(body.x, y, body.width, 1),
                    );
                    y += 1;
                }
            }
        }

        // Subtle separator
        if y < max_y {
            y += 1;
        }
        cards_drawn += 1;
    }

    // Bottom Load More button if continuation is available
    if state.continuation.is_some() && y < max_y {
        let lbl = if state.loading_more {
            format!(" ◌ {}… ", t("Loading more"))
        } else {
            format!(
                " + {} ({}) ",
                t("Load more comments"),
                state.items.len()
            )
        };
        let w = (UnicodeWidthStr::width(lbl.as_str()) as u16).min(body.width);
        let r = Rect::new(body.x, max_y - 1, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
        hits.push(r, HitAction::Comment(CommentAction::LoadMore));
    }

    cards_drawn.max(1)
}

/// Renders the interactive Video Description panel with:
/// - `[🌐 Translate description]` toggle
/// - Clickable timestamps extracted from description -> `CommentAction::JumpTimestamp`
/// - Clickable safe links (`http://`/`https://` & YouTube links) -> `CommentAction::OpenLink`
#[allow(clippy::too_many_arguments)]
pub fn render_interactive_description(
    frame: &mut Frame<'_>,
    area: Rect,
    description: &str,
    api_links: &[DescriptionLink],
    comments: &CommentsState,
    scroll: usize,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.width < 14 || area.height < 3 {
        return;
    }

    // Row 0: Translate description toggle + link/timestamp counts
    let tr_lbl = if comments.desc_translating {
        format!(" ◌ {}… ", t("Translating"))
    } else if comments.desc_show_translated && comments.desc_translated.is_some() {
        format!(" 🌐 {} ", t("Show original"))
    } else {
        format!(" 🌐 {} ", t("Translate description"))
    };
    let tr_w = (UnicodeWidthStr::width(tr_lbl.as_str()) as u16).min(area.width);
    let tr_r = Rect::new(area.x, area.y, tr_w, 1);
    frame.render_widget(
        Paragraph::new(tr_lbl).style(theme.chip_style(comments.desc_show_translated)),
        tr_r,
    );
    hits.push(tr_r, HitAction::Comment(CommentAction::TranslateDescription));

    let mut y = area.y + 1;
    let max_y = area.y + area.height;

    // Clickable timestamps strip (up to 6)
    let timestamps = extract_timestamps(description);
    if !timestamps.is_empty() && y < max_y {
        let mut tx = area.x;
        for (lbl, secs) in timestamps.iter().take(6) {
            let chip = format!(" ⏱ {lbl} ");
            let w = UnicodeWidthStr::width(chip.as_str()) as u16;
            if tx + w > area.x + area.width {
                break;
            }
            let r = Rect::new(tx, y, w, 1);
            frame.render_widget(
                Paragraph::new(chip).style(Style::default().fg(theme.link).bg(theme.chip)),
                r,
            );
            hits.push(r, HitAction::Comment(CommentAction::JumpTimestamp(*secs)));
            tx += w + 1;
        }
        y += 1;
    }

    // Clickable safe links strip (up to 3 rows)
    let safe_links = extract_safe_links(description, api_links);
    for link in safe_links.iter().take(3) {
        if y >= max_y {
            break;
        }
        let icon = if link.internal_route.is_some() {
            "▶"
        } else {
            "🔗"
        };
        let line = format!(" {icon} {}", fit_text(&link.label, area.width.saturating_sub(4) as usize));
        let r = Rect::new(area.x, y, area.width, 1);
        frame.render_widget(
            Paragraph::new(line).style(Style::default().fg(theme.link).add_modifier(Modifier::UNDERLINED)),
            r,
        );
        hits.push(r, HitAction::Comment(CommentAction::OpenLink(link.url.clone())));
        y += 1;
    }

    if y < max_y {
        let body_text = if comments.desc_show_translated {
            comments
                .desc_translated
                .as_deref()
                .unwrap_or(description)
        } else {
            description
        };
        let lines: Vec<Line<'_>> = body_text
            .lines()
            .skip(scroll)
            .map(|l| Line::from(Span::styled(l.to_string(), theme.muted())))
            .collect();
        frame.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: false }),
            Rect::new(area.x, y, area.width, max_y.saturating_sub(y)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_mm_ss_and_h_mm_ss_timestamps_accurately() {
        let ts = extract_timestamps("Intro 0:00, Rust borrow checker at 4:10 and deep dive 1:02:05 (ignore 99:99)");
        assert_eq!(ts.len(), 3);
        assert_eq!(ts[0], ("0:00".into(), 0.0));
        assert_eq!(ts[1], ("4:10".into(), 250.0));
        assert_eq!(ts[2], ("1:02:05".into(), 3725.0));
    }

    #[test]
    fn timed_sort_orders_over_1200_virtualized_comments_instantaneously() {
        let mut st = CommentsState::default();
        for i in 0..1200 {
            let text = if i % 10 == 0 {
                format!("Check {}:05 awesome part #{i}", (1200 - i) / 60)
            } else {
                format!("Regular comment #{i}")
            };
            st.items.push(Comment {
                id: format!("c{i}"),
                author: format!("user{i}"),
                text,
                ..Default::default()
            });
        }
        assert_eq!(st.visible_indices().len(), 1200);
        st.sort = CommentSort::Timed;
        let timed = st.visible_indices();
        assert_eq!(timed.len(), 120);
        // Sorted ascending by timestamp!
        for w in timed.windows(2) {
            assert!(w[0].1.unwrap() <= w[1].1.unwrap());
        }
        st.move_selection(50, 8);
        assert_eq!(st.selected, 50);
        assert!(st.scroll <= 50 && 50 < st.scroll + 8);
    }

    #[test]
    fn safe_links_accept_https_and_reject_unsafe_schemes() {
        let desc = "Watch https://youtu.be/dQw4w9WgXcQ and visit https://rust-lang.org not javascript:alert(1) or file:///etc/passwd";
        let links = extract_safe_links(desc, &[]);
        assert_eq!(links.len(), 2);
        assert!(links[0].internal_route.is_some());
        assert_eq!(links[1].url, "https://rust-lang.org");
    }
}

