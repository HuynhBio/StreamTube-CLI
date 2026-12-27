//! Main TUI application state machine and event-driven loop (0% idle CPU).
mod actions;
mod handlers;
mod input;
mod render;
mod runtime;
#[cfg(test)]
mod tests;

pub use runtime::run_tui;
use runtime::{fetch_generic_route, initial_route};
use super::clipboard;
use super::image_pool::{ImagePool, ImageProtocol};
use super::keymap::{TuiCommand, record_binding, resolve_command};
use super::pages::PageState;
use super::pages::channel::{self, ChannelAction, ChannelLoaded, ChannelSpecialTab, render_channel};
use super::pages::comments::{CommentAction, CommentComposer, CommentSort};
use super::pages::downloads::{
    self as dl_page, DownloadsAction, DownloadsFocusField, render_downloads_page,
};
use super::pages::home::{self, HomeChip, render_home};
use super::pages::library::{
    self, HistoryAction, HistoryTab, LibraryAction, LibraryRow, render_history, render_library,
};
use super::pages::offline::{OfflineAction, render_offline_page};
use super::pages::playlist::{
    self, PlaylistAction, PlaylistSource, RemotePlaylistLoaded, render_playlist,
};
use super::pages::search::{self, SearchFilterAction, render_search};
use super::pages::settings::{
    BrowserSignInUi, OAuthLoginUi, SettingRowId, SettingsAction, SettingsSection,
    SettingsTextEdit, render_settings_page,
};
use super::pages::shorts::{ShortsAction, ShortsState, render_shorts_page};
use super::pages::subscriptions::{
    self, ChannelFilterTab, SubsAction, render_manage_channels, render_subscriptions_feed,
};
use super::pages::watch::{
    WatchAction, WatchSideTab, render_now_playing_bar, render_watch_page,
};
use super::player::{PlayerManager, RenderMode};
use super::theme::{ACCENT_PALETTE, Theme, ThemeMode, fit_text, next_accent};
use super::widgets::chrome::{
    SearchSuggestion, SidebarMode, SidebarView, TopBarView, primary_sidebar_items,
    render_drawer_overlay, render_search_suggestions, render_sidebar, render_status_bar,
    render_top_bar,
};
use super::widgets::file_browser::{
    FileBrowserAction, FileBrowserPurpose, FileBrowserState, FilePickerMode, render_file_browser,
};
use super::widgets::overlays::{
    ContextMenuItem, ContextMenuState, MenuCommand, PaletteCommand, ToastEntry,
    command_palette_matches, render_command_palette, render_context_menu, render_help_modal,
    render_lan_cast_modal, render_language_modal, render_theme_modal, render_toasts,
};
use super::widgets::video_card::render_video_grid;
use super::widgets::{HitAction, HitMap};
use crate::core::api::{auth, history, http, innertube, streams, translate, web};
use crate::core::api::types::{
    ChatBatch, Comment, CommentPage, Item, Page, PlaylistItem, VideoItem,
};
use crate::core::downloads::{self, JobStatus};
use crate::core::feed::{self, ChannelStatus};
use crate::core::i18n::{AppLanguage, t, tf};
use crate::core::{import, incognito, lan_cast, locale, offline};
use crate::core::player::{aspect, playback_logic, shorts_preload};
use crate::core::route::{Route, route_from_link};
use crate::core::shortcuts::{self, Action};
use crate::core::store::{self, Settings};
use crate::events::{self, AppEvent, ToastAction, ToastActionKind};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, select, unbounded};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Paragraph};
use ratatui::{Frame, Terminal};
use std::collections::{HashMap, HashSet};
use std::io::{self, Stdout};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Maximum simultaneously open TUI tabs (matches Desktop).
pub const MAX_TABS: usize = 20;

/// Focus region inside the main TUI shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusArea {
    Content,
    Sidebar,
    Search,
}

/// Active modal dialog over the TUI shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModalState {
    Help {
        scroll: usize,
    },
    Theme,
    Language {
        selected: usize,
        quick_input: String,
        quick_result: Option<String>,
        translating: bool,
    },
    LanCast {
        addresses: Vec<std::net::Ipv4Addr>,
        selected_ip: usize,
        url: Option<String>,
        qr_text: Option<String>,
        error: Option<String>,
    },
    FileBrowser(FileBrowserState),
    CommandPalette {
        query: String,
        selected: usize,
    },
}

/// A single browser-style tab with its own route, page state, history stacks, and incognito flag.
#[derive(Clone, Debug)]
pub struct TabState {
    pub id: u64,
    pub route: Route,
    pub title: String,
    pub pinned: bool,
    pub incognito: bool,
    pub history: Vec<Route>,
    pub forward: Vec<Route>,
    pub page: PageState,
    /// Video list used by generic/shell routes (Offline, Shorts, Watch preview).
    pub videos: Vec<VideoItem>,
    pub selected: usize,
    pub scroll_row: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub request_serial: u64,
    pub playing: bool,
}

