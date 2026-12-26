//! Subscriptions Feed page (`SubscriptionsState`) and Manage Channels page (`ChannelsState`):
//! - Subscription profiles & content filters (`All`, `Videos`, `Shorts`, `Live`)
//! - Day-bucket grouping (`Today`, `Yesterday`, `This week`, `Older`)
//! - Pinned Favorite Channels (`★`), Live Now (`🔴` + concurrent viewers), Scheduled/Upcoming
//!   streams with local-timezone date & countdown, Inactive channel threshold filtering
//!   (`30d`/`90d`/`180d`/`365d`/`730d`), background activity scanner, and bulk unsubscribe for
//!   deleted/terminated (dead) channels.
use crate::core::api::types::VideoItem;
use crate::core::api::{auth, json};
use crate::core::feed::{self, ChannelStatus};
use crate::core::i18n::t;
use crate::core::incognito;
use crate::core::route::Route;
use crate::core::store::{self, FavoriteChannel, Subscription, SubscriptionFilter};
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::video_card::render_video_grid;
use crate::tui::widgets::{HitAction, HitMap};
use chrono::{DateTime, Local};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use unicode_width::UnicodeWidthStr;

/// Inactive channel threshold presets (in days), matching Desktop.
pub const INACTIVE_DAY_OPTIONS: &[(i64, &str)] = &[
    (30, "30d"),
    (90, "90d"),
    (180, "180d"),
    (365, "1y"),
    (730, "2y"),
];

/// Status filter tabs on the Manage Channels page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelFilterTab {
    #[default]
    All,
    Live,
    Upcoming,
    NewVideos,
    Inactive,
    Dead,
}

impl ChannelFilterTab {
    pub const ALL: &[Self] = &[
        Self::All,
        Self::Live,
        Self::Upcoming,
        Self::NewVideos,
        Self::Inactive,
        Self::Dead,
    ];
}

/// Interactive button actions on Subscriptions & Manage Channels pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubsAction {
    SetProfile(Option<i64>),
    SetKindFilter(SubscriptionFilter),
    ToggleGroupByDay,
    RefreshFeed,
    OpenManageChannels,
    OpenFeed,
    SetChannelTab(ChannelFilterTab),
    SetInactiveDays(i64),
    ScanActivity,
    BulkUnsubscribeDead,
    TogglePinFavorite(String),
    UnsubscribeChannel(String),
    OpenLiveOrChannel(String),
    FocusChannelFilter,
}

/// Formats a scheduled Unix timestamp in the machine's local timezone plus a human countdown
/// (e.g. `"26/12 20:00 · in 2h 15m"` or `"26/12 20:00 · starting soon"`).
pub fn format_local_countdown(ts: i64, now: i64) -> String {
    let local_str = DateTime::from_timestamp(ts, 0)
        .map(|dt| dt.with_timezone(&Local).format("%d/%m %H:%M").to_string())
        .unwrap_or_default();
    let wait = ts.saturating_sub(now);
    let countdown = if wait <= 60 {
        t("starting soon").to_string()
    } else if wait < 3600 {
        format!("in {}m", wait / 60)
    } else if wait < 86400 {
        let h = wait / 3600;
        let m = (wait % 3600) / 60;
        if m > 0 {
            format!("in {h}h {m}m")
        } else {
            format!("in {h}h")
        }
    } else {
        let d = wait / 86400;
        let h = (wait % 86400) / 3600;
        if h > 0 {
            format!("in {d}d {h}h")
        } else {
            format!("in {d}d")
        }
    };
    if local_str.is_empty() {
        countdown
    } else {
        format!("{local_str} · {countdown}")
    }
}

/// Returns whether a channel is considered inactive relative to `cutoff_ts`.
pub fn is_channel_inactive(status: Option<&ChannelStatus>, cutoff_ts: i64) -> bool {
    let Some(st) = status else {
        return false;
    };
    if st.is_dead || st.is_live || st.has_upcoming() {
        return false;
    }
    match st.latest_video_ts {
        Some(ts) => ts < cutoff_ts,
        None => st.latest_checked,
    }
}

/// Computes day bucket label for a video's upload timestamp.
pub fn day_bucket_label(v: &VideoItem, now: i64) -> &'static str {
    let ts = v
        .published_ts
        .or_else(|| v.published_text.as_deref().and_then(json::parse_relative_time));
    let Some(ts) = ts else {
        return "Older";
    };
    let age = now.saturating_sub(ts);
    if age < 86400 {
        "Today"
    } else if age < 2 * 86400 {
        "Yesterday"
    } else if age < 7 * 86400 {
        "This week"
    } else {
        "Older"
    }
}

