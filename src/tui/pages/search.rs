//! Search page with the full interactive YouTube filter bar (Sort, Upload date, Type,
//! Duration, HD, 4K, HDR, Live, Subtitles/CC, Creative Commons), mixed result cards
//! (Videos, Channels, Playlists), deduplication, and continuation pagination.
use crate::core::ai_detect::{self, AiStatus};
use crate::core::api::innertube::{self, SearchFilter};
use crate::core::api::types::{ChannelItem, Item, PlaylistItem, VideoItem};
use crate::core::i18n::t;
use crate::core::{offline, store};
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use anyhow::Result;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

pub const SORT_OPTIONS: &[(u8, &str)] = &[
    (0, "Relevance"),
    (1, "Rating"),
    (2, "Upload date"),
    (3, "View count"),
];

pub const DATE_OPTIONS: &[(u8, &str)] = &[
    (0, "Any time"),
    (1, "Last hour"),
    (2, "Today"),
    (3, "This week"),
    (4, "This month"),
    (5, "This year"),
];

pub const KIND_OPTIONS: &[(u8, &str)] = &[
    (0, "All"),
    (1, "Video"),
    (2, "Channel"),
    (3, "Playlist"),
    (4, "Movie"),
];

pub const DURATION_OPTIONS: &[(u8, &str)] = &[
    (0, "Any"),
    (1, "< 4 min"),
    (3, "4–20 min"),
    (2, "> 20 min"),
];

/// Interactive filter mutation clicked or toggled in [`SearchState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchFilterAction {
    TogglePanel,
    SetSort(u8),
    SetDate(u8),
    SetKind(u8),
    SetDuration(u8),
    ToggleHd,
    ToggleFourK,
    ToggleHdr,
    ToggleLive,
    ToggleSubtitles,
    ToggleCreativeCommons,
    Reset,
}

/// Per-tab state for `Route::Search(query)`.
#[derive(Clone, Debug)]
pub struct SearchState {
    pub query: String,
    pub filter: SearchFilter,
    pub show_filters: bool,
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    pub selected: usize,
    pub scroll: usize,
    pub serial: u64,
}

impl SearchState {
    pub fn new(query: String) -> Self {
        Self {
            query,
            filter: SearchFilter::default(),
            show_filters: false,
            items: Vec::new(),
            continuation: None,
            loading: false,
            loading_more: false,
            error: None,
            selected: 0,
            scroll: 0,
            serial: 0,
        }
    }

    /// Applies a filter mutation and returns `true` when search results need to reload.
    pub fn apply_filter(&mut self, action: SearchFilterAction) -> bool {
        match action {
            SearchFilterAction::TogglePanel => {
                self.show_filters = !self.show_filters;
                false
            }
            SearchFilterAction::SetSort(v) => {
                if self.filter.sort == v {
                    return false;
                }
                self.filter.sort = v;
                true
            }
            SearchFilterAction::SetDate(v) => {
                if self.filter.date == v {
                    return false;
                }
                self.filter.date = v;
                true
            }
            SearchFilterAction::SetKind(v) => {
                if self.filter.kind == v {
                    return false;
                }
                self.filter.kind = v;
                true
            }
            SearchFilterAction::SetDuration(v) => {
                if self.filter.duration == v {
                    return false;
                }
                self.filter.duration = v;
                true
            }
            SearchFilterAction::ToggleHd => {
                self.filter.hd = !self.filter.hd;
                true
            }
            SearchFilterAction::ToggleFourK => {
                self.filter.four_k = !self.filter.four_k;
                true
            }
            SearchFilterAction::ToggleHdr => {
                self.filter.hdr = !self.filter.hdr;
                true
            }
            SearchFilterAction::ToggleLive => {
                self.filter.live = !self.filter.live;
                true
            }
            SearchFilterAction::ToggleSubtitles => {
                self.filter.subtitles = !self.filter.subtitles;
                true
            }
            SearchFilterAction::ToggleCreativeCommons => {
                self.filter.creative_commons = !self.filter.creative_commons;
                true
            }
            SearchFilterAction::Reset => {
                if self.filter.is_default() {
                    return false;
                }
                self.filter = SearchFilter::default();
                true
            }
        }
    }