impl TabState {
    pub fn new(id: u64, route: Route, pinned: bool, incognito: bool) -> Self {
        let title = route.title();
        let page = PageState::for_route(&route);
        Self {
            id,
            route,
            title,
            pinned,
            incognito,
            history: Vec::new(),
            forward: Vec::new(),
            page,
            videos: Vec::new(),
            selected: 0,
            scroll_row: 0,
            loading: false,
            error: None,
            request_serial: 0,
            playing: false,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self.route {
            Route::Home | Route::Explore(_) => "🏠",
            Route::Shorts(_) => "⚡",
            Route::Subscriptions | Route::Channels => "📺",
            Route::History => "🕒",
            Route::Library | Route::LocalPlaylist(_) | Route::Playlist(_) => "📚",
            Route::Search(_) => "🔍",
            Route::Channel(_) => "👤",
            Route::Watch { .. } => "▶",
            Route::Settings => "⚙",
            Route::Downloads => "⬇",
            Route::Offline => "💾",
        }
    }

    pub fn is_loading(&self) -> bool {
        match &self.page {
            PageState::Home(s) => s.loading || s.loading_more,
            PageState::Search(s) => s.loading || s.loading_more,
            PageState::Subscriptions(s) => s.refreshing,
            PageState::Channels(s) => s.scanning,
            PageState::Channel(s) => s.loading || s.loading_more,
            PageState::Playlist(s) => s.loading || s.loading_more,
            PageState::Library(s) => s.loading_account,
            PageState::History(s) => s.loading_account || s.loading_more,
            PageState::Watch(_)
            | PageState::Downloads(_)
            | PageState::Offline(_)
            | PageState::Settings(_) => false,
            PageState::Shorts(s) => s.loading || s.loading_more,
            PageState::Generic => self.loading,
        }
    }

    /// Returns the video at visual index `idx` on the active page (for context menu / play / copy).
    pub fn video_at(&self, idx: usize) -> Option<VideoItem> {
        match &self.page {
            PageState::Home(s) => s.visible_videos().get(idx).cloned(),
            PageState::Search(s) => s.visible_items().get(idx).and_then(|it| it.as_video().cloned()),
            PageState::Subscriptions(s) => s.visible_videos().get(idx).cloned(),
            PageState::Channel(s) => s.visible_videos().get(idx).cloned(),
            PageState::Playlist(s) => s.visible_videos().get(idx).map(|(_, v)| v.clone()),
            PageState::History(s) => match s.tab {
                HistoryTab::Device => s.visible_device().get(idx).map(|e| e.video.clone()),
                HistoryTab::Account => s.visible_account().get(idx).cloned(),
                HistoryTab::Searches => None,
            },
            PageState::Channels(_)
            | PageState::Library(_)
            | PageState::Watch(_)
            | PageState::Shorts(_)
            | PageState::Downloads(_)
            | PageState::Offline(_)
            | PageState::Settings(_) => None,
            PageState::Generic => self.videos.get(idx).cloned(),
        }
    }

    pub fn current_selected_index(&self) -> usize {
        match &self.page {
            PageState::Home(s) => s.selected,
            PageState::Search(s) => s.selected,
            PageState::Subscriptions(s) => s.selected,
            PageState::Channels(s) => s.selected,
            PageState::Channel(s) => s.selected,
            PageState::Playlist(s) => s.selected,
            PageState::Library(s) => s.selected,
            PageState::History(s) => s.selected,
            PageState::Watch(s) => match s.side_tab {
                WatchSideTab::Comments => s.comments.selected,
                _ => s.side_selected,
            },
            PageState::Shorts(s) => s.comments.selected,
            PageState::Downloads(s) => s.selected,
            PageState::Offline(s) => s.selected,
            PageState::Settings(s) => s.selected,
            PageState::Generic => self.selected,
        }
    }

    pub fn has_inline_input_focused(&self) -> bool {
        match &self.page {
            PageState::Channels(s) => s.filter_focused,
            PageState::Channel(s) => s.search_focused,
            PageState::Playlist(s) => s.filter_focused,
            PageState::Library(s) => s.creating_playlist,
            PageState::History(s) => s.filter_focused,
            PageState::Watch(s) => s.has_text_input_focused(),
            PageState::Shorts(s) => s.has_text_input_focused(),
            PageState::Downloads(s) => s.has_input_focused(),
            PageState::Offline(s) => s.filter_focused,
            PageState::Settings(s) => s.has_input_focused(),
            _ => false,
        }
    }
}

/// Results returned by background TUI worker threads into the event loop.
pub enum WorkResult {
    HomeLoaded {
        tab_id: u64,
        serial: u64,
        append: bool,
        result: Result<Page, String>,
    },
    SearchLoaded {
        tab_id: u64,
        serial: u64,
        append: bool,
        result: Result<Page, String>,
    },
    SubsFeedLoaded {
        tab_id: u64,
        serial: u64,
        videos: Vec<VideoItem>,
        failed: usize,
    },
    ChannelActivityScanned {
        ok: usize,
        failed: usize,
        statuses: HashMap<String, ChannelStatus>,
    },
    ChannelLoaded {
        tab_id: u64,
        serial: u64,
        append: bool,
        result: Result<ChannelLoaded, String>,
    },
    PlaylistLoaded {
        tab_id: u64,
        serial: u64,
        result: Result<RemotePlaylistLoaded, String>,
    },
    PlaylistMoreLoaded {
        tab_id: u64,
        serial: u64,
        result: Result<(Vec<VideoItem>, Option<String>), String>,
    },
    AccountPlaylistsLoaded {
        tab_id: u64,
        serial: u64,
        result: Result<Vec<PlaylistItem>, String>,
    },
    AccountHistoryLoaded {
        tab_id: u64,
        serial: u64,
        append: bool,
        result: Result<history::Page, String>,
    },
    GenericFeedLoaded {
        tab_id: u64,
        serial: u64,
        title: Option<String>,
        videos: Result<Vec<VideoItem>, String>,
    },
    SuggestionsLoaded {
        serial: u64,
        query: String,
        remote: Vec<String>,
    },
    QuickTranslateDone {
        serial: u64,
        result: Result<String, String>,
    },
    ChannelStatusesUpdated(HashMap<String, ChannelStatus>),
    CommentsLoaded {
        tab_id: u64,
        serial: u64,
        append: bool,
        result: Result<CommentPage, String>,
    },
    CommentRepliesLoaded {
        tab_id: u64,
        serial: u64,
        comment_id: String,
        result: Result<Vec<Comment>, String>,
    },
    CommentTranslated {
        tab_id: u64,
        serial: u64,
        comment_id: String,
        result: Result<String, String>,
    },
    DescriptionTranslated {
        tab_id: u64,
        serial: u64,
        result: Result<String, String>,
    },
    CommentPosted {
        tab_id: u64,
        serial: u64,
        result: Result<String, String>,
    },
    LiveChatBatchLoaded {
        tab_id: u64,
        serial: u64,
        result: Result<ChatBatch, String>,
    },
    LiveChatTranslated {
        tab_id: u64,
        serial: u64,
        entries: Vec<(String, String)>,
    },
    LiveChatSent {
        tab_id: u64,
        serial: u64,
        result: Result<(), String>,
    },
    ShortsFeedLoaded {
        tab_id: u64,
        serial: u64,
        append: bool,
        result: Result<(Vec<VideoItem>, Option<String>), String>,
    },
    OAuthCodeReady {
        user_code: String,
        activate_url: String,
        cancel: Arc<AtomicBool>,
    },
    OAuthFinished(Result<String, String>),
    BrowserSignInFinished(Result<String, String>),
    SubsSynced(Result<(usize, usize), String>),
}

/// Full TUI shell state (testable independently with `ratatui::backend::TestBackend`).
pub struct TuiApp {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    next_tab_id: u64,
    /// Number of consecutive background tabs opened from `active_tab` so they stay in order.
    bg_tab_run: usize,
    pub focus: FocusArea,
    pub sidebar_expanded: bool,
    pub drawer_open: bool,
    pub sidebar_selected: usize,
    pub search_query: String,
    pub suggestions: Vec<SearchSuggestion>,
    pub selected_suggestion: Option<usize>,
    pub show_suggestions: bool,
    suggestion_serial: u64,
    pending_suggestion_at: Option<Instant>,
    pub context_menu: Option<ContextMenuState>,
    pub modal: Option<ModalState>,
    pub toasts: Vec<ToastEntry>,
    next_toast_id: u64,
    pub theme: Theme,
    pub vim_mode: bool,
    pub images: ImagePool,
    pub players: PlayerManager,
    pub mini_dismissed: bool,
    pub hits: HitMap,
    pub channel_statuses: HashMap<String, ChannelStatus>,
    pub last_grid_cols: usize,
    pub last_visible_rows: usize,
    pub last_viewport: Rect,
    pub pending_kitty_rect: Option<Rect>,
    cached_profile_name: String,
    cached_profile_at: Instant,
    pub tooltip: Option<String>,
    translate_serial: u64,
    work_tx: Sender<WorkResult>,
    spawn_network: bool,
    undo_hidden: HashMap<String, String>,
    pub should_quit: bool,
}

impl TuiApp {
    /// Creates a live interactive [`TuiApp`] backed by the user's SQLite store & settings.
    pub fn new(work_tx: Sender<WorkResult>, initial_incognito: bool) -> Self {
        let images = ImagePool::new();
        let mut app = Self::build(work_tx, images, initial_incognito, true);
        app.load_current_tab(false);
        app.spawn_status_refresh();
        app
    }