/// Toggles pinning a channel in `settings.favorite_channels` (syncs with sidebar immediately).
pub fn toggle_favorite_channel(channel_id: &str, name: &str, avatar: Option<String>) -> bool {
    let mut now_pinned = false;
    store::update_settings(|s| {
        if let Some(pos) = s
            .favorite_channels
            .iter()
            .position(|c| c.channel_id == channel_id)
        {
            s.favorite_channels.remove(pos);
            now_pinned = false;
        } else {
            s.favorite_channels.push(FavoriteChannel {
                channel_id: channel_id.to_string(),
                name: name.to_string(),
                avatar,
            });
            now_pinned = true;
        }
    });
    now_pinned
}

pub fn is_favorite_channel(channel_id: &str) -> bool {
    store::settings_snapshot()
        .favorite_channels
        .iter()
        .any(|c| c.channel_id == channel_id)
}

/// Unsubscribes from a single channel locally (+ YouTube account if signed in) and unpins it.
pub fn unsubscribe_channel(channel_id: &str) {
    store::unsubscribe(channel_id);
    feed::forget_dead_channel(channel_id);
    store::update_settings(|s| {
        s.favorite_channels.retain(|c| c.channel_id != channel_id);
    });
    if auth::signed_in() {
        let cid = channel_id.to_string();
        std::thread::spawn(move || {
            let _ = auth::subscribe(&cid, false);
        });
    }
}

/// Bulk-unsubscribes every deleted/terminated channel currently detected.
pub fn bulk_unsubscribe_dead(statuses: &HashMap<String, ChannelStatus>) -> usize {
    let dead_ids: Vec<String> = store::subscriptions()
        .into_iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.is_dead))
        .map(|s| s.channel_id)
        .collect();
    let count = dead_ids.len();
    for cid in dead_ids {
        unsubscribe_channel(&cid);
    }
    count
}

// ───────────────────────── Subscriptions Feed Page ─────────────────────────

#[derive(Clone, Debug)]
pub struct SubscriptionsState {
    pub profile: Option<i64>,
    pub videos: Vec<VideoItem>,
    pub updated_at: Option<i64>,
    pub refreshing: bool,
    pub progress: Arc<(AtomicUsize, AtomicUsize)>,
    pub selected: usize,
    pub scroll_row: usize,
    pub serial: u64,
}

impl SubscriptionsState {
    pub fn new() -> Self {
        let mut st = Self {
            profile: None,
            videos: Vec::new(),
            updated_at: None,
            refreshing: false,
            progress: Arc::new((AtomicUsize::new(0), AtomicUsize::new(0))),
            selected: 0,
            scroll_row: 0,
            serial: 0,
        };
        st.load_cached();
        st
    }

    pub fn profile_filter(&self) -> Option<Vec<String>> {
        self.profile.and_then(|id| {
            store::profiles()
                .into_iter()
                .find(|p| p.id == id)
                .map(|p| p.channels)
        })
    }

    pub fn load_cached(&mut self) {
        let filter = self.profile_filter();
        let (vids, updated) = feed::cached_feed(filter.as_deref());
        self.videos = vids;
        self.updated_at = updated;
    }

    pub fn visible_videos(&self) -> Vec<VideoItem> {
        let settings = store::settings_snapshot();
        let kind = settings.subscription_filter;
        self.videos
            .iter()
            .filter(|v| !store::is_filtered(v, &settings))
            .filter(|v| match kind {
                SubscriptionFilter::All => true,
                SubscriptionFilter::Videos => !v.is_short && !v.is_live && !v.is_upcoming,
                SubscriptionFilter::Shorts => v.is_short,
                SubscriptionFilter::Live => v.is_live || v.is_upcoming,
            })
            .cloned()
            .collect()
    }
}

impl Default for SubscriptionsState {
    fn default() -> Self {
        Self::new()
    }
}

/// Background fetcher for the Subscriptions feed (uses account feed when signed in, else parallel local refresh).
pub fn fetch_subscriptions_feed(
    profile_filter: Option<Vec<String>>,
    progress: Arc<(AtomicUsize, AtomicUsize)>,
) -> (Vec<VideoItem>, usize) {
    if profile_filter.is_none()
        && auth::signed_in()
        && let Ok((mut vids, _cont)) = auth::subscriptions_videos(4)
        && !vids.is_empty()
    {
        feed::sort_feed(&mut vids);
        feed::ingest_videos(&vids);
        return (vids, 0);
    }
    let (vids, failed) = feed::refresh(profile_filter, move |done, total| {
        progress.0.store(done, Ordering::SeqCst);
        progress.1.store(total, Ordering::SeqCst);
    });
    feed::ingest_videos(&vids);
    (vids, failed)
}

