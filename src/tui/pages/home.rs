//! Home page: All / Recently uploaded / Explore category chips, local recommendations,
//! Desktop-compatible `home_cache` warm start, feed freshening, deduplication,
//! and infinite-scroll continuation pagination.
use crate::core::api::innertube::{self, EXPLORE};
use crate::core::api::types::{Item, Page, VideoItem};
use crate::core::api::{auth, json, web};
use crate::core::i18n::{t, tf};
use crate::core::{feed, incognito, recommend, store};
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::video_card::render_video_grid;
use crate::tui::widgets::{HitAction, HitMap};
use anyhow::{Result, bail};
use parking_lot::Mutex;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

/// Prefixes encoding which API client must handle a Home continuation token.
const ACCOUNT_PREFIX: &str = "acct:";
const MUSIC_PREFIX: &str = "music:";
const WEB_PREFIX: &str = "web:";
const CACHE_VERSION: i64 = 2;
const RECENT_DAYS: i64 = 14;

static LAST_TOP: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Active chip selected on [`HomeState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeChip {
    All,
    RecentlyUploaded,
    Explore(usize),
}

impl HomeChip {
    pub fn title(self) -> String {
        match self {
            Self::All => t("All").to_string(),
            Self::RecentlyUploaded => t("Recently uploaded").to_string(),
            Self::Explore(i) => EXPLORE
                .get(i)
                .map(|(name, _)| t(name).to_string())
                .unwrap_or_else(|| t("Explore").to_string()),
        }
    }

    pub fn chip_list() -> Vec<Self> {
        let mut out = Vec::with_capacity(EXPLORE.len() + 2);
        out.push(Self::All);
        out.push(Self::RecentlyUploaded);
        if !store::settings_snapshot().hide_explore {
            for i in 0..EXPLORE.len() {
                out.push(Self::Explore(i));
            }
        }
        out
    }

    pub fn from_index(idx: usize) -> Self {
        Self::chip_list().get(idx).copied().unwrap_or(Self::All)
    }

    pub fn to_index(self) -> usize {
        Self::chip_list()
            .iter()
            .position(|c| *c == self)
            .unwrap_or(0)
    }
}

/// Per-tab state for the Home / Explore feed page.
#[derive(Clone, Debug)]
pub struct HomeState {
    pub chip: HomeChip,
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    pub selected: usize,
    pub scroll_row: usize,
    pub serial: u64,
}

impl HomeState {
    pub fn new(chip: HomeChip) -> Self {
        let warm = if chip == HomeChip::All {
            cached_home().unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            chip,
            items: warm,
            continuation: None,
            loading: false,
            loading_more: false,
            error: None,
            selected: 0,
            scroll_row: 0,
            serial: 0,
        }
    }

    /// Filtered video list respecting user settings (`hide_shorts`, blocked channels, hidden videos, etc.).
    pub fn visible_videos(&self) -> Vec<VideoItem> {
        let settings = store::settings_snapshot();
        if settings.hide_home_feed && self.chip == HomeChip::All {
            return Vec::new();
        }
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Video(v) if !store::is_filtered(v, &settings) => Some(v.clone()),
                _ => None,
            })
            .collect()
    }

    /// Replaces items with a deduplicated set, resetting pagination state cleanly.
    pub fn set_items(&mut self, incoming: Vec<Item>, continuation: Option<String>) {
        self.items = dedup_items(incoming);
        self.continuation = continuation;
        self.loading = false;
        self.loading_more = false;
        self.error = None;
        if self.selected >= self.visible_videos().len() {
            self.selected = 0;
            self.scroll_row = 0;
        }
    }

    /// Appends continuation items while deduplicating against existing items.
    pub fn append_items(&mut self, incoming: Vec<Item>, next_continuation: Option<String>) {
        append_unique_items(&mut self.items, incoming);
        self.continuation = next_continuation.filter(|n| self.continuation.as_ref() != Some(n));
        self.loading_more = false;
    }

    /// Returns true if the user's selection is near the end and more pages can be fetched.
    pub fn should_load_more(&self, visible_len: usize, cols: usize) -> bool {
        !self.loading
            && !self.loading_more
            && self.continuation.is_some()
            && visible_len > 0
            && self.selected + cols.saturating_mul(2) >= visible_len
    }
}

/// Deduplication key shared across initial loads and continuation pages.
pub fn item_dedup_key(item: &Item) -> Option<(u8, String)> {
    match item {
        Item::Video(v) if !v.id.is_empty() => Some((0, v.id.clone())),
        Item::Channel(c) if !c.id.is_empty() => Some((1, c.id.clone())),
        Item::Playlist(p) if !p.id.is_empty() => Some((2, p.id.clone())),
        _ => None,
    }
}

pub fn dedup_items(items: Vec<Item>) -> Vec<Item> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|it| item_dedup_key(it).is_none_or(|k| seen.insert(k)))
        .collect()
}

pub fn append_unique_items(target: &mut Vec<Item>, incoming: Vec<Item>) -> usize {
    let mut seen: HashSet<(u8, String)> = target.iter().filter_map(item_dedup_key).collect();
    let before = target.len();
    target.extend(
        incoming
            .into_iter()
            .filter(|it| item_dedup_key(it).is_none_or(|k| seen.insert(k))),
    );
    target.len() - before
}

fn feed_source() -> &'static str {
    if web::connected() {
        "web"
    } else if auth::signed_in() {
        "account"
    } else {
        "local"
    }
}

fn cached_home() -> Option<Vec<Item>> {
    if incognito::active() {
        return None;
    }
    let raw = store::kv_get("home_cache")?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    if v.get("version").and_then(serde_json::Value::as_i64) != Some(CACHE_VERSION)
        || v.get("source")?.as_str()? != feed_source()
        || json::now() - v.get("at")?.as_i64()? > 3 * 24 * 3600
    {
        return None;
    }
    let items: Vec<Item> = serde_json::from_value(v.get("items")?.clone()).ok()?;
    (!items.is_empty()).then_some(items)
}

fn save_home_cache(items: &[Item]) {
    if incognito::active() || items.is_empty() {
        return;
    }
    let v = serde_json::json!({
        "version": CACHE_VERSION,
        "source": feed_source(),
        "at": json::now(),
        "items": items.iter().take(60).collect::<Vec<_>>(),
    });
    store::kv_set("home_cache", &v.to_string());
}

/// Rotates previously shown top items downward on refresh so repeated refreshes feel fresh.
pub fn freshen_items(items: Vec<Item>) -> Vec<Item> {
    use rand::seq::SliceRandom;
    let last: HashSet<String> = LAST_TOP.lock().iter().cloned().collect();
    let vid_id = |i: &Item| match i {
        Item::Video(v) => Some(v.id.clone()),
        _ => None,
    };
    let (mut fresh, mut seen): (Vec<Item>, Vec<Item>) = items
        .into_iter()
        .partition(|i| vid_id(i).is_none_or(|id| !last.contains(&id)));
    let mut rng = rand::rng();
    for chunk in fresh.chunks_mut(8) {
        chunk.shuffle(&mut rng);
    }
    seen.shuffle(&mut rng);
    fresh.append(&mut seen);
    *LAST_TOP.lock() = fresh.iter().take(24).filter_map(vid_id).collect();
    fresh
}

/// Aggregates uploads from the last 14 days across Home feed + subscriptions, newest first.
pub fn fetch_recently_uploaded() -> Result<Vec<Item>> {
    let mut videos: Vec<VideoItem> = Vec::new();
    let mut add_page = |res: Result<Page>| {
        if let Ok(page) = res {
            videos.extend(page.items.into_iter().filter_map(|i| match i {
                Item::Video(v) => Some(v),
                _ => None,
            }));
        }
    };

    if web::connected() {
        let first = web::home();
        let next = first.as_ref().ok().and_then(|p| p.continuation.clone());
        add_page(first);
        if let Some(tok) = next {
            add_page(web::browse_continue(&tok));
        }
    } else if auth::signed_in() {
        let first = auth::home();
        let next = first.as_ref().ok().and_then(|p| p.continuation.clone());
        add_page(first);
        if let Some(tok) = next {
            add_page(auth::browse_continue(&tok));
        }
    } else if recommend::available() {
        add_page(Ok(Page {
            items: recommend::for_you(),
            continuation: None,
        }));
    }

    if auth::signed_in() {
        add_page(auth::subscriptions_feed());
    }
    if !incognito::active() && !store::subscriptions().is_empty() {
        let (cached, _) = feed::cached_feed(None);
        videos.extend(cached.into_iter().take(150));
    }

    let since = json::now() - RECENT_DAYS * 86400;
    let mut seen = HashSet::new();
    let mut recent: Vec<(i64, VideoItem)> = videos
        .into_iter()
        .filter(|v| !v.is_short && !v.is_upcoming && !v.is_live)
        .filter_map(|v| {
            let ts = v.published_ts.or_else(|| {
                v.published_text
                    .as_deref()
                    .and_then(json::parse_relative_time)
            })?;
            (ts >= since && seen.insert(v.id.clone())).then_some((ts, v))
        })
        .collect();

    if recent.is_empty() {
        bail!(
            "{}",
            tf!(
                "No videos from the last {0} days in your feed yet. Sign in or subscribe to some channels to fill this up.",
                RECENT_DAYS
            )
        );
    }

    recent.sort_by_key(|(ts, _)| std::cmp::Reverse(*ts));
    Ok(recent
        .into_iter()
        .take(120)
        .map(|(ts, mut v)| {
            v.published_text = Some(json::relative_from_ts(ts));
            Item::Video(v)
        })
        .collect())
}

/// Fetches a Home/Explore chip synchronously (intended for background worker threads).
pub fn fetch_chip(chip: HomeChip, manual_refresh: bool) -> Result<Page> {
    match chip {
        HomeChip::RecentlyUploaded => Ok(Page {
            items: fetch_recently_uploaded()?,
            continuation: None,
        }),
        HomeChip::Explore(idx) => {
            let (name, browse_id) = EXPLORE.get(idx).copied().unwrap_or(EXPLORE[0]);
            if name == "Music"
                && auth::signed_in()
                && let Ok(mut p) = auth::music()
                && !p.items.is_empty()
            {
                p.continuation = p.continuation.map(|t| format!("{MUSIC_PREFIX}{t}"));
                p.items = dedup_items(p.items);
                return Ok(p);
            }
            let mut p = innertube::explore(browse_id)?;
            p.items = dedup_items(p.items);
            Ok(p)
        }
        HomeChip::All => {
            let mut page = if web::connected() {
                web::home().map(|mut p| {
                    p.continuation = p.continuation.map(|t| format!("{WEB_PREFIX}{t}"));
                    p
                })
            } else if auth::signed_in() {
                auth::home().map(|mut p| {
                    p.continuation = p.continuation.map(|t| format!("{ACCOUNT_PREFIX}{t}"));
                    p
                })
            } else {
                Err(anyhow::anyhow!("not signed in"))
            }
            .ok()
            .filter(|p| !p.items.is_empty());

            if page.is_none() && recommend::available() {
                let rec = recommend::for_you();
                if !rec.is_empty() {
                    page = Some(Page {
                        items: rec,
                        continuation: None,
                    });
                }
            }

            if page.is_none()
                && let Ok(raw) = innertube::browse("FEwhat_to_watch", None)
            {
                let p = innertube::collect_items(&raw);
                if !p.items.is_empty() {
                    page = Some(p);
                }
            }

            let mut resolved = match page {
                Some(p) => p,
                None => innertube::explore(EXPLORE[0].1)?,
            };

            resolved.items = dedup_items(resolved.items);
            if manual_refresh {
                resolved.items = freshen_items(resolved.items);
            } else if !resolved.items.is_empty() {
                *LAST_TOP.lock() = resolved
                    .items
                    .iter()
                    .take(24)
                    .filter_map(|i| i.as_video().map(|v| v.id.clone()))
                    .collect();
            }
            save_home_cache(&resolved.items);
            Ok(resolved)
        }
    }
}

/// Fetches the next continuation page for Home/Explore.
pub fn fetch_continuation(token: &str) -> Result<Page> {
    if let Some(tok) = token.strip_prefix(WEB_PREFIX) {
        let mut p = web::browse_continue(tok)?;
        p.continuation = p.continuation.map(|t| format!("{WEB_PREFIX}{t}"));
        return Ok(p);
    }
    if let Some(tok) = token.strip_prefix(ACCOUNT_PREFIX) {
        let mut p = auth::browse_continue(tok)?;
        p.continuation = p.continuation.map(|t| format!("{ACCOUNT_PREFIX}{t}"));
        return Ok(p);
    }
    if let Some(tok) = token.strip_prefix(MUSIC_PREFIX) {
        let mut p = auth::music_continue(tok)?;
        p.continuation = p.continuation.map(|t| format!("{MUSIC_PREFIX}{t}"));
        return Ok(p);
    }
    innertube::browse_continue(token)
}

/// Renders the complete HomePage (chip bar + virtualized thumbnail grid + continuation status).
/// Returns `(grid_cols, visible_rows)` for keyboard navigation.
#[allow(clippy::too_many_arguments)]
pub fn render_home(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &HomeState,
    focused: bool,
    incognito_tab: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> (usize, usize) {
    if area.width < 12 || area.height < 5 {
        return (1, 1);
    }

    // 1. Chip bar: All | Recently uploaded | Explore categories...
    let chip_area = Rect::new(area.x, area.y, area.width, 1);
    let chips = HomeChip::chip_list();
    let mut x = chip_area.x;
    for (idx, chip) in chips.iter().enumerate() {
        let label = format!(" {} ", chip.title());
        let w = UnicodeWidthStr::width(label.as_str()) as u16;
        if x + w > chip_area.x + chip_area.width {
            break;
        }
        let rect = Rect::new(x, chip_area.y, w, 1);
        frame.render_widget(
            Paragraph::new(label).style(theme.chip_style(*chip == state.chip)),
            rect,
        );
        hits.push(rect, HitAction::ExploreChip(idx));
        x += w + 1;
    }

    let content_area = Rect::new(
        area.x,
        area.y + 2,
        area.width,
        area.height.saturating_sub(2),
    );
    let settings = store::settings_snapshot();
    if settings.hide_home_feed && state.chip == HomeChip::All {
        let lines = vec![
            Line::from(Span::styled(
                t("Home feed is hidden"),
                Style::default()
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                t("Use Search (/) or Subscriptions, or re-enable Home feed in Settings."),
                theme.muted(),
            )),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), content_area);
        return (1, 1);
    }

    let visible = state.visible_videos();
    if state.loading && visible.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("◌ {}…", t("Loading")))
                .style(Style::default().fg(theme.link)),
            content_area,
        );
        return (1, 1);
    }
    if let Some(err) = &state.error
        && visible.is_empty()
    {
        let lines = vec![
            Line::from(Span::styled(
                t("Could not load videos"),
                Style::default()
                    .fg(theme.error)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(err.clone(), theme.muted())),
            Line::from(Span::styled(
                format!("[Ctrl+R / F5] {}", t("Try again")),
                Style::default().fg(theme.link),
            )),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), content_area);
        return (1, 1);
    }
    if visible.is_empty() {
        frame.render_widget(
            Paragraph::new(t("No videos to display")).style(theme.muted()),
            content_area,
        );
        return (1, 1);
    }

    let footer_h = if state.loading_more || state.continuation.is_some() {
        1u16
    } else {
        0u16
    };
    let grid_area = Rect::new(
        content_area.x,
        content_area.y,
        content_area.width,
        content_area.height.saturating_sub(footer_h),
    );
    let (cols, vis_rows) = render_video_grid(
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
    );

    if footer_h > 0 {
        let foot = Rect::new(
            content_area.x,
            content_area.y + grid_area.height,
            content_area.width,
            1,
        );
        if state.loading_more {
            frame.render_widget(
                Paragraph::new(format!("◌ {}…", t("Loading more")))
                    .style(Style::default().fg(theme.link)),
                foot,
            );
        } else if state.continuation.is_some() {
            let label = format!(" [↓ {} ({} {})] ", t("Load more"), visible.len(), t("videos"));
            let w = (UnicodeWidthStr::width(label.as_str()) as u16).min(foot.width);
            let btn = Rect::new(foot.x, foot.y, w, 1);
            frame.render_widget(
                Paragraph::new(fit_text(&label, w as usize)).style(theme.chip_style(false)),
                btn,
            );
            hits.push(btn, HitAction::LoadMore);
        }
    }

    (cols, vis_rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_vid(id: &str) -> Item {
        Item::Video(VideoItem {
            id: id.into(),
            title: format!("Video {id}"),
            channel_name: "Channel".into(),
            ..Default::default()
        })
    }

    #[test]
    fn dedup_and_append_unique_items_preserve_order_without_duplicates() {
        let initial = dedup_items(vec![mk_vid("a"), mk_vid("b"), mk_vid("a"), mk_vid("c")]);
        assert_eq!(initial.len(), 3);
        let mut list = initial;
        let added = append_unique_items(&mut list, vec![mk_vid("b"), mk_vid("d"), mk_vid("e")]);
        assert_eq!(added, 2);
        assert_eq!(list.len(), 5);
    }

    #[test]
    fn home_chip_list_includes_all_recent_and_explore_categories() {
        let chips = HomeChip::chip_list();
        assert_eq!(chips[0], HomeChip::All);
        assert_eq!(chips[1], HomeChip::RecentlyUploaded);
        assert_eq!(HomeChip::from_index(0), HomeChip::All);
        assert_eq!(HomeChip::from_index(1), HomeChip::RecentlyUploaded);
    }
}