    /// Creates a headless [`TuiApp`] for deterministic `TestBackend` snapshot & unit tests.
    pub fn new_headless(protocol: ImageProtocol) -> (Self, Receiver<WorkResult>) {
        let (tx, rx) = unbounded();
        let images = ImagePool::new_headless(protocol);
        let app = Self::build(tx, images, false, false);
        (app, rx)
    }

    fn build(
        work_tx: Sender<WorkResult>,
        images: ImagePool,
        initial_incognito: bool,
        spawn_network: bool,
    ) -> Self {
        if initial_incognito {
            incognito::set(true);
        }
        let settings = store::settings_snapshot();
        let theme = Theme::from_settings(&settings);
        let vim_mode = store::kv_get("tui_vim_mode").as_deref() == Some("1");

        let mut next_tab_id = 1u64;
        let mut tabs = Vec::new();
        let pinned_routes: Vec<Route> = store::kv_get("pinned_tabs")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        for route in pinned_routes.into_iter().take(MAX_TABS.saturating_sub(1)) {
            tabs.push(TabState::new(next_tab_id, route, true, false));
            next_tab_id += 1;
        }
        let active_tab = tabs.len();
        let start_route = initial_route(&settings);
        tabs.push(TabState::new(
            next_tab_id,
            start_route,
            false,
            initial_incognito,
        ));
        next_tab_id += 1;
        incognito::set_tab(initial_incognito);

        let active_tab_id = tabs[active_tab].id;

        Self {
            tabs,
            active_tab,
            next_tab_id,
            bg_tab_run: 0,
            focus: FocusArea::Content,
            sidebar_expanded: false,
            drawer_open: false,
            sidebar_selected: 0,
            search_query: String::new(),
            suggestions: Vec::new(),
            selected_suggestion: None,
            show_suggestions: false,
            suggestion_serial: 0,
            pending_suggestion_at: None,
            context_menu: None,
            modal: None,
            toasts: Vec::new(),
            next_toast_id: 1,
            theme,
            vim_mode,
            images,
            players: PlayerManager::new(active_tab_id),
            mini_dismissed: false,
            hits: HitMap::default(),
            channel_statuses: feed::channel_statuses(),
            last_grid_cols: 3,
            last_visible_rows: 2,
            last_viewport: Rect::new(0, 0, 120, 34),
            pending_kitty_rect: None,
            cached_profile_name: String::new(),
            cached_profile_at: Instant::now() - Duration::from_secs(10),
            tooltip: None,
            translate_serial: 0,
            work_tx,
            spawn_network,
            undo_hidden: HashMap::new(),
            should_quit: false,
        }
    }