#[allow(clippy::too_many_arguments)]
pub fn render_subscriptions_feed(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &SubscriptionsState,
    statuses: &HashMap<String, ChannelStatus>,
    focused: bool,
    incognito_tab: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> (usize, usize) {
    if area.width < 16 || area.height < 6 {
        return (1, 1);
    }
    if incognito::active() {
        frame.render_widget(
            Paragraph::new(t("Subscriptions are hidden while Incognito is on."))
                .style(Style::default().fg(theme.incognito)),
            area,
        );
        return (1, 1);
    }

    let settings = store::settings_snapshot();
    let subs = store::subscriptions();
    let live_count = subs
        .iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.is_live))
        .count();
    let upcoming_count = subs
        .iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.has_upcoming()))
        .count();

    // Row 0: Header + Live/Upcoming quick jump + [Manage channels] + [Refresh]
    let header_area = Rect::new(area.x, area.y, area.width, 1);
    let mut x = header_area.x;
    let title = format!("📺 {} ({})", t("Subscriptions"), subs.len());
    let tw = UnicodeWidthStr::width(title.as_str()) as u16;
    frame.render_widget(
        Paragraph::new(title).style(
            Style::default()
                .fg(theme.text)
                .add_modifier(Modifier::BOLD),
        ),
        Rect::new(x, header_area.y, tw.min(header_area.width), 1),
    );
    x += tw + 2;

    if live_count > 0 {
        let lbl = format!(" 🔴 {} ({live_count}) ", t("Live"));
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if x + w <= header_area.x + header_area.width {
            let r = Rect::new(x, header_area.y, w, 1);
            frame.render_widget(
                Paragraph::new(lbl).style(
                    Style::default()
                        .fg(theme.accent_fg)
                        .bg(theme.live)
                        .add_modifier(Modifier::BOLD),
                ),
                r,
            );
            hits.push(r, HitAction::Subs(SubsAction::SetChannelTab(ChannelFilterTab::Live)));
            x += w + 1;
        }
    }
    if upcoming_count > 0 {
        let lbl = format!(" ⏰ {} ({upcoming_count}) ", t("Scheduled live"));
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if x + w <= header_area.x + header_area.width {
            let r = Rect::new(x, header_area.y, w, 1);
            frame.render_widget(
                Paragraph::new(lbl).style(Style::default().fg(theme.bg).bg(theme.warning)),
                r,
            );
            hits.push(
                r,
                HitAction::Subs(SubsAction::SetChannelTab(ChannelFilterTab::Upcoming)),
            );
        }
    }

    let mut rx = header_area.x + header_area.width;
    let manage_lbl = format!(" ⚙ {} ", t("Manage channels"));
    let mw = UnicodeWidthStr::width(manage_lbl.as_str()) as u16;
    if rx >= header_area.x + mw {
        rx -= mw;
        let r = Rect::new(rx, header_area.y, mw, 1);
        frame.render_widget(Paragraph::new(manage_lbl).style(theme.chip_style(false)), r);
        hits.push(r, HitAction::Subs(SubsAction::OpenManageChannels));
        rx = rx.saturating_sub(1);
    }
    let refresh_lbl = if state.refreshing {
        let d = state.progress.0.load(Ordering::Relaxed);
        let tot = state.progress.1.load(Ordering::Relaxed);
        if tot > 0 {
            format!(" ◌ {d}/{tot} ")
        } else {
            format!(" ◌ {}… ", t("Refreshing"))
        }
    } else {
        format!(" ↻ {} ", t("Refresh"))
    };
    let rw = UnicodeWidthStr::width(refresh_lbl.as_str()) as u16;
    if rx >= header_area.x + rw {
        rx -= rw;
        let r = Rect::new(rx, header_area.y, rw, 1);
        frame.render_widget(
            Paragraph::new(refresh_lbl).style(theme.chip_style(state.refreshing)),
            r,
        );
        hits.push(r, HitAction::Subs(SubsAction::RefreshFeed));
    }

    // Row 1: Kind filter chips + Profile chips + Day grouping toggle
    let filter_y = area.y + 1;
    let mut fx = area.x;
    for (kind, label) in [
        (SubscriptionFilter::All, "All"),
        (SubscriptionFilter::Videos, "Videos"),
        (SubscriptionFilter::Shorts, "Shorts"),
        (SubscriptionFilter::Live, "Live"),
    ] {
        let lbl = format!(" {} ", t(label));
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if fx + w > area.x + area.width {
            break;
        }
        let r = Rect::new(fx, filter_y, w, 1);
        frame.render_widget(
            Paragraph::new(lbl).style(theme.chip_style(settings.subscription_filter == kind)),
            r,
        );
        hits.push(r, HitAction::Subs(SubsAction::SetKindFilter(kind)));
        fx += w + 1;
    }

    let profiles = store::profiles();
    if !profiles.is_empty() && fx + 10 < area.x + area.width {
        fx += 1;
        let all_p = format!(" {} ", t("All channels"));
        let aw = UnicodeWidthStr::width(all_p.as_str()) as u16;
        if fx + aw <= area.x + area.width {
            let r = Rect::new(fx, filter_y, aw, 1);
            frame.render_widget(
                Paragraph::new(all_p).style(theme.chip_style(state.profile.is_none())),
                r,
            );
            hits.push(r, HitAction::Subs(SubsAction::SetProfile(None)));
            fx += aw + 1;
        }
        for pr in &profiles {
            let lbl = format!(" {} ({}) ", pr.name, pr.channels.len());
            let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
            if fx + w > area.x + area.width {
                break;
            }
            let r = Rect::new(fx, filter_y, w, 1);
            frame.render_widget(
                Paragraph::new(lbl).style(theme.chip_style(state.profile == Some(pr.id))),
                r,
            );
            hits.push(r, HitAction::Subs(SubsAction::SetProfile(Some(pr.id))));
            fx += w + 1;
        }
    }

    // Row 2: Optional day-bucket indicator for current selected video
    let visible = state.visible_videos();
    let grid_top = if settings.feed_group_by_day && !visible.is_empty() {
        let now = json::now();
        let cur_bucket = visible
            .get(state.selected.min(visible.len() - 1))
            .map(|v| day_bucket_label(v, now))
            .unwrap_or("Today");
        let today_cnt = visible
            .iter()
            .filter(|v| day_bucket_label(v, now) == "Today")
            .count();
        let yest_cnt = visible
            .iter()
            .filter(|v| day_bucket_label(v, now) == "Yesterday")
            .count();
        let week_cnt = visible
            .iter()
            .filter(|v| day_bucket_label(v, now) == "This week")
            .count();
        let strip = format!(
            "📅 {}: {}  •  {}: {today_cnt}  |  {}: {yest_cnt}  |  {}: {week_cnt}",
            t("Group"),
            t(cur_bucket),
            t("Today"),
            t("Yesterday"),
            t("This week")
        );
        frame.render_widget(
            Paragraph::new(fit_text(&strip, area.width as usize)).style(theme.muted()),
            Rect::new(area.x, area.y + 2, area.width, 1),
        );
        area.y + 3
    } else {
        area.y + 3
    };

    let grid_area = Rect::new(
        area.x,
        grid_top,
        area.width,
        (area.y + area.height).saturating_sub(grid_top),
    );
    if visible.is_empty() {
        let msg = if subs.is_empty() {
            t("No subscriptions yet. Subscribe to channels to see their latest uploads here.")
        } else if state.refreshing {
            t("Refreshing subscriptions…")
        } else {
            t("No videos match the selected filter.")
        };
        frame.render_widget(
            Paragraph::new(msg)
                .wrap(Wrap { trim: false })
                .style(theme.muted()),
            grid_area,
        );
        return (1, 1);
    }

    render_video_grid(
        frame,
        grid_area,
        &visible,
        state.selected.min(visible.len().saturating_sub(1)),
        state.scroll_row,
        focused,
        incognito_tab,
        images,
        theme,
        hits,
    )
}