    pub fn active_filter_count(&self) -> usize {
        let f = self.filter;
        (f.sort != 0) as usize
            + (f.date != 0) as usize
            + (f.kind != 0) as usize
            + (f.duration != 0) as usize
            + f.hd as usize
            + f.four_k as usize
            + f.hdr as usize
            + f.live as usize
            + f.subtitles as usize
            + f.creative_commons as usize
    }

    /// Results filtered through the user's distraction-free & blocklist settings.
    pub fn visible_items(&self) -> Vec<Item> {
        let settings = store::settings_snapshot();
        self.items
            .iter()
            .filter(|item| match item {
                Item::Video(v) => !store::is_filtered(v, &settings),
                Item::Channel(c) => !store::is_blocked_channel(&c.id, &settings),
                Item::Playlist(_) => true,
            })
            .cloned()
            .collect()
    }

    pub fn set_results(&mut self, incoming: Vec<Item>, continuation: Option<String>) {
        self.items.clear();
        append_results(&mut self.items, incoming);
        self.continuation = continuation;
        self.loading = false;
        self.loading_more = false;
        self.error = None;
        self.selected = 0;
        self.scroll = 0;
    }

    pub fn append_results(&mut self, incoming: Vec<Item>, next_continuation: Option<String>) {
        append_results(&mut self.items, incoming);
        self.continuation = next_continuation.filter(|n| self.continuation.as_ref() != Some(n));
        self.loading_more = false;
    }

    pub fn should_load_more(&self, visible_len: usize) -> bool {
        !self.loading
            && !self.loading_more
            && self.continuation.is_some()
            && visible_len > 0
            && self.selected + 3 >= visible_len
    }
}

/// Deduplicates search items (Videos, Channels, Playlists) in-place.
pub fn append_results(items: &mut Vec<Item>, incoming: Vec<Item>) {
    let key = |item: &Item| {
        let id = match item {
            Item::Video(v) => &v.id,
            Item::Channel(c) => &c.id,
            Item::Playlist(p) => &p.id,
        };
        (std::mem::discriminant(item), id.clone())
    };
    let mut seen: HashSet<_> = items.iter().map(key).collect();
    items.extend(incoming.into_iter().filter(|it| seen.insert(key(it))));
}

/// Runs a search query with `filter` (for background worker threads).
pub fn fetch_search(query: &str, filter: SearchFilter) -> Result<crate::core::api::types::Page> {
    innertube::search(query, &filter)
}

/// Fetches the next search continuation page.
pub fn fetch_search_continue(token: &str) -> Result<crate::core::api::types::Page> {
    innertube::search_continue(token)
}