    pub fn active_tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    pub fn active_tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }

    /// Next deadline needed by timers (toast expiration or search suggestion debounce).
    /// Returns `None` when completely idle so the event loop sleeps at 0% CPU.
    pub fn next_deadline(&self) -> Option<Instant> {
        let mut earliest = self.pending_suggestion_at;
        for toast in &self.toasts {
            earliest = match earliest {
                Some(e) => Some(e.min(toast.expires_at)),
                None => Some(toast.expires_at),
            };
        }
        // Poll progress softly (4x/s) ONLY while a live multi-channel refresh/scan is active.
        let busy_progress = match &self.active_tab().page {
            PageState::Subscriptions(s) => s.refreshing,
            PageState::Channels(s) => s.scanning,
            _ => false,
        };
        if busy_progress {
            let poll = Instant::now() + Duration::from_millis(250);
            earliest = match earliest {
                Some(e) => Some(e.min(poll)),
                None => Some(poll),
            };
        }
        // Schedule exact Live Chat poll wakeup or 1s Premiere Waiting Room countdown tick.
        if let PageState::Watch(st) = &self.active_tab().page {
            if st.live_chat.is_available() && !st.live_chat.ended && !st.live_chat.polling {
                let at = st.live_chat.next_poll_at;
                earliest = match earliest {
                    Some(e) => Some(e.min(at)),
                    None => Some(at),
                };
            }
            if self
                .players
                .session_for_tab(self.active_tab().id)
                .is_some_and(|s| s.upcoming_slate.is_some())
            {
                let tick = Instant::now() + Duration::from_secs(1);
                earliest = match earliest {
                    Some(e) => Some(e.min(tick)),
                    None => Some(tick),
                };
            }
        }
        earliest
    }

    /// Processes due timers (toast expirations & debounced search suggestions).
    pub fn tick_timers(&mut self, now: Instant) -> bool {
        let mut changed = false;
        let before = self.toasts.len();
        self.toasts.retain(|t| t.expires_at > now);
        if self.toasts.len() != before {
            changed = true;
        }
        if let Some(at) = self.pending_suggestion_at
            && now >= at
        {
            self.pending_suggestion_at = None;
            self.dispatch_suggestions_fetch();
        }
        if self.players.sweep_expired_background(now) > 0 {
            changed = true;
        }
        self.players.poll_all_live_viewers();
        if self.tick_watch_and_shorts() {
            changed = true;
        }
        if matches!(
            &self.active_tab().page,
            PageState::Subscriptions(s) if s.refreshing
        ) || matches!(&self.active_tab().page, PageState::Channels(s) if s.scanning)
        {
            changed = true;
        }
        changed
    }

    pub fn refresh_theme(&mut self) {
        let s = store::settings_snapshot();
        self.theme = Theme::from_settings(&s);
    }

    fn save_pinned_tabs(&self) {
        let routes: Vec<Route> = self
            .tabs
            .iter()
            .filter(|t| t.pinned)
            .map(|t| t.route.clone())
            .collect();
        if let Ok(json) = serde_json::to_string(&routes) {
            store::kv_set("pinned_tabs", &json);
        }
    }

    // ───────────────────────── Multi-Tab Management ─────────────────────────