// ───────────────────────── Manage Channels Page ─────────────────────────

#[derive(Clone, Debug)]
pub struct ChannelsState {
    pub filter_tab: ChannelFilterTab,
    pub inactive_days: i64,
    pub query: String,
    pub filter_focused: bool,
    pub scanning: bool,
    pub scan_progress: Arc<(AtomicUsize, AtomicUsize)>,
    pub selected: usize,
    pub scroll: usize,
}

impl ChannelsState {
    pub fn new(initial_tab: ChannelFilterTab) -> Self {
        Self {
            filter_tab: initial_tab,
            inactive_days: 180,
            query: String::new(),
            filter_focused: false,
            scanning: false,
            scan_progress: Arc::new((AtomicUsize::new(0), AtomicUsize::new(0))),
            selected: 0,
            scroll: 0,
        }
    }

    /// Computes the filtered and sorted list of subscribed channels for the current tab.
    pub fn filtered_channels(
        &self,
        statuses: &HashMap<String, ChannelStatus>,
        now: i64,
    ) -> Vec<Subscription> {
        let q = self.query.trim().to_lowercase();
        let cutoff_ts = now.saturating_sub(self.inactive_days * 86400);
        let mut subs: Vec<Subscription> = store::subscriptions()
            .into_iter()
            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q))
            .filter(|s| match self.filter_tab {
                ChannelFilterTab::All => true,
                ChannelFilterTab::Live => statuses.get(&s.channel_id).is_some_and(|st| st.is_live),
                ChannelFilterTab::Upcoming => {
                    statuses.get(&s.channel_id).is_some_and(|st| st.has_upcoming())
                }
                ChannelFilterTab::NewVideos => {
                    statuses.get(&s.channel_id).is_some_and(|st| st.has_new())
                }
                ChannelFilterTab::Inactive => {
                    is_channel_inactive(statuses.get(&s.channel_id), cutoff_ts)
                }
                ChannelFilterTab::Dead => statuses.get(&s.channel_id).is_some_and(|st| st.is_dead),
            })
            .collect();

        match self.filter_tab {
            ChannelFilterTab::Inactive => {
                subs.sort_by(|a, b| {
                    let ta = statuses
                        .get(&a.channel_id)
                        .and_then(|st| st.latest_video_ts)
                        .unwrap_or(0);
                    let tb = statuses
                        .get(&b.channel_id)
                        .and_then(|st| st.latest_video_ts)
                        .unwrap_or(0);
                    ta.cmp(&tb)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            ChannelFilterTab::Upcoming => {
                subs.sort_by(|a, b| {
                    let key = |cid: &str| match statuses.get(cid).and_then(|st| st.upcoming_ts) {
                        Some(ts) => (0u8, ts.saturating_sub(now).max(0)),
                        None => (1u8, i64::MAX),
                    };
                    key(&a.channel_id)
                        .cmp(&key(&b.channel_id))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            _ => {
                feed::sort_subscriptions_by_status(&mut subs, statuses);
            }
        }
        subs
    }
}

/// Renders the full Manage Channels page (status tabs with live counts, inactive threshold chips,
/// scan activity button, bulk dead-channel cleanup, pinned favorites, countdowns).
#[allow(clippy::too_many_arguments)]
pub fn render_manage_channels(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &ChannelsState,
    statuses: &HashMap<String, ChannelStatus>,
    focused: bool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 20 || area.height < 8 {
        return 1;
    }
    if incognito::active() {
        frame.render_widget(
            Paragraph::new(t("Subscriptions are hidden while Incognito is on."))
                .style(Style::default().fg(theme.incognito)),
            area,
        );
        return 1;
    }

    let now = json::now();
    let all_subs = store::subscriptions();
    let cutoff_ts = now.saturating_sub(state.inactive_days * 86400);
    let live_cnt = all_subs
        .iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.is_live))
        .count();
    let up_cnt = all_subs
        .iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.has_upcoming()))
        .count();
    let new_cnt = all_subs
        .iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.has_new()))
        .count();
    let inact_cnt = all_subs
        .iter()
        .filter(|s| is_channel_inactive(statuses.get(&s.channel_id), cutoff_ts))
        .count();
    let dead_cnt = all_subs
        .iter()
        .filter(|s| statuses.get(&s.channel_id).is_some_and(|st| st.is_dead))
        .count();

    // Row 0: Back to feed + Title + Inline filter box + [Scan activity]
    let header_area = Rect::new(area.x, area.y, area.width, 1);
    let back_lbl = format!(" ← {} ", t("Feed"));
    let bw = UnicodeWidthStr::width(back_lbl.as_str()) as u16;
    let back_r = Rect::new(header_area.x, header_area.y, bw, 1);
    frame.render_widget(Paragraph::new(back_lbl).style(theme.chip_style(false)), back_r);
    hits.push(back_r, HitAction::Subs(SubsAction::OpenFeed));

    let title_x = header_area.x + bw + 1;
    let scan_lbl = if state.scanning {
        let d = state.scan_progress.0.load(Ordering::Relaxed);
        let tot = state.scan_progress.1.load(Ordering::Relaxed);
        format!(" ◌ {} {d}/{tot} ", t("Scanning"))
    } else {
        format!(" 🔍 {} ", t("Scan activity"))
    };
    let sw = UnicodeWidthStr::width(scan_lbl.as_str()) as u16;
    let scan_x = (header_area.x + header_area.width).saturating_sub(sw);
    if scan_x > title_x + 4 {
        let sr = Rect::new(scan_x, header_area.y, sw, 1);
        frame.render_widget(
            Paragraph::new(scan_lbl).style(theme.chip_style(state.scanning)),
            sr,
        );
        hits.push(sr, HitAction::Subs(SubsAction::ScanActivity));
    }

    let filter_box_w = 24u16.min(scan_x.saturating_sub(title_x + 2));
    if filter_box_w >= 10 {
        let fx = scan_x.saturating_sub(filter_box_w + 1);
        let f_rect = Rect::new(fx, header_area.y, filter_box_w, 1);
        let f_text = if state.query.is_empty() && !state.filter_focused {
            format!(" [f] {} ", t("Filter channels"))
        } else if state.filter_focused {
            format!(" {}▏", state.query)
        } else {
            format!(" {} ", state.query)
        };
        let f_style = if state.filter_focused {
            Style::default().fg(theme.text).bg(theme.surface2)
        } else {
            Style::default().fg(theme.text2).bg(theme.chip)
        };
        frame.render_widget(
            Paragraph::new(fit_text(&f_text, filter_box_w as usize)).style(f_style),
            f_rect,
        );
        hits.push(f_rect, HitAction::Subs(SubsAction::FocusChannelFilter));

        let title_w = fx.saturating_sub(title_x + 1);
        let heading = format!("{} ({})", t("Manage channels"), all_subs.len());
        frame.render_widget(
            Paragraph::new(fit_text(&heading, title_w as usize))
                .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
            Rect::new(title_x, header_area.y, title_w, 1),
        );
    }

    // Row 1: Status filter tabs
    let tab_y = area.y + 1;
    let mut tx = area.x;
    let tabs_spec: [(ChannelFilterTab, String); 6] = [
        (ChannelFilterTab::All, format!(" {} ({}) ", t("All"), all_subs.len())),
        (ChannelFilterTab::Live, format!(" 🔴 {} ({live_cnt}) ", t("Live"))),
        (
            ChannelFilterTab::Upcoming,
            format!(" ⏰ {} ({up_cnt}) ", t("Scheduled live")),
        ),
        (
            ChannelFilterTab::NewVideos,
            format!(" • {} ({new_cnt}) ", t("New videos")),
        ),
        (
            ChannelFilterTab::Inactive,
            format!(" ⏳ {} ({inact_cnt}) ", t("Inactive")),
        ),
        (
            ChannelFilterTab::Dead,
            format!(" ✕ {} ({dead_cnt}) ", t("Deleted / Terminated")),
        ),
    ];
    for (tab, lbl) in tabs_spec {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if tx + w > area.x + area.width {
            break;
        }
        let r = Rect::new(tx, tab_y, w, 1);
        frame.render_widget(
            Paragraph::new(lbl).style(theme.chip_style(state.filter_tab == tab)),
            r,
        );
        hits.push(r, HitAction::Subs(SubsAction::SetChannelTab(tab)));
        tx += w + 1;
    }

    // Row 2: Contextual controls (Inactive threshold chips OR Bulk Unsubscribe Dead button)
    let mut list_y = area.y + 3;
    if state.filter_tab == ChannelFilterTab::Inactive {
        let mut ix = area.x;
        let lbl = format!(" {}: ", t("Inactive for"));
        let lw = UnicodeWidthStr::width(lbl.as_str()) as u16;
        frame.render_widget(
            Paragraph::new(lbl).style(theme.muted()),
            Rect::new(ix, area.y + 2, lw, 1),
        );
        ix += lw;
        for &(days, short) in INACTIVE_DAY_OPTIONS {
            let chip = format!(" {short} ");
            let w = UnicodeWidthStr::width(chip.as_str()) as u16;
            if ix + w > area.x + area.width {
                break;
            }
            let r = Rect::new(ix, area.y + 2, w, 1);
            frame.render_widget(
                Paragraph::new(chip).style(theme.chip_style(state.inactive_days == days)),
                r,
            );
            hits.push(r, HitAction::Subs(SubsAction::SetInactiveDays(days)));
            ix += w + 1;
        }
    } else if state.filter_tab == ChannelFilterTab::Dead && dead_cnt > 0 {
        let bulk_lbl = format!(" 🗑 {} ({dead_cnt}) ", t("Unsubscribe all deleted channels"));
        let bw = (UnicodeWidthStr::width(bulk_lbl.as_str()) as u16).min(area.width);
        let r = Rect::new(area.x, area.y + 2, bw, 1);
        frame.render_widget(
            Paragraph::new(bulk_lbl).style(
                Style::default()
                    .fg(theme.accent_fg)
                    .bg(theme.error)
                    .add_modifier(Modifier::BOLD),
            ),
            r,
        );
        hits.push(r, HitAction::Subs(SubsAction::BulkUnsubscribeDead));
    } else {
        list_y = area.y + 2;
    }

    let list_area = Rect::new(
        area.x,
        list_y,
        area.width,
        (area.y + area.height).saturating_sub(list_y),
    );
    let filtered = state.filtered_channels(statuses, now);
    if filtered.is_empty() {
        let hint = if state.filter_tab == ChannelFilterTab::Inactive
            || state.filter_tab == ChannelFilterTab::Dead
        {
            t("No channels in this category yet. Click 'Scan activity' to check all subscriptions.")
        } else {
            t("No channels match this filter.")
        };
        frame.render_widget(
            Paragraph::new(hint).wrap(Wrap { trim: false }).style(theme.muted()),
            list_area,
        );
        return 1;
    }

    let row_h = 3u16;
    let vis_rows = (list_area.height / row_h).max(1) as usize;
    let s_cfg = store::settings_snapshot();

    for (slot, sub) in filtered
        .iter()
        .skip(state.scroll)
        .take(vis_rows)
        .enumerate()
    {
        let abs_idx = state.scroll + slot;
        let ry = list_area.y + (slot as u16) * row_h;
        let rect = Rect::new(list_area.x, ry, list_area.width, row_h);
        let is_sel = abs_idx == state.selected;
        let st = statuses.get(&sub.channel_id);
        let pinned = is_favorite_channel(&sub.channel_id);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(if is_sel && focused {
                Style::default().fg(theme.accent)
            } else {
                Style::default().fg(theme.border)
            })
            .style(if is_sel {
                Style::default().bg(theme.surface2)
            } else {
                theme.surface_style()
            });
        let inner = block.inner(rect);
        frame.render_widget(block, rect);
        if inner.width < 12 || inner.height == 0 {
            continue;
        }

        // Right action buttons: [★ Pin] [✕ Unsub]
        let unsub_lbl = format!(" ✕ {} ", t("Unsubscribe"));
        let pin_lbl = if pinned {
            format!(" ★ {} ", t("Pinned"))
        } else {
            format!(" ☆ {} ", t("Pin"))
        };
        let uw = UnicodeWidthStr::width(unsub_lbl.as_str()) as u16;
        let pw = UnicodeWidthStr::width(pin_lbl.as_str()) as u16;
        let mut right_x = inner.x + inner.width;
        if right_x >= inner.x + uw + pw + 8 {
            right_x -= uw;
            let ur = Rect::new(right_x, inner.y, uw, 1);
            frame.render_widget(
                Paragraph::new(unsub_lbl).style(Style::default().fg(theme.error).bg(theme.chip)),
                ur,
            );
            hits.push(
                ur,
                HitAction::Subs(SubsAction::UnsubscribeChannel(sub.channel_id.clone())),
            );

            right_x -= pw + 1;
            let pr = Rect::new(right_x, inner.y, pw, 1);
            frame.render_widget(
                Paragraph::new(pin_lbl).style(if pinned {
                    Style::default()
                        .fg(theme.bg)
                        .bg(theme.warning)
                        .add_modifier(Modifier::BOLD)
                } else {
                    theme.chip_style(false)
                }),
                pr,
            );
            hits.push(
                pr,
                HitAction::Subs(SubsAction::TogglePinFavorite(sub.channel_id.clone())),
            );
        }

        let text_w = right_x.saturating_sub(inner.x + 1);
        let mut spans: Vec<Span<'static>> = Vec::new();
        if pinned {
            spans.push(Span::styled("★ ", Style::default().fg(theme.warning)));
        }
        spans.push(Span::styled(
            fit_text(&sub.name, (text_w as usize).min(28)),
            Style::default()
                .fg(theme.text)
                .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
        ));

        if let Some(st) = st {
            if st.is_live {
                let viewers = (!s_cfg.hide_view_counts && s_cfg.show_live_viewers)
                    .then(|| st.live_viewers.as_deref().and_then(feed::compact_viewers))
                    .flatten();
                let live_badge = match viewers {
                    Some(v) => format!(" 🔴 LIVE · {v} "),
                    None => " 🔴 LIVE ".to_string(),
                };
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    live_badge,
                    Style::default()
                        .fg(theme.accent_fg)
                        .bg(theme.live)
                        .add_modifier(Modifier::BOLD),
                ));
                if let Some(lt) = &st.live_title {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(fit_text(lt, 34), theme.muted()));
                }
            } else if st.has_upcoming() {
                let when = st
                    .upcoming_ts
                    .map(|ts| format_local_countdown(ts, now))
                    .unwrap_or_else(|| t("Scheduled live").to_string());
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    format!(" ⏰ {when} "),
                    Style::default().fg(theme.bg).bg(theme.warning),
                ));
                if let Some(ut) = &st.upcoming_title {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(fit_text(ut, 30), theme.muted()));
                }
            } else if st.is_dead {
                let reason = st
                    .dead_reason
                    .as_deref()
                    .unwrap_or(t("Channel deleted or terminated"));
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    format!(" ✕ {} ", fit_text(reason, 36)),
                    Style::default().fg(theme.accent_fg).bg(theme.error),
                ));
            } else if st.has_new() {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    format!(" • {} {} ", st.new_videos, t("new")),
                    Style::default().fg(theme.accent_fg).bg(theme.link),
                ));
            } else if let Some(ts) = st.latest_video_ts {
                spans.push(Span::raw("  "));
                spans.push(Span::styled(
                    format!("{} {}", t("Last upload:"), json::relative_from_ts(ts)),
                    theme.subtle(),
                ));
            }
        }

        let main_r = Rect::new(inner.x, inner.y, text_w, 1);
        frame.render_widget(Paragraph::new(Line::from(spans)), main_r);
        hits.push(
            main_r,
            HitAction::Subs(SubsAction::OpenLiveOrChannel(sub.channel_id.clone())),
        );
    }

    vis_rows
}