/// Renders the SearchPage (header + collapsible full filter bar + rich mixed result rows).
/// Returns `(visible_rows)` for vertical scroll calculations.
#[allow(clippy::too_many_arguments)]
pub fn render_search(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &SearchState,
    focused: bool,
    incognito_tab: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 20 || area.height < 6 {
        return 1;
    }

    let visible = state.visible_items();
    let active_filters = state.active_filter_count();

    // ── Header row: Search query + count + [Filters (N) ▾] + [Reset] ──
    let header_area = Rect::new(area.x, area.y, area.width, 1);
    let filter_btn_label = if active_filters > 0 {
        format!(
            " ⚙ {} ({active_filters}) {} ",
            t("Filters"),
            if state.show_filters { "▴" } else { "▾" }
        )
    } else {
        format!(
            " ⚙ {} {} ",
            t("Filters"),
            if state.show_filters { "▴" } else { "▾" }
        )
    };
    let reset_label = format!(" ↺ {} ", t("Reset"));
    let filter_w = UnicodeWidthStr::width(filter_btn_label.as_str()) as u16;
    let reset_w = if active_filters > 0 {
        UnicodeWidthStr::width(reset_label.as_str()) as u16 + 1
    } else {
        0
    };
    let title_w = header_area.width.saturating_sub(filter_w + reset_w + 1);
    let heading = format!(
        "🔍 \"{}\"  ({} {})",
        state.query,
        visible.len(),
        t("results")
    );
    frame.render_widget(
        Paragraph::new(fit_text(&heading, title_w as usize))
            .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(header_area.x, header_area.y, title_w, 1),
    );

    let mut rx = header_area.x + header_area.width;
    if active_filters > 0 && rx >= header_area.x + reset_w {
        rx -= reset_w - 1;
        let r_rect = Rect::new(rx, header_area.y, reset_w - 1, 1);
        frame.render_widget(
            Paragraph::new(reset_label).style(Style::default().fg(theme.error).bg(theme.chip)),
            r_rect,
        );
        hits.push(r_rect, HitAction::SearchFilter(SearchFilterAction::Reset));
        rx = rx.saturating_sub(1);
    }
    if rx >= header_area.x + filter_w {
        rx -= filter_w;
        let f_rect = Rect::new(rx, header_area.y, filter_w, 1);
        frame.render_widget(
            Paragraph::new(filter_btn_label)
                .style(theme.chip_style(state.show_filters || active_filters > 0)),
            f_rect,
        );
        hits.push(f_rect, HitAction::SearchFilter(SearchFilterAction::TogglePanel));
    }

    let mut y = area.y + 1;

    // ── Collapsible Full Filter Panel (5 rows: Sort, Date, Type, Duration, Features) ──
    if state.show_filters && area.height >= 12 {
        let panel_h = 7u16;
        let panel_rect = Rect::new(area.x, y, area.width, panel_h);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.border))
            .style(theme.surface_style());
        let inner = block.inner(panel_rect);
        frame.render_widget(block, panel_rect);
        render_filter_panel(frame, inner, &state.filter, theme, hits);
        y += panel_h;
    } else {
        y += 1;
    }

    let list_area = Rect::new(area.x, y, area.width, (area.y + area.height).saturating_sub(y));
    if list_area.height < 4 {
        return 1;
    }

    if state.loading && visible.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("◌ {}…", t("Loading")))
                .style(Style::default().fg(theme.link)),
            list_area,
        );
        return 1;
    }
    if let Some(err) = &state.error
        && visible.is_empty()
    {
        let lines = vec![
            Line::from(Span::styled(
                t("Search failed"),
                Style::default()
                    .fg(theme.error)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(err.clone(), theme.muted())),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), list_area);
        return 1;
    }
    if visible.is_empty() {
        frame.render_widget(
            Paragraph::new(t("No results found")).style(theme.muted()),
            list_area,
        );
        return 1;
    }

    // Horizontal rich result rows (height 6 cells per item: thumbnail on left + full metadata on right)
    let row_h = 6u16;
    let footer_h = if state.loading_more || state.continuation.is_some() {
        1u16
    } else {
        0u16
    };
    let rows_area_h = list_area.height.saturating_sub(footer_h);
    let visible_rows = (rows_area_h / row_h).max(1) as usize;
    let settings = store::settings_snapshot();

    for (slot, item) in visible
        .iter()
        .skip(state.scroll)
        .take(visible_rows)
        .enumerate()
    {
        let abs_idx = state.scroll + slot;
        let ry = list_area.y + (slot as u16) * row_h;
        let rect = Rect::new(list_area.x, ry, list_area.width, row_h.min(rows_area_h - (slot as u16) * row_h));
        let is_sel = abs_idx == state.selected;
        render_search_item_row(
            frame,
            rect,
            item,
            is_sel && focused,
            is_sel,
            incognito_tab,
            settings.mark_ai_videos,
            settings.hide_view_counts,
            images,
            theme,
        );
        hits.push(rect, HitAction::OpenCard(abs_idx));
    }

    if footer_h > 0 {
        let foot = Rect::new(
            list_area.x,
            list_area.y + rows_area_h,
            list_area.width,
            1,
        );
        if state.loading_more {
            frame.render_widget(
                Paragraph::new(format!("◌ {}…", t("Loading more")))
                    .style(Style::default().fg(theme.link)),
                foot,
            );
        } else if state.continuation.is_some() {
            let label = format!(" [↓ {}] ", t("Load more"));
            let w = (UnicodeWidthStr::width(label.as_str()) as u16).min(foot.width);
            let btn = Rect::new(foot.x, foot.y, w, 1);
            frame.render_widget(Paragraph::new(label).style(theme.chip_style(false)), btn);
            hits.push(btn, HitAction::LoadMore);
        }
    }

    visible_rows
}