    pub fn open_tab(&mut self, route: Route, switch: bool, is_incognito: bool) {
        if self.tabs.len() >= MAX_TABS {
            self.push_toast(
                tf!("You can have up to {0} tabs open", MAX_TABS),
                Vec::new(),
                Duration::from_secs(4),
            );
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let inherit_incog = is_incognito || self.active_tab().incognito;
        let pinned_count = self.tabs.iter().take_while(|t| t.pinned).count();
        let insert_at = if switch {
            (self.active_tab + 1).max(pinned_count).min(self.tabs.len())
        } else {
            let pos = (self.active_tab + 1 + self.bg_tab_run)
                .max(pinned_count)
                .min(self.tabs.len());
            self.bg_tab_run += 1;
            pos
        };
        let tab = TabState::new(id, route, false, inherit_incog);
        self.tabs.insert(insert_at, tab);
        if switch {
            self.switch_tab(insert_at);
        } else {
            self.load_tab_index(insert_at, false);
            self.push_toast(
                t("Opened in background tab").to_string(),
                Vec::new(),
                Duration::from_secs(2),
            );
        }
    }

    pub fn switch_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.active_tab = index;
        self.bg_tab_run = 0;
        self.context_menu = None;
        let tab_id = self.tabs[index].id;
        self.players.on_tab_switched(tab_id);
        let is_incog = self.tabs[index].incognito;
        incognito::set_tab(is_incog);
        if let Route::Search(q) = &self.tabs[index].route {
            self.search_query = q.clone();
        }
        let needs_load = match &self.tabs[index].page {
            PageState::Home(s) => s.items.is_empty() && !s.loading,
            PageState::Search(s) => s.items.is_empty() && !s.loading,
            PageState::Channel(s) => s.info.is_none() && !s.loading,
            PageState::Playlist(s) => !s.is_local() && s.videos.is_empty() && !s.loading,
            PageState::Generic => self.tabs[index].videos.is_empty() && !self.tabs[index].loading,
            _ => false,
        };
        if needs_load {
            self.load_current_tab(false);
        }
    }

    pub fn next_tab(&mut self) {
        if self.tabs.len() > 1 {
            self.switch_tab((self.active_tab + 1) % self.tabs.len());
        }
    }

    pub fn prev_tab(&mut self) {
        if self.tabs.len() > 1 {
            let prev = if self.active_tab == 0 {
                self.tabs.len() - 1
            } else {
                self.active_tab - 1
            };
            self.switch_tab(prev);
        }
    }