/// Resolves the best target route when activating a channel row in Manage Channels
/// (opens the live stream directly when on the Live tab, otherwise opens the Channel page).
pub fn route_for_channel_row(
    tab: ChannelFilterTab,
    channel_id: &str,
    statuses: &HashMap<String, ChannelStatus>,
) -> Route {
    if tab == ChannelFilterTab::Live
        && let Some(vid) = statuses
            .get(channel_id)
            .and_then(|st| st.live_video_id.clone())
    {
        return Route::Watch {
            id: vid,
            playlist: None,
            start: None,
        };
    }
    if tab == ChannelFilterTab::Upcoming
        && let Some(vid) = statuses
            .get(channel_id)
            .and_then(|st| st.upcoming_video_id.clone())
    {
        return Route::Watch {
            id: vid,
            playlist: None,
            start: None,
        };
    }
    Route::Channel(channel_id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_upcoming_countdown_in_local_timezone() {
        let now = 1_750_000_000i64;
        assert!(format_local_countdown(now + 30, now).contains("starting soon"));
        assert!(format_local_countdown(now + 1800, now).contains("in 30m"));
        assert!(format_local_countdown(now + 7500, now).contains("in 2h 5m"));
        assert!(format_local_countdown(now + 90_000, now).contains("in 1d 1h"));
    }

    #[test]
    fn detects_inactive_channels_and_day_buckets() {
        let now = 1_750_000_000i64;
        let cutoff = now - 180 * 86400;
        let old = ChannelStatus {
            latest_video_ts: Some(cutoff - 10),
            latest_checked: true,
            ..Default::default()
        };
        let active = ChannelStatus {
            latest_video_ts: Some(now - 3600),
            latest_checked: true,
            ..Default::default()
        };
        let dead = ChannelStatus {
            is_dead: true,
            latest_video_ts: Some(cutoff - 10),
            ..Default::default()
        };
        assert!(is_channel_inactive(Some(&old), cutoff));
        assert!(!is_channel_inactive(Some(&active), cutoff));
        assert!(!is_channel_inactive(Some(&dead), cutoff));

        let v_today = VideoItem {
            published_ts: Some(now - 300),
            ..Default::default()
        };
        let v_week = VideoItem {
            published_ts: Some(now - 4 * 86400),
            ..Default::default()
        };
        assert_eq!(day_bucket_label(&v_today, now), "Today");
        assert_eq!(day_bucket_label(&v_week, now), "This week");
    }
}