fn render_filter_panel(
    frame: &mut Frame<'_>,
    inner: Rect,
    filter: &SearchFilter,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let label_w = 13u16.min(inner.width / 3);
    let draw_group = |frame: &mut Frame<'_>,
                      row_y: u16,
                      title: &str,
                      options: &[(u8, &str)],
                      active_val: u8,
                      make_action: fn(u8) -> SearchFilterAction,
                      hits: &mut HitMap| {
        if row_y >= inner.y + inner.height {
            return;
        }
        frame.render_widget(
            Paragraph::new(fit_text(title, label_w as usize))
                .style(Style::default().fg(theme.text2).bg(theme.surface)),
            Rect::new(inner.x, row_y, label_w, 1),
        );
        let mut x = inner.x + label_w;
        for &(val, name) in options {
            let text = format!(" {} ", t(name));
            let w = UnicodeWidthStr::width(text.as_str()) as u16;
            if x + w > inner.x + inner.width {
                break;
            }
            let r = Rect::new(x, row_y, w, 1);
            frame.render_widget(
                Paragraph::new(text).style(theme.chip_style(val == active_val)),
                r,
            );
            hits.push(r, HitAction::SearchFilter(make_action(val)));
            x += w + 1;
        }
    };

    draw_group(
        frame,
        inner.y,
        t("Sort by"),
        SORT_OPTIONS,
        filter.sort,
        SearchFilterAction::SetSort,
        hits,
    );
    draw_group(
        frame,
        inner.y + 1,
        t("Upload date"),
        DATE_OPTIONS,
        filter.date,
        SearchFilterAction::SetDate,
        hits,
    );
    draw_group(
        frame,
        inner.y + 2,
        t("Type"),
        KIND_OPTIONS,
        filter.kind,
        SearchFilterAction::SetKind,
        hits,
    );
    draw_group(
        frame,
        inner.y + 3,
        t("Duration"),
        DURATION_OPTIONS,
        filter.duration,
        SearchFilterAction::SetDuration,
        hits,
    );

    // Row 5: Multi-toggle feature flags (HD, 4K, HDR, Live, Subtitles, Creative Commons)
    let feat_y = inner.y + 4;
    if feat_y < inner.y + inner.height {
        frame.render_widget(
            Paragraph::new(fit_text(t("Features"), label_w as usize))
                .style(Style::default().fg(theme.text2).bg(theme.surface)),
            Rect::new(inner.x, feat_y, label_w, 1),
        );
        let features: [(&str, bool, SearchFilterAction); 6] = [
            ("HD", filter.hd, SearchFilterAction::ToggleHd),
            ("4K", filter.four_k, SearchFilterAction::ToggleFourK),
            ("HDR", filter.hdr, SearchFilterAction::ToggleHdr),
            ("Live", filter.live, SearchFilterAction::ToggleLive),
            ("Subtitles/CC", filter.subtitles, SearchFilterAction::ToggleSubtitles),
            ("CC License", filter.creative_commons, SearchFilterAction::ToggleCreativeCommons),
        ];
        let mut x = inner.x + label_w;
        for (label, on, act) in features {
            let text = if on {
                format!(" ✓ {} ", t(label))
            } else {
                format!(" {} ", t(label))
            };
            let w = UnicodeWidthStr::width(text.as_str()) as u16;
            if x + w > inner.x + inner.width {
                break;
            }
            let r = Rect::new(x, feat_y, w, 1);
            frame.render_widget(Paragraph::new(text).style(theme.chip_style(on)), r);
            hits.push(r, HitAction::SearchFilter(act));
            x += w + 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_search_item_row(
    frame: &mut Frame<'_>,
    rect: Rect,
    item: &Item,
    highlighted: bool,
    selected: bool,
    incognito_tab: bool,
    mark_ai: bool,
    hide_views: bool,
    images: &mut ImagePool,
    theme: &Theme,
) {
    let border_style = if highlighted {
        theme.border_style(true, incognito_tab)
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
    if inner.width < 12 || inner.height < 2 {
        return;
    }

    let thumb_w = (inner.height.saturating_mul(32) / 9).clamp(12, 22).min(inner.width / 3);
    let thumb_rect = Rect::new(inner.x, inner.y, thumb_w, inner.height);
    let meta_x = inner.x + thumb_w + 1;
    let meta_w = inner.width.saturating_sub(thumb_w + 1);
    let meta_rect = Rect::new(meta_x, inner.y, meta_w, inner.height);

    match item {
        Item::Video(v) => render_video_row_body(
            frame,
            thumb_rect,
            meta_rect,
            v,
            highlighted,
            mark_ai,
            hide_views,
            images,
            theme,
            bg_style,
        ),
        Item::Channel(c) => {
            render_channel_row_body(frame, thumb_rect, meta_rect, c, images, theme, bg_style);
        }
        Item::Playlist(p) => {
            render_playlist_row_body(frame, thumb_rect, meta_rect, p, images, theme, bg_style);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_video_row_body(
    frame: &mut Frame<'_>,
    thumb_rect: Rect,
    meta_rect: Rect,
    v: &VideoItem,
    highlighted: bool,
    mark_ai: bool,
    hide_views: bool,
    images: &mut ImagePool,
    theme: &Theme,
    bg_style: Style,
) {
    let thumb_url = if v.thumbnail.is_empty() && !v.id.is_empty() {
        format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", v.id)
    } else {
        v.thumbnail.clone()
    };
    images.render_url(&thumb_url, frame, thumb_rect, Style::default().bg(theme.chip));

    let w = meta_rect.width as usize;
    let mut badges: Vec<Span<'static>> = Vec::new();
    if v.is_live {
        badges.push(Span::styled(
            " ● LIVE ",
            Style::default()
                .fg(theme.accent_fg)
                .bg(theme.live)
                .add_modifier(Modifier::BOLD),
        ));
        badges.push(Span::raw(" "));
    } else if let Some(dur) = v.duration_text.as_deref().filter(|s| !s.is_empty()) {
        badges.push(Span::styled(
            format!(" {dur} "),
            Style::default().fg(theme.text).bg(theme.chip),
        ));
        badges.push(Span::raw(" "));
    }
    if offline::info_for(&v.id).is_some() {
        badges.push(Span::styled(
            " Offline ",
            Style::default().fg(theme.bg).bg(theme.offline_badge),
        ));
        badges.push(Span::raw(" "));
    }
    if mark_ai && let Some(det) = ai_detect::detect_video(v) {
        let (lbl, col) = match det.status {
            AiStatus::Ai => (" AI ", theme.ai_badge),
            AiStatus::UsesAi => (" AI+ ", theme.link),
            AiStatus::Suspected => (" AI? ", theme.warning),
        };
        badges.push(Span::styled(
            lbl,
            Style::default()
                .fg(theme.bg)
                .bg(col)
                .add_modifier(Modifier::BOLD),
        ));
        badges.push(Span::raw(" "));
    }
    badges.push(Span::styled(
        fit_text(&v.title, w.saturating_sub(14)),
        Style::default()
            .fg(theme.text)
            .add_modifier(if highlighted { Modifier::BOLD } else { Modifier::empty() }),
    ));

    let mut sub_parts: Vec<&str> = Vec::new();
    if !v.channel_name.is_empty() {
        sub_parts.push(&v.channel_name);
    }
    if !hide_views
        && let Some(views) = v.views_text.as_deref().filter(|s| !s.is_empty())
    {
        sub_parts.push(views);
    }
    if let Some(pub_t) = v.published_text.as_deref().filter(|s| !s.is_empty()) {
        sub_parts.push(pub_t);
    }
    let desc = v.description_snippet.as_deref().unwrap_or("");
    let lines = vec![
        Line::from(badges),
        Line::from(Span::styled(
            fit_text(&sub_parts.join(" • "), w),
            Style::default().fg(theme.text2),
        )),
        Line::from(Span::styled(
            fit_text(desc, w),
            Style::default().fg(theme.text3),
        )),
    ];
    frame.render_widget(Paragraph::new(lines).style(bg_style), meta_rect);
}

fn render_channel_row_body(
    frame: &mut Frame<'_>,
    thumb_rect: Rect,
    meta_rect: Rect,
    c: &ChannelItem,
    images: &mut ImagePool,
    theme: &Theme,
    bg_style: Style,
) {
    if let Some(av) = c.avatar.as_deref() {
        images.render_url(av, frame, thumb_rect, Style::default().bg(theme.chip));
    } else {
        frame.render_widget(
            Paragraph::new(" 👤 ").style(Style::default().fg(theme.text2).bg(theme.chip)),
            thumb_rect,
        );
    }
    let subscribed = store::is_subscribed(&c.id);
    let w = meta_rect.width as usize;
    let mut meta = Vec::new();
    if let Some(h) = c.handle.as_deref().filter(|s| !s.is_empty()) {
        meta.push(h);
    }
    if let Some(sub) = c.subscribers_text.as_deref().filter(|s| !s.is_empty()) {
        meta.push(sub);
    }
    if let Some(vc) = c.video_count_text.as_deref().filter(|s| !s.is_empty()) {
        meta.push(vc);
    }
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {} ", t("Channel")),
                Style::default().fg(theme.accent_fg).bg(theme.link),
            ),
            Span::raw(" "),
            Span::styled(
                fit_text(&c.name, w.saturating_sub(24)),
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            if subscribed {
                Span::styled(
                    format!(" ✓ {} ", t("Subscribed")),
                    Style::default().fg(theme.members).bg(theme.chip),
                )
            } else {
                Span::styled(
                    format!(" + {} ", t("Subscribe")),
                    Style::default().fg(theme.text2).bg(theme.chip),
                )
            },
        ]),
        Line::from(Span::styled(fit_text(&meta.join(" • "), w), theme.muted())),
        Line::from(Span::styled(
            fit_text(c.description.as_deref().unwrap_or(""), w),
            theme.subtle(),
        )),
    ];
    frame.render_widget(Paragraph::new(lines).style(bg_style), meta_rect);
}

fn render_playlist_row_body(
    frame: &mut Frame<'_>,
    thumb_rect: Rect,
    meta_rect: Rect,
    p: &PlaylistItem,
    images: &mut ImagePool,
    theme: &Theme,
    bg_style: Style,
) {
    if let Some(th) = p.thumbnail.as_deref() {
        images.render_url(th, frame, thumb_rect, Style::default().bg(theme.chip));
    } else {
        frame.render_widget(
            Paragraph::new(" 📚 ").style(Style::default().fg(theme.text2).bg(theme.chip)),
            thumb_rect,
        );
    }
    let w = meta_rect.width as usize;
    let mut meta = Vec::new();
    if let Some(ch) = p.channel_name.as_deref().filter(|s| !s.is_empty()) {
        meta.push(ch);
    }
    if let Some(cnt) = p.video_count_text.as_deref().filter(|s| !s.is_empty()) {
        meta.push(cnt);
    }
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {} ", t("Playlist")),
                Style::default().fg(theme.bg).bg(theme.warning),
            ),
            Span::raw(" "),
            Span::styled(
                fit_text(&p.title, w.saturating_sub(14)),
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(fit_text(&meta.join(" • "), w), theme.muted())),
    ];
    frame.render_widget(Paragraph::new(lines).style(bg_style), meta_rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_filter_actions_toggle_flags_and_reset_cleanly() {
        let mut st = SearchState::new("rust".into());
        assert_eq!(st.active_filter_count(), 0);
        assert!(!st.apply_filter(SearchFilterAction::TogglePanel));
        assert!(st.show_filters);

        assert!(st.apply_filter(SearchFilterAction::SetSort(3)));
        assert!(st.apply_filter(SearchFilterAction::SetDate(3)));
        assert!(st.apply_filter(SearchFilterAction::SetDuration(2)));
        assert!(st.apply_filter(SearchFilterAction::ToggleFourK));
        assert!(st.apply_filter(SearchFilterAction::ToggleHdr));
        assert!(st.apply_filter(SearchFilterAction::ToggleLive));
        assert!(st.apply_filter(SearchFilterAction::ToggleSubtitles));
        assert_eq!(st.active_filter_count(), 7);
        assert!(st.filter.encode().is_some());

        assert!(st.apply_filter(SearchFilterAction::Reset));
        assert_eq!(st.active_filter_count(), 0);
        assert!(st.filter.is_default());
    }

    #[test]
    fn append_results_deduplicates_across_videos_channels_and_playlists() {
        let mut items = Vec::new();
        append_results(
            &mut items,
            vec![
                Item::Video(VideoItem { id: "v1".into(), ..Default::default() }),
                Item::Channel(ChannelItem { id: "c1".into(), ..Default::default() }),
                Item::Video(VideoItem { id: "v1".into(), ..Default::default() }),
            ],
        );
        assert_eq!(items.len(), 2);
        append_results(
            &mut items,
            vec![
                Item::Channel(ChannelItem { id: "c1".into(), ..Default::default() }),
                Item::Playlist(PlaylistItem { id: "p1".into(), ..Default::default() }),
            ],
        );
        assert_eq!(items.len(), 3);
    }
}

