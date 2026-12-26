//! Channel page: channel banner/header, Subscribe & Pin Favorite buttons, About description,
//! native YouTube tabs (`Videos`, `Shorts`, `Streams`, `Playlists`, etc.) + special `Live now`
//! and `Upcoming` tabs with local timezone countdowns, sort chips (`Latest`, `Popular`, `Oldest`),
//! in-channel search, and continuation pagination.
use super::subscriptions::{format_local_countdown, is_favorite_channel, toggle_favorite_channel};
use crate::core::api::types::{ChannelItem, ChannelTab, Item, Page, SortChip, VideoItem};
use crate::core::api::{auth, innertube, json};
use crate::core::i18n::t;
use crate::core::{feed, incognito, store};
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::video_card::render_video_grid;
use crate::tui::widgets::{HitAction, HitMap};
use anyhow::Result;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

/// Channel tabs preserved across all content languages (matching Desktop).
pub const WANTED_TABS: &[&str] = &[
    "featured",
    "videos",
    "shorts",
    "streams",
    "podcasts",
    "releases",
    "playlists",
    "courses",
    "shows",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelSpecialTab {
    None,
    LiveNow,
    Upcoming,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelAction {
    SelectTab(usize),
    SelectSpecial(ChannelSpecialTab),
    SelectSort(usize),
    ToggleSubscribe,
    TogglePinFavorite,
    ToggleAbout,
    FocusSearch,
    ClearSearch,
}

/// Result returned when fetching a channel or switching its tab/sort/search.
#[derive(Clone, Debug)]
pub struct ChannelLoaded {
    pub info: Option<ChannelItem>,
    pub tabs: Option<Vec<ChannelTab>>,
    pub sort_chips: Option<Vec<SortChip>>,
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub live_videos: Option<Vec<VideoItem>>,
    pub upcoming_videos: Option<Vec<VideoItem>>,
}

/// Per-tab state for `Route::Channel(channel_id)`.
#[derive(Clone, Debug)]
pub struct ChannelState {
    pub channel_id: String,
    pub info: Option<ChannelItem>,
    pub tabs: Vec<ChannelTab>,
    pub active_tab: usize,
    pub special_tab: ChannelSpecialTab,
    pub sort_chips: Vec<SortChip>,
    pub items: Vec<Item>,
    pub live_videos: Vec<VideoItem>,
    pub upcoming_videos: Vec<VideoItem>,
    pub continuation: Option<String>,
    pub search_query: String,
    pub search_focused: bool,
    pub active_search: Option<String>,
    pub about_open: bool,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    pub selected: usize,
    pub scroll_row: usize,
    pub serial: u64,
}

impl ChannelState {
    pub fn new(channel_id: String) -> Self {
        if !incognito::active() && store::is_subscribed(&channel_id) {
            store::mark_channel_seen(&channel_id);
        }
        let live_videos = feed::channel_live_videos(&channel_id);
        let upcoming_videos = feed::channel_upcoming(&channel_id);
        Self {
            channel_id,
            info: None,
            tabs: Vec::new(),
            active_tab: 0,
            special_tab: ChannelSpecialTab::None,
            sort_chips: Vec::new(),
            items: Vec::new(),
            live_videos,
            upcoming_videos,
            continuation: None,
            search_query: String::new(),
            search_focused: false,
            active_search: None,
            about_open: false,
            loading: false,
            loading_more: false,
            error: None,
            selected: 0,
            scroll_row: 0,
            serial: 0,
        }
    }

    pub fn visible_videos(&self) -> Vec<VideoItem> {
        let settings = store::settings_snapshot();
        match self.special_tab {
            ChannelSpecialTab::LiveNow => self.live_videos.clone(),
            ChannelSpecialTab::Upcoming => self.upcoming_videos.clone(),
            ChannelSpecialTab::None => self
                .items
                .iter()
                .filter_map(|it| match it {
                    Item::Video(v) if !store::is_filtered(v, &settings) => Some(v.clone()),
                    Item::Playlist(p) => Some(VideoItem {
                        id: p.first_video_id.clone().unwrap_or_default(),
                        title: format!("📚 {}", p.title),
                        channel_name: p.channel_name.clone().unwrap_or_default(),
                        thumbnail: p.thumbnail.clone().unwrap_or_default(),
                        views_text: p.video_count_text.clone(),
                        playlist_id: Some(p.id.clone()),
                        ..Default::default()
                    }),
                    _ => None,
                })
                .collect(),
        }
    }

    pub fn toggle_subscribe(&self) -> bool {
        let cid = &self.channel_id;
        let name = self
            .info
            .as_ref()
            .map(|i| i.name.as_str())
            .unwrap_or(cid.as_str());
        let avatar = self.info.as_ref().and_then(|i| i.avatar.as_deref());
        let next = !store::is_subscribed(cid);
        if next {
            store::subscribe(cid, name, avatar);
        } else {
            store::unsubscribe(cid);
        }
        if auth::signed_in() {
            let id = cid.clone();
            std::thread::spawn(move || {
                let _ = auth::subscribe(&id, next);
            });
        }
        next
    }

    pub fn toggle_pin_favorite(&self) -> bool {
        let name = self
            .info
            .as_ref()
            .map(|i| i.name.as_str())
            .unwrap_or(self.channel_id.as_str());
        let avatar = self.info.as_ref().and_then(|i| i.avatar.clone());
        toggle_favorite_channel(&self.channel_id, name, avatar)
    }

    pub fn should_load_more(&self, visible_len: usize, cols: usize) -> bool {
        self.special_tab == ChannelSpecialTab::None
            && !self.loading
            && !self.loading_more
            && self.continuation.is_some()
            && visible_len > 0
            && self.selected + cols.saturating_mul(2) >= visible_len
    }
}

/// Fetches the channel's initial header, tabs, Videos tab, plus live/upcoming streams.
pub fn fetch_channel_initial(channel_id: &str) -> Result<ChannelLoaded> {
    let cp = innertube::channel(channel_id, Some(feed::VIDEOS_TAB))?;
    let hide_shorts = store::settings_snapshot().hide_shorts;
    let tabs: Vec<ChannelTab> = cp
        .tabs
        .into_iter()
        .filter(|t| WANTED_TABS.contains(&t.kind.as_str()))
        .filter(|t| !(hide_shorts && t.kind == "shorts"))
        .collect();
    if !incognito::active() && store::is_subscribed(&cp.info.id) {
        store::subscribe(&cp.info.id, &cp.info.name, cp.info.avatar.as_deref());
        store::mark_channel_seen(&cp.info.id);
        feed::update_channel_from_items(&cp.info.id, &cp.page.items);
    }
    let (live, upcoming) = innertube::channel_live_and_upcoming(channel_id)
        .unwrap_or_else(|_| (feed::channel_live_videos(channel_id), feed::channel_upcoming(channel_id)));
    Ok(ChannelLoaded {
        info: Some(cp.info),
        tabs: Some(tabs),
        sort_chips: Some(cp.sort_chips),
        items: cp.page.items,
        continuation: cp.page.continuation,
        live_videos: Some(live),
        upcoming_videos: Some(upcoming),
    })
}

/// Fetches a specific channel tab (Videos, Shorts, Streams, Playlists, ...).
pub fn fetch_channel_tab(channel_id: &str, params: Option<&str>) -> Result<ChannelLoaded> {
    let cp = innertube::channel(channel_id, params)?;
    Ok(ChannelLoaded {
        info: None,
        tabs: None,
        sort_chips: Some(cp.sort_chips),
        items: cp.page.items,
        continuation: cp.page.continuation,
        live_videos: None,
        upcoming_videos: None,
    })
}

/// Fetches a channel tab sorted by a sort chip token (`Latest` / `Popular` / `Oldest`).
pub fn fetch_channel_sort(token: &str) -> Result<Page> {
    innertube::browse_continue(token)
}

/// Runs an in-channel search query (`innertube::channel_search`).
pub fn fetch_channel_search(channel_id: &str, query: &str) -> Result<Page> {
    innertube::channel_search(channel_id, query)
}

/// Renders the ChannelPage (header + tabs + Live/Upcoming + sort chips + in-channel search + grid).
#[allow(clippy::too_many_arguments)]
pub fn render_channel(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &ChannelState,
    focused: bool,
    incognito_tab: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> (usize, usize) {
    if area.width < 20 || area.height < 8 {
        return (1, 1);
    }

    let name = state
        .info
        .as_ref()
        .map(|i| i.name.as_str())
        .unwrap_or(&state.channel_id);
    let subscribed = store::is_subscribed(&state.channel_id);
    let pinned = is_favorite_channel(&state.channel_id);

    // ── Row 0–1: Channel header card ──
    let mut rx = area.x + area.width;
    let sub_lbl = if subscribed {
        format!(" ✓ {} ", t("Subscribed"))
    } else {
        format!(" + {} ", t("Subscribe"))
    };
    let pin_lbl = if pinned {
        format!(" ★ {} ", t("Pinned"))
    } else {
        format!(" ☆ {} ", t("Pin"))
    };
    let about_lbl = format!(" ℹ {} ", t("About"));

    for (lbl, style, act) in [
        (
            sub_lbl,
            if subscribed {
                Style::default()
                    .fg(theme.members)
                    .bg(theme.chip)
                    .add_modifier(Modifier::BOLD)
            } else {
                theme.accent_pill()
            },
            ChannelAction::ToggleSubscribe,
        ),
        (
            pin_lbl,
            if pinned {
                Style::default()
                    .fg(theme.bg)
                    .bg(theme.warning)
                    .add_modifier(Modifier::BOLD)
            } else {
                theme.chip_style(false)
            },
            ChannelAction::TogglePinFavorite,
        ),
        (
            about_lbl,
            theme.chip_style(state.about_open),
            ChannelAction::ToggleAbout,
        ),
    ] {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if rx < area.x + w + 10 {
            break;
        }
        rx -= w;
        let r = Rect::new(rx, area.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(style), r);
        hits.push(r, HitAction::Channel(act));
        rx = rx.saturating_sub(1);
    }

    let title_w = rx.saturating_sub(area.x);
    let mut sub_meta = Vec::new();
    if let Some(info) = &state.info {
        if let Some(h) = info.handle.as_deref().filter(|s| !s.is_empty()) {
            sub_meta.push(h);
        }
        if !store::settings_snapshot().hide_subscriber_counts
            && let Some(sc) = info.subscribers_text.as_deref().filter(|s| !s.is_empty())
        {
            sub_meta.push(sc);
        }
        if let Some(vc) = info.video_count_text.as_deref().filter(|s| !s.is_empty()) {
            sub_meta.push(vc);
        }
    }
    frame.render_widget(
        Paragraph::new(format!("👤 {}", fit_text(name, title_w.saturating_sub(3) as usize)))
            .style(
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            ),
        Rect::new(area.x, area.y, title_w, 1),
    );
    frame.render_widget(
        Paragraph::new(fit_text(&sub_meta.join(" • "), area.width as usize)).style(theme.muted()),
        Rect::new(area.x, area.y + 1, area.width, 1),
    );

    let mut y = area.y + 2;

    // Optional About panel
    if state.about_open
        && let Some(desc) = state
            .info
            .as_ref()
            .and_then(|i| i.description.as_deref())
            .filter(|d| !d.is_empty())
    {
        let about_h = 5u16.min(area.height / 3);
        let rect = Rect::new(area.x, y, area.width, about_h);
        let block = Block::default()
            .title(format!(" {} ", t("About")))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.border))
            .style(theme.surface_style());
        let inner = block.inner(rect);
        frame.render_widget(block, rect);
        frame.render_widget(
            Paragraph::new(desc).wrap(Wrap { trim: true }).style(theme.muted()),
            inner,
        );
        y += about_h;
    }

    // ── Channel Tabs + Special Live/Upcoming Tabs + In-channel Search Box ──
    let tab_y = y;
    let search_w = 24u16.min(area.width / 3);
    let search_x = (area.x + area.width).saturating_sub(search_w);
    let search_rect = Rect::new(search_x, tab_y, search_w, 1);
    let search_label = if state.search_query.is_empty() && !state.search_focused {
        format!(" [s] {} ", t("Search channel"))
    } else if state.search_focused {
        format!(" 🔍 {}▏", state.search_query)
    } else {
        format!(" 🔍 {} ×", state.search_query)
    };
    frame.render_widget(
        Paragraph::new(fit_text(&search_label, search_w as usize)).style(if state.search_focused {
            Style::default().fg(theme.text).bg(theme.surface2)
        } else {
            Style::default().fg(theme.text2).bg(theme.chip)
        }),
        search_rect,
    );
    hits.push(search_rect, HitAction::Channel(ChannelAction::FocusSearch));
    if !state.search_query.is_empty() && search_w >= 4 {
        hits.push(
            Rect::new(search_rect.x + search_rect.width - 2, tab_y, 2, 1),
            HitAction::Channel(ChannelAction::ClearSearch),
        );
    }

    let mut tx = area.x;
    let max_tx = search_x.saturating_sub(1);
    for (idx, tab) in state.tabs.iter().enumerate() {
        let lbl = format!(" {} ", tab.title);
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if tx + w > max_tx {
            break;
        }
        let is_active = state.special_tab == ChannelSpecialTab::None
            && state.active_search.is_none()
            && state.active_tab == idx;
        let r = Rect::new(tx, tab_y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(is_active)), r);
        hits.push(r, HitAction::Channel(ChannelAction::SelectTab(idx)));
        tx += w + 1;
    }

    if !state.live_videos.is_empty() {
        let lbl = format!(" 🔴 {} ({}) ", t("Live"), state.live_videos.len());
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if tx + w <= max_tx {
            let r = Rect::new(tx, tab_y, w, 1);
            let active = state.special_tab == ChannelSpecialTab::LiveNow;
            frame.render_widget(
                Paragraph::new(lbl).style(if active {
                    Style::default()
                        .fg(theme.accent_fg)
                        .bg(theme.live)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.live).bg(theme.chip)
                }),
                r,
            );
            hits.push(
                r,
                HitAction::Channel(ChannelAction::SelectSpecial(ChannelSpecialTab::LiveNow)),
            );
            tx += w + 1;
        }
    }
    if !state.upcoming_videos.is_empty() {
        let lbl = format!(" ⏰ {} ({}) ", t("Upcoming"), state.upcoming_videos.len());
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if tx + w <= max_tx {
            let r = Rect::new(tx, tab_y, w, 1);
            let active = state.special_tab == ChannelSpecialTab::Upcoming;
            frame.render_widget(
                Paragraph::new(lbl).style(if active {
                    Style::default()
                        .fg(theme.bg)
                        .bg(theme.warning)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.warning).bg(theme.chip)
                }),
                r,
            );
            hits.push(
                r,
                HitAction::Channel(ChannelAction::SelectSpecial(ChannelSpecialTab::Upcoming)),
            );
        }
    }
    y += 1;

    // ── Sort Chips row (Latest / Popular / Oldest) OR Search status banner ──
    if let Some(q) = &state.active_search {
        let banner = format!(" 🔍 {}: \"{}\" ", t("Search in channel"), q);
        frame.render_widget(
            Paragraph::new(fit_text(&banner, area.width as usize))
                .style(Style::default().fg(theme.link)),
            Rect::new(area.x, y, area.width, 1),
        );
        y += 1;
    } else if state.special_tab == ChannelSpecialTab::None && !state.sort_chips.is_empty() {
        let mut sx = area.x;
        for (idx, chip) in state.sort_chips.iter().enumerate() {
            let lbl = format!(" {} ", chip.title);
            let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
            if sx + w > area.x + area.width {
                break;
            }
            let r = Rect::new(sx, y, w, 1);
            frame.render_widget(
                Paragraph::new(lbl).style(theme.chip_style(chip.selected)),
                r,
            );
            hits.push(r, HitAction::Channel(ChannelAction::SelectSort(idx)));
            sx += w + 1;
        }
        y += 1;
    } else if state.special_tab == ChannelSpecialTab::Upcoming && !state.upcoming_videos.is_empty() {
        let now = json::now();
        let next_ts = state
            .upcoming_videos
            .iter()
            .filter_map(feed::upcoming_start_time)
            .min();
        if let Some(ts) = next_ts {
            let cd = format!(" ⏰ {}: {} ", t("Next premiere"), format_local_countdown(ts, now));
            frame.render_widget(
                Paragraph::new(fit_text(&cd, area.width as usize))
                    .style(Style::default().fg(theme.warning)),
                Rect::new(area.x, y, area.width, 1),
            );
            y += 1;
        }
    }

    y += 1;
    let grid_area = Rect::new(
        area.x,
        y,
        area.width,
        (area.y + area.height).saturating_sub(y),
    );
    if grid_area.height < 4 {
        return (1, 1);
    }

    let visible = state.visible_videos();
    if state.loading && visible.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("◌ {}…", t("Loading")))
                .style(Style::default().fg(theme.link)),
            grid_area,
        );
        return (1, 1);
    }
    if let Some(err) = &state.error
        && visible.is_empty()
    {
        frame.render_widget(
            Paragraph::new(err.as_str())
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(theme.error)),
            grid_area,
        );
        return (1, 1);
    }
    if visible.is_empty() {
        frame.render_widget(
            Paragraph::new(t("No videos to display")).style(theme.muted()),
            grid_area,
        );
        return (1, 1);
    }

    let footer_h = if state.special_tab == ChannelSpecialTab::None
        && (state.loading_more || state.continuation.is_some())
    {
        1u16
    } else {
        0u16
    };
    let cards_rect = Rect::new(
        grid_area.x,
        grid_area.y,
        grid_area.width,
        grid_area.height.saturating_sub(footer_h),
    );
    let (cols, vis_rows) = render_video_grid(
        frame,
        cards_rect,
        &visible,
        state.selected.min(visible.len().saturating_sub(1)),
        state.scroll_row,
        focused,
        incognito_tab,
        images,
        theme,
        hits,
    );

    if footer_h > 0 {
        let foot = Rect::new(grid_area.x, grid_area.y + cards_rect.height, grid_area.width, 1);
        if state.loading_more {
            frame.render_widget(
                Paragraph::new(format!("◌ {}…", t("Loading more")))
                    .style(Style::default().fg(theme.link)),
                foot,
            );
        } else {
            let lbl = format!(" [↓ {}] ", t("Load more"));
            let w = (UnicodeWidthStr::width(lbl.as_str()) as u16).min(foot.width);
            let btn = Rect::new(foot.x, foot.y, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), btn);
            hits.push(btn, HitAction::LoadMore);
        }
    }

    (cols, vis_rows)
}