    pub fn close_tab(&mut self, index: usize) {
        if self.tabs.len() <= 1 || index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].pinned {
            self.push_toast(
                t("Unpin tab before closing").to_string(),
                Vec::new(),
                Duration::from_secs(3),
            );
            return;
        }
        let closed = self.tabs.remove(index);
        self.players.on_tab_closed(closed.id);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if index < self.active_tab {
            self.active_tab -= 1;
        }
        self.bg_tab_run = 0;
        let cur_id = self.active_tab().id;
        self.players.on_tab_switched(cur_id);
        incognito::set_tab(self.active_tab().incognito);
    }

    pub fn toggle_pin_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        let active_id = if index == self.active_tab {
            tab.id
        } else {
            self.tabs
                .get(if index < self.active_tab {
                    self.active_tab - 1
                } else {
                    self.active_tab
                })
                .map(|t| t.id)
                .unwrap_or(tab.id)
        };
        let mut updated = tab;
        updated.pinned = !updated.pinned;
        let pinned_end = self.tabs.iter().take_while(|t| t.pinned).count();
        self.tabs.insert(pinned_end, updated);
        if let Some(pos) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_tab = pos;
        }
        self.save_pinned_tabs();
    }

    pub fn duplicate_tab(&mut self, index: usize) {
        if let Some(src) = self.tabs.get(index) {
            self.open_tab(src.route.clone(), true, src.incognito);
        }
    }

    pub fn close_other_tabs(&mut self, keep_index: usize) {
        if keep_index >= self.tabs.len() {
            return;
        }
        let keep_id = self.tabs[keep_index].id;
        self.tabs.retain(|t| t.id == keep_id || t.pinned);
        self.active_tab = self
            .tabs
            .iter()
            .position(|t| t.id == keep_id)
            .unwrap_or(0);
        self.bg_tab_run = 0;
        incognito::set_tab(self.active_tab().incognito);
    }

    pub fn close_tabs_to_right(&mut self, index: usize) {
        if index + 1 >= self.tabs.len() {
            return;
        }
        let active_id = self.active_tab().id;
        let mut kept = Vec::with_capacity(self.tabs.len());
        for (i, tab) in self.tabs.drain(..).enumerate() {
            if i <= index || tab.pinned {
                kept.push(tab);
            }
        }
        self.tabs = kept;
        self.active_tab = self
            .tabs
            .iter()
            .position(|t| t.id == active_id)
            .unwrap_or_else(|| self.tabs.len().saturating_sub(1));
        self.bg_tab_run = 0;
        incognito::set_tab(self.active_tab().incognito);
    }

    // ───────────────────────── Navigation & Data Loading ─────────────────────────

    pub fn navigate(&mut self, route: Route) {
        self.bg_tab_run = 0;
        self.context_menu = None;
        self.show_suggestions = false;
        self.drawer_open = false;
        self.focus = FocusArea::Content;

        let tab = self.active_tab_mut();
        if tab.route != route {
            let prev = std::mem::replace(&mut tab.route, route.clone());
            tab.history.push(prev);
            tab.forward.clear();
        }
        tab.title = route.title();
        tab.page = PageState::for_route(&route);
        tab.selected = 0;
        tab.scroll_row = 0;
        tab.error = None;
        if let Route::Search(q) = &route {
            self.search_query = q.clone();
            if !incognito::active() && store::settings_snapshot().search_history_enabled {
                store::search_history_add(q);
            }
        }
        self.load_current_tab(false);
    }

    pub fn nav_back(&mut self) {
        let tab = self.active_tab_mut();
        let Some(prev) = tab.history.pop() else {
            return;
        };
        let cur = std::mem::replace(&mut tab.route, prev.clone());
        tab.forward.push(cur);
        tab.title = prev.title();
        tab.page = PageState::for_route(&prev);
        tab.selected = 0;
        tab.scroll_row = 0;
        self.bg_tab_run = 0;
        self.load_current_tab(false);
    }

    pub fn nav_forward(&mut self) {
        let tab = self.active_tab_mut();
        let Some(next) = tab.forward.pop() else {
            return;
        };
        let cur = std::mem::replace(&mut tab.route, next.clone());
        tab.history.push(cur);
        tab.title = next.title();
        tab.page = PageState::for_route(&next);
        tab.selected = 0;
        tab.scroll_row = 0;
        self.bg_tab_run = 0;
        self.load_current_tab(false);
    }

    pub fn load_current_tab(&mut self, manual_refresh: bool) {
        self.load_tab_index(self.active_tab, manual_refresh);
    }

    fn load_tab_index(&mut self, idx: usize, manual_refresh: bool) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        tab.request_serial += 1;
        let serial = tab.request_serial;
        let tab_id = tab.id;
        let tab_incog = tab.incognito || incognito::global_active();
        let tx = self.work_tx.clone();

        match &mut tab.page {
            PageState::Home(st) => {
                st.serial = serial;
                if !self.spawn_network {
                    st.loading = false;
                    return;
                }
                st.loading = true;
                st.error = None;
                let chip = st.chip;
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || {
                        home::fetch_chip(chip, manual_refresh)
                    })
                    .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::HomeLoaded {
                        tab_id,
                        serial,
                        append: false,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Search(st) => {
                st.serial = serial;
                if !self.spawn_network {
                    st.loading = false;
                    return;
                }
                st.loading = true;
                st.error = None;
                let q = st.query.clone();
                let filter = st.filter;
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || search::fetch_search(&q, filter))
                        .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::SearchLoaded {
                        tab_id,
                        serial,
                        append: false,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Subscriptions(st) => {
                st.load_cached();
                let stale = st
                    .updated_at
                    .map(|at| crate::core::api::json::now() - at > 30 * 60)
                    .unwrap_or(true);
                if !self.spawn_network || incognito::active() {
                    return;
                }
                if manual_refresh || stale || st.videos.is_empty() {
                    st.serial = serial;
                    st.refreshing = true;
                    st.progress.0.store(0, Ordering::SeqCst);
                    st.progress
                        .1
                        .store(store::subscriptions().len(), Ordering::SeqCst);
                    let filter = st.profile_filter();
                    let prog = Arc::clone(&st.progress);
                    std::thread::spawn(move || {
                        let (videos, failed) =
                            subscriptions::fetch_subscriptions_feed(filter, prog);
                        let _ = tx.send(WorkResult::SubsFeedLoaded {
                            tab_id,
                            serial,
                            videos,
                            failed,
                        });
                        events::request_redraw();
                    });
                }
            }
            PageState::Channels(_) => {
                self.channel_statuses = feed::channel_statuses();
            }
            PageState::Channel(st) => {
                st.serial = serial;
                if !self.spawn_network {
                    st.loading = false;
                    return;
                }
                st.loading = true;
                st.error = None;
                let cid = st.channel_id.clone();
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || {
                        channel::fetch_channel_initial(&cid)
                    })
                    .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::ChannelLoaded {
                        tab_id,
                        serial,
                        append: false,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Playlist(st) => match st.source.clone() {
                PlaylistSource::Local(_) => {
                    st.reload_local();
                    tab.title = st.title.clone();
                }
                PlaylistSource::Remote(id) => {
                    st.serial = serial;
                    if !self.spawn_network {
                        st.loading = false;
                        return;
                    }
                    st.loading = true;
                    st.error = None;
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(tab_incog, || {
                            playlist::fetch_remote_playlist(&id)
                        })
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::PlaylistLoaded {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            },
            PageState::Library(st) => {
                st.serial = serial;
                if !self.spawn_network || incognito::active() {
                    return;
                }
                st.loading_account = true;
                std::thread::spawn(move || {
                    let res = library::fetch_account_playlists().map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::AccountPlaylistsLoaded {
                        tab_id,
                        serial,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::History(st) => {
                st.serial = serial;
                if !self.spawn_network || incognito::active() || history::Account::current().is_none()
                {
                    return;
                }
                st.loading_account = true;
                std::thread::spawn(move || {
                    let res = library::fetch_account_history(None).map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::AccountHistoryLoaded {
                        tab_id,
                        serial,
                        append: false,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Watch(st) => {
                let vid_id = st.video_id.clone();
                let (playlist_id, start_secs) = match &tab.route {
                    Route::Watch { playlist, start, .. } => (playlist.clone(), *start),
                    _ => (None, None),
                };
                let spawn_net = self.spawn_network;
                let existing_matches = self
                    .players
                    .session_for_tab(tab_id)
                    .and_then(|s| s.video.as_ref())
                    .is_some_and(|v| v.id == vid_id);
                if !existing_matches || manual_refresh {
                    let placeholder = VideoItem {
                        id: vid_id.clone(),
                        title: tab.title.clone(),
                        thumbnail: format!("https://i.ytimg.com/vi/{vid_id}/hqdefault.jpg"),
                        ..Default::default()
                    };
                    let sess = self.players.ensure_session_for_tab(tab_id, tab_incog);
                    sess.is_short_mode = false;
                    sess.play_video(placeholder, playlist_id, start_secs, spawn_net);
                }
            }
            PageState::Shorts(st) => {
                let spawn_net = self.spawn_network;
                // If channel Shorts context was already pre-loaded, play immediately and preload next 5!
                if !st.feed.is_empty() && !manual_refresh {
                    let cur = st.current().cloned();
                    let quality = store::settings_snapshot().default_quality;
                    let audio_only = store::settings_snapshot().audio_only;
                    if spawn_net {
                        st.sync_preload(quality, audio_only, true);
                    }
                    if let Some(vid) = cur {
                        let sess = self.players.ensure_session_for_tab(tab_id, tab_incog);
                        sess.is_short_mode = true;
                        let same = sess.video.as_ref().is_some_and(|v| v.id == vid.id);
                        if !same {
                            sess.play_video(vid, None, None, spawn_net);
                        }
                    }
                    return;
                }
                let seed = st.seed_id.clone().or_else(|| {
                    store::history_list("", 20)
                        .into_iter()
                        .find(|e| e.video.is_short)
                        .map(|e| e.video.id)
                });
                // Stop any previously playing regular video so it never lingers inside Shorts
                // while the Shorts feed is resolving.
                if let Some(sess) = self.players.active_session_mut()
                    && sess.video.as_ref().is_some_and(|v| !v.is_short)
                {
                    sess.stop_for_switch();
                }
                if !spawn_net {
                    return;
                }
                st.serial += 1;
                let sh_serial = st.serial;
                st.loading = true;
                st.error = None;
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || {
                        innertube::shorts_feed(None, seed.as_deref())
                    })
                    .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::ShortsFeedLoaded {
                        tab_id,
                        serial: sh_serial,
                        append: false,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Downloads(_) | PageState::Offline(_) => {
                tab.loading = false;
                tab.error = None;
            }
            PageState::Settings(st) => {
                tab.loading = false;
                tab.error = None;
                if manual_refresh {
                    st.detected_players = downloads::detect_players();
                }
            }
            PageState::Generic => {
                let route = tab.route.clone();
                match &route {
                    Route::Offline => {
                        tab.loading = false;
                        tab.error = None;
                        tab.videos = offline::ready_videos()
                            .into_iter()
                            .map(|(video, _)| video)
                            .collect();
                    }
                    Route::Settings | Route::Downloads => {
                        tab.loading = false;
                        tab.error = None;
                        tab.videos.clear();
                    }
                    _ => {
                        if !self.spawn_network {
                            tab.loading = false;
                            return;
                        }
                        tab.loading = true;
                        tab.error = None;
                        std::thread::spawn(move || {
                            let res =
                                incognito::with_scope(tab_incog, || fetch_generic_route(&route));
                            let (title, videos) = match res {
                                Ok((t, v)) => (t, Ok(v)),
                                Err(e) => (None, Err(e.to_string())),
                            };
                            let _ = tx.send(WorkResult::GenericFeedLoaded {
                                tab_id,
                                serial,
                                title,
                                videos,
                            });
                            events::request_redraw();
                        });
                    }
                }
            }
        }
    }

    /// Triggers continuation loading (`Load more`) for the currently active page if supported.
    pub fn trigger_load_more(&mut self) {
        if !self.spawn_network {
            return;
        }
        let tx = self.work_tx.clone();
        let tab = self.active_tab_mut();
        let tab_id = tab.id;
        let tab_incog = tab.incognito || incognito::global_active();

        match &mut tab.page {
            PageState::Home(st) => {
                if st.loading || st.loading_more {
                    return;
                }
                let Some(tok) = st.continuation.clone() else {
                    return;
                };
                st.loading_more = true;
                let serial = st.serial;
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || home::fetch_continuation(&tok))
                        .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::HomeLoaded {
                        tab_id,
                        serial,
                        append: true,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Search(st) => {
                if st.loading || st.loading_more {
                    return;
                }
                let Some(tok) = st.continuation.clone() else {
                    return;
                };
                st.loading_more = true;
                let serial = st.serial;
                std::thread::spawn(move || {
                    let res =
                        incognito::with_scope(tab_incog, || search::fetch_search_continue(&tok))
                            .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::SearchLoaded {
                        tab_id,
                        serial,
                        append: true,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Channel(st) => {
                if st.loading || st.loading_more || st.special_tab != ChannelSpecialTab::None {
                    return;
                }
                let Some(tok) = st.continuation.clone() else {
                    return;
                };
                st.loading_more = true;
                let serial = st.serial;
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || {
                        let page = innertube::browse_continue(&tok)?;
                        Ok::<ChannelLoaded, anyhow::Error>(ChannelLoaded {
                            info: None,
                            tabs: None,
                            sort_chips: None,
                            items: page.items,
                            continuation: page.continuation,
                            live_videos: None,
                            upcoming_videos: None,
                        })
                    })
                    .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::ChannelLoaded {
                        tab_id,
                        serial,
                        append: true,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::Playlist(st) => {
                if st.loading || st.loading_more || st.is_local() {
                    return;
                }
                let Some(tok) = st.continuation.clone() else {
                    return;
                };
                st.loading_more = true;
                let serial = st.serial;
                let authed = st.authed;
                std::thread::spawn(move || {
                    let res = incognito::with_scope(tab_incog, || {
                        playlist::fetch_remote_playlist_more(&tok, authed)
                    })
                    .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::PlaylistMoreLoaded {
                        tab_id,
                        serial,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            PageState::History(st) => {
                if st.tab != HistoryTab::Account || st.loading_account || st.loading_more {
                    return;
                }
                let Some(tok) = st.account_continuation.clone() else {
                    return;
                };
                st.loading_more = true;
                let serial = st.serial;
                std::thread::spawn(move || {
                    let res = library::fetch_account_history(Some(&tok)).map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::AccountHistoryLoaded {
                        tab_id,
                        serial,
                        append: true,
                        result: res,
                    });
                    events::request_redraw();
                });
            }
            _ => {}
        }
    }

    fn spawn_status_refresh(&self) {
        if !self.spawn_network || incognito::active() {
            return;
        }
        let tx = self.work_tx.clone();
        std::thread::spawn(move || {
            let _ = feed::refresh_channel_statuses(false);
            let statuses = feed::channel_statuses();
            let _ = tx.send(WorkResult::ChannelStatusesUpdated(statuses));
            events::request_redraw();
        });
    }

    fn prequeue_thumbs(&self, items: &[Item]) {
        for it in items.iter().take(12) {
            if let Some(v) = it.as_video() {
                let thumb = if v.thumbnail.is_empty() && !v.id.is_empty() {
                    format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", v.id)
                } else {
                    v.thumbnail.clone()
                };
                self.images.request(&thumb);
            }
        }
    }

    fn prequeue_video_thumbs(&self, videos: &[VideoItem]) {
        for v in videos.iter().take(12) {
            let thumb = if v.thumbnail.is_empty() && !v.id.is_empty() {
                format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", v.id)
            } else {
                v.thumbnail.clone()
            };
            self.images.request(&thumb);
        }
    }

    // ───────────────────────── Search Bar & Live Suggestions ─────────────────────────

    pub fn focus_search(&mut self) {
        self.focus = FocusArea::Search;
        self.context_menu = None;
        self.modal = None;
        self.rebuild_local_suggestions();
        self.show_suggestions = !self.suggestions.is_empty();
        if !self.search_query.trim().is_empty() {
            self.pending_suggestion_at = Some(Instant::now() + Duration::from_millis(180));
        }
    }

    pub fn update_search_input(&mut self, query: String) {
        self.search_query = query;
        self.selected_suggestion = None;
        self.rebuild_local_suggestions();
        self.show_suggestions = !self.suggestions.is_empty();
        if self.search_query.trim().is_empty() {
            self.pending_suggestion_at = None;
        } else {
            self.pending_suggestion_at = Some(Instant::now() + Duration::from_millis(180));
        }
    }

    fn rebuild_local_suggestions(&mut self) {
        let q = self.search_query.trim();
        let mut out = Vec::new();
        if !incognito::active() {
            for h in store::search_history(q, 6) {
                out.push(SearchSuggestion {
                    text: h,
                    from_history: true,
                });
            }
        }
        self.suggestions = out;
    }

    fn dispatch_suggestions_fetch(&mut self) {
        let query = self.search_query.trim().to_string();
        if query.is_empty() || !self.spawn_network {
            return;
        }
        self.suggestion_serial += 1;
        let serial = self.suggestion_serial;
        let tx = self.work_tx.clone();
        let incog = self.active_tab().incognito || incognito::global_active();
        std::thread::spawn(move || {
            let remote = incognito::with_scope(incog, || {
                innertube::suggestions(&query).unwrap_or_default()
            });
            let _ = tx.send(WorkResult::SuggestionsLoaded {
                serial,
                query,
                remote,
            });
            events::request_redraw();
        });
    }

    pub fn merge_remote_suggestions(&mut self, serial: u64, query: &str, remote: Vec<String>) {
        if serial != self.suggestion_serial || self.search_query.trim() != query {
            return;
        }
        self.rebuild_local_suggestions();
        let mut seen: HashSet<String> = self
            .suggestions
            .iter()
            .map(|s| s.text.to_lowercase())
            .collect();
        for item in remote {
            if seen.insert(item.to_lowercase()) {
                self.suggestions.push(SearchSuggestion {
                    text: item,
                    from_history: false,
                });
            }
            if self.suggestions.len() >= 10 {
                break;
            }
        }
        self.show_suggestions = self.focus == FocusArea::Search && !self.suggestions.is_empty();
    }

    pub fn submit_search(&mut self) {
        let chosen = self
            .selected_suggestion
            .and_then(|i| self.suggestions.get(i))
            .map(|s| s.text.clone())
            .unwrap_or_else(|| self.search_query.clone());
        let trimmed = chosen.trim().to_string();
        self.show_suggestions = false;
        self.selected_suggestion = None;
        self.pending_suggestion_at = None;
        self.focus = FocusArea::Content;
        if trimmed.is_empty() {
            return;
        }
        self.search_query = trimmed.clone();
        if let Some(route) = route_from_link(&trimmed) {
            self.navigate(route);
        } else {
            self.navigate(Route::Search(trimmed));
        }
    }

    // ───────────────────────── Page-Specific Action Handlers ─────────────────────────

}
