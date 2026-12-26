//! Main TUI application state machine and event-driven loop (0% idle CPU).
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
    WatchAction, WatchSideTab, render_mini_player, render_watch_page,
};
use super::player::{PlayerManager, RenderMode};
use super::theme::{ACCENT_PALETTE, Theme, ThemeMode, fit_text, next_accent};
use super::widgets::chrome::{
    SearchSuggestion, SidebarMode, SidebarView, TabDisplay, TopBarView, primary_sidebar_items,
    render_drawer_overlay, render_search_suggestions, render_sidebar, render_status_bar,
    render_tab_bar, render_top_bar,
};
use super::widgets::file_browser::{
    FileBrowserAction, FileBrowserPurpose, FileBrowserState, FilePickerMode, render_file_browser,
};
use super::widgets::overlays::{
    ContextMenuItem, ContextMenuState, MenuCommand, ToastEntry, render_context_menu,
    render_help_modal, render_lan_cast_modal, render_language_modal, render_theme_modal,
    render_toasts,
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

/// Action requested from the TUI loop that needs raw-mode handoff (launching CLI player queue).
enum LoopControl {
    Continue,
    Quit,
    LaunchQueue(Vec<VideoItem>),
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
    pub tooltip: Option<String>,
    translate_serial: u64,
    work_tx: Sender<WorkResult>,
    spawn_network: bool,
    undo_hidden: HashMap<String, String>,
    pending_launch: Option<Vec<VideoItem>>,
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
            sidebar_expanded: true,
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
            tooltip: None,
            translate_serial: 0,
            work_tx,
            spawn_network,
            undo_hidden: HashMap::new(),
            pending_launch: None,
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

    fn handle_search_filter_action(&mut self, act: SearchFilterAction) {
        let needs_reload = match &mut self.active_tab_mut().page {
            PageState::Search(st) => st.apply_filter(act),
            _ => false,
        };
        if needs_reload {
            self.load_current_tab(false);
        }
    }

    fn handle_subs_action(&mut self, act: SubsAction) {
        match act {
            SubsAction::SetProfile(pid) => {
                if let PageState::Subscriptions(st) = &mut self.active_tab_mut().page {
                    st.profile = pid;
                    st.load_cached();
                    st.selected = 0;
                    st.scroll_row = 0;
                }
            }
            SubsAction::SetKindFilter(kind) => {
                store::update_settings(|s| s.subscription_filter = kind);
                if let PageState::Subscriptions(st) = &mut self.active_tab_mut().page {
                    st.selected = 0;
                    st.scroll_row = 0;
                }
            }
            SubsAction::ToggleGroupByDay => {
                store::update_settings(|s| s.feed_group_by_day = !s.feed_group_by_day);
            }
            SubsAction::RefreshFeed => {
                self.load_current_tab(true);
            }
            SubsAction::OpenManageChannels => {
                self.navigate(Route::Channels);
            }
            SubsAction::OpenFeed => {
                self.navigate(Route::Subscriptions);
            }
            SubsAction::SetChannelTab(tab_kind) => {
                if !matches!(self.active_tab().page, PageState::Channels(_)) {
                    self.navigate(Route::Channels);
                }
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.filter_tab = tab_kind;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SubsAction::SetInactiveDays(days) => {
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.inactive_days = days;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SubsAction::ScanActivity => {
                if !self.spawn_network || offline::is_network_offline() {
                    return;
                }
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    if st.scanning {
                        return;
                    }
                    let total = store::subscriptions().len();
                    if total == 0 {
                        return;
                    }
                    st.scanning = true;
                    st.scan_progress.0.store(0, Ordering::SeqCst);
                    st.scan_progress.1.store(total, Ordering::SeqCst);
                    let prog = Arc::clone(&st.scan_progress);
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let (ok, failed) = feed::scan_channel_activity(move |d, tot| {
                            prog.0.store(d, Ordering::SeqCst);
                            prog.1.store(tot, Ordering::SeqCst);
                        });
                        let statuses = feed::channel_statuses();
                        let _ = tx.send(WorkResult::ChannelActivityScanned {
                            ok,
                            failed,
                            statuses,
                        });
                        events::request_redraw();
                    });
                }
            }
            SubsAction::BulkUnsubscribeDead => {
                let removed = subscriptions::bulk_unsubscribe_dead(&self.channel_statuses);
                self.channel_statuses = feed::channel_statuses();
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.selected = 0;
                    st.scroll = 0;
                }
                self.push_toast(
                    tf!("Unsubscribed from {0} deleted channels", removed),
                    Vec::new(),
                    Duration::from_secs(4),
                );
            }
            SubsAction::TogglePinFavorite(cid) => {
                if let Some(sub) = store::subscriptions()
                    .into_iter()
                    .find(|s| s.channel_id == cid)
                {
                    let pinned = subscriptions::toggle_favorite_channel(
                        &sub.channel_id,
                        &sub.name,
                        sub.avatar,
                    );
                    self.push_toast(
                        t(if pinned {
                            "Pinned to sidebar"
                        } else {
                            "Unpinned from sidebar"
                        })
                        .to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            SubsAction::UnsubscribeChannel(cid) => {
                subscriptions::unsubscribe_channel(&cid);
                self.channel_statuses = feed::channel_statuses();
                self.push_toast(
                    t("Unsubscribed").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            SubsAction::OpenLiveOrChannel(cid) => {
                let filter_tab = match &self.active_tab().page {
                    PageState::Channels(s) => s.filter_tab,
                    _ => ChannelFilterTab::All,
                };
                let route =
                    subscriptions::route_for_channel_row(filter_tab, &cid, &self.channel_statuses);
                self.navigate(route);
            }
            SubsAction::FocusChannelFilter => {
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
        }
    }

    fn handle_channel_action(&mut self, act: ChannelAction) {
        let tx = self.work_tx.clone();
        let spawn_net = self.spawn_network;
        let tab = self.active_tab_mut();
        let tab_id = tab.id;
        let tab_incog = tab.incognito || incognito::global_active();

        match act {
            ChannelAction::SelectTab(idx) => {
                if let PageState::Channel(st) = &mut tab.page
                    && let Some(ctab) = st.tabs.get(idx).cloned()
                {
                    st.active_tab = idx;
                    st.special_tab = ChannelSpecialTab::None;
                    st.active_search = None;
                    st.selected = 0;
                    st.scroll_row = 0;
                    if !spawn_net {
                        return;
                    }
                    st.loading = true;
                    st.serial += 1;
                    let serial = st.serial;
                    let cid = st.channel_id.clone();
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(tab_incog, || {
                            channel::fetch_channel_tab(&cid, ctab.params.as_deref())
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
            }
            ChannelAction::SelectSpecial(sp) => {
                if let PageState::Channel(st) = &mut tab.page {
                    st.special_tab = sp;
                    st.active_search = None;
                    st.selected = 0;
                    st.scroll_row = 0;
                }
            }
            ChannelAction::SelectSort(idx) => {
                if let PageState::Channel(st) = &mut tab.page
                    && let Some(token) = st.sort_chips.get(idx).map(|c| c.token.clone())
                {
                    for (i, chip) in st.sort_chips.iter_mut().enumerate() {
                        chip.selected = i == idx;
                    }
                    st.selected = 0;
                    st.scroll_row = 0;
                    if !spawn_net {
                        return;
                    }
                    st.loading = true;
                    st.serial += 1;
                    let serial = st.serial;
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(tab_incog, || {
                            let page = channel::fetch_channel_sort(&token)?;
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
                            append: false,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            ChannelAction::ToggleSubscribe => {
                let subscribed = match &tab.page {
                    PageState::Channel(st) => Some(st.toggle_subscribe()),
                    _ => None,
                };
                if let Some(sub) = subscribed {
                    self.push_toast(
                        t(if sub { "Subscribed" } else { "Unsubscribed" }).to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ChannelAction::TogglePinFavorite => {
                let pinned = match &tab.page {
                    PageState::Channel(st) => Some(st.toggle_pin_favorite()),
                    _ => None,
                };
                if let Some(p) = pinned {
                    self.push_toast(
                        t(if p {
                            "Pinned to sidebar"
                        } else {
                            "Unpinned from sidebar"
                        })
                        .to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ChannelAction::ToggleAbout => {
                if let PageState::Channel(st) = &mut tab.page {
                    st.about_open = !st.about_open;
                }
            }
            ChannelAction::FocusSearch => {
                if let PageState::Channel(st) = &mut tab.page {
                    st.search_focused = true;
                }
            }
            ChannelAction::ClearSearch => {
                let had_search = if let PageState::Channel(st) = &mut tab.page {
                    let had = st.active_search.is_some();
                    st.search_query.clear();
                    st.active_search = None;
                    st.search_focused = false;
                    had
                } else {
                    false
                };
                if had_search {
                    self.load_current_tab(false);
                }
            }
        }
    }

    fn submit_channel_search(&mut self) {
        let tx = self.work_tx.clone();
        let spawn_net = self.spawn_network;
        let tab = self.active_tab_mut();
        let tab_id = tab.id;
        let tab_incog = tab.incognito || incognito::global_active();
        if let PageState::Channel(st) = &mut tab.page {
            st.search_focused = false;
            let q = st.search_query.trim().to_string();
            if q.is_empty() {
                st.active_search = None;
                return;
            }
            st.active_search = Some(q.clone());
            st.special_tab = ChannelSpecialTab::None;
            st.selected = 0;
            st.scroll_row = 0;
            if !spawn_net {
                return;
            }
            st.loading = true;
            st.serial += 1;
            let serial = st.serial;
            let cid = st.channel_id.clone();
            std::thread::spawn(move || {
                let res = incognito::with_scope(tab_incog, || {
                    let page = channel::fetch_channel_search(&cid, &q)?;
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
                    append: false,
                    result: res,
                });
                events::request_redraw();
            });
        }
    }

    fn handle_playlist_action(&mut self, act: PlaylistAction) {
        match act {
            PlaylistAction::PlayAll => {
                let vids: Vec<VideoItem> = match &self.active_tab().page {
                    PageState::Playlist(st) => {
                        st.visible_videos().into_iter().map(|(_, v)| v).collect()
                    }
                    _ => Vec::new(),
                };
                if let Some(first) = vids.first().cloned() {
                    self.start_watch_queue(vids, 0, first);
                }
            }
            PlaylistAction::ShuffleAll => {
                let mut vids: Vec<VideoItem> = match &self.active_tab().page {
                    PageState::Playlist(st) => {
                        st.visible_videos().into_iter().map(|(_, v)| v).collect()
                    }
                    _ => Vec::new(),
                };
                use rand::seq::SliceRandom;
                vids.shuffle(&mut rand::rng());
                if let Some(first) = vids.first().cloned() {
                    self.start_watch_queue(vids, 0, first);
                }
            }
            PlaylistAction::DownloadAll => {
                if let PageState::Playlist(st) = &self.active_tab().page {
                    let n = st.download_all_visible();
                    self.push_toast(
                        tf!("Queued {0} videos for download", n),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            PlaylistAction::SaveAllOffline => {
                if let PageState::Playlist(st) = &self.active_tab().page {
                    let n = st.save_all_offline();
                    self.push_toast(
                        tf!("Queued {0} videos for offline library", n),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            PlaylistAction::ToggleSaveRemote => {
                if let PageState::Playlist(st) = &self.active_tab().page
                    && let Some(saved) = st.toggle_save_remote()
                {
                    self.push_toast(
                        t(if saved {
                            "Playlist saved"
                        } else {
                            "Playlist removed from library"
                        })
                        .to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            PlaylistAction::SetSort(code) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.sort = code;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            PlaylistAction::FocusFilter => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
            PlaylistAction::ClearFilter => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.filter_query.clear();
                    st.filter_focused = false;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            PlaylistAction::MoveItemUp(vid) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.move_local_item(&vid, -1);
                }
            }
            PlaylistAction::MoveItemDown(vid) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.move_local_item(&vid, 1);
                }
            }
            PlaylistAction::RemoveItem(vid) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.remove_local_item(&vid);
                }
            }
        }
    }

    fn handle_library_action(&mut self, act: LibraryAction) {
        match act {
            LibraryAction::OpenLocalPlaylist(id) => self.navigate(Route::LocalPlaylist(id)),
            LibraryAction::OpenRemotePlaylist(id) => self.navigate(Route::Playlist(id)),
            LibraryAction::DeleteLocalPlaylist(id) => {
                store::playlist_delete(id);
                if let PageState::Library(st) = &mut self.active_tab_mut().page {
                    let max = st.rows().len().saturating_sub(1);
                    st.selected = st.selected.min(max);
                }
                self.push_toast(
                    t("Playlist deleted").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            LibraryAction::StartNewPlaylist => {
                if let PageState::Library(st) = &mut self.active_tab_mut().page {
                    st.creating_playlist = true;
                    st.new_playlist_name.clear();
                }
            }
            LibraryAction::OpenHistory => self.navigate(Route::History),
            LibraryAction::OpenOffline => self.navigate(Route::Offline),
            LibraryAction::RefreshAccountPlaylists => self.load_current_tab(true),
        }
    }

    fn handle_history_action(&mut self, act: HistoryAction) {
        match act {
            HistoryAction::SetTab(htab) => {
                if let PageState::History(st) = &mut self.active_tab_mut().page {
                    st.tab = htab;
                    st.selected = 0;
                    st.scroll = 0;
                }
                if htab == HistoryTab::Account {
                    self.load_current_tab(false);
                }
            }
            HistoryAction::FocusFilter => {
                if let PageState::History(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
            HistoryAction::ClearFilter => {
                if let PageState::History(st) = &mut self.active_tab_mut().page {
                    st.filter_query.clear();
                    st.filter_focused = false;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            HistoryAction::DeleteSelected => {
                if let PageState::History(st) = &mut self.active_tab_mut().page
                    && st.delete_selected()
                {
                    self.push_toast(t("Removed").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            HistoryAction::DeleteVideo(vid) => {
                store::history_remove(&vid);
                self.push_toast(t("Removed").to_string(), Vec::new(), Duration::from_secs(2));
            }
            HistoryAction::DeleteSearch(q) => {
                store::search_history_remove(&q);
                self.push_toast(t("Removed").to_string(), Vec::new(), Duration::from_secs(2));
            }
            HistoryAction::ClearAll => {
                if let PageState::History(st) = &mut self.active_tab_mut().page
                    && st.clear_current_tab()
                {
                    self.push_toast(
                        t("History cleared").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            HistoryAction::RefreshAccount => self.load_current_tab(true),
        }
    }

    // ───────────────────────── Toasts & Context Menu ─────────────────────────

    pub fn push_toast(&mut self, message: String, actions: Vec<ToastAction>, duration: Duration) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastEntry {
            id,
            message,
            actions,
            expires_at: Instant::now() + duration,
        });
        while self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn trigger_toast_action(&mut self, toast_id: u64, action_idx: usize) {
        let Some(pos) = self.toasts.iter().position(|t| t.id == toast_id) else {
            return;
        };
        let Some(act) = self.toasts[pos].actions.get(action_idx).cloned() else {
            return;
        };
        self.toasts.remove(pos);
        match act.kind {
            ToastActionKind::FetchYtDlp => downloads::fetch_ytdlp(),
            ToastActionKind::FetchFfmpeg => downloads::fetch_ffmpeg(),
            ToastActionKind::Download360p(video) => downloads::start(video, Some("360".into())),
            ToastActionKind::Custom(tag) => {
                if self.players.handle_sponsorblock_toast(&tag) {
                    return;
                }
                if let Some(vid) = tag.strip_prefix("undo_hide:") {
                    store::update_settings(|s| s.hidden_videos.retain(|(id, _)| id != vid));
                    self.undo_hidden.remove(vid);
                    self.push_toast(t("Restored").to_string(), Vec::new(), Duration::from_secs(2));
                    self.load_current_tab(false);
                }
            }
        }
    }

    pub fn open_video_context_menu(&mut self, idx: usize, anchor_x: u16, anchor_y: u16) {
        let Some(video) = self.active_tab().video_at(idx) else {
            return;
        };
        self.set_selected_index(idx);
        let url = format!("https://www.youtube.com/watch?v={}", video.id);
        let mut items = vec![
            ContextMenuItem {
                icon: "▶",
                label: t("Play").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInCurrentTab,
            },
            ContextMenuItem {
                icon: "↗",
                label: t("Open in new tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInNewTab,
            },
            ContextMenuItem {
                icon: "⧉",
                label: t("Open in background tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInBackgroundTab,
            },
            ContextMenuItem {
                icon: "🕵",
                label: t("Open in incognito tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInIncognitoTab,
            },
            ContextMenuItem {
                icon: "📋",
                label: t("Copy link").to_string(),
                checked: None,
                divider_above: true,
                command: MenuCommand::CopyLink(url),
            },
            ContextMenuItem {
                icon: "💾",
                label: t("Save offline").to_string(),
                checked: Some(offline::info_for(&video.id).is_some()),
                divider_above: false,
                command: MenuCommand::SaveOffline(video.id.clone()),
            },
            ContextMenuItem {
                icon: "⬇",
                label: t("Download").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::QueueDownload(video.id.clone()),
            },
            ContextMenuItem {
                icon: "🕒",
                label: t("Watch later").to_string(),
                checked: None,
                divider_above: true,
                command: MenuCommand::AddWatchLater(video.id.clone()),
            },
            ContextMenuItem {
                icon: "★",
                label: t("Favorites").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::ToggleFavoriteVideo(video.id.clone()),
            },
        ];
        if let Some(ch_id) = video.channel_id.clone().filter(|s| !s.is_empty()) {
            items.push(ContextMenuItem {
                icon: "👤",
                label: format!("{}: {}", t("Channel"), fit_text(&video.channel_name, 20)),
                checked: None,
                divider_above: true,
                command: MenuCommand::OpenChannel(ch_id),
            });
        }
        items.push(ContextMenuItem {
            icon: "✕",
            label: t("Hide video").to_string(),
            checked: None,
            divider_above: true,
            command: MenuCommand::HideVideo(video.id.clone(), video.title.clone()),
        });

        self.context_menu = Some(ContextMenuState {
            anchor_x,
            anchor_y,
            title: fit_text(&video.title, 28),
            items,
            selected: 0,
        });
    }

    pub fn open_tab_context_menu(&mut self, tab_idx: usize, anchor_x: u16, anchor_y: u16) {
        let Some(tab) = self.tabs.get(tab_idx) else {
            return;
        };
        let pin_label = if tab.pinned {
            t("Unpin tab")
        } else {
            t("Pin tab")
        };
        let items = vec![
            ContextMenuItem {
                icon: "📌",
                label: pin_label.to_string(),
                checked: Some(tab.pinned),
                divider_above: false,
                command: MenuCommand::PinToggleTab(tab_idx),
            },
            ContextMenuItem {
                icon: "⧉",
                label: t("Duplicate tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::DuplicateTab(tab_idx),
            },
            ContextMenuItem {
                icon: "🕵",
                label: t("New incognito tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::NewIncognitoTab,
            },
            ContextMenuItem {
                icon: "×",
                label: t("Close tab").to_string(),
                checked: None,
                divider_above: true,
                command: MenuCommand::CloseTab(tab_idx),
            },
            ContextMenuItem {
                icon: "⊘",
                label: t("Close other tabs").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::CloseOtherTabs(tab_idx),
            },
            ContextMenuItem {
                icon: "⇥",
                label: t("Close tabs to the right").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::CloseTabsRight(tab_idx),
            },
        ];
        self.context_menu = Some(ContextMenuState {
            anchor_x,
            anchor_y,
            title: fit_text(&tab.title, 24),
            items,
            selected: 0,
        });
    }

    fn execute_menu_command(&mut self, cmd: MenuCommand) {
        self.context_menu = None;
        let sel = self.active_tab().current_selected_index();
        let selected_video = self.active_tab().video_at(sel);
        match cmd {
            MenuCommand::OpenInCurrentTab => {
                if let Some(v) = selected_video {
                    self.open_video(v, false, false);
                }
            }
            MenuCommand::OpenInNewTab => {
                if let Some(v) = selected_video {
                    self.open_tab(
                        Route::Watch {
                            id: v.id,
                            playlist: None,
                            start: None,
                        },
                        true,
                        false,
                    );
                }
            }
            MenuCommand::OpenInBackgroundTab => {
                if let Some(v) = selected_video {
                    self.open_tab(
                        Route::Watch {
                            id: v.id,
                            playlist: None,
                            start: None,
                        },
                        false,
                        false,
                    );
                }
            }
            MenuCommand::OpenInIncognitoTab => {
                if let Some(v) = selected_video {
                    self.open_tab(
                        Route::Watch {
                            id: v.id,
                            playlist: None,
                            start: None,
                        },
                        true,
                        true,
                    );
                }
            }
            MenuCommand::CopyLink(url) => {
                let ok = clipboard::copy_text(&url);
                let msg = if ok {
                    t("Copied to clipboard")
                } else {
                    t("Could not copy to clipboard")
                };
                self.push_toast(msg.to_string(), Vec::new(), Duration::from_secs(3));
            }
            MenuCommand::SaveOffline(_) => {
                if let Some(v) = selected_video {
                    offline::save_video(v);
                }
            }
            MenuCommand::QueueDownload(_) => {
                if let Some(v) = selected_video {
                    let fmt = store::settings_snapshot().download_format.clone();
                    downloads::start(v, Some(fmt));
                }
            }
            MenuCommand::AddWatchLater(_) => {
                if let Some(v) = selected_video
                    && let Some(wl) = store::playlists()
                        .into_iter()
                        .find(|p| p.protected && p.name.eq_ignore_ascii_case("Watch later"))
                {
                    store::playlist_add(wl.id, &v);
                    self.push_toast(
                        t("Saved to Watch later").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            MenuCommand::ToggleFavoriteVideo(_) => {
                if let Some(v) = selected_video
                    && let Some(fav) = store::playlists()
                        .into_iter()
                        .find(|p| p.protected && p.name.eq_ignore_ascii_case("Favorites"))
                {
                    store::playlist_add(fav.id, &v);
                    self.push_toast(
                        t("Saved to Favorites").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            MenuCommand::HideVideo(id, title) => {
                store::update_settings(|s| {
                    if !s.hidden_videos.iter().any(|(vid, _)| vid == &id) {
                        s.hidden_videos.push((id.clone(), title.clone()));
                    }
                });
                self.undo_hidden.insert(id.clone(), title);
                self.push_toast(
                    t("Video hidden").to_string(),
                    vec![ToastAction {
                        label: t("Undo").to_string(),
                        kind: ToastActionKind::Custom(format!("undo_hide:{id}")),
                    }],
                    Duration::from_secs(6),
                );
            }
            MenuCommand::OpenChannel(ch_id) => self.navigate(Route::Channel(ch_id)),
            MenuCommand::PinToggleTab(i) => self.toggle_pin_tab(i),
            MenuCommand::DuplicateTab(i) => self.duplicate_tab(i),
            MenuCommand::CloseTab(i) => self.close_tab(i),
            MenuCommand::CloseOtherTabs(i) => self.close_other_tabs(i),
            MenuCommand::CloseTabsRight(i) => self.close_tabs_to_right(i),
            MenuCommand::NewIncognitoTab => self.open_tab(Route::Home, true, true),
        }
    }

    fn start_watch_queue(&mut self, videos: Vec<VideoItem>, start_idx: usize, first: VideoItem) {
        self.mini_dismissed = false;
        let id = first.id.clone();
        let title = first.title.clone();
        let playlist = first.playlist_id.clone();
        let tab_id = self.active_tab().id;
        let tab_incog = self.active_tab().incognito;
        let spawn_net = self.spawn_network;
        let sess = self.players.ensure_session_for_tab(tab_id, tab_incog);
        sess.play_queue(videos, start_idx, spawn_net);
        self.navigate(Route::Watch {
            id,
            playlist,
            start: None,
        });
        self.active_tab_mut().title = title;
    }

    fn open_video(&mut self, video: VideoItem, new_tab: bool, background: bool) {
        // Show/playlist cards open their playlist directly.
        if video.id.is_empty()
            && let Some(pl) = video.playlist_id
        {
            if new_tab {
                self.open_tab(Route::Playlist(pl), !background, false);
            } else {
                self.navigate(Route::Playlist(pl));
            }
            return;
        }
        if new_tab {
            self.open_tab(
                Route::Watch {
                    id: video.id,
                    playlist: video.playlist_id,
                    start: None,
                },
                !background,
                false,
            );
            return;
        }
        self.mini_dismissed = false;
        let id = video.id.clone();
        let title = video.title.clone();
        let playlist = video.playlist_id.clone();
        let tab_id = self.active_tab().id;
        let tab_incog = self.active_tab().incognito;
        let spawn_net = self.spawn_network;
        let sess = self.players.ensure_session_for_tab(tab_id, tab_incog);
        sess.play_video(video, playlist.clone(), None, spawn_net);
        self.navigate(Route::Watch {
            id,
            playlist,
            start: None,
        });
        self.active_tab_mut().title = title;
    }

    // ───────────────────────── Theme / Language / Protocol Controls ─────────────────────────

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        store::update_settings(|s| s.theme = mode.setting_value().to_string());
        self.refresh_theme();
        self.push_toast(
            format!("{}: {}", t("Theme"), t(mode.label())),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn cycle_theme(&mut self) {
        self.set_theme_mode(self.theme.mode.next());
    }

    pub fn set_accent(&mut self, hex: u32) {
        store::update_settings(|s| s.accent = hex);
        self.refresh_theme();
        self.push_toast(
            format!("{}: {}", t("Accent color"), self.theme.accent_name()),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn cycle_accent(&mut self) {
        self.set_accent(next_accent(self.theme.accent_hex));
    }

    pub fn set_language(&mut self, lang: AppLanguage) {
        store::update_settings(|s| s.app_language = lang);
        for tab in &mut self.tabs {
            if !matches!(
                tab.route,
                Route::Watch { .. } | Route::Search(_) | Route::Channel(_) | Route::Playlist(_)
            ) {
                tab.title = tab.route.title();
            }
        }
        let name = AppLanguage::OPTIONS
            .iter()
            .find(|(l, _)| *l == lang)
            .map(|(_, n)| *n)
            .unwrap_or(lang.code());
        self.push_toast(
            format!("{}: {name}", t("Language")),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn cycle_language(&mut self) {
        let cur = crate::core::i18n::language();
        let idx = AppLanguage::OPTIONS
            .iter()
            .position(|(l, _)| *l == cur)
            .unwrap_or(0);
        let next = AppLanguage::OPTIONS[(idx + 1) % AppLanguage::OPTIONS.len()].0;
        self.set_language(next);
    }

    pub fn set_image_protocol(&mut self, proto: ImageProtocol) {
        self.images.set_protocol(proto);
        self.push_toast(
            format!("{}: {}", t("Image renderer"), proto.label()),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn toggle_vim_mode(&mut self) {
        self.vim_mode = !self.vim_mode;
        store::kv_set("tui_vim_mode", if self.vim_mode { "1" } else { "0" });
        self.push_toast(
            if self.vim_mode {
                "Vim navigation: ON".to_string()
            } else {
                "Vim navigation: OFF".to_string()
            },
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn toggle_sidebar(&mut self) {
        let mode = SidebarMode::for_width(self.last_viewport.width, self.sidebar_expanded);
        if mode == SidebarMode::Hidden || self.drawer_open {
            self.drawer_open = !self.drawer_open;
        } else {
            self.sidebar_expanded = !self.sidebar_expanded;
        }
    }

    // ───────────────────────── Background Work & EventBus Handlers ─────────────────────────

    pub fn handle_work_result(&mut self, msg: WorkResult) {
        match msg {
            WorkResult::HomeLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let mut loaded_items = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Home(st) = &mut tab.page
                    && st.serial == serial
                {
                    match result {
                        Ok(page) => {
                            if append {
                                st.append_items(page.items, page.continuation);
                            } else {
                                st.set_items(page.items, page.continuation);
                            }
                            loaded_items = Some(st.items.clone());
                        }
                        Err(e) => {
                            st.loading = false;
                            st.loading_more = false;
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some(items) = loaded_items {
                    self.prequeue_thumbs(&items);
                }
            }
            WorkResult::SearchLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let mut loaded_items = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Search(st) = &mut tab.page
                    && st.serial == serial
                {
                    match result {
                        Ok(page) => {
                            if append {
                                st.append_results(page.items, page.continuation);
                            } else {
                                st.set_results(page.items, page.continuation);
                            }
                            loaded_items = Some(st.items.clone());
                        }
                        Err(e) => {
                            st.loading = false;
                            st.loading_more = false;
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some(items) = loaded_items {
                    self.prequeue_thumbs(&items);
                }
            }
            WorkResult::SubsFeedLoaded {
                tab_id,
                serial,
                videos,
                failed,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Subscriptions(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.refreshing = false;
                    st.videos = videos;
                    st.updated_at = Some(crate::core::api::json::now());
                    preq = Some(st.videos.clone());
                }
                self.channel_statuses = feed::channel_statuses();
                if let Some(v) = preq {
                    self.prequeue_video_thumbs(&v);
                }
                if failed > 0 {
                    self.push_toast(
                        tf!("{0} channels could not be refreshed", failed),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                }
            }
            WorkResult::ChannelActivityScanned {
                ok,
                failed,
                statuses,
            } => {
                self.channel_statuses = statuses;
                for tab in &mut self.tabs {
                    if let PageState::Channels(st) = &mut tab.page {
                        st.scanning = false;
                    }
                }
                let msg = if failed > 0 {
                    tf!("Checked {0} channels ({1} failed)", ok, failed)
                } else {
                    tf!("Checked activity for {0} channels", ok)
                };
                self.push_toast(msg, Vec::new(), Duration::from_secs(4));
            }
            WorkResult::ChannelLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Channel(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading = false;
                    st.loading_more = false;
                    match result {
                        Ok(data) => {
                            if let Some(info) = data.info {
                                tab.title = info.name.clone();
                                st.info = Some(info);
                            }
                            if let Some(tabs) = data.tabs {
                                st.active_tab =
                                    tabs.iter().position(|t| t.kind == "videos").unwrap_or(0);
                                st.tabs = tabs;
                            }
                            if let Some(chips) = data.sort_chips {
                                st.sort_chips = chips;
                            }
                            if let Some(live) = data.live_videos {
                                st.live_videos = live;
                            }
                            if let Some(up) = data.upcoming_videos {
                                st.upcoming_videos = up;
                            }
                            if append {
                                home::append_unique_items(&mut st.items, data.items);
                            } else {
                                st.items = home::dedup_items(data.items);
                            }
                            st.continuation = data
                                .continuation
                                .filter(|next| st.continuation.as_ref() != Some(next));
                            st.error = None;
                            preq = Some(st.items.clone());
                        }
                        Err(e) => {
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some(items) = preq {
                    self.prequeue_thumbs(&items);
                }
            }
            WorkResult::PlaylistLoaded {
                tab_id,
                serial,
                result,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Playlist(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading = false;
                    match result {
                        Ok(data) => {
                            tab.title = data.info.title.clone();
                            st.title = data.info.title.clone();
                            st.owner = data.info.channel_name.clone();
                            st.count_text = data.info.video_count_text.clone();
                            st.description = data.description;
                            st.info = Some(data.info);
                            st.authed = data.authed;
                            st.videos = data.videos;
                            st.continuation = data.continuation;
                            st.error = None;
                            preq = Some(st.videos.clone());
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
                if let Some(v) = preq {
                    self.prequeue_video_thumbs(&v);
                }
            }
            WorkResult::PlaylistMoreLoaded {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Playlist(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading_more = false;
                    if let Ok((more, next)) = result {
                        innertube::append_unique_videos(&mut st.videos, more);
                        st.continuation = next.filter(|n| st.continuation.as_ref() != Some(n));
                    }
                }
            }
            WorkResult::AccountPlaylistsLoaded {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Library(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading_account = false;
                    match result {
                        Ok(list) => {
                            st.account_playlists = list;
                            st.account_error = None;
                        }
                        Err(e) => st.account_error = Some(e),
                    }
                }
            }
            WorkResult::AccountHistoryLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::History(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading_account = false;
                    st.loading_more = false;
                    match result {
                        Ok(page) => {
                            if append {
                                let seen: HashSet<String> = st
                                    .account_entries
                                    .iter()
                                    .map(|e| e.video.id.clone())
                                    .collect();
                                st.account_entries.extend(
                                    page.entries
                                        .into_iter()
                                        .filter(|e| !seen.contains(&e.video.id)),
                                );
                            } else {
                                st.account_entries = page.entries;
                            }
                            st.account_continuation = page
                                .continuation
                                .filter(|n| st.account_continuation.as_ref() != Some(n));
                            st.account_error = None;
                        }
                        Err(e) => {
                            if !append {
                                st.account_error = Some(e);
                            }
                        }
                    }
                }
            }
            WorkResult::GenericFeedLoaded {
                tab_id,
                serial,
                title,
                videos,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && tab.request_serial == serial
                {
                    tab.loading = false;
                    if let Some(t) = title {
                        tab.title = t;
                    }
                    match videos {
                        Ok(list) => {
                            tab.videos = list;
                            tab.error = None;
                            preq = Some(tab.videos.clone());
                        }
                        Err(e) => tab.error = Some(e),
                    }
                }
                if let Some(v) = preq {
                    self.prequeue_video_thumbs(&v);
                }
            }
            WorkResult::SuggestionsLoaded {
                serial,
                query,
                remote,
            } => self.merge_remote_suggestions(serial, &query, remote),
            WorkResult::QuickTranslateDone { serial, result } => {
                if serial == self.translate_serial
                    && let Some(ModalState::Language {
                        quick_result,
                        translating,
                        ..
                    }) = &mut self.modal
                {
                    *translating = false;
                    *quick_result = Some(match result {
                        Ok(s) => s,
                        Err(e) => format!("Error: {e}"),
                    });
                }
            }
            WorkResult::ChannelStatusesUpdated(statuses) => {
                self.channel_statuses = statuses;
            }
            WorkResult::CommentsLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.loading = false;
                        cs.loading_more = false;
                        match result {
                            Ok(page) => {
                                if append {
                                    let seen: HashSet<String> =
                                        cs.items.iter().map(|c| c.id.clone()).collect();
                                    cs.items.extend(
                                        page.comments
                                            .into_iter()
                                            .filter(|c| !seen.contains(&c.id)),
                                    );
                                } else {
                                    cs.items = page.comments;
                                    cs.selected = 0;
                                    cs.scroll = 0;
                                }
                                cs.continuation = page
                                    .continuation
                                    .filter(|n| cs.continuation.as_ref() != Some(n));
                                if page.count_text.is_some() {
                                    cs.count_text = page.count_text;
                                }
                                if page.sort_top_token.is_some() {
                                    cs.sort_top_token = page.sort_top_token;
                                }
                                if page.sort_new_token.is_some() {
                                    cs.sort_new_token = page.sort_new_token;
                                }
                                if page.create_params.is_some() {
                                    cs.create_params = page.create_params;
                                }
                                if page.account.is_some() {
                                    cs.account = page.account;
                                }
                                cs.error = None;
                            }
                            Err(e) => {
                                if !append {
                                    cs.error = Some(e);
                                }
                            }
                        }
                    }
                }
            }
            WorkResult::CommentRepliesLoaded {
                tab_id,
                serial,
                comment_id,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.loading_replies.remove(&comment_id);
                        if let Ok(reps) = result {
                            cs.replies.insert(comment_id, reps);
                        }
                    }
                }
            }
            WorkResult::CommentTranslated {
                tab_id,
                serial,
                comment_id,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.translating.remove(&comment_id);
                        match result {
                            Ok(tr) => {
                                cs.translations.insert(comment_id.clone(), tr);
                                cs.show_original.remove(&comment_id);
                            }
                            Err(e) => {
                                self.push_toast(
                                    format!("Translate failed: {e}"),
                                    Vec::new(),
                                    Duration::from_secs(3),
                                );
                            }
                        }
                    }
                }
            }
            WorkResult::DescriptionTranslated {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.comments.serial == serial
                {
                    st.comments.desc_translating = false;
                    match result {
                        Ok(tr) => {
                            st.comments.desc_translated = Some(tr);
                            st.comments.desc_show_translated = true;
                        }
                        Err(e) => {
                            self.push_toast(
                                format!("Translate failed: {e}"),
                                Vec::new(),
                                Duration::from_secs(3),
                            );
                        }
                    }
                }
            }
            WorkResult::CommentPosted {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.submitting = false;
                        match result {
                            Ok(msg) => {
                                cs.composer = None;
                                self.push_toast(msg, Vec::new(), Duration::from_secs(3));
                            }
                            Err(e) => {
                                self.push_toast(e, Vec::new(), Duration::from_secs(4));
                            }
                        }
                    }
                }
            }
            WorkResult::LiveChatBatchLoaded {
                tab_id,
                serial,
                result,
            } => {
                let mut to_translate: Vec<(String, String)> = Vec::new();
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.live_chat.serial == serial
                {
                    match result {
                        Ok(batch) => {
                            if batch.send_params.is_some() {
                                st.live_chat.send_params = batch.send_params;
                            }
                            if batch.account.is_some() {
                                st.live_chat.account = batch.account;
                            }
                            let added = st.live_chat.push_batch(
                                batch.messages,
                                batch.next,
                                batch.timeout_ms,
                            );
                            if st.live_chat.auto_translate {
                                for m in added {
                                    if translate::is_translatable(&m.text)
                                        && !st.live_chat.translations.contains_key(&m.id)
                                        && st.live_chat.translating.insert(m.id.clone())
                                    {
                                        to_translate.push((m.id, m.text));
                                    }
                                }
                            }
                        }
                        Err(_) => {
                            st.live_chat.polling = false;
                            st.live_chat.ended = true;
                        }
                    }
                }
                if !to_translate.is_empty() && self.spawn_network {
                    self.spawn_live_chat_batch_translate(tab_id, serial, to_translate);
                }
            }
            WorkResult::LiveChatTranslated {
                tab_id,
                serial,
                entries,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.live_chat.serial == serial
                {
                    for (id, tr) in entries {
                        st.live_chat.translating.remove(&id);
                        st.live_chat.translations.insert(id, tr);
                    }
                }
            }
            WorkResult::LiveChatSent {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.live_chat.serial == serial
                {
                    st.live_chat.sending = false;
                    match result {
                        Ok(()) => {
                            st.live_chat.input.clear();
                            self.push_toast(
                                t("Message sent").to_string(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                        Err(e) => {
                            self.push_toast(e, Vec::new(), Duration::from_secs(4));
                        }
                    }
                }
            }
            WorkResult::ShortsFeedLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let spawn_net = self.spawn_network;
                let mut start_play: Option<(VideoItem, bool)> = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Shorts(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading = false;
                    st.loading_more = false;
                    let incog = tab.incognito;
                    match result {
                        Ok((mut items, next)) => {
                            if !append
                                && let Some(seed_id) = st.seed_id.clone()
                                && !items.iter().any(|v| v.id == seed_id)
                            {
                                items.insert(
                                    0,
                                    VideoItem {
                                        id: seed_id.clone(),
                                        thumbnail: innertube::default_thumb(&seed_id),
                                        is_short: true,
                                        ..Default::default()
                                    },
                                );
                            }
                            if append {
                                st.append_unique(items);
                            } else {
                                st.feed = items;
                                st.index = 0;
                                start_play = st.current().cloned().map(|v| (v, incog));
                            }
                            st.continuation = next;
                            st.error = None;
                            let s = store::settings_snapshot();
                            if spawn_net {
                                st.sync_preload(s.default_quality, s.audio_only, true);
                            }
                        }
                        Err(e) => {
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some((vid, incog)) = start_play {
                    let sess = self.players.ensure_session_for_tab(tab_id, incog);
                    sess.is_short_mode = true;
                    sess.play_video(vid, None, None, spawn_net);
                }
            }
            WorkResult::OAuthCodeReady {
                user_code,
                activate_url,
                cancel,
            } => {
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.oauth_login = Some(OAuthLoginUi {
                            user_code: user_code.clone(),
                            activate_url: activate_url.clone(),
                            status: t("Waiting for approval in browser…").to_string(),
                            cancel: Arc::clone(&cancel),
                        });
                    }
                }
                let _ = clipboard::copy_text(&user_code);
                let _ = open::that_detached(&activate_url);
                self.push_toast(
                    format!("🔑 OAuth code copied: {user_code}"),
                    Vec::new(),
                    Duration::from_secs(6),
                );
            }
            WorkResult::OAuthFinished(res) => {
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.oauth_login = None;
                        st.status_banner = Some(match &res {
                            Ok(msg) => msg.clone(),
                            Err(e) => format!("OAuth: {e}"),
                        });
                    }
                }
                match res {
                    Ok(msg) => self.push_toast(msg, Vec::new(), Duration::from_secs(4)),
                    Err(e) => self.push_toast(format!("OAuth: {e}"), Vec::new(), Duration::from_secs(4)),
                }
            }
            WorkResult::BrowserSignInFinished(res) => {
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.browser_login = None;
                        st.status_banner = Some(match &res {
                            Ok(msg) => msg.clone(),
                            Err(e) => format!("Browser sign-in: {e}"),
                        });
                    }
                }
                match res {
                    Ok(msg) => self.push_toast(msg, Vec::new(), Duration::from_secs(4)),
                    Err(e) => self.push_toast(
                        format!("Browser sign-in: {e}"),
                        Vec::new(),
                        Duration::from_secs(4),
                    ),
                }
            }
            WorkResult::SubsSynced(res) => match res {
                Ok((added, total)) => {
                    self.push_toast(
                        tf!("Synced subscriptions ({0} new, {1} total)", added, total),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                }
                Err(e) => {
                    self.push_toast(
                        format!("Sync failed: {e}"),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                }
            },
        }
    }

    pub fn handle_app_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Redraw | AppEvent::DownloadsChanged | AppEvent::OfflineChanged => {
                self.images.drain_ready();
            }
            AppEvent::Toast {
                message,
                actions,
                duration,
            } => self.push_toast(message, actions, duration),
            AppEvent::Navigate(route) => self.navigate(route),
            AppEvent::NeedDownloadDir { pending_count } => {
                self.push_toast(
                    format!(
                        "{} ({pending_count})",
                        t("Choose a download folder")
                    ),
                    Vec::new(),
                    Duration::from_secs(4),
                );
                self.open_file_browser(FileBrowserPurpose::DownloadDir);
            }
            AppEvent::NetworkStatusChanged { offline } => {
                if offline {
                    self.push_toast(
                        t("Offline mode active — switched to Offline library").to_string(),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                    if store::settings_snapshot().offline_enabled
                        && !matches!(
                            self.active_tab().page,
                            PageState::Watch(_) | PageState::Offline(_) | PageState::Settings(_)
                        )
                    {
                        self.navigate(Route::Offline);
                    }
                } else {
                    self.push_toast(
                        t("Back online").to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            AppEvent::MediaCommand(cmd) => {
                self.players.handle_media_command(cmd, self.spawn_network);
            }
            AppEvent::Mpv { player_id, event } => {
                self.players
                    .route_mpv_event(player_id, event, self.spawn_network);
            }
        }
    }

    // ───────────────────────── Keyboard & Mouse Dispatch ─────────────────────────

    pub fn handle_key(&mut self, ev: KeyEvent) {
        if ev.kind != KeyEventKind::Press {
            return;
        }

        if let Some(modal) = self.modal.clone() {
            self.handle_modal_key(ev, modal);
            return;
        }

        if self.context_menu.is_some() {
            match ev.code {
                KeyCode::Esc => self.context_menu = None,
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Some(m) = &mut self.context_menu {
                        m.move_up();
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if let Some(m) = &mut self.context_menu {
                        m.move_down();
                    }
                }
                KeyCode::Enter => {
                    if let Some(cmd) = self
                        .context_menu
                        .as_ref()
                        .and_then(|m| m.items.get(m.selected))
                        .map(|i| i.command.clone())
                    {
                        self.execute_menu_command(cmd);
                    }
                }
                _ => self.context_menu = None,
            }
            return;
        }

        if self.focus == FocusArea::Search {
            self.handle_search_key(ev);
            return;
        }

        if self.active_tab().has_inline_input_focused() {
            self.handle_inline_input_key(ev);
            return;
        }

        // Page-specific quick keys when browsing page content.
        if self.focus == FocusArea::Content && !ev.modifiers.contains(KeyModifiers::CONTROL) {
            if self.try_page_hotkey(ev) {
                return;
            }
        }

        // Number keys `1`..`4` trigger actions on the newest actionable toast.
        if ev.modifiers.is_empty()
            && let KeyCode::Char(c @ '1'..='4') = ev.code
            && let Some((tid, idx)) = self.toasts.last().and_then(|t| {
                let i = (c as usize) - ('1' as usize);
                (i < t.actions.len()).then_some((t.id, i))
            })
        {
            self.trigger_toast_action(tid, idx);
            return;
        }

        let settings = store::settings_snapshot();
        let Some(cmd) = resolve_command(ev, &settings.shortcuts, self.vim_mode) else {
            return;
        };

        match cmd {
            TuiCommand::Quit => self.should_quit = true,
            TuiCommand::Cancel => {
                if self.drawer_open {
                    self.drawer_open = false;
                } else if self.focus != FocusArea::Content {
                    self.focus = FocusArea::Content;
                }
            }
            TuiCommand::ToggleHelp => self.modal = Some(ModalState::Help { scroll: 0 }),
            TuiCommand::CycleTheme => self.cycle_theme(),
            TuiCommand::CycleAccent => self.cycle_accent(),
            TuiCommand::CycleLanguage => self.cycle_language(),
            TuiCommand::OpenTranslateMenu => {
                let cur = crate::core::i18n::language();
                let selected = AppLanguage::OPTIONS
                    .iter()
                    .position(|(l, _)| *l == cur)
                    .unwrap_or(0);
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input: String::new(),
                    quick_result: None,
                    translating: false,
                });
            }
            TuiCommand::OpenContextMenu => {
                if self.focus == FocusArea::Content {
                    let sel = self.active_tab().current_selected_index();
                    let ax = self.last_viewport.width / 2;
                    let ay = self.last_viewport.height / 3;
                    self.open_video_context_menu(sel, ax, ay);
                }
            }
            TuiCommand::FocusNextRegion => {
                self.focus = match self.focus {
                    FocusArea::Content => FocusArea::Sidebar,
                    FocusArea::Sidebar => {
                        self.focus_search();
                        return;
                    }
                    FocusArea::Search => FocusArea::Content,
                };
            }
            TuiCommand::FocusPrevRegion => {
                self.focus = match self.focus {
                    FocusArea::Content => FocusArea::Sidebar,
                    FocusArea::Sidebar => FocusArea::Content,
                    FocusArea::Search => FocusArea::Sidebar,
                };
            }
            TuiCommand::MoveUp => self.move_selection(0, -1),
            TuiCommand::MoveDown => self.move_selection(0, 1),
            TuiCommand::MoveLeft => self.move_selection(-1, 0),
            TuiCommand::MoveRight => self.move_selection(1, 0),
            TuiCommand::JumpTop => {
                if self.focus == FocusArea::Sidebar {
                    self.sidebar_selected = 0;
                } else {
                    self.set_selected_index(0);
                }
            }
            TuiCommand::JumpBottom => {
                if self.focus == FocusArea::Sidebar {
                    self.sidebar_selected = primary_sidebar_items().len().saturating_sub(1);
                } else {
                    let len = self.current_page_len();
                    if len > 0 {
                        self.set_selected_index(len - 1);
                    }
                }
            }
            TuiCommand::PageDown => {
                let step = self.current_page_step();
                let len = self.current_page_len();
                if len > 0 {
                    let cur = self.active_tab().current_selected_index();
                    self.set_selected_index((cur + step).min(len - 1));
                }
            }
            TuiCommand::PageUp => {
                let step = self.current_page_step();
                let cur = self.active_tab().current_selected_index();
                self.set_selected_index(cur.saturating_sub(step));
            }
            TuiCommand::Activate => self.activate_focused(false),
            TuiCommand::OpenInBackgroundTab => self.activate_focused(true),
            TuiCommand::Shortcut(action) => self.handle_shortcut(action),
        }
    }

    fn handle_inline_input_key(&mut self, ev: KeyEvent) {
        match &mut self.active_tab_mut().page {
            PageState::Channels(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::Channel(st) if st.search_focused => match ev.code {
                KeyCode::Esc => st.search_focused = false,
                KeyCode::Enter => self.submit_channel_search(),
                KeyCode::Backspace => {
                    st.search_query.pop();
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.search_query.push(c);
                }
                _ => {}
            },
            PageState::Playlist(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.filter_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.filter_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::History(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.filter_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.filter_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::Library(st) if st.creating_playlist => match ev.code {
                KeyCode::Esc => {
                    st.creating_playlist = false;
                    st.new_playlist_name.clear();
                }
                KeyCode::Enter => {
                    if st.create_playlist_from_input().is_some() {
                        self.push_toast(
                            t("Playlist created").to_string(),
                            Vec::new(),
                            Duration::from_secs(2),
                        );
                    }
                }
                KeyCode::Backspace => {
                    st.new_playlist_name.pop();
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.new_playlist_name.push(c);
                }
                _ => {}
            },
            PageState::Watch(st) if st.comments.composer.is_some() => match ev.code {
                KeyCode::Esc => st.comments.composer = None,
                KeyCode::Enter => self.handle_comment_action(CommentAction::SubmitComposer),
                KeyCode::Backspace => {
                    if let Some(comp) = &mut st.comments.composer {
                        comp.text_mut().pop();
                    }
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    if let Some(comp) = &mut st.comments.composer {
                        comp.text_mut().push(c);
                    }
                }
                _ => {}
            },
            PageState::Watch(st) if st.live_chat.input_focused => match ev.code {
                KeyCode::Esc => st.live_chat.input_focused = false,
                KeyCode::Enter => self.handle_watch_action(WatchAction::SendChatMessage),
                KeyCode::Backspace => {
                    st.live_chat.input.pop();
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.live_chat.input.push(c);
                }
                _ => {}
            },
            PageState::Shorts(st) if st.comments_open && st.comments.composer.is_some() => {
                match ev.code {
                    KeyCode::Esc => st.comments.composer = None,
                    KeyCode::Enter => self.handle_comment_action(CommentAction::SubmitComposer),
                    KeyCode::Backspace => {
                        if let Some(comp) = &mut st.comments.composer {
                            comp.text_mut().pop();
                        }
                    }
                    KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                        if let Some(comp) = &mut st.comments.composer {
                            comp.text_mut().push(c);
                        }
                    }
                    _ => {}
                }
            }
            PageState::Downloads(st) if st.has_input_focused() => match ev.code {
                KeyCode::Esc => st.focus_field = DownloadsFocusField::None,
                KeyCode::Enter => {
                    let was_url = st.focus_field == DownloadsFocusField::UrlInput;
                    st.focus_field = DownloadsFocusField::None;
                    if was_url {
                        self.handle_downloads_action(DownloadsAction::StartVideoDownload);
                    }
                }
                KeyCode::Backspace => match st.focus_field {
                    DownloadsFocusField::UrlInput => {
                        st.url_input.pop();
                    }
                    DownloadsFocusField::AudioLangs => {
                        st.audio_langs_input.pop();
                    }
                    DownloadsFocusField::None => {}
                },
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    match st.focus_field {
                        DownloadsFocusField::UrlInput => st.url_input.push(c),
                        DownloadsFocusField::AudioLangs => st.audio_langs_input.push(c),
                        DownloadsFocusField::None => {}
                    }
                }
                _ => {}
            },
            PageState::Offline(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.filter_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.filter_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::Settings(st) if st.recording_shortcut.is_some() => {
                let Some(action) = st.recording_shortcut else {
                    return;
                };
                if ev.code == KeyCode::Esc {
                    st.recording_shortcut = None;
                    return;
                }
                if let Some(canon) = record_binding(ev) {
                    st.recording_shortcut = None;
                    let mut conflict = None;
                    store::update_settings(|s| {
                        conflict = shortcuts::set_binding(&mut s.shortcuts, action, &canon);
                    });
                    let msg = if let Some(prev) = conflict {
                        format!(
                            "Bound [{}] → {} (unassigned {})",
                            t(action.label()),
                            canon,
                            t(prev.label())
                        )
                    } else {
                        format!("Bound [{}] → {}", t(action.label()), canon)
                    };
                    self.push_toast(msg, Vec::new(), Duration::from_secs(3));
                }
            }
            PageState::Settings(st) if st.text_edit.is_some() => match ev.code {
                KeyCode::Esc => st.text_edit = None,
                KeyCode::Enter => {
                    let edit = st.text_edit.take();
                    if let Some(edit) = edit {
                        self.commit_settings_text_edit(edit);
                    }
                }
                KeyCode::Backspace => {
                    if let Some(edit) = &mut st.text_edit {
                        edit.text_mut().pop();
                    }
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    if let Some(edit) = &mut st.text_edit {
                        edit.text_mut().push(c);
                    }
                }
                _ => {}
            },
            PageState::Settings(st) if st.search_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.search_focused = false,
                KeyCode::Backspace => {
                    st.search_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.search_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn try_page_hotkey(&mut self, ev: KeyEvent) -> bool {
        match &self.active_tab().page {
            PageState::Search(_) => match ev.code {
                KeyCode::Char('f') => {
                    self.handle_search_filter_action(SearchFilterAction::TogglePanel);
                    true
                }
                _ => false,
            },
            PageState::Subscriptions(_) => match ev.code {
                KeyCode::Char('c') => {
                    self.handle_subs_action(SubsAction::OpenManageChannels);
                    true
                }
                _ => false,
            },
            PageState::Channels(st) => {
                let filtered = st.filtered_channels(&self.channel_statuses, crate::core::api::json::now());
                let sel_cid = filtered.get(st.selected).map(|s| s.channel_id.clone());
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_subs_action(SubsAction::FocusChannelFilter);
                        true
                    }
                    KeyCode::Char('s') => {
                        self.handle_subs_action(SubsAction::ScanActivity);
                        true
                    }
                    KeyCode::Char('p') => {
                        if let Some(cid) = sel_cid {
                            self.handle_subs_action(SubsAction::TogglePinFavorite(cid));
                        }
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(cid) = sel_cid {
                            self.handle_subs_action(SubsAction::UnsubscribeChannel(cid));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Channel(_) => match ev.code {
                KeyCode::Char('s') => {
                    self.handle_channel_action(ChannelAction::FocusSearch);
                    true
                }
                KeyCode::Char('a') => {
                    self.handle_channel_action(ChannelAction::ToggleAbout);
                    true
                }
                KeyCode::Char('p') => {
                    self.handle_channel_action(ChannelAction::TogglePinFavorite);
                    true
                }
                _ => false,
            },
            PageState::Playlist(st) => {
                let sel_vid = st.visible_videos().get(st.selected).map(|(_, v)| v.id.clone());
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_playlist_action(PlaylistAction::FocusFilter);
                        true
                    }
                    KeyCode::Char('P') => {
                        self.handle_playlist_action(PlaylistAction::PlayAll);
                        true
                    }
                    KeyCode::Char('S') => {
                        self.handle_playlist_action(PlaylistAction::ShuffleAll);
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete if st.is_local() => {
                        if let Some(vid) = sel_vid {
                            self.handle_playlist_action(PlaylistAction::RemoveItem(vid));
                        }
                        true
                    }
                    KeyCode::Char('K') if st.is_local() => {
                        if let Some(vid) = sel_vid {
                            self.handle_playlist_action(PlaylistAction::MoveItemUp(vid));
                        }
                        true
                    }
                    KeyCode::Char('J') if st.is_local() => {
                        if let Some(vid) = sel_vid {
                            self.handle_playlist_action(PlaylistAction::MoveItemDown(vid));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Library(st) => {
                let sel_row = st.rows().get(st.selected).cloned();
                match ev.code {
                    KeyCode::Char('n') => {
                        self.handle_library_action(LibraryAction::StartNewPlaylist);
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(LibraryRow::Local(p)) = sel_row
                            && !p.protected
                        {
                            self.handle_library_action(LibraryAction::DeleteLocalPlaylist(p.id));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::History(_) => match ev.code {
                KeyCode::Char('f') => {
                    self.handle_history_action(HistoryAction::FocusFilter);
                    true
                }
                KeyCode::Char('x') | KeyCode::Delete => {
                    self.handle_history_action(HistoryAction::DeleteSelected);
                    true
                }
                KeyCode::Char('C') => {
                    self.handle_history_action(HistoryAction::ClearAll);
                    true
                }
                _ => false,
            },
            PageState::Watch(st) => {
                let on_comments = st.side_tab == WatchSideTab::Comments;
                let on_chat = st.side_tab == WatchSideTab::LiveChat;
                let sel_comment_id = st.comments.selected_comment().map(|c| c.id.clone());
                match ev.code {
                    KeyCode::Char(' ') => {
                        self.handle_watch_action(WatchAction::TogglePause);
                        true
                    }
                    KeyCode::Char('v') => {
                        self.handle_watch_action(WatchAction::CycleRenderMode);
                        true
                    }
                    KeyCode::Char('T') => {
                        self.handle_watch_action(WatchAction::ToggleSubTranslate);
                        true
                    }
                    KeyCode::Char('S') => {
                        self.handle_watch_action(WatchAction::IdentifyMusicShazam);
                        true
                    }
                    KeyCode::Char('K') => {
                        self.handle_watch_action(WatchAction::OpenLanCast);
                        true
                    }
                    KeyCode::Char('i') if on_chat => {
                        self.handle_watch_action(WatchAction::FocusChatInput);
                        true
                    }
                    KeyCode::Char('t') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::TranslateComment(cid));
                        }
                        true
                    }
                    KeyCode::Char('l') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::ToggleLike(cid));
                        }
                        true
                    }
                    KeyCode::Char('r') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::ToggleReplies(cid));
                        }
                        true
                    }
                    KeyCode::Char('R') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::StartReply(cid));
                        }
                        true
                    }
                    KeyCode::Char('u') => {
                        if let Some(sess) = self.players.active_session_mut()
                            && sess.unskip_last()
                        {
                            self.push_toast(
                                t("Returned to skipped segment").to_string(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                        true
                    }
                    KeyCode::Char('e') => {
                        self.handle_watch_action(WatchAction::CycleEq);
                        true
                    }
                    KeyCode::Char('N') => {
                        self.handle_watch_action(WatchAction::ToggleNormalize);
                        true
                    }
                    _ => false,
                }
            }
            PageState::Shorts(st) => {
                let comments_open = st.comments_open;
                let sel_comment_id = st.comments.selected_comment().map(|c| c.id.clone());
                match ev.code {
                    KeyCode::Up | KeyCode::Char('k') if !comments_open => {
                        self.handle_shorts_action(ShortsAction::PrevShort);
                        true
                    }
                    KeyCode::Down | KeyCode::Char('j') if !comments_open => {
                        self.handle_shorts_action(ShortsAction::NextShort);
                        true
                    }
                    KeyCode::Char(' ') => {
                        self.handle_shorts_action(ShortsAction::TogglePause);
                        true
                    }
                    KeyCode::Char('c') => {
                        self.handle_shorts_action(ShortsAction::ToggleComments);
                        true
                    }
                    KeyCode::Char('a') => {
                        self.handle_shorts_action(ShortsAction::ToggleAutoAdvance);
                        true
                    }
                    KeyCode::Char('v') => {
                        self.handle_shorts_action(ShortsAction::CycleRenderMode);
                        true
                    }
                    KeyCode::Char('T') => {
                        self.handle_shorts_action(ShortsAction::ToggleSubTranslate);
                        true
                    }
                    KeyCode::Char('S') => {
                        self.handle_shorts_action(ShortsAction::IdentifyMusic);
                        true
                    }
                    KeyCode::Char('K') => {
                        self.open_lan_cast_modal();
                        true
                    }
                    KeyCode::Char('t') if comments_open => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::TranslateComment(cid));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Downloads(st) => {
                let sel_job_id = downloads::jobs().lock().get(st.selected).map(|j| j.id);
                match ev.code {
                    KeyCode::Char('a') => {
                        self.handle_downloads_action(DownloadsAction::FocusUrl);
                        true
                    }
                    KeyCode::Char('l') => {
                        self.handle_downloads_action(DownloadsAction::FocusAudioLangs);
                        true
                    }
                    KeyCode::Char('f') => {
                        self.handle_downloads_action(DownloadsAction::CycleFormat);
                        true
                    }
                    KeyCode::Char('c') => {
                        if let Some(id) = sel_job_id {
                            self.handle_downloads_action(DownloadsAction::CancelJob(id));
                        }
                        true
                    }
                    KeyCode::Char('r') => {
                        if let Some(id) = sel_job_id {
                            self.handle_downloads_action(DownloadsAction::RetryJob(id));
                        }
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(id) = sel_job_id {
                            self.handle_downloads_action(DownloadsAction::RemoveJob(id));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Offline(st) => {
                let all = offline::items().lock().clone();
                let sel_id = st.visible_items(&all).get(st.selected).map(|it| it.id);
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_offline_action(OfflineAction::FocusFilter);
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(id) = sel_id {
                            self.handle_offline_action(OfflineAction::DeleteItem(id));
                        }
                        true
                    }
                    KeyCode::Char('c') => {
                        if let Some(id) = sel_id {
                            self.handle_offline_action(OfflineAction::CancelItem(id));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Settings(st) => {
                let settings = store::settings_snapshot();
                let rows = st.visible_rows(&settings, self.images.protocol(), self.vim_mode);
                let sel_row_id = rows.get(st.selected).map(|r| r.id.clone());
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_settings_action(SettingsAction::FocusSearch);
                        true
                    }
                    KeyCode::Char(c @ '1'..='8') if st.search_query.is_empty() => {
                        let idx = (c as usize) - ('1' as usize);
                        if let Some(&sec) = SettingsSection::ALL.get(idx) {
                            self.handle_settings_action(SettingsAction::SelectSection(sec));
                        }
                        true
                    }
                    KeyCode::Left => {
                        if let Some(id) = sel_row_id {
                            self.handle_settings_action(SettingsAction::StepRow(id, -1));
                        }
                        true
                    }
                    KeyCode::Right => {
                        if let Some(id) = sel_row_id {
                            self.handle_settings_action(SettingsAction::StepRow(id, 1));
                        }
                        true
                    }
                    KeyCode::Delete | KeyCode::Backspace => {
                        if let Some(SettingRowId::ShortcutAction(act)) = sel_row_id {
                            self.handle_settings_action(SettingsAction::ClearShortcut(act));
                            return true;
                        }
                        false
                    }
                    KeyCode::Char('r') => {
                        if let Some(SettingRowId::ShortcutAction(act)) = sel_row_id {
                            self.handle_settings_action(SettingsAction::ResetShortcut(act));
                            return true;
                        }
                        false
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn handle_watch_action(&mut self, act: WatchAction) {
        let spawn_net = self.spawn_network;
        match act {
            WatchAction::TogglePause => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_pause();
                }
            }
            WatchAction::PrevVideo => {
                if let Some(s) = self.players.active_session_mut() {
                    s.play_prev(spawn_net);
                }
            }
            WatchAction::NextVideo => {
                if let Some(s) = self.players.active_session_mut() {
                    s.play_next(spawn_net);
                }
            }
            WatchAction::SeekRatio(r) => {
                if let Some(s) = self.players.active_session_mut()
                    && s.duration > 0.0
                {
                    let target = r.clamp(0.0, 1.0) * s.duration;
                    s.seek_to(target);
                }
            }
            WatchAction::SeekTo(secs) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_to(secs);
                }
            }
            WatchAction::CycleRenderMode => {
                if let Some(s) = self.players.active_session_mut() {
                    let mode = s.cycle_render_mode(spawn_net);
                    self.push_toast(
                        format!("{}: {}", t("Display mode"), mode.label()),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::CycleQuality => {
                if let Some(s) = self.players.active_session_mut() {
                    let next = s
                        .step_quality(true, spawn_net)
                        .or_else(|| {
                            s.available_qualities.first().copied().map(|q| {
                                s.set_quality(q, spawn_net);
                                q
                            })
                        });
                    if let Some(q) = next {
                        self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                    }
                }
            }
            WatchAction::StepSpeed => {
                if let Some(s) = self.players.active_session_mut() {
                    if s.speed >= 3.99 {
                        s.set_speed(0.5);
                    } else {
                        s.step_speed(true);
                    }
                    let sp = s.speed;
                    self.push_toast(format!("Speed: {sp:.2}x"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::CycleAspect => {
                if let Some(s) = self.players.active_session_mut() {
                    let lbl = s.cycle_aspect_mode();
                    self.push_toast(format!("Aspect: {lbl}"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::RotateVideo => {
                if let Some(s) = self.players.active_session_mut() {
                    s.rotate_next();
                    let rot = s.rotation;
                    self.push_toast(format!("Rotation: {rot}°"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::MarkA => {
                if let Some(s) = self.players.active_session_mut() {
                    s.mark_a();
                    self.push_toast(t("A-B repeat: point A set").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::MarkB => {
                if let Some(s) = self.players.active_session_mut() {
                    s.mark_b();
                    self.push_toast(t("A-B repeat active").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::ClearAb => {
                if let Some(s) = self.players.active_session_mut() {
                    s.clear_ab();
                    self.push_toast(t("A-B repeat cleared").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::CycleEq => {
                if let Some(s) = self.players.active_session_mut() {
                    let lbl = s.cycle_eq_preset();
                    self.push_toast(format!("EQ: {lbl}"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::ToggleNormalize => {
                if let Some(s) = self.players.active_session_mut() {
                    let on = s.toggle_normalize_volume();
                    self.push_toast(
                        format!("Normalize volume: {}", if on { "ON" } else { "OFF" }),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::ToggleLoop => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_loop();
                }
            }
            WatchAction::ToggleCaptions => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_captions();
                }
            }
            WatchAction::CycleCaptionTrack => {
                if let Some(s) = self.players.active_session_mut() {
                    let msg = s.cycle_caption_track();
                    self.push_toast(msg, Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::ToggleSubTranslate => {
                if let Some(s) = self.players.active_session_mut() {
                    let on = s.toggle_sub_translate();
                    let (_, lang_name) = translate::configured_sub_target();
                    self.push_toast(
                        format!(
                            "{}: {} ({})",
                            t("Subtitle translation"),
                            if on { "ON" } else { "OFF" },
                            lang_name
                        ),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::ToggleStats => {
                if let Some(s) = self.players.active_session_mut() {
                    s.show_stats = !s.show_stats;
                    if s.show_stats {
                        s.refresh_stats();
                    }
                }
            }
            WatchAction::JumpToLive => {
                if let Some(s) = self.players.active_session_mut() {
                    s.jump_to_live();
                }
            }
            WatchAction::CheckUpcomingLive => {
                if let Some(s) = self.players.active_session_mut() {
                    s.check_upcoming_live(spawn_net);
                }
            }
            WatchAction::IdentifyMusicShazam => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.side_tab = WatchSideTab::Music;
                }
                if let Some(s) = self.players.active_session_mut() {
                    s.identify_music_shazam();
                }
            }
            WatchAction::OpenMusicVideo(vid) => {
                self.navigate(Route::Watch {
                    id: vid,
                    playlist: None,
                    start: None,
                });
            }
            WatchAction::SearchMusicQuery(q) => {
                self.navigate(Route::Search(q));
            }
            WatchAction::CopyMusicText(txt) => {
                let _ = clipboard::copy_text(&txt);
                self.push_toast(format!("📋 {txt}"), Vec::new(), Duration::from_secs(2));
            }
            WatchAction::OpenLanCast => self.open_lan_cast_modal(),
            WatchAction::SetChatMode(mode) => {
                let tab_id = self.active_tab().id;
                let mut poll_args = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.switch_mode(mode);
                    if let Some(tok) = st.live_chat.next_token.clone() {
                        st.live_chat.polling = true;
                        poll_args = Some((st.live_chat.serial, tok));
                    }
                }
                if let Some((serial, tok)) = poll_args && self.spawn_network {
                    self.spawn_live_chat_poll(tab_id, serial, tok);
                }
            }
            WatchAction::ToggleChatAutoTranslate => {
                let tab_id = self.active_tab().id;
                let mut to_tr = Vec::new();
                let mut serial = 0;
                let mut on = false;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.auto_translate = !st.live_chat.auto_translate;
                    on = st.live_chat.auto_translate;
                    serial = st.live_chat.serial;
                    if on {
                        for m in st.live_chat.messages.iter().rev().take(20) {
                            if translate::is_translatable(&m.text)
                                && !st.live_chat.translations.contains_key(&m.id)
                                && st.live_chat.translating.insert(m.id.clone())
                            {
                                to_tr.push((m.id.clone(), m.text.clone()));
                            }
                        }
                    }
                }
                if !to_tr.is_empty() && self.spawn_network {
                    self.spawn_live_chat_batch_translate(tab_id, serial, to_tr);
                }
                self.push_toast(
                    format!(
                        "Live Chat Auto-Translate: {}",
                        if on { "ON" } else { "OFF" }
                    ),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            WatchAction::TranslateChatMessage(msg_id) => {
                let tab_id = self.active_tab().id;
                let mut job = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page
                    && let Some(m) = st.live_chat.messages.iter().find(|m| m.id == msg_id)
                    && translate::is_translatable(&m.text)
                    && st.live_chat.translating.insert(msg_id.clone())
                {
                    job = Some((st.live_chat.serial, vec![(msg_id, m.text.clone())]));
                }
                if let Some((serial, batch)) = job && self.spawn_network {
                    self.spawn_live_chat_batch_translate(tab_id, serial, batch);
                }
            }
            WatchAction::FocusChatInput => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.input_focused = true;
                }
            }
            WatchAction::SendChatMessage => {
                let tab_id = self.active_tab().id;
                let mut payload = None;
                let mut err_msg = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    let txt = st.live_chat.input.trim().to_string();
                    if txt.is_empty() {
                        st.live_chat.input_focused = false;
                        return;
                    }
                    if let (Some(acc), Some(params)) =
                        (st.live_chat.account.clone(), st.live_chat.send_params.clone())
                    {
                        st.live_chat.sending = true;
                        payload = Some((st.live_chat.serial, acc, params, txt));
                    } else {
                        err_msg = Some(t("Sign in via Browser in Settings to send Live Chat messages").to_string());
                    }
                }
                if let Some(msg) = err_msg {
                    self.push_toast(msg, Vec::new(), Duration::from_secs(4));
                } else if let Some((serial, acc, params, txt)) = payload && self.spawn_network {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = innertube::send_live_chat(&acc, &params, &txt)
                            .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::LiveChatSent {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            WatchAction::ScrollChatUp => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.scroll_from_bottom =
                        st.live_chat.scroll_from_bottom.saturating_add(3);
                }
            }
            WatchAction::ScrollChatDown => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.scroll_from_bottom =
                        st.live_chat.scroll_from_bottom.saturating_sub(3);
                }
            }
            WatchAction::SetSideTab(tab) => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.side_tab = tab;
                    st.side_selected = 0;
                    st.side_scroll = 0;
                }
            }
            WatchAction::PlayQueueIndex(i) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.play_queue_index(i, spawn_net);
                }
            }
            WatchAction::MoveQueueUp(i) => {
                if i > 0
                    && let Some(s) = self.players.active_session_mut()
                {
                    s.move_queue_item(i, i - 1);
                }
            }
            WatchAction::MoveQueueDown(i) => {
                if let Some(s) = self.players.active_session_mut()
                    && i + 1 < s.queue.len()
                {
                    s.move_queue_item(i, i + 1);
                }
            }
            WatchAction::RemoveQueueIndex(i) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.remove_queue_item(i);
                }
            }
            WatchAction::ShuffleQueue => {
                if let Some(s) = self.players.active_session_mut() {
                    s.shuffle_queue_keeping_current();
                    self.push_toast(t("Queue shuffled").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::RemoveWatchedQueue => {
                if let Some(s) = self.players.active_session_mut() {
                    let n = s.remove_watched_from_queue();
                    self.push_toast(
                        tf!("Removed {0} watched videos", n),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::ToggleLoopQueue => {
                if let Some(s) = self.players.active_session_mut() {
                    s.loop_queue = !s.loop_queue;
                }
            }
            WatchAction::EnqueueRelated(idx) => {
                let vid = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .and_then(|w| w.related.iter().filter_map(|i| i.as_video()).nth(idx).cloned());
                if let Some(v) = vid
                    && let Some(s) = self.players.active_session_mut()
                {
                    s.enqueue(v);
                    self.push_toast(t("Added to queue").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::PlayRelated(idx) => {
                let vid = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .and_then(|w| w.related.iter().filter_map(|i| i.as_video()).nth(idx).cloned());
                if let Some(v) = vid {
                    self.open_video(v, false, false);
                }
            }
            WatchAction::ScrollDown => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.page_scroll = st.page_scroll.saturating_add(3);
                    st.mini_dismissed = false;
                }
            }
            WatchAction::ScrollUp => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.page_scroll = st.page_scroll.saturating_sub(3);
                }
            }
            WatchAction::ExpandMiniPlayer => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.page_scroll = 0;
                    st.mini_dismissed = false;
                } else if let Some(vid) = self
                    .players
                    .active_session()
                    .and_then(|s| s.video.as_ref())
                    .map(|v| v.id.clone())
                {
                    self.navigate(Route::Watch {
                        id: vid,
                        playlist: None,
                        start: None,
                    });
                }
            }
            WatchAction::DismissMiniPlayer => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.mini_dismissed = true;
                } else {
                    self.mini_dismissed = true;
                    if let Some(s) = self.players.active_session_mut() {
                        s.teardown_engine();
                    }
                }
            }
        }
    }

    // ───────────────────────── Phase 6: Comments, Live Chat, Shorts, LAN Cast ─────────────────────────

    fn tick_watch_and_shorts(&mut self) -> bool {
        let mut changed = false;
        let active_id = self.active_tab().id;
        let spawn_net = self.spawn_network;

        let watch_info_snap = self
            .players
            .session_for_tab(active_id)
            .and_then(|s| s.watch_info.clone());

        let mut fetch_comments: Option<(u64, u64, String, bool)> = None;
        let mut poll_chat: Option<(u64, u64, String)> = None;

        if let PageState::Watch(st) = &mut self.active_tab_mut().page {
            if let Some(info) = &watch_info_snap
                && st.hydrated_watch_id.as_deref() != Some(info.id.as_str())
            {
                st.hydrated_watch_id = Some(info.id.clone());
                st.comments.reset_for_video(
                    info.id.clone(),
                    info.comments_sort.0.clone().or_else(|| info.comments_token.clone()),
                    info.comments_sort.1.clone(),
                    info.comment_count_text.clone(),
                );
                if let Some(tok) = info.comments_token.clone() {
                    st.comments.loading = true;
                    fetch_comments = Some((active_id, st.comments.serial, tok, false));
                }
                st.live_chat
                    .reset_for_video(info.id.clone(), info.live_chat.clone());
                if st.live_chat.is_available() && st.side_tab == WatchSideTab::Queue {
                    st.side_tab = WatchSideTab::LiveChat;
                }
                changed = true;
            }
            if st.live_chat.due_for_poll()
                && let Some(tok) = st.live_chat.next_token.clone()
            {
                st.live_chat.polling = true;
                poll_chat = Some((active_id, st.live_chat.serial, tok));
            }
        }

        let sess_short_snap = self
            .players
            .session_for_tab(active_id)
            .map(|s| (s.eof_count, s.loading));
        let mut advance_short = false;
        let mut loop_short = false;
        let mut preload_sync: Option<(Vec<VideoItem>, usize)> = None;
        if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
            if let Some(info) = &watch_info_snap
                && st.hydrated_comment_id.as_deref() != Some(info.id.as_str())
            {
                st.hydrated_comment_id = Some(info.id.clone());
                st.comments.reset_for_video(
                    info.id.clone(),
                    info.comments_sort.0.clone().or_else(|| info.comments_token.clone()),
                    info.comments_sort.1.clone(),
                    info.comment_count_text.clone(),
                );
                if let Some(tok) = info.comments_token.clone() {
                    st.comments.loading = true;
                    fetch_comments = Some((active_id, st.comments.serial, tok, false));
                }
                changed = true;
            }
            if let Some((eof_count, loading)) = sess_short_snap {
                if eof_count != st.last_eof_count {
                    st.last_eof_count = eof_count;
                    if store::settings_snapshot().shorts_autoadvance {
                        advance_short = true;
                    } else {
                        loop_short = true;
                    }
                }
                if !loading && !st.feed.is_empty() {
                    preload_sync = Some((st.feed.clone(), st.index));
                }
            }
        } else {
            shorts_preload::suspend();
        }
        if loop_short && let Some(s_mut) = self.players.active_session_mut() {
            s_mut.seek_to(0.0);
            s_mut.set_paused(false);
        }

        if let Some((tab_id, serial, tok, append)) = fetch_comments && spawn_net {
            self.spawn_comments_fetch(tab_id, serial, tok, append);
        }
        if let Some((tab_id, serial, tok)) = poll_chat && spawn_net {
            self.spawn_live_chat_poll(tab_id, serial, tok);
        }
        if let Some((feed, idx)) = preload_sync && spawn_net && idx < feed.len() {
            let s = store::settings_snapshot();
            shorts_preload::update(&feed[idx..], s.default_quality, s.audio_only, true);
        }
        if advance_short {
            self.handle_shorts_action(ShortsAction::NextShort);
            changed = true;
        }
        changed
    }

    fn spawn_comments_fetch(&self, tab_id: u64, serial: u64, token: String, append: bool) {
        let tx = self.work_tx.clone();
        std::thread::spawn(move || {
            let res = innertube::account_comments(&token).map_err(|e| e.to_string());
            let _ = tx.send(WorkResult::CommentsLoaded {
                tab_id,
                serial,
                append,
                result: res,
            });
            events::request_redraw();
        });
    }

    fn spawn_live_chat_poll(&self, tab_id: u64, serial: u64, token: String) {
        let tx = self.work_tx.clone();
        std::thread::spawn(move || {
            let res = innertube::account_live_chat(&token).map_err(|e| e.to_string());
            let _ = tx.send(WorkResult::LiveChatBatchLoaded {
                tab_id,
                serial,
                result: res,
            });
            events::request_redraw();
        });
    }

    fn spawn_live_chat_batch_translate(
        &self,
        tab_id: u64,
        serial: u64,
        messages: Vec<(String, String)>,
    ) {
        let tx = self.work_tx.clone();
        let (target_code, _) = translate::configured_chat_target();
        let engine = store::settings_snapshot().chat_translate_engine.clone();
        let target = target_code.to_string();
        std::thread::spawn(move || {
            let mut entries = Vec::with_capacity(messages.len());
            for (id, text) in messages {
                if let Ok(tr) = translate::translate_with_engine(&text, &target, &engine) {
                    entries.push((id, tr));
                }
            }
            if !entries.is_empty() {
                let _ = tx.send(WorkResult::LiveChatTranslated {
                    tab_id,
                    serial,
                    entries,
                });
                events::request_redraw();
            }
        });
    }

    fn handle_comment_action(&mut self, act: CommentAction) {
        let tab_id = self.active_tab().id;
        let spawn_net = self.spawn_network;

        match act {
            CommentAction::SetSort(sort) => {
                let mut fetch = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    cs.sort = sort;
                    cs.selected = 0;
                    cs.scroll = 0;
                    match sort {
                        CommentSort::Top => {
                            if let Some(tok) = cs.sort_top_token.clone() {
                                cs.serial += 1;
                                cs.loading = true;
                                cs.items.clear();
                                fetch = Some((cs.serial, tok));
                            }
                        }
                        CommentSort::Newest => {
                            if let Some(tok) = cs.sort_new_token.clone() {
                                cs.serial += 1;
                                cs.loading = true;
                                cs.items.clear();
                                fetch = Some((cs.serial, tok));
                            }
                        }
                        CommentSort::Timed => {}
                    }
                }
                if let Some((serial, tok)) = fetch && spawn_net {
                    self.spawn_comments_fetch(tab_id, serial, tok, false);
                }
            }
            CommentAction::Select(idx) => {
                let vis = self.last_visible_rows.max(1);
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    let cur = cs.selected as isize;
                    cs.move_selection(idx as isize - cur, vis);
                }
            }
            CommentAction::LoadMore => {
                let mut fetch = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && !cs.loading_more
                    && let Some(tok) = cs.continuation.clone()
                {
                    cs.loading_more = true;
                    fetch = Some((cs.serial, tok));
                }
                if let Some((serial, tok)) = fetch && spawn_net {
                    self.spawn_comments_fetch(tab_id, serial, tok, true);
                }
            }
            CommentAction::TranslateComment(cid) => {
                let mut job = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    if cs.translations.contains_key(&cid) {
                        if !cs.show_original.remove(&cid) {
                            cs.show_original.insert(cid);
                        }
                    } else if let Some(text) =
                        cs.items.iter().find(|c| c.id == cid).map(|c| c.text.clone())
                        && cs.translating.insert(cid.clone())
                    {
                        job = Some((cs.serial, cid, text));
                    }
                }
                if let Some((serial, cid, text)) = job && spawn_net {
                    let tx = self.work_tx.clone();
                    let (target, _) = translate::configured_target();
                    let target = target.to_string();
                    std::thread::spawn(move || {
                        let res = translate::translate(&text, &target).map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::CommentTranslated {
                            tab_id,
                            serial,
                            comment_id: cid,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            CommentAction::ToggleLike(cid) => {
                let mut react_job = None;
                let mut need_login = false;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    let acc = cs.account.clone();
                    if let Some(c) = cs.items.iter_mut().find(|c| c.id == cid) {
                        let actions = if c.actions.liked {
                            c.actions.unlike.clone()
                        } else {
                            c.actions.like.clone()
                        };
                        if let Some(acc) = acc && !actions.is_empty() {
                            c.actions.liked = !c.actions.liked;
                            if c.actions.liked && !c.actions.liked_count.is_empty() {
                                c.likes = c.actions.liked_count.clone();
                            } else if !c.actions.liked && !c.actions.unliked_count.is_empty() {
                                c.likes = c.actions.unliked_count.clone();
                            }
                            react_job = Some((acc, actions));
                        } else {
                            need_login = true;
                        }
                    }
                }
                if need_login {
                    self.push_toast(
                        t("Sign in via Browser to like comments").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                } else if let Some((acc, actions)) = react_job && spawn_net {
                    std::thread::spawn(move || {
                        if let Err(e) = innertube::react_to_comment(&acc, &actions) {
                            events::toast(format!("Like failed: {e}"));
                        }
                    });
                }
            }
            CommentAction::ToggleReplies(cid) => {
                let mut fetch_job = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    if !cs.expanded_replies.remove(&cid) {
                        cs.expanded_replies.insert(cid.clone());
                        if !cs.replies.contains_key(&cid)
                            && let Some(tok) = cs
                                .items
                                .iter()
                                .find(|c| c.id == cid)
                                .and_then(|c| c.replies_token.clone())
                            && cs.loading_replies.insert(cid.clone())
                        {
                            fetch_job = Some((cs.serial, cid, tok));
                        }
                    }
                }
                if let Some((serial, cid, tok)) = fetch_job && spawn_net {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = innertube::account_comments(&tok)
                            .map(|p| p.comments)
                            .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::CommentRepliesLoaded {
                            tab_id,
                            serial,
                            comment_id: cid,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            CommentAction::StartNewComment => {
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    cs.composer = Some(CommentComposer::NewComment {
                        text: String::new(),
                    });
                }
            }
            CommentAction::StartReply(cid) => {
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && let Some(c) = cs.items.iter().find(|c| c.id == cid)
                    && let Some(params) = c.actions.reply.clone()
                {
                    cs.composer = Some(CommentComposer::ReplyTo {
                        comment_id: cid,
                        author: c.author.clone(),
                        params,
                        text: String::new(),
                    });
                }
            }
            CommentAction::CancelComposer => {
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    cs.composer = None;
                }
            }
            CommentAction::SubmitComposer => {
                let mut post_job = None;
                let mut err_msg = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && let Some(comp) = cs.composer.clone()
                {
                    let text = comp.text().trim().to_string();
                    if text.is_empty() {
                        cs.composer = None;
                        return;
                    }
                    if let Some(acc) = cs.account.clone() {
                        match comp {
                            CommentComposer::NewComment { .. } => {
                                if let Some(params) = cs.create_params.clone() {
                                    cs.submitting = true;
                                    post_job = Some((cs.serial, acc, params, text, false));
                                } else {
                                    err_msg = Some(
                                        t("Comments cannot be posted on this video").to_string(),
                                    );
                                }
                            }
                            CommentComposer::ReplyTo { params, .. } => {
                                cs.submitting = true;
                                post_job = Some((cs.serial, acc, params, text, true));
                            }
                        }
                    } else {
                        err_msg = Some(
                            t("Sign in via Browser in Settings to post comments").to_string(),
                        );
                    }
                }
                if let Some(msg) = err_msg {
                    self.push_toast(msg, Vec::new(), Duration::from_secs(4));
                } else if let Some((serial, acc, params, text, is_reply)) = post_job && spawn_net {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = if is_reply {
                            innertube::post_reply(&acc, &params, &text)
                                .map(|_| t("Reply posted").to_string())
                        } else {
                            innertube::post_comment(&acc, &params, &text)
                                .map(|_| t("Comment posted").to_string())
                        }
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::CommentPosted {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            CommentAction::JumpTimestamp(secs) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_to(secs);
                    self.push_toast(
                        format!("⏱ {}", super::pages::watch::format_time(secs)),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            CommentAction::OpenLink(url) => {
                if !http::is_safe_remote_url(&url, false) {
                    self.push_toast(
                        t("Blocked unsafe link").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                    return;
                }
                if let Some(route) = route_from_link(&url) {
                    self.navigate(route);
                } else if open::that_detached(&url).is_err() {
                    let _ = clipboard::copy_text(&url);
                    self.push_toast(format!("📋 {url}"), Vec::new(), Duration::from_secs(3));
                }
            }
            CommentAction::TranslateDescription => {
                let desc = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .map(|w| w.description.clone())
                    .unwrap_or_default();
                let mut job = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    if st.comments.desc_translated.is_some() {
                        st.comments.desc_show_translated = !st.comments.desc_show_translated;
                    } else if !desc.trim().is_empty() && !st.comments.desc_translating {
                        st.comments.desc_translating = true;
                        job = Some((st.comments.serial, desc));
                    }
                }
                if let Some((serial, text)) = job && spawn_net {
                    let tx = self.work_tx.clone();
                    let (target, _) = translate::configured_target();
                    let target = target.to_string();
                    std::thread::spawn(move || {
                        let res = translate::translate(&text, &target).map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::DescriptionTranslated {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
        }
    }

    fn handle_shorts_action(&mut self, act: ShortsAction) {
        let tab_id = self.active_tab().id;
        let incog = self.active_tab().incognito;
        let spawn_net = self.spawn_network;

        match act {
            ShortsAction::PrevShort | ShortsAction::NextShort => {
                let delta = if act == ShortsAction::NextShort { 1 } else { -1 };
                let mut next_vid = None;
                let mut fetch_more = None;
                if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
                    next_vid = st.step(delta);
                    let s = store::settings_snapshot();
                    if spawn_net {
                        st.sync_preload(s.default_quality, s.audio_only, true);
                    }
                    if st.should_fetch_more()
                        && let Some(tok) = st.continuation.clone()
                    {
                        st.loading_more = true;
                        fetch_more = Some((st.serial, tok));
                    }
                }
                if let Some(vid) = next_vid {
                    let sess = self.players.ensure_session_for_tab(tab_id, incog);
                    sess.is_short_mode = true;
                    sess.play_video(vid, None, None, spawn_net);
                }
                if let Some((serial, tok)) = fetch_more && spawn_net {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(incog, || {
                            innertube::shorts_feed(Some(&tok), None)
                        })
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::ShortsFeedLoaded {
                            tab_id,
                            serial,
                            append: true,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            ShortsAction::TogglePause => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_pause();
                }
            }
            ShortsAction::ToggleAutoAdvance => {
                let next = !store::settings_snapshot().shorts_autoadvance;
                store::update_settings(|s| s.shorts_autoadvance = next);
                self.push_toast(
                    format!(
                        "{}: {}",
                        t("Shorts auto-advance"),
                        if next { "ON" } else { "OFF" }
                    ),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            ShortsAction::ToggleComments => {
                if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
                    st.comments_open = !st.comments_open;
                }
            }
            ShortsAction::CycleRenderMode => {
                if let Some(s) = self.players.active_session_mut() {
                    let mode = s.cycle_render_mode(spawn_net);
                    self.push_toast(
                        format!("{}: {}", t("Display mode"), mode.label()),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ShortsAction::ToggleSubTranslate => {
                self.handle_watch_action(WatchAction::ToggleSubTranslate);
            }
            ShortsAction::ToggleSubscribe => {
                let info = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .map(|w| (w.channel.id.clone(), w.channel.name.clone(), w.channel.avatar.clone()));
                if let Some((cid, name, avatar)) = info && !cid.is_empty() {
                    let subbed = if store::is_subscribed(&cid) {
                        store::unsubscribe(&cid);
                        false
                    } else {
                        store::subscribe(&cid, &name, avatar.as_deref());
                        true
                    };
                    self.push_toast(
                        if subbed {
                            format!("✓ {}: {name}", t("Subscribed"))
                        } else {
                            format!("{}: {name}", t("Unsubscribed"))
                        },
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ShortsAction::IdentifyMusic => {
                if let Some(s) = self.players.active_session_mut() {
                    s.identify_music_shazam();
                }
            }
            ShortsAction::OpenInWatch => {
                let vid = match &self.active_tab().page {
                    PageState::Shorts(st) => st.current().map(|v| v.id.clone()),
                    _ => None,
                };
                if let Some(id) = vid {
                    self.navigate(Route::Watch {
                        id,
                        playlist: None,
                        start: None,
                    });
                }
            }
            ShortsAction::CopyLink => {
                let vid = match &self.active_tab().page {
                    PageState::Shorts(st) => st.current().map(|v| v.id.clone()),
                    _ => None,
                };
                if let Some(id) = vid {
                    let url = format!("https://www.youtube.com/shorts/{id}");
                    let _ = clipboard::copy_text(&url);
                    self.push_toast(format!("📋 {url}"), Vec::new(), Duration::from_secs(2));
                }
            }
            ShortsAction::ClearChannelContext => {
                if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
                    st.channel_context = None;
                    st.feed.clear();
                    st.index = 0;
                    st.continuation = None;
                }
                self.load_current_tab(true);
            }
        }
    }

    pub fn open_lan_cast_modal(&mut self) {
        let addresses = lan_cast::addresses().unwrap_or_default();
        let active_url = lan_cast::url();
        let qr_text = active_url
            .as_deref()
            .and_then(|u| crate::cli::output::render_qr_unicode(u).ok());
        self.modal = Some(ModalState::LanCast {
            addresses,
            selected_ip: 0,
            url: active_url,
            qr_text,
            error: None,
        });
    }

    fn toggle_lan_cast(&mut self) {
        let Some(ModalState::LanCast {
            addresses,
            selected_ip,
            url,
            qr_text,
            error,
        }) = &mut self.modal
        else {
            return;
        };
        if url.is_some() {
            lan_cast::stop();
            *url = None;
            *qr_text = None;
            *error = None;
            return;
        }
        let Some(&ip) = addresses.get(*selected_ip) else {
            *error = Some(t("No private LAN IPv4 address found").to_string());
            return;
        };
        match lan_cast::start(ip) {
            Ok(new_url) => {
                *qr_text = crate::cli::output::render_qr_unicode(&new_url).ok();
                *url = Some(new_url);
                *error = None;
            }
            Err(e) => *error = Some(e.to_string()),
        }
    }

    fn cycle_translate_lang_code(current: &str) -> String {
        let mut codes: Vec<&'static str> = vec![locale::AUTO_TRANSLATE_LANG];
        for &(code, _) in locale::LANGUAGES {
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
        let idx = codes.iter().position(|&c| c == current).unwrap_or(0);
        codes[(idx + 1) % codes.len()].to_string()
    }

    // ───────────────────────── Phase 7: Downloads, Offline, Settings & File Browser ─────────────────────────

    fn handle_downloads_action(&mut self, act: DownloadsAction) {
        match act {
            DownloadsAction::FocusUrl => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.focus_field = DownloadsFocusField::UrlInput;
                }
            }
            DownloadsAction::FocusAudioLangs => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.focus_field = DownloadsFocusField::AudioLangs;
                }
            }
            DownloadsAction::CycleFormat => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.format_idx = (st.format_idx + 1) % downloads::FORMATS.len();
                    let (id, _) = st.selected_format();
                    store::update_settings(|s| s.download_format = id.to_string());
                }
            }
            DownloadsAction::CycleCodec => {
                let next = match store::settings_snapshot().codec_pref.as_str() {
                    "vp9" => "av1",
                    "av1" => "h264",
                    _ => "vp9",
                };
                store::update_settings(|s| s.codec_pref = next.to_string());
            }
            DownloadsAction::CycleAudioKbps => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.audio_kbps_idx = (st.audio_kbps_idx + 1) % downloads::AUDIO_QUALITIES.len();
                }
            }
            DownloadsAction::StartVideoDownload => {
                let (raw, fmt_spec, langs, fmt_id, kbps) = match &self.active_tab().page {
                    PageState::Downloads(st) => {
                        let (fid, _) = st.selected_format();
                        let (kbps, _) = st.selected_audio_kbps();
                        (
                            st.url_input.clone(),
                            st.build_format_spec(),
                            st.parsed_audio_langs(),
                            fid.to_string(),
                            kbps,
                        )
                    }
                    _ => return,
                };
                let Some(vid_id) = dl_page::resolve_download_video_id(&raw) else {
                    self.push_toast(
                        t("Enter a valid YouTube URL or 11-char video ID").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                    return;
                };
                let video = VideoItem {
                    id: vid_id.clone(),
                    title: format!("YouTube [{vid_id}]"),
                    thumbnail: innertube::default_thumb(&vid_id),
                    ..Default::default()
                };
                if langs.len() > 1 || kbps > 0 {
                    downloads::start_with_options(
                        video,
                        fmt_id.clone(),
                        fmt_id == "audio",
                        kbps,
                        langs,
                        Vec::new(),
                    );
                } else {
                    downloads::start(video, Some(fmt_spec));
                }
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.url_input.clear();
                }
            }
            DownloadsAction::StartTranscript(ext) => {
                let raw = match &self.active_tab().page {
                    PageState::Downloads(st) => st.url_input.clone(),
                    _ => return,
                };
                let Some(vid_id) = dl_page::resolve_download_video_id(&raw) else {
                    self.push_toast(
                        t("Enter a YouTube URL or ID first to download transcript").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                    return;
                };
                if ext == "vtt" {
                    dl_page::export_vtt_transcript(vid_id);
                } else {
                    let video = VideoItem {
                        id: vid_id.clone(),
                        title: format!("Transcript [{vid_id}]"),
                        thumbnail: innertube::default_thumb(&vid_id),
                        ..Default::default()
                    };
                    downloads::start(video, Some(ext));
                }
            }
            DownloadsAction::RescanTools => {
                streams::reset_ytdlp_cache();
                let yt = streams::ytdlp_path().is_some();
                let ff = downloads::ffmpeg_path().is_some();
                self.push_toast(
                    format!(
                        "Tools rescanned — yt-dlp: {} • FFmpeg: {}",
                        if yt { "OK" } else { "Missing" },
                        if ff { "OK" } else { "Missing" }
                    ),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            DownloadsAction::FetchYtDlp => downloads::fetch_ytdlp(),
            DownloadsAction::FetchFfmpeg => downloads::fetch_ffmpeg(),
            DownloadsAction::PickDownloadDir => {
                self.open_file_browser(FileBrowserPurpose::DownloadDir);
            }
            DownloadsAction::OpenDownloadDir => {
                let dir = store::settings_snapshot().download_dir.clone();
                let _ = open::that_detached(&dir);
            }
            DownloadsAction::ClearFinished => {
                downloads::clear_history();
                self.push_toast(
                    t("Cleared finished downloads").to_string(),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            DownloadsAction::SelectJob(idx) => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.selected = idx;
                }
            }
            DownloadsAction::CancelJob(id) => {
                downloads::cancel(id);
                self.push_toast(t("Download cancelled").to_string(), Vec::new(), Duration::from_secs(2));
            }
            DownloadsAction::RetryJob(id) => {
                let job = downloads::jobs().lock().iter().find(|j| j.id == id).cloned();
                if let Some(j) = job {
                    downloads::remove(id);
                    downloads::start(j.video, Some(j.format));
                }
            }
            DownloadsAction::OpenJobFile(id) => {
                let path = downloads::jobs()
                    .lock()
                    .iter()
                    .find(|j| j.id == id)
                    .and_then(|j| match &j.status {
                        JobStatus::Done(p) => Some(p.clone()),
                        _ => None,
                    });
                if let Some(p) = path {
                    downloads::open_file(&p);
                }
            }
            DownloadsAction::DeleteJobFile(id) => {
                downloads::delete_file(id);
                self.push_toast(t("Deleted downloaded file").to_string(), Vec::new(), Duration::from_secs(2));
            }
            DownloadsAction::RemoveJob(id) => downloads::remove(id),
        }
    }

    fn handle_offline_action(&mut self, act: OfflineAction) {
        match act {
            OfflineAction::ToggleEnabled => {
                let next = !store::settings_snapshot().offline_enabled;
                store::update_settings(|s| s.offline_enabled = next);
            }
            OfflineAction::CycleQuality => {
                let cur = store::settings_snapshot().offline_quality.clone();
                let idx = offline::QUALITIES
                    .iter()
                    .position(|(k, _)| *k == cur)
                    .unwrap_or(2);
                let (next_k, next_l) = offline::QUALITIES[(idx + 1) % offline::QUALITIES.len()];
                store::update_settings(|s| s.offline_quality = next_k.to_string());
                self.push_toast(format!("Offline quality: {next_l}"), Vec::new(), Duration::from_secs(2));
            }
            OfflineAction::StepWarnPercent(delta) => {
                store::update_settings(|s| {
                    let cur = s.offline_warn_percent as i16 + delta as i16;
                    s.offline_warn_percent = cur.clamp(0, 99) as u8;
                });
            }
            OfflineAction::StepLockPercent(delta) => {
                store::update_settings(|s| {
                    let cur = s.offline_lock_percent as i16 + delta as i16;
                    s.offline_lock_percent = cur.clamp(0, 99) as u8;
                });
            }
            OfflineAction::PickOfflineDir => {
                self.open_file_browser(FileBrowserPurpose::OfflineDir);
            }
            OfflineAction::RecheckNetwork => {
                offline::recheck_network();
                self.push_toast(
                    t("Checking internet connection…").to_string(),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            OfflineAction::FocusFilter => {
                if let PageState::Offline(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
            OfflineAction::ClearFilter => {
                if let PageState::Offline(st) = &mut self.active_tab_mut().page {
                    st.filter_query.clear();
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            OfflineAction::ClearAll => {
                offline::clear_all();
                self.push_toast(
                    t("Cleared all offline videos").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            OfflineAction::SelectItem(idx) => {
                if let PageState::Offline(st) = &mut self.active_tab_mut().page {
                    st.selected = idx;
                }
            }
            OfflineAction::PlayItem(id) => {
                let vid = offline::items()
                    .lock()
                    .iter()
                    .find(|it| it.id == id)
                    .map(|it| it.video.clone());
                if let Some(v) = vid {
                    self.open_video(v, false, false);
                }
            }
            OfflineAction::CancelItem(id) => offline::cancel(id),
            OfflineAction::DeleteItem(id) => {
                offline::delete(id);
                self.push_toast(t("Removed offline video").to_string(), Vec::new(), Duration::from_secs(2));
            }
        }
    }

    fn handle_settings_action(&mut self, act: SettingsAction) {
        match act {
            SettingsAction::SelectSection(sec) => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.section = sec;
                    st.search_query.clear();
                    st.search_focused = false;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SettingsAction::FocusSearch => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.search_focused = true;
                }
            }
            SettingsAction::ClearSearch => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.search_query.clear();
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SettingsAction::SelectRow(idx) => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.selected = idx;
                }
            }
            SettingsAction::ResetShortcut(action) => {
                store::update_settings(|s| {
                    shortcuts::reset_binding(&mut s.shortcuts, action);
                });
                self.push_toast(
                    format!("Reset [{}] to default", t(action.label())),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            SettingsAction::ClearShortcut(action) => {
                store::update_settings(|s| {
                    shortcuts::clear_binding(&mut s.shortcuts, action);
                });
                self.push_toast(
                    format!("Unassigned [{}]", t(action.label())),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            SettingsAction::OpenFileBrowser(purpose) => self.open_file_browser(purpose),
            SettingsAction::StepRow(id, dir) => match id {
                SettingRowId::GridColumns => {
                    store::update_settings(|s| {
                        let next = (s.grid_columns as i32 + dir as i32).clamp(0, 8) as u32;
                        s.grid_columns = next;
                    });
                }
                SettingRowId::OfflineWarnPercent => {
                    store::update_settings(|s| {
                        let next = (s.offline_warn_percent as i16 + (dir as i16) * 5).clamp(0, 99);
                        s.offline_warn_percent = next as u8;
                    });
                }
                SettingRowId::OfflineLockPercent => {
                    store::update_settings(|s| {
                        let next = (s.offline_lock_percent as i16 + (dir as i16) * 5).clamp(0, 99);
                        s.offline_lock_percent = next as u8;
                    });
                }
                SettingRowId::ShortsPreload => {
                    store::update_settings(|s| {
                        let next = (s.shorts_preload as i16 + dir as i16).clamp(0, 5) as u8;
                        s.shorts_preload = next;
                    });
                }
                SettingRowId::SponsorBlockMinDur => {
                    store::update_settings(|s| {
                        s.sb_min_duration = (s.sb_min_duration + (dir as f64) * 0.5).clamp(0.0, 30.0);
                    });
                }
                _ => self.handle_settings_action(SettingsAction::ActivateRow(id)),
            },
            SettingsAction::ActivateRow(id) => self.activate_setting_row(id),
        }
    }

    fn activate_setting_row(&mut self, id: SettingRowId) {
        match id {
            SettingRowId::ThemeMode => self.cycle_theme(),
            SettingRowId::AccentColor => self.cycle_accent(),
            SettingRowId::AppLanguage => self.cycle_language(),
            SettingRowId::ImageProtocol => {
                let next = self.images.protocol().next();
                self.set_image_protocol(next);
            }
            SettingRowId::VimMode | SettingRowId::ShortcutVimToggle => self.toggle_vim_mode(),
            SettingRowId::AmbientMode => store::update_settings(|s| s.ambient_mode = !s.ambient_mode),
            SettingRowId::AlwaysShowTabBar => {
                store::update_settings(|s| s.always_show_tab_bar = !s.always_show_tab_bar);
            }
            SettingRowId::GridColumns => {
                store::update_settings(|s| s.grid_columns = (s.grid_columns + 1) % 7);
            }
            SettingRowId::Density => {
                store::update_settings(|s| {
                    s.density = match s.density.as_str() {
                        "compact" => "normal".into(),
                        "normal" => "comfy".into(),
                        _ => "compact".into(),
                    };
                });
            }
            SettingRowId::OriginalVideoTitles => {
                store::update_settings(|s| s.original_video_titles = !s.original_video_titles);
            }
            SettingRowId::DefaultQuality => {
                const Q: &[u32] = &[360, 480, 720, 1080, 1440, 2160];
                store::update_settings(|s| {
                    let i = Q.iter().position(|&q| q == s.default_quality).unwrap_or(3);
                    s.default_quality = Q[(i + 1) % Q.len()];
                });
            }
            SettingRowId::CodecPref => {
                store::update_settings(|s| {
                    s.codec_pref = match s.codec_pref.as_str() {
                        "vp9" => "av1".into(),
                        "av1" => "h264".into(),
                        _ => "vp9".into(),
                    };
                });
            }
            SettingRowId::DefaultSpeed => {
                const SP: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
                store::update_settings(|s| {
                    let i = SP
                        .iter()
                        .position(|&x| (x - s.default_speed).abs() < 0.05)
                        .unwrap_or(2);
                    s.default_speed = SP[(i + 1) % SP.len()];
                });
            }
            SettingRowId::RememberSpeed => store::update_settings(|s| s.remember_speed = !s.remember_speed),
            SettingRowId::RememberQuality => store::update_settings(|s| s.remember_quality = !s.remember_quality),
            SettingRowId::AutoplayNext => store::update_settings(|s| s.autoplay_next = !s.autoplay_next),
            SettingRowId::ResumePlayback => store::update_settings(|s| s.resume_playback = !s.resume_playback),
            SettingRowId::HwDec => store::update_settings(|s| s.hwdec = !s.hwdec),
            SettingRowId::AudioOnly => store::update_settings(|s| s.audio_only = !s.audio_only),
            SettingRowId::EnhancedBitrate => store::update_settings(|s| s.enhanced_bitrate = !s.enhanced_bitrate),
            SettingRowId::CaptionsEnabled => store::update_settings(|s| s.captions_enabled = !s.captions_enabled),
            SettingRowId::SubTranslate => {
                store::update_settings(|s| s.sub_translate = !s.sub_translate);
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::SubBilingual => {
                store::update_settings(|s| s.sub_bilingual = !s.sub_bilingual);
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::SubTranslateLang => {
                store::update_settings(|s| {
                    s.sub_translate_lang = Self::cycle_translate_lang_code(&s.sub_translate_lang);
                });
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::SubTranslateEngine => {
                store::update_settings(|s| {
                    s.sub_translate_engine = if s.sub_translate_engine == "google" {
                        "bing".into()
                    } else {
                        "google".into()
                    };
                });
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::ChatBilingual => store::update_settings(|s| s.chat_bilingual = !s.chat_bilingual),
            SettingRowId::ChatTranslateLang => {
                store::update_settings(|s| {
                    s.chat_translate_lang = Self::cycle_translate_lang_code(&s.chat_translate_lang);
                });
            }
            SettingRowId::EqPreset => {
                store::update_settings(|s| {
                    let i = playback_logic::EQ_PRESETS
                        .iter()
                        .position(|(k, _, _)| *k == s.eq_preset)
                        .unwrap_or(0);
                    s.eq_preset =
                        playback_logic::EQ_PRESETS[(i + 1) % playback_logic::EQ_PRESETS.len()]
                            .0
                            .to_string();
                });
            }
            SettingRowId::NormalizeVolume => {
                store::update_settings(|s| s.normalize_volume = !s.normalize_volume);
            }
            SettingRowId::AspectMode => {
                store::update_settings(|s| {
                    s.aspect_mode = aspect::next_mode(&s.aspect_mode).to_string();
                });
            }
            SettingRowId::ShowHeatmap => store::update_settings(|s| s.show_heatmap = !s.show_heatmap),
            SettingRowId::MiniPlayerScroll => {
                store::update_settings(|s| s.miniplayer_while_scrolling = !s.miniplayer_while_scrolling);
            }
            SettingRowId::MiniPlayerLeave => {
                store::update_settings(|s| s.miniplayer_on_leave = !s.miniplayer_on_leave);
            }
            SettingRowId::IndependentTabPlayback => {
                store::update_settings(|s| s.independent_tab_playback = !s.independent_tab_playback);
            }
            SettingRowId::ShortsAutoAdvance => {
                store::update_settings(|s| s.shorts_autoadvance = !s.shorts_autoadvance);
            }
            SettingRowId::ShortsPreload => {
                store::update_settings(|s| s.shorts_preload = (s.shorts_preload + 1) % 6);
            }
            SettingRowId::ShortsInPlayer => {
                store::update_settings(|s| s.shorts_in_player = !s.shorts_in_player);
            }
            SettingRowId::ShowLiveViewers => {
                store::update_settings(|s| s.show_live_viewers = !s.show_live_viewers);
            }
            SettingRowId::SponsorBlockEnabled => {
                store::update_settings(|s| s.sponsorblock = !s.sponsorblock);
            }
            SettingRowId::SponsorBlockMinDur => {
                store::update_settings(|s| {
                    s.sb_min_duration = if s.sb_min_duration >= 5.0 { 0.0 } else { s.sb_min_duration + 0.5 };
                });
            }
            SettingRowId::SponsorBlockNotify => {
                store::update_settings(|s| s.sb_notify = !s.sb_notify);
            }
            SettingRowId::SponsorCategory(cat) => {
                store::update_settings(|s| {
                    let cur = s.sb_actions.get(&cat).map(String::as_str).unwrap_or("off");
                    let next = match cur {
                        "skip" => "ask",
                        "ask" => "show",
                        "show" => "off",
                        _ => "skip",
                    };
                    s.sb_actions.insert(cat.clone(), next.to_string());
                });
            }
            SettingRowId::DeArrowTitles => store::update_settings(|s| s.dearrow_titles = !s.dearrow_titles),
            SettingRowId::DeArrowThumbs => store::update_settings(|s| s.dearrow_thumbnails = !s.dearrow_thumbnails),
            SettingRowId::RydEnabled => store::update_settings(|s| s.ryd = !s.ryd),
            SettingRowId::MarkAiVideos => store::update_settings(|s| s.mark_ai_videos = !s.mark_ai_videos),
            SettingRowId::HideShorts => store::update_settings(|s| s.hide_shorts = !s.hide_shorts),
            SettingRowId::HideLive => store::update_settings(|s| s.hide_live = !s.hide_live),
            SettingRowId::HideUpcoming => store::update_settings(|s| s.hide_upcoming = !s.hide_upcoming),
            SettingRowId::HideMembersOnly => store::update_settings(|s| s.hide_members_only = !s.hide_members_only),
            SettingRowId::HideWatchedInFeed => store::update_settings(|s| s.hide_watched_in_feed = !s.hide_watched_in_feed),
            SettingRowId::HideComments => store::update_settings(|s| s.hide_comments = !s.hide_comments),
            SettingRowId::HideRelated => store::update_settings(|s| s.hide_related = !s.hide_related),
            SettingRowId::AddBlockedKeyword => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::AddBlockedKeyword(String::new()));
                }
            }
            SettingRowId::ClearBlockedKeywords => {
                store::update_settings(|s| s.blocked_keywords.clear());
                self.push_toast(t("Cleared blocked keywords").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::ClearHiddenVideos => {
                store::update_settings(|s| s.hidden_videos.clear());
                self.push_toast(t("Restored all hidden videos").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::PickDownloadDir => self.open_file_browser(FileBrowserPurpose::DownloadDir),
            SettingRowId::DownloadFormat => {
                store::update_settings(|s| {
                    let i = downloads::FORMATS
                        .iter()
                        .position(|(k, _, _)| *k == s.download_format)
                        .unwrap_or(0);
                    s.download_format = downloads::FORMATS[(i + 1) % downloads::FORMATS.len()].0.into();
                });
            }
            SettingRowId::EditDownloadName => {
                let cur = store::settings_snapshot().download_name.clone();
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::DownloadNameTemplate(cur));
                }
            }
            SettingRowId::RescanTools => self.handle_downloads_action(DownloadsAction::RescanTools),
            SettingRowId::PickYtDlp => self.open_file_browser(FileBrowserPurpose::YtDlpPath),
            SettingRowId::FetchYtDlp => downloads::fetch_ytdlp(),
            SettingRowId::PickFfmpeg => self.open_file_browser(FileBrowserPurpose::FfmpegPath),
            SettingRowId::FetchFfmpeg => downloads::fetch_ffmpeg(),
            SettingRowId::ScanExternalPlayers => {
                let found = downloads::detect_players();
                let count = found.len();
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.detected_players = found;
                }
                self.push_toast(
                    format!("Detected {count} external media players"),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            SettingRowId::SelectDetectedPlayer(idx) => {
                let chosen = match &self.active_tab().page {
                    PageState::Settings(st) => st.detected_players.get(idx).cloned(),
                    _ => None,
                };
                if let Some(p) = chosen {
                    store::update_settings(|s| s.external_player = p.command.clone());
                    self.push_toast(
                        format!("External player: {}", p.name),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            SettingRowId::PickExternalPlayer => self.open_file_browser(FileBrowserPurpose::ExternalPlayer),
            SettingRowId::ClearExternalPlayer => {
                store::update_settings(|s| s.external_player.clear());
                self.push_toast(t("Using built-in libmpv").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::OfflineEnabled => self.handle_offline_action(OfflineAction::ToggleEnabled),
            SettingRowId::PickOfflineDir => self.open_file_browser(FileBrowserPurpose::OfflineDir),
            SettingRowId::OfflineQuality => self.handle_offline_action(OfflineAction::CycleQuality),
            SettingRowId::OfflineWarnPercent => self.handle_offline_action(OfflineAction::StepWarnPercent(5)),
            SettingRowId::OfflineLockPercent => self.handle_offline_action(OfflineAction::StepLockPercent(5)),
            SettingRowId::ShortcutResetAll => {
                store::update_settings(|s| shortcuts::reset_all(&mut s.shortcuts));
                self.push_toast(
                    t("All 51 shortcuts reset to defaults").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            SettingRowId::ShortcutAction(action) => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.recording_shortcut = Some(action);
                }
            }
            SettingRowId::StartOAuthLogin => {
                if !self.spawn_network {
                    return;
                }
                let tx = self.work_tx.clone();
                let cancel = Arc::new(AtomicBool::new(false));
                let cancel_bg = Arc::clone(&cancel);
                std::thread::spawn(move || match auth::start_login() {
                    Ok(dc) => {
                        let code = dc.user_code.clone();
                        let url = dc.sign_in_url().to_string();
                        let _ = tx.send(WorkResult::OAuthCodeReady {
                            user_code: code,
                            activate_url: url,
                            cancel: Arc::clone(&cancel_bg),
                        });
                        events::request_redraw();
                        let mut wait = dc.interval.max(3);
                        let deadline = Instant::now() + Duration::from_secs(dc.expires_in.min(600));
                        while !cancel_bg.load(Ordering::Relaxed) && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_secs(wait));
                            if cancel_bg.load(Ordering::Relaxed) {
                                return;
                            }
                            match auth::poll_login(&dc) {
                                Ok(auth::PollResult::Pending) => {}
                                Ok(auth::PollResult::SlowDown) => wait = (wait + 2).min(15),
                                Ok(auth::PollResult::Approved(grant)) => {
                                    let acc = grant.activate();
                                    let _ = tx.send(WorkResult::OAuthFinished(Ok(format!(
                                        "Signed in as {}",
                                        acc.name
                                    ))));
                                    events::request_redraw();
                                    return;
                                }
                                Err(e) => {
                                    let _ = tx.send(WorkResult::OAuthFinished(Err(e.to_string())));
                                    events::request_redraw();
                                    return;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(WorkResult::OAuthFinished(Err(e.to_string())));
                        events::request_redraw();
                    }
                });
            }
            SettingRowId::OpenOAuthUrl => {
                if let PageState::Settings(st) = &self.active_tab().page
                    && let Some(oa) = &st.oauth_login
                {
                    let _ = clipboard::copy_text(&oa.user_code);
                    let _ = open::that_detached(&oa.activate_url);
                    self.push_toast(
                        format!("Copied code {} & opened browser", oa.user_code),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            SettingRowId::CancelOAuthLogin => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page
                    && let Some(oa) = st.oauth_login.take()
                {
                    oa.cancel.store(true, Ordering::Relaxed);
                }
            }
            SettingRowId::SwitchAccount(idx) => {
                if let Some(acc) = auth::switch_to(idx) {
                    self.push_toast(
                        format!("Switched to {}", acc.name),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            SettingRowId::SyncSubscriptions => {
                if !self.spawn_network {
                    return;
                }
                let tx = self.work_tx.clone();
                std::thread::spawn(move || {
                    let res = auth::sync_subscriptions().map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::SubsSynced(res));
                    events::request_redraw();
                });
            }
            SettingRowId::SignOutOAuth => {
                auth::sign_out();
                self.push_toast(t("Signed out").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::StartBrowserSignIn => {
                if !self.spawn_network {
                    return;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                let ready = Arc::new(AtomicBool::new(false));
                let confirmed = Arc::new(AtomicBool::new(false));
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.browser_login = Some(BrowserSignInUi {
                        status: t("Browser opened — sign in, then press Enter here").to_string(),
                        ready: Arc::clone(&ready),
                        confirmed: Arc::clone(&confirmed),
                        cancel: Arc::clone(&cancel),
                    });
                }
                let tx = self.work_tx.clone();
                std::thread::spawn(move || {
                    let res = web::browser_sign_in(cancel, ready, confirmed)
                        .map(|name| format!("Browser connected: {name}"))
                        .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::BrowserSignInFinished(res));
                    events::request_redraw();
                });
            }
            SettingRowId::ConfirmBrowserSignIn => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page
                    && let Some(bl) = &mut st.browser_login
                {
                    bl.confirmed.store(true, Ordering::Relaxed);
                    bl.status = t("Reading cookies…").to_string();
                }
            }
            SettingRowId::CancelBrowserSignIn => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page
                    && let Some(bl) = st.browser_login.take()
                {
                    bl.cancel.store(true, Ordering::Relaxed);
                }
            }
            SettingRowId::DisconnectBrowser => {
                web::disconnect();
                self.push_toast(t("Browser session disconnected").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::ImportCookiesTxt => self.open_file_browser(FileBrowserPurpose::ImportCookiesTxt),
            SettingRowId::EditProxyUrl => {
                let cur = store::settings_snapshot().proxy.clone();
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::ProxyUrl(cur));
                }
            }
            SettingRowId::ClearProxyUrl => {
                store::update_settings(|s| s.proxy.clear());
                self.push_toast(t("Proxy cleared").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::Ipv4Only => store::update_settings(|s| s.ipv4_only = !s.ipv4_only),
            SettingRowId::CreateProfile => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::NewProfileName(String::new()));
                }
            }
            SettingRowId::DeleteProfile(pid) => {
                store::delete_profile(pid);
                self.push_toast(t("Profile deleted").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::HistoryEnabled => store::update_settings(|s| s.history_enabled = !s.history_enabled),
            SettingRowId::SearchHistoryEnabled => {
                store::update_settings(|s| s.search_history_enabled = !s.search_history_enabled);
            }
            SettingRowId::ExportBackupJson => self.open_file_browser(FileBrowserPurpose::ExportBackupJson),
            SettingRowId::ExportSubsCsv => self.open_file_browser(FileBrowserPurpose::ExportSubsCsv),
            SettingRowId::ExportSubsOpml => self.open_file_browser(FileBrowserPurpose::ExportSubsOpml),
            SettingRowId::ImportDataFile => self.open_file_browser(FileBrowserPurpose::ImportBackupOrData),
            SettingRowId::ImportFreeTubeBlocked => {
                self.open_file_browser(FileBrowserPurpose::ImportFreeTubeBlocked);
            }
            SettingRowId::PortableInfo => {
                let p = store::data_dir().to_string_lossy().into_owned();
                let _ = clipboard::copy_text(&p);
                self.push_toast(format!("📋 {p}"), Vec::new(), Duration::from_secs(2));
            }
        }
    }

    fn commit_settings_text_edit(&mut self, edit: SettingsTextEdit) {
        match edit {
            SettingsTextEdit::ProxyUrl(url) => {
                store::update_settings(|s| s.proxy = url.trim().to_string());
                self.push_toast(t("Proxy updated").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingsTextEdit::DownloadNameTemplate(tmpl) => {
                store::update_settings(|s| s.download_name = tmpl.trim().to_string());
                self.push_toast(t("Filename template saved").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingsTextEdit::AddBlockedKeyword(kw) => {
                let clean = kw.trim().to_string();
                if !clean.is_empty() {
                    store::update_settings(|s| {
                        if !s.blocked_keywords.iter().any(|k| k.eq_ignore_ascii_case(&clean)) {
                            s.blocked_keywords.push(clean.clone());
                        }
                    });
                    self.push_toast(format!("Blocked keyword: {clean}"), Vec::new(), Duration::from_secs(2));
                }
            }
            SettingsTextEdit::NewProfileName(name) => {
                let clean = name.trim();
                if !clean.is_empty() {
                    let count = store::profiles().len();
                    let color = ACCENT_PALETTE[count % ACCENT_PALETTE.len()].0;
                    store::create_profile(clean, color);
                    self.push_toast(format!("Created profile: {clean}"), Vec::new(), Duration::from_secs(2));
                }
            }
        }
    }

    pub fn open_file_browser(&mut self, purpose: FileBrowserPurpose) {
        let s = store::settings_snapshot();
        let (title, mode, start, exts, def_name) = match purpose {
            FileBrowserPurpose::DownloadDir => (
                t("Choose download folder"),
                FilePickerMode::PickDirectory,
                std::path::PathBuf::from(&s.download_dir),
                vec![],
                None,
            ),
            FileBrowserPurpose::OfflineDir => (
                t("Choose offline library folder"),
                FilePickerMode::PickDirectory,
                offline::offline_dir(),
                vec![],
                None,
            ),
            FileBrowserPurpose::ExternalPlayer => (
                t("Select external player executable"),
                FilePickerMode::PickFile,
                dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")),
                if cfg!(windows) { vec!["exe".into()] } else { vec![] },
                None,
            ),
            FileBrowserPurpose::YtDlpPath => (
                t("Select yt-dlp binary"),
                FilePickerMode::PickFile,
                store::data_dir(),
                if cfg!(windows) { vec!["exe".into()] } else { vec![] },
                None,
            ),
            FileBrowserPurpose::FfmpegPath => (
                t("Select FFmpeg binary"),
                FilePickerMode::PickFile,
                store::data_dir(),
                if cfg!(windows) { vec!["exe".into()] } else { vec![] },
                None,
            ),
            FileBrowserPurpose::ImportCookiesTxt => (
                t("Import cookies.txt"),
                FilePickerMode::PickFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["txt".into()],
                None,
            ),
            FileBrowserPurpose::ImportBackupOrData => (
                t("Import JSON / Takeout CSV / FreeTube .db / OPML"),
                FilePickerMode::PickFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["json".into(), "csv".into(), "db".into(), "opml".into(), "xml".into()],
                None,
            ),
            FileBrowserPurpose::ImportFreeTubeBlocked => (
                t("Import FreeTube settings.db"),
                FilePickerMode::PickFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["db".into()],
                None,
            ),
            FileBrowserPurpose::ExportBackupJson => (
                t("Export full backup (.json)"),
                FilePickerMode::SaveFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["json".into()],
                Some("streamtube-backup.json".into()),
            ),
            FileBrowserPurpose::ExportSubsCsv => (
                t("Export subscriptions (.csv)"),
                FilePickerMode::SaveFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["csv".into()],
                Some("subscriptions.csv".into()),
            ),
            FileBrowserPurpose::ExportSubsOpml => (
                t("Export subscriptions (.opml)"),
                FilePickerMode::SaveFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["opml".into()],
                Some("subscriptions.opml".into()),
            ),
        };
        let fb = FileBrowserState::open(title, mode, purpose, start, exts, def_name);
        self.modal = Some(ModalState::FileBrowser(fb));
    }

    fn handle_file_browser_action(&mut self, act: FileBrowserAction) {
        let mut confirmed: Option<(FileBrowserPurpose, std::path::PathBuf)> = None;
        if let Some(ModalState::FileBrowser(fb)) = &mut self.modal {
            match act {
                FileBrowserAction::UpDir => fb.go_parent(),
                FileBrowserAction::SelectEntry(idx) => {
                    if fb.selected == idx {
                        if let Some(path) = fb.activate_selected() {
                            confirmed = Some((fb.purpose.clone(), path));
                        }
                    } else {
                        fb.selected = idx;
                    }
                }
                FileBrowserAction::Confirm => {
                    if let Some(path) = fb.confirm_path() {
                        confirmed = Some((fb.purpose.clone(), path));
                    }
                }
                FileBrowserAction::Cancel => {
                    self.modal = None;
                    return;
                }
                FileBrowserAction::ToggleNameInput => {
                    fb.editing_name = !fb.editing_name;
                }
                FileBrowserAction::CreateDir => {
                    if fb.name_input.trim().is_empty() {
                        fb.editing_name = true;
                    } else {
                        fb.create_subdir();
                    }
                }
                FileBrowserAction::SwitchRoot(root) => fb.navigate_to(root),
            }
        }
        if let Some((purpose, path)) = confirmed {
            self.modal = None;
            self.apply_file_browser_path(purpose, path);
        }
    }

    fn apply_file_browser_path(&mut self, purpose: FileBrowserPurpose, path: std::path::PathBuf) {
        let path_str = path.to_string_lossy().into_owned();
        let msg = match purpose {
            FileBrowserPurpose::DownloadDir => {
                store::update_settings(|s| {
                    s.download_dir = path_str.clone();
                    s.download_dir_chosen = true;
                });
                format!("Download folder: {path_str}")
            }
            FileBrowserPurpose::OfflineDir => {
                offline::move_all_to_dir(path_str.clone());
                format!("Offline folder: {path_str}")
            }
            FileBrowserPurpose::ExternalPlayer => {
                store::update_settings(|s| s.external_player = path_str.clone());
                format!("External player: {path_str}")
            }
            FileBrowserPurpose::YtDlpPath => {
                store::update_settings(|s| s.ytdlp_path = path_str.clone());
                streams::reset_ytdlp_cache();
                format!("yt-dlp path: {path_str}")
            }
            FileBrowserPurpose::FfmpegPath => {
                store::update_settings(|s| s.ffmpeg_path = path_str.clone());
                format!("FFmpeg path: {path_str}")
            }
            FileBrowserPurpose::ImportCookiesTxt => match web::import_cookies_txt(&path) {
                Ok(name) => format!("Imported cookies: {name}"),
                Err(e) => format!("Cookies import failed: {e}"),
            },
            FileBrowserPurpose::ImportBackupOrData => match import::import_file(&path) {
                Ok(rep) => rep.to_string(),
                Err(e) => format!("Import failed: {e}"),
            },
            FileBrowserPurpose::ImportFreeTubeBlocked => {
                match import::import_freetube_blocked_channels(&path) {
                    Ok(n) => format!("Imported {n} FreeTube blocked channels"),
                    Err(e) => format!("Import failed: {e}"),
                }
            }
            FileBrowserPurpose::ExportBackupJson => match import::export_backup(&path) {
                Ok(()) => format!("Exported backup → {path_str}"),
                Err(e) => format!("Export failed: {e}"),
            },
            FileBrowserPurpose::ExportSubsCsv | FileBrowserPurpose::ExportSubsOpml => {
                match import::export_subscriptions(&path) {
                    Ok(()) => format!("Exported subscriptions → {path_str}"),
                    Err(e) => format!("Export failed: {e}"),
                }
            }
        };
        if let PageState::Settings(st) = &mut self.active_tab_mut().page {
            st.status_banner = Some(msg.clone());
        }
        self.push_toast(msg, Vec::new(), Duration::from_secs(4));
    }

    fn handle_shortcut(&mut self, action: Action) {
        let spawn_net = self.spawn_network;
        let seek_step = store::settings_snapshot().seek_step.max(1.0);
        match action {
            Action::ToggleSidebar => self.toggle_sidebar(),
            Action::FocusSearch | Action::OpenLink => self.focus_search(),
            Action::Refresh => self.load_current_tab(true),
            Action::NavBack => self.nav_back(),
            Action::NavForward => self.nav_forward(),
            Action::NewTab => self.open_tab(Route::Home, true, false),
            Action::NewIncognitoTab => self.open_tab(Route::Home, true, true),
            Action::CloseTab => self.close_tab(self.active_tab),
            Action::NextTab => self.next_tab(),
            Action::PrevTab => self.prev_tab(),
            Action::OpenSettings => self.navigate(Route::Settings),
            Action::PlayPause => self.handle_watch_action(WatchAction::TogglePause),
            Action::SeekBackShort => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(-seek_step);
                }
            }
            Action::SeekForwardShort => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(seek_step);
                }
            }
            Action::SeekBackLong => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(-10.0);
                }
            }
            Action::SeekForwardLong => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(10.0);
                }
            }
            Action::VolumeUp => {
                if let Some(s) = self.players.active_session_mut() {
                    s.adjust_volume(5.0);
                }
            }
            Action::VolumeDown => {
                if let Some(s) = self.players.active_session_mut() {
                    s.adjust_volume(-5.0);
                }
            }
            Action::Mute => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_mute();
                }
            }
            Action::Captions => self.handle_watch_action(WatchAction::ToggleCaptions),
            Action::SpeedDown => {
                if let Some(s) = self.players.active_session_mut() {
                    s.step_speed(false);
                }
            }
            Action::SpeedUp => {
                if let Some(s) = self.players.active_session_mut() {
                    s.step_speed(true);
                }
            }
            Action::ResetSpeed => {
                if let Some(s) = self.players.active_session_mut() {
                    s.reset_speed();
                }
            }
            Action::QualityUp => {
                if let Some(s) = self.players.active_session_mut()
                    && let Some(q) = s.step_quality(true, spawn_net)
                {
                    self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                }
            }
            Action::QualityDown => {
                if let Some(s) = self.players.active_session_mut()
                    && let Some(q) = s.step_quality(false, spawn_net)
                {
                    self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                }
            }
            Action::ToggleLoop => self.handle_watch_action(WatchAction::ToggleLoop),
            Action::JumpToLive => self.handle_watch_action(WatchAction::JumpToLive),
            Action::FramePrev => {
                if let Some(s) = self.players.active_session_mut() {
                    s.frame_step(false);
                }
            }
            Action::FrameNext => {
                if let Some(s) = self.players.active_session_mut() {
                    s.frame_step(true);
                }
            }
            Action::ChapterPrev => {
                if let Some(s) = self.players.active_session_mut() {
                    s.prev_chapter();
                }
            }
            Action::ChapterNext => {
                if let Some(s) = self.players.active_session_mut() {
                    s.next_chapter();
                }
            }
            Action::NextVideo => self.handle_watch_action(WatchAction::NextVideo),
            Action::PrevVideo => self.handle_watch_action(WatchAction::PrevVideo),
            Action::AudioOnly => {
                if let Some(s) = self.players.active_session_mut() {
                    let target = if s.active_mode == RenderMode::AudioOnly {
                        RenderMode::Auto
                    } else {
                        RenderMode::AudioOnly
                    };
                    s.set_render_mode(target, spawn_net);
                    let lbl = s.active_mode.label();
                    self.push_toast(format!("Mode: {lbl}"), Vec::new(), Duration::from_secs(2));
                }
            }
            Action::AbMarkA => self.handle_watch_action(WatchAction::MarkA),
            Action::AbMarkB => self.handle_watch_action(WatchAction::MarkB),
            Action::AbClear => self.handle_watch_action(WatchAction::ClearAb),
            Action::Miniplayer => {
                if matches!(self.active_tab().page, PageState::Watch(_)) {
                    self.nav_back();
                } else {
                    self.handle_watch_action(WatchAction::ExpandMiniPlayer);
                }
            }
            Action::AspectRatio => self.handle_watch_action(WatchAction::CycleAspect),
            Action::RotateVideo => self.handle_watch_action(WatchAction::RotateVideo),
            Action::Stats => self.handle_watch_action(WatchAction::ToggleStats),
            _ => {}
        }
    }

    fn handle_search_key(&mut self, ev: KeyEvent) {
        match ev.code {
            KeyCode::Esc => {
                self.show_suggestions = false;
                self.selected_suggestion = None;
                self.focus = FocusArea::Content;
            }
            KeyCode::Enter => self.submit_search(),
            KeyCode::Down => {
                if !self.suggestions.is_empty() {
                    self.show_suggestions = true;
                    self.selected_suggestion = Some(match self.selected_suggestion {
                        None => 0,
                        Some(i) => (i + 1) % self.suggestions.len(),
                    });
                }
            }
            KeyCode::Up => {
                if !self.suggestions.is_empty() {
                    self.show_suggestions = true;
                    self.selected_suggestion = Some(match self.selected_suggestion {
                        None | Some(0) => self.suggestions.len() - 1,
                        Some(i) => i - 1,
                    });
                }
            }
            KeyCode::Backspace => {
                let mut q = self.search_query.clone();
                q.pop();
                self.update_search_input(q);
            }
            KeyCode::Char('u') if ev.modifiers.contains(KeyModifiers::CONTROL) => {
                self.update_search_input(String::new());
            }
            KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                let mut q = self.search_query.clone();
                q.push(c);
                self.update_search_input(q);
            }
            _ => {}
        }
    }

    fn handle_modal_key(&mut self, ev: KeyEvent, modal: ModalState) {
        match ev.code {
            KeyCode::Esc => {
                self.modal = None;
                return;
            }
            KeyCode::F(2) => {
                self.cycle_theme();
                return;
            }
            KeyCode::F(3) => {
                self.cycle_accent();
                return;
            }
            KeyCode::F(4) => {
                self.cycle_language();
                return;
            }
            _ => {}
        }

        match modal {
            ModalState::Help { mut scroll } => match ev.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::PageUp => {
                    scroll = scroll.saturating_sub(10);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::Char('q') | KeyCode::Char('?') => self.modal = None,
                _ => {}
            },
            ModalState::Theme => match ev.code {
                KeyCode::Char('v') | KeyCode::Char('V') => self.toggle_vim_mode(),
                KeyCode::Char('p') | KeyCode::Char('P') => {
                    let next = self.images.protocol().next();
                    self.set_image_protocol(next);
                }
                KeyCode::Char('q') => self.modal = None,
                _ => {}
            },
            ModalState::Language {
                mut selected,
                mut quick_input,
                quick_result,
                mut translating,
            } => {
                match ev.code {
                    KeyCode::Down => selected = (selected + 1) % AppLanguage::OPTIONS.len(),
                    KeyCode::Up => {
                        selected = if selected == 0 {
                            AppLanguage::OPTIONS.len() - 1
                        } else {
                            selected - 1
                        };
                    }
                    KeyCode::Tab => self.set_language(AppLanguage::OPTIONS[selected].0),
                    KeyCode::Backspace => {
                        quick_input.pop();
                    }
                    KeyCode::Enter => {
                        if quick_input.trim().is_empty() {
                            self.set_language(AppLanguage::OPTIONS[selected].0);
                            self.modal = None;
                            return;
                        } else if self.spawn_network {
                            translating = true;
                            self.translate_serial += 1;
                            let serial = self.translate_serial;
                            let text = quick_input.clone();
                            let settings = store::settings_snapshot();
                            let src = settings.translate_source_lang.clone();
                            let dst = if settings.translate_lang == "auto" {
                                crate::core::i18n::language().code().to_string()
                            } else {
                                settings.translate_lang.clone()
                            };
                            let engine = settings.translate_engine.clone();
                            let tx = self.work_tx.clone();
                            std::thread::spawn(move || {
                                let res = translate::translate_with_source_and_engine(
                                    &text, &src, &dst, &engine,
                                )
                                .map_err(|e| e.to_string());
                                let _ = tx.send(WorkResult::QuickTranslateDone {
                                    serial,
                                    result: res,
                                });
                                events::request_redraw();
                            });
                        }
                    }
                    KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                        quick_input.push(c);
                    }
                    _ => {}
                }
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input,
                    quick_result,
                    translating,
                });
            }
            ModalState::LanCast {
                addresses,
                mut selected_ip,
                url,
                qr_text,
                error,
            } => match ev.code {
                KeyCode::Down | KeyCode::Char('j') if !addresses.is_empty() => {
                    selected_ip = (selected_ip + 1) % addresses.len();
                    self.modal = Some(ModalState::LanCast {
                        addresses,
                        selected_ip,
                        url,
                        qr_text,
                        error,
                    });
                }
                KeyCode::Up | KeyCode::Char('k') if !addresses.is_empty() => {
                    selected_ip = if selected_ip == 0 {
                        addresses.len() - 1
                    } else {
                        selected_ip - 1
                    };
                    self.modal = Some(ModalState::LanCast {
                        addresses,
                        selected_ip,
                        url,
                        qr_text,
                        error,
                    });
                }
                KeyCode::Enter => self.toggle_lan_cast(),
                KeyCode::Char('c') => {
                    if let Some(u) = url {
                        let _ = clipboard::copy_text(&u);
                        self.push_toast(format!("📋 {u}"), Vec::new(), Duration::from_secs(2));
                    }
                }
                KeyCode::Char('q') => self.modal = None,
                _ => {}
            },
            ModalState::FileBrowser(mut fb) => {
                if fb.editing_name {
                    match ev.code {
                        KeyCode::Esc => fb.editing_name = false,
                        KeyCode::Enter => {
                            if fb.mode == FilePickerMode::SaveFile {
                                if let Some(path) = fb.confirm_path() {
                                    let purpose = fb.purpose.clone();
                                    self.modal = None;
                                    self.apply_file_browser_path(purpose, path);
                                    return;
                                }
                            } else {
                                fb.create_subdir();
                            }
                        }
                        KeyCode::Backspace => {
                            fb.name_input.pop();
                        }
                        KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                            fb.name_input.push(c);
                        }
                        _ => {}
                    }
                    self.modal = Some(ModalState::FileBrowser(fb));
                    return;
                }
                match ev.code {
                    KeyCode::Down | KeyCode::Char('j') => fb.move_selection(1, 14),
                    KeyCode::Up | KeyCode::Char('k') => fb.move_selection(-1, 14),
                    KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => fb.go_parent(),
                    KeyCode::Right | KeyCode::Char('l') => {
                        if let Some(path) = fb.activate_selected() {
                            let purpose = fb.purpose.clone();
                            self.modal = None;
                            self.apply_file_browser_path(purpose, path);
                            return;
                        }
                    }
                    KeyCode::Enter => {
                        let res = if fb.mode == FilePickerMode::PickDirectory {
                            fb.confirm_path()
                        } else {
                            fb.activate_selected().or_else(|| fb.confirm_path())
                        };
                        if let Some(path) = res {
                            let purpose = fb.purpose.clone();
                            self.modal = None;
                            self.apply_file_browser_path(purpose, path);
                            return;
                        }
                    }
                    KeyCode::Char('n') => fb.editing_name = true,
                    KeyCode::Char('q') => {
                        self.modal = None;
                        return;
                    }
                    _ => {}
                }
                self.modal = Some(ModalState::FileBrowser(fb));
            }
        }
    }

    pub fn handle_paste(&mut self, text: String) {
        let cleaned = text.trim().to_string();
        if cleaned.is_empty() {
            return;
        }
        if let Some(ModalState::Language {
            selected,
            mut quick_input,
            quick_result,
            translating,
        }) = self.modal.take()
        {
            quick_input.push_str(&cleaned);
            self.modal = Some(ModalState::Language {
                selected,
                quick_input,
                quick_result,
                translating,
            });
            return;
        }
        self.focus = FocusArea::Search;
        let mut combined = self.search_query.clone();
        combined.push_str(&cleaned);
        self.update_search_input(combined);
    }

    pub fn handle_mouse(&mut self, ev: MouseEvent) {
        match ev.kind {
            MouseEventKind::ScrollDown => {
                if let Some(ModalState::Help { scroll }) = &mut self.modal {
                    *scroll = scroll.saturating_add(3);
                } else if self.modal.is_none() {
                    self.move_selection(0, 1);
                }
            }
            MouseEventKind::ScrollUp => {
                if let Some(ModalState::Help { scroll }) = &mut self.modal {
                    *scroll = scroll.saturating_sub(3);
                } else if self.modal.is_none() {
                    self.move_selection(0, -1);
                }
            }
            MouseEventKind::Down(button) => {
                let hit = self.hits.hit_test(ev.column, ev.row).cloned();
                self.handle_mouse_click(button, ev.modifiers, ev.column, ev.row, hit);
            }
            MouseEventKind::Moved => {
                let next_tip = match self.hits.hit_test(ev.column, ev.row) {
                    Some(HitAction::SidebarRoute(route))
                        if SidebarMode::for_width(self.last_viewport.width, self.sidebar_expanded)
                            == SidebarMode::CollapsedRail =>
                    {
                        Some(route.title())
                    }
                    Some(HitAction::ToggleSidebar) => Some(t("Toggle sidebar").to_string()),
                    Some(HitAction::OpenTranslateMenu) => {
                        Some(format!("{} / {}", t("Language"), t("Translate")))
                    }
                    Some(HitAction::OpenThemeMenu) => {
                        Some(format!("{} / {}", t("Theme"), t("Accent color")))
                    }
                    _ => None,
                };
                self.tooltip = next_tip;
            }
            _ => {}
        }
    }

    fn handle_mouse_click(
        &mut self,
        button: MouseButton,
        modifiers: KeyModifiers,
        col: u16,
        row: u16,
        hit: Option<HitAction>,
    ) {
        if button == MouseButton::Right {
            match hit {
                Some(HitAction::OpenCard(idx)) => self.open_video_context_menu(idx, col, row),
                Some(HitAction::SelectTab(idx)) => self.open_tab_context_menu(idx, col, row),
                _ => self.context_menu = None,
            }
            return;
        }

        if button == MouseButton::Middle {
            match hit {
                Some(HitAction::OpenCard(idx)) => {
                    if let Some(v) = self.active_tab().video_at(idx) {
                        self.open_video(v, true, true);
                    }
                }
                Some(HitAction::SelectTab(idx)) => self.close_tab(idx),
                _ => {}
            }
            return;
        }

        if button != MouseButton::Left {
            return;
        }

        let Some(action) = hit else {
            self.context_menu = None;
            self.show_suggestions = false;
            return;
        };

        if !matches!(action, HitAction::ContextMenuItem(_)) {
            self.context_menu = None;
        }

        match action {
            HitAction::ToggleSidebar => self.toggle_sidebar(),
            HitAction::NavBack => self.nav_back(),
            HitAction::NavForward => self.nav_forward(),
            HitAction::Refresh => self.load_current_tab(true),
            HitAction::BrandHome => self.navigate(Route::Home),
            HitAction::FocusSearch => self.focus_search(),
            HitAction::ClearSearch => {
                self.update_search_input(String::new());
                self.focus_search();
            }
            HitAction::PickSuggestion(idx) => {
                self.selected_suggestion = Some(idx);
                self.submit_search();
            }
            HitAction::OpenTranslateMenu => {
                let cur = crate::core::i18n::language();
                let selected = AppLanguage::OPTIONS
                    .iter()
                    .position(|(l, _)| *l == cur)
                    .unwrap_or(0);
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input: String::new(),
                    quick_result: None,
                    translating: false,
                });
            }
            HitAction::OpenThemeMenu => self.modal = Some(ModalState::Theme),
            HitAction::NewTab => self.open_tab(Route::Home, true, false),
            HitAction::ToggleIncognito => {
                let next = !incognito::global_active();
                incognito::set(next);
                self.push_toast(
                    t(if next {
                        "Incognito mode is on"
                    } else {
                        "Incognito mode is off"
                    })
                    .to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            HitAction::OpenSettings => self.navigate(Route::Settings),
            HitAction::ToggleHelp => self.modal = Some(ModalState::Help { scroll: 0 }),
            HitAction::CycleImageProtocol => {
                let next = self.images.protocol().next();
                self.set_image_protocol(next);
            }
            HitAction::SelectTab(idx) => self.switch_tab(idx),
            HitAction::CloseTab(idx) => self.close_tab(idx),
            HitAction::SidebarRoute(route) => self.navigate(route),
            HitAction::ExploreChip(idx) => {
                let chip = HomeChip::from_index(idx);
                if let PageState::Home(st) = &mut self.active_tab_mut().page {
                    st.chip = chip;
                    st.selected = 0;
                    st.scroll_row = 0;
                    st.continuation = None;
                    st.items.clear();
                    self.active_tab_mut().title = chip.title();
                } else {
                    self.navigate(match chip {
                        HomeChip::Explore(i) => Route::Explore(i),
                        _ => Route::Home,
                    });
                    if let PageState::Home(st) = &mut self.active_tab_mut().page {
                        st.chip = chip;
                    }
                }
                self.load_current_tab(false);
            }
            HitAction::OpenCard(idx) => {
                self.set_selected_index(idx);
                self.focus = FocusArea::Content;
                let bg = modifiers.contains(KeyModifiers::CONTROL);
                self.activate_content_index(idx, bg);
            }
            HitAction::LoadMore => self.trigger_load_more(),
            HitAction::SearchFilter(act) => self.handle_search_filter_action(act),
            HitAction::Subs(act) => self.handle_subs_action(act),
            HitAction::Channel(act) => self.handle_channel_action(act),
            HitAction::Playlist(act) => self.handle_playlist_action(act),
            HitAction::Library(act) => self.handle_library_action(act),
            HitAction::History(act) => self.handle_history_action(act),
            HitAction::Watch(act) => self.handle_watch_action(act),
            HitAction::Comment(act) => self.handle_comment_action(act),
            HitAction::Shorts(act) => self.handle_shorts_action(act),
            HitAction::Downloads(act) => self.handle_downloads_action(act),
            HitAction::Offline(act) => self.handle_offline_action(act),
            HitAction::Settings(act) => self.handle_settings_action(act),
            HitAction::FileBrowser(act) => self.handle_file_browser_action(act),
            HitAction::ContextMenuItem(idx) => {
                if let Some(cmd) = self
                    .context_menu
                    .as_ref()
                    .and_then(|m| m.items.get(idx))
                    .map(|i| i.command.clone())
                {
                    self.execute_menu_command(cmd);
                }
            }
            HitAction::ToastAction {
                toast_id,
                action_idx,
            } => self.trigger_toast_action(toast_id, action_idx),
            HitAction::DismissToast(id) => self.toasts.retain(|t| t.id != id),
            HitAction::CloseModal => self.modal = None,
            HitAction::SelectLanguage(idx) => {
                if let Some(&(lang, _)) = AppLanguage::OPTIONS.get(idx) {
                    self.set_language(lang);
                    if let Some(ModalState::Language { selected, .. }) = &mut self.modal {
                        *selected = idx;
                    }
                }
            }
            HitAction::ToggleSubTranslate => {
                store::update_settings(|s| s.sub_translate = !s.sub_translate);
                self.players.notify_translation_settings_changed();
            }
            HitAction::ToggleSubBilingual => {
                store::update_settings(|s| s.sub_bilingual = !s.sub_bilingual);
                self.players.notify_translation_settings_changed();
            }
            HitAction::CycleSubTranslateLang => {
                store::update_settings(|s| {
                    s.sub_translate_lang = Self::cycle_translate_lang_code(&s.sub_translate_lang);
                });
                self.players.notify_translation_settings_changed();
            }
            HitAction::CycleSubTranslateEngine => {
                store::update_settings(|s| {
                    s.sub_translate_engine = if s.sub_translate_engine == "google" {
                        "bing".into()
                    } else {
                        "google".into()
                    };
                });
                self.players.notify_translation_settings_changed();
            }
            HitAction::ToggleChatBilingual => {
                store::update_settings(|s| s.chat_bilingual = !s.chat_bilingual);
            }
            HitAction::CycleChatTranslateLang => {
                store::update_settings(|s| {
                    s.chat_translate_lang = Self::cycle_translate_lang_code(&s.chat_translate_lang);
                });
            }
            HitAction::CycleGeneralTranslateLang => {
                store::update_settings(|s| {
                    s.translate_lang = Self::cycle_translate_lang_code(&s.translate_lang);
                });
            }
            HitAction::CycleGeneralTranslateEngine => {
                store::update_settings(|s| {
                    s.translate_engine = if s.translate_engine == "google" {
                        "bing".into()
                    } else {
                        "google".into()
                    };
                });
            }
            HitAction::OpenLanCastModal => self.open_lan_cast_modal(),
            HitAction::LanCastSelectIp(idx) => {
                if let Some(ModalState::LanCast { selected_ip, addresses, .. }) = &mut self.modal
                    && idx < addresses.len()
                {
                    *selected_ip = idx;
                }
            }
            HitAction::LanCastToggle => self.toggle_lan_cast(),
            HitAction::LanCastCopyUrl => {
                if let Some(ModalState::LanCast { url: Some(u), .. }) = &self.modal {
                    let u = u.clone();
                    let _ = clipboard::copy_text(&u);
                    self.push_toast(format!("📋 {u}"), Vec::new(), Duration::from_secs(2));
                }
            }
            HitAction::SelectThemeMode(idx) => {
                if let Some(&mode) = ThemeMode::ALL.get(idx) {
                    self.set_theme_mode(mode);
                }
            }
            HitAction::SelectAccent(idx) => {
                if let Some(&(hex, _)) = ACCENT_PALETTE.get(idx) {
                    self.set_accent(hex);
                }
            }
            HitAction::SelectImageProtocol(idx) => {
                if let Some(&proto) = ImageProtocol::ALL.get(idx) {
                    self.set_image_protocol(proto);
                }
            }
            HitAction::ToggleVimMode => self.toggle_vim_mode(),
        }
    }

    // ───────────────────────── Unified Page Selection & Scrolling ─────────────────────────

    fn current_page_len(&self) -> usize {
        let now = crate::core::api::json::now();
        match &self.active_tab().page {
            PageState::Home(s) => s.visible_videos().len(),
            PageState::Search(s) => s.visible_items().len(),
            PageState::Subscriptions(s) => s.visible_videos().len(),
            PageState::Channels(s) => s.filtered_channels(&self.channel_statuses, now).len(),
            PageState::Channel(s) => s.visible_videos().len(),
            PageState::Playlist(s) => s.visible_videos().len(),
            PageState::Library(s) => s.rows().len(),
            PageState::History(s) => s.visible_count(),
            PageState::Watch(s) => match s.side_tab {
                WatchSideTab::Queue => self
                    .players
                    .active_session()
                    .map(|p| p.queue.len())
                    .unwrap_or(0),
                WatchSideTab::Chapters => self
                    .players
                    .active_session()
                    .and_then(|p| p.watch_info.as_ref())
                    .map(|w| w.chapters.len())
                    .unwrap_or(0),
                WatchSideTab::UpNext => self
                    .players
                    .active_session()
                    .and_then(|p| p.watch_info.as_ref())
                    .map(|w| w.related.iter().filter(|i| i.as_video().is_some()).count())
                    .unwrap_or(0),
                WatchSideTab::Comments => s.comments.visible_indices().len(),
                WatchSideTab::LiveChat | WatchSideTab::Music | WatchSideTab::Details => 0,
            },
            PageState::Shorts(s) => {
                if s.comments_open {
                    s.comments.visible_indices().len()
                } else {
                    s.feed.len()
                }
            }
            PageState::Downloads(_) => downloads::jobs().lock().len(),
            PageState::Offline(s) => {
                let all = offline::items().lock().clone();
                s.visible_items(&all).len()
            }
            PageState::Settings(s) => {
                let settings = store::settings_snapshot();
                s.visible_rows(&settings, self.images.protocol(), self.vim_mode)
                    .len()
            }
            PageState::Generic => self.active_tab().videos.len(),
        }
    }

    fn current_page_is_grid(&self) -> bool {
        matches!(
            &self.active_tab().page,
            PageState::Home(_)
                | PageState::Subscriptions(_)
                | PageState::Channel(_)
                | PageState::Generic
        )
    }

    fn current_page_step(&self) -> usize {
        if self.current_page_is_grid() {
            self.last_grid_cols
                .max(1)
                .saturating_mul(self.last_visible_rows.max(1))
        } else {
            self.last_visible_rows.max(1)
        }
    }

    fn set_selected_index(&mut self, idx: usize) {
        let cols = self.last_grid_cols.max(1);
        let vis = self.last_visible_rows.max(1);
        let mut auto_more = false;
        let len = self.current_page_len();
        let clamped = if len == 0 { 0 } else { idx.min(len - 1) };

        match &mut self.active_tab_mut().page {
            PageState::Home(s) => {
                s.selected = clamped;
                let row = clamped / cols;
                if row < s.scroll_row {
                    s.scroll_row = row;
                } else if row >= s.scroll_row + vis {
                    s.scroll_row = row + 1 - vis;
                }
                auto_more = s.should_load_more(len, cols);
            }
            PageState::Search(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
                auto_more = s.should_load_more(len);
            }
            PageState::Subscriptions(s) => {
                s.selected = clamped;
                let row = clamped / cols;
                if row < s.scroll_row {
                    s.scroll_row = row;
                } else if row >= s.scroll_row + vis {
                    s.scroll_row = row + 1 - vis;
                }
            }
            PageState::Channels(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Channel(s) => {
                s.selected = clamped;
                let row = clamped / cols;
                if row < s.scroll_row {
                    s.scroll_row = row;
                } else if row >= s.scroll_row + vis {
                    s.scroll_row = row + 1 - vis;
                }
                auto_more = s.should_load_more(len, cols);
            }
            PageState::Playlist(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
                if !s.is_local() && s.continuation.is_some() && clamped + 3 >= len {
                    auto_more = true;
                }
            }
            PageState::Library(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::History(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
                if s.tab == HistoryTab::Account
                    && s.account_continuation.is_some()
                    && clamped + 3 >= len
                {
                    auto_more = true;
                }
            }
            PageState::Watch(s) => {
                if s.side_tab == WatchSideTab::Comments {
                    let cur = s.comments.selected as isize;
                    s.comments.move_selection(clamped as isize - cur, vis);
                    auto_more = s.comments.should_load_more();
                } else {
                    s.side_selected = clamped;
                    if clamped < s.side_scroll {
                        s.side_scroll = clamped;
                    } else if clamped >= s.side_scroll + vis {
                        s.side_scroll = clamped + 1 - vis;
                    }
                }
            }
            PageState::Shorts(s) => {
                if s.comments_open {
                    let cur = s.comments.selected as isize;
                    s.comments.move_selection(clamped as isize - cur, vis);
                    auto_more = s.comments.should_load_more();
                }
            }
            PageState::Downloads(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Offline(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Settings(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Generic => {
                let tab = self.active_tab_mut();
                tab.selected = clamped;
                let row = clamped / cols;
                if row < tab.scroll_row {
                    tab.scroll_row = row;
                } else if row >= tab.scroll_row + vis {
                    tab.scroll_row = row + 1 - vis;
                }
            }
        }
        if auto_more {
            self.trigger_load_more();
        }
    }

    fn move_selection(&mut self, dx: isize, dy: isize) {
        if self.focus == FocusArea::Sidebar {
            let max = primary_sidebar_items().len().saturating_sub(1) as isize;
            let cur = self.sidebar_selected as isize;
            self.sidebar_selected = (cur + dy).clamp(0, max) as usize;
            if let Some((_, label, _)) = primary_sidebar_items().get(self.sidebar_selected) {
                self.tooltip = Some(t(label).to_string());
            }
            return;
        }
        self.tooltip = None;
        let len = self.current_page_len();
        if len == 0 {
            return;
        }
        let cols = if self.current_page_is_grid() {
            self.last_grid_cols.max(1) as isize
        } else {
            1
        };
        let delta = dx + dy * cols;
        let cur = self.active_tab().current_selected_index() as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        self.set_selected_index(next);
    }

    fn activate_focused(&mut self, background_tab: bool) {
        if self.focus == FocusArea::Sidebar {
            if let Some((_, _, route)) =
                primary_sidebar_items().into_iter().nth(self.sidebar_selected)
            {
                if background_tab {
                    self.open_tab(route, false, false);
                } else {
                    self.navigate(route);
                }
            }
            return;
        }
        let idx = self.active_tab().current_selected_index();
        self.activate_content_index(idx, background_tab);
    }

    fn activate_content_index(&mut self, idx: usize, background_tab: bool) {
        match &self.active_tab().page {
            PageState::Search(st) => {
                if let Some(item) = st.visible_items().get(idx).cloned() {
                    match item {
                        Item::Video(v) => self.open_video(v, background_tab, background_tab),
                        Item::Channel(c) => {
                            if background_tab {
                                self.open_tab(Route::Channel(c.id), false, false);
                            } else {
                                self.navigate(Route::Channel(c.id));
                            }
                        }
                        Item::Playlist(p) => {
                            if background_tab {
                                self.open_tab(Route::Playlist(p.id), false, false);
                            } else {
                                self.navigate(Route::Playlist(p.id));
                            }
                        }
                    }
                }
            }
            PageState::Channels(st) => {
                let list =
                    st.filtered_channels(&self.channel_statuses, crate::core::api::json::now());
                if let Some(sub) = list.get(idx) {
                    let route = subscriptions::route_for_channel_row(
                        st.filter_tab,
                        &sub.channel_id,
                        &self.channel_statuses,
                    );
                    if background_tab {
                        self.open_tab(route, false, false);
                    } else {
                        self.navigate(route);
                    }
                }
            }
            PageState::Library(st) => {
                if let Some(row) = st.rows().get(idx) {
                    let route = row.route();
                    if background_tab {
                        self.open_tab(route, false, false);
                    } else {
                        self.navigate(route);
                    }
                }
            }
            PageState::History(st) if st.tab == HistoryTab::Searches => {
                if let Some(q) = st.visible_searches().get(idx).cloned() {
                    if background_tab {
                        self.open_tab(Route::Search(q), false, false);
                    } else {
                        self.navigate(Route::Search(q));
                    }
                }
            }
            PageState::Channel(st)
                if st.special_tab == ChannelSpecialTab::None
                    && st
                        .tabs
                        .get(st.active_tab)
                        .is_some_and(|t| t.kind == "shorts") =>
            {
                let channel_shorts = st.visible_videos();
                let ch_name = st
                    .info
                    .as_ref()
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| st.channel_id.clone());
                if let Some(v) = channel_shorts.get(idx).cloned() {
                    if store::settings_snapshot().shorts_in_player {
                        self.open_video(v, background_tab, background_tab);
                    } else {
                        let route = Route::Shorts(Some(v.id.clone()));
                        if background_tab {
                            self.open_tab(route, false, false);
                        } else {
                            self.navigate(route);
                            if let PageState::Shorts(sh) = &mut self.active_tab_mut().page {
                                *sh = ShortsState::with_channel_context(ch_name, channel_shorts, idx);
                            }
                            self.load_current_tab(false);
                        }
                    }
                }
            }
            PageState::Downloads(_) => {
                let job_id = downloads::jobs().lock().get(idx).map(|j| j.id);
                if let Some(id) = job_id {
                    self.handle_downloads_action(DownloadsAction::OpenJobFile(id));
                }
            }
            PageState::Offline(st) => {
                let all = offline::items().lock().clone();
                let item_id = st.visible_items(&all).get(idx).map(|it| it.id);
                if let Some(id) = item_id {
                    self.handle_offline_action(OfflineAction::PlayItem(id));
                }
            }
            PageState::Settings(st) => {
                let settings = store::settings_snapshot();
                let row_id = st
                    .visible_rows(&settings, self.images.protocol(), self.vim_mode)
                    .get(idx)
                    .map(|r| r.id.clone());
                if let Some(id) = row_id {
                    self.handle_settings_action(SettingsAction::ActivateRow(id));
                }
            }
            _ => {
                if let Some(v) = self.active_tab().video_at(idx) {
                    self.open_video(v, background_tab, background_tab);
                }
            }
        }
    }

    // ───────────────────────── Frame Renderer ─────────────────────────

    pub fn draw(&mut self, frame: &mut Frame<'_>) {
        self.images.drain_ready();
        self.players.drain_all(self.spawn_network);
        for tab in &mut self.tabs {
            tab.playing = self.players.is_tab_playing(tab.id);
        }
        self.hits.clear();
        let area = frame.area();
        self.last_viewport = area;
        frame.render_widget(Block::default().style(self.theme.base()), area);

        let settings = store::settings_snapshot();
        let show_tabs = self.tabs.len() > 1 || settings.always_show_tab_bar;

        let vert = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Length(if show_tabs { 1 } else { 0 }),
                Constraint::Min(5),
                Constraint::Length(1),
            ])
            .split(area);

        let top_area = vert[0];
        let tab_area = vert[1];
        let body_area = vert[2];
        let status_area = vert[3];

        let top_view = TopBarView {
            search_query: &self.search_query,
            search_focused: self.focus == FocusArea::Search,
            can_back: !self.active_tab().history.is_empty(),
            can_forward: !self.active_tab().forward.is_empty(),
            incognito_global: incognito::global_active(),
            incognito_tab: self.active_tab().incognito,
            loading: self.active_tab().is_loading(),
            language_code: settings.app_language.code(),
            sidebar_open: self.sidebar_expanded,
        };
        let search_rect = render_top_bar(frame, top_area, &top_view, &self.theme, &mut self.hits);

        if show_tabs {
            let tab_displays: Vec<TabDisplay<'_>> = self
                .tabs
                .iter()
                .enumerate()
                .map(|(i, tab)| TabDisplay {
                    title: &tab.title,
                    icon: tab.icon(),
                    active: i == self.active_tab,
                    pinned: tab.pinned,
                    incognito: tab.incognito,
                    playing: tab.playing,
                })
                .collect();
            render_tab_bar(frame, tab_area, &tab_displays, &self.theme, &mut self.hits);
        }

        let sidebar_mode = SidebarMode::for_width(area.width, self.sidebar_expanded);
        let sidebar_w = sidebar_mode.width();
        let body_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(sidebar_w), Constraint::Min(20)])
            .split(body_area);

        let subs = if incognito::active() {
            Vec::new()
        } else {
            store::subscriptions()
        };
        let active_downloads = downloads::jobs()
            .lock()
            .iter()
            .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
            .count();
        let active_route = self.active_tab().route.clone();
        let active_incog = self.active_tab().incognito || incognito::global_active();
        if sidebar_w > 0 {
            let sidebar_view = SidebarView {
                mode: sidebar_mode,
                active_route: &active_route,
                focused: self.focus == FocusArea::Sidebar,
                selected_index: self.sidebar_selected,
                favorite_channels: &settings.favorite_channels,
                subscriptions: &subs,
                channel_statuses: &self.channel_statuses,
                active_downloads,
                incognito: active_incog,
            };
            render_sidebar(frame, body_cols[0], &sidebar_view, &self.theme, &mut self.hits);
        }

        let mut embed_rect = self.render_page_body(frame, body_cols[1]);

        let on_watch_or_shorts = matches!(
            self.active_tab().page,
            PageState::Watch(_) | PageState::Shorts(_)
        );
        if !on_watch_or_shorts
            && !self.mini_dismissed
            && settings.miniplayer_on_leave
            && let Some(sess) = self.players.active_session_mut()
            && sess.has_video()
        {
            let mini_embed = render_mini_player(
                frame,
                body_area,
                sess,
                &mut self.images,
                &self.theme,
                &mut self.hits,
            );
            if sess.active_mode == RenderMode::EmbeddedWid {
                embed_rect = mini_embed;
            }
        }

        render_status_bar(
            frame,
            status_area,
            self.images.protocol(),
            self.vim_mode,
            offline::is_network_offline(),
            self.tooltip.as_deref(),
            &self.theme,
            &mut self.hits,
        );

        let overlay_occludes = self.drawer_open
            || (self.show_suggestions && self.focus == FocusArea::Search)
            || self.context_menu.is_some()
            || self.modal.is_some();
        if let Some(sess) = self.players.active_session_mut() {
            let sync_target = if overlay_occludes { None } else { embed_rect };
            sess.sync_embed_bounds(sync_target, area.width, area.height);
        }

        if self.drawer_open {
            let drawer_view = SidebarView {
                mode: SidebarMode::Expanded,
                active_route: &active_route,
                focused: true,
                selected_index: self.sidebar_selected,
                favorite_channels: &settings.favorite_channels,
                subscriptions: &subs,
                channel_statuses: &self.channel_statuses,
                active_downloads,
                incognito: active_incog,
            };
            render_drawer_overlay(frame, body_area, &drawer_view, &self.theme, &mut self.hits);
        }
        if self.show_suggestions && self.focus == FocusArea::Search {
            render_search_suggestions(
                frame,
                search_rect,
                area,
                &self.suggestions,
                self.selected_suggestion,
                &self.theme,
                &mut self.hits,
            );
        }
        if let Some(menu) = &self.context_menu {
            render_context_menu(frame, area, menu, &self.theme, &mut self.hits);
        }
        render_toasts(frame, area, &self.toasts, &self.theme, &mut self.hits);

        if let Some(modal) = &self.modal {
            match modal {
                ModalState::Help { scroll } => render_help_modal(
                    frame,
                    area,
                    &settings.shortcuts,
                    *scroll,
                    &self.theme,
                    &mut self.hits,
                ),
                ModalState::Theme => render_theme_modal(
                    frame,
                    area,
                    &self.theme,
                    self.images.protocol(),
                    self.vim_mode,
                    &mut self.hits,
                ),
                ModalState::Language {
                    selected,
                    quick_input,
                    quick_result,
                    translating,
                } => render_language_modal(
                    frame,
                    area,
                    settings.app_language,
                    *selected,
                    quick_input,
                    quick_result.as_deref(),
                    *translating,
                    &self.theme,
                    &mut self.hits,
                ),
                ModalState::LanCast {
                    addresses,
                    selected_ip,
                    url,
                    qr_text,
                    error,
                } => render_lan_cast_modal(
                    frame,
                    area,
                    addresses,
                    *selected_ip,
                    url.as_deref(),
                    qr_text.as_deref(),
                    error.as_deref(),
                    &self.theme,
                    &mut self.hits,
                ),
                ModalState::FileBrowser(fb) => {
                    render_file_browser(frame, area, fb, &self.theme, &mut self.hits);
                }
            }
        }
    }

    fn render_page_body(&mut self, frame: &mut Frame<'_>, area: Rect) -> Option<Rect> {
        let padded = Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        );
        if padded.width < 12 || padded.height < 4 {
            return None;
        }

        let focused = self.focus == FocusArea::Content && self.modal.is_none();
        let incog = self.active_tab().incognito || incognito::global_active();
        let tab_id = self.active_tab().id;
        let page_snapshot = self.active_tab().page.clone();

        match &page_snapshot {
            PageState::Home(st) => {
                let (cols, vis) = render_home(
                    frame,
                    padded,
                    st,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = cols;
                self.last_visible_rows = vis;
                None
            }
            PageState::Search(st) => {
                let vis = render_search(
                    frame,
                    padded,
                    st,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Subscriptions(st) => {
                let (cols, vis) = render_subscriptions_feed(
                    frame,
                    padded,
                    st,
                    &self.channel_statuses,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = cols;
                self.last_visible_rows = vis;
                None
            }
            PageState::Channels(st) => {
                let vis = render_manage_channels(
                    frame,
                    padded,
                    st,
                    &self.channel_statuses,
                    focused,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Channel(st) => {
                let (cols, vis) = render_channel(
                    frame,
                    padded,
                    st,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = cols;
                self.last_visible_rows = vis;
                None
            }
            PageState::Playlist(st) => {
                let vis = render_playlist(
                    frame,
                    padded,
                    st,
                    focused,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Library(st) => {
                let vis = render_library(
                    frame,
                    padded,
                    st,
                    focused,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::History(st) => {
                let vis = render_history(
                    frame,
                    padded,
                    st,
                    focused,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Watch(st) => {
                let sess = self.players.ensure_session_for_tab(tab_id, incog);
                let out = render_watch_page(
                    frame,
                    padded,
                    st,
                    sess,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = out.side_visible_rows.max(1);
                out.embed_rect
            }
            PageState::Shorts(st) => {
                let sess = self.players.ensure_session_for_tab(tab_id, incog);
                let out = render_shorts_page(
                    frame,
                    padded,
                    st,
                    sess,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = out.comments_visible_rows.max(1);
                out.embed_rect
            }
            PageState::Downloads(st) => {
                let vis = render_downloads_page(frame, padded, st, &self.theme, &mut self.hits);
                self.last_grid_cols = 1;
                self.last_visible_rows = vis.max(1);
                None
            }
            PageState::Offline(st) => {
                let vis = render_offline_page(frame, padded, st, &self.theme, &mut self.hits);
                self.last_grid_cols = 1;
                self.last_visible_rows = vis.max(1);
                None
            }
            PageState::Settings(st) => {
                let vis = render_settings_page(
                    frame,
                    padded,
                    st,
                    self.images.protocol(),
                    self.vim_mode,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis.max(1);
                None
            }
            PageState::Generic => {
                self.render_generic_page(frame, padded, focused, incog);
                None
            }
        }
    }

    fn render_generic_page(
        &mut self,
        frame: &mut Frame<'_>,
        padded: Rect,
        focused: bool,
        incog: bool,
    ) {
        let header = format!("{} {}", self.active_tab().icon(), self.active_tab().title);
        frame.render_widget(
            Paragraph::new(fit_text(&header, padded.width as usize))
                .style(Style::default().fg(self.theme.text).add_modifier(Modifier::BOLD)),
            Rect::new(padded.x, padded.y, padded.width, 1),
        );
        let grid_area = Rect::new(
            padded.x,
            padded.y + 2,
            padded.width,
            padded.height.saturating_sub(2),
        );

        let videos = self.active_tab().videos.clone();
        if self.active_tab().loading && videos.is_empty() {
            frame.render_widget(
                Paragraph::new(format!("◌ {}…", t("Loading")))
                    .style(Style::default().fg(self.theme.link)),
                grid_area,
            );
            return;
        }
        if videos.is_empty() {
            frame.render_widget(
                Paragraph::new(t("No videos to display")).style(self.theme.muted()),
                grid_area,
            );
            return;
        }

        let (cols, vis) = render_video_grid(
            frame,
            grid_area,
            &videos,
            self.active_tab().selected,
            self.active_tab().scroll_row,
            focused,
            incog,
            &mut self.images,
            &self.theme,
            &mut self.hits,
        );
        self.last_grid_cols = cols;
        self.last_visible_rows = vis;
    }
}

fn initial_route(settings: &Settings) -> Route {
    match settings.start_page.as_str() {
        "subscriptions" => Route::Subscriptions,
        "history" => Route::History,
        "library" => Route::Library,
        "offline" => Route::Offline,
        _ => Route::Home,
    }
}

fn fetch_generic_route(route: &Route) -> Result<(Option<String>, Vec<VideoItem>)> {
    match route {
        Route::Shorts(id) => {
            let (vids, _) = innertube::shorts_feed(None, id.as_deref())?;
            Ok((Some("Shorts".to_string()), vids))
        }
        Route::Watch { id, .. } => {
            let wn = innertube::watch_next(id, None)?;
            let mut vids = vec![VideoItem {
                id: id.clone(),
                title: wn.title.clone(),
                channel_name: wn.channel.name.clone(),
                channel_id: Some(wn.channel.id.clone()),
                views_text: Some(wn.views_text.clone()),
                published_text: Some(wn.date_text.clone()),
                thumbnail: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
                ..Default::default()
            }];
            for item in wn.related {
                if let Item::Video(rel) = item {
                    vids.push(rel);
                }
            }
            Ok((Some(wn.title), vids))
        }
        _ => Ok((None, Vec::new())),
    }
}

// ───────────────────────── Terminal Setup, Panic Hook & Event Loop ─────────────────────────

struct TerminalGuard {
    active: bool,
}

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode().context("enable terminal raw mode")?;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )
        .context("enter alternate screen")?;
        Ok(Self { active: true })
    }

    fn suspend(&mut self) {
        if self.active {
            restore_terminal_now();
            self.active = false;
        }
    }

    fn resume(&mut self) -> Result<()> {
        if !self.active {
            enable_raw_mode().context("re-enable raw mode")?;
            let mut stdout = io::stdout();
            execute!(
                stdout,
                EnterAlternateScreen,
                EnableMouseCapture,
                EnableBracketedPaste
            )
            .context("re-enter alternate screen")?;
            self.active = true;
        }
        Ok(())
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.active {
            restore_terminal_now();
            self.active = false;
        }
    }
}

fn restore_terminal_now() {
    let _ = disable_raw_mode();
    let mut stdout = io::stdout();
    let _ = execute!(
        stdout,
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen
    );
    let _ = crossterm::execute!(stdout, crossterm::cursor::Show);
}

fn install_panic_hook() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal_now();
        prev(info);
    }));
}

/// Starts the 0%-idle-CPU event-driven TUI loop.
pub fn run_tui(initial_incognito: bool) -> Result<()> {
    install_panic_hook();
    let (work_tx, work_rx) = unbounded::<WorkResult>();
    let bus_rx = events::subscribe();

    let mut app = TuiApp::new(work_tx, initial_incognito);

    let mut guard = TerminalGuard::enter()?;
    let mut terminal: Terminal<CrosstermBackend<Stdout>> =
        Terminal::new(CrosstermBackend::new(io::stdout())).context("init ratatui terminal")?;
    terminal.clear()?;

    let stop_reader = Arc::new(AtomicBool::new(false));
    let pause_reader = Arc::new(AtomicBool::new(false));
    let (term_tx, term_rx) = unbounded::<TermEvent>();
    spawn_term_reader(term_tx, Arc::clone(&stop_reader), Arc::clone(&pause_reader));

    let mut dirty = true;
    loop {
        if dirty {
            terminal.draw(|frame| app.draw(frame))?;
            dirty = false;
        }

        let control = if let Some(queue) = app.pending_launch.take() {
            LoopControl::LaunchQueue(queue)
        } else if app.should_quit {
            LoopControl::Quit
        } else {
            LoopControl::Continue
        };

        match control {
            LoopControl::Quit => break,
            LoopControl::LaunchQueue(videos) => {
                pause_reader.store(true, Ordering::SeqCst);
                guard.suspend();
                let opts = crate::cli::player::PlayOptions::default();
                let entries: Vec<crate::cli::player::QueueEntry> = videos
                    .into_iter()
                    .map(|video| {
                        if let Some((path, _, offline_vid)) = offline::info_for(&video.id) {
                            crate::cli::player::QueueEntry::LocalFile {
                                path,
                                video: offline_vid,
                            }
                        } else {
                            crate::cli::player::QueueEntry::Online(video)
                        }
                    })
                    .collect();
                if let Err(err) = crate::cli::player::run_queue(entries, opts) {
                    app.push_toast(
                        format!("Playback error: {err}"),
                        Vec::new(),
                        Duration::from_secs(5),
                    );
                }
                guard.resume()?;
                terminal.clear()?;
                pause_reader.store(false, Ordering::SeqCst);
                dirty = true;
                continue;
            }
            LoopControl::Continue => {}
        }

        let wait = app
            .next_deadline()
            .map(|d| d.saturating_duration_since(Instant::now()));

        if let Some(dur) = wait {
            let tick = crossbeam_channel::after(dur);
            select! {
                recv(term_rx) -> msg => {
                    if let Ok(ev) = msg {
                        handle_term_event(&mut app, ev);
                        dirty = true;
                    }
                }
                recv(bus_rx) -> msg => {
                    if let Ok(ev) = msg {
                        app.handle_app_event(ev);
                        dirty = true;
                    }
                }
                recv(work_rx) -> msg => {
                    if let Ok(res) = msg {
                        app.handle_work_result(res);
                        dirty = true;
                    }
                }
                recv(tick) -> _ => {
                    if app.tick_timers(Instant::now()) {
                        dirty = true;
                    }
                }
            }
        } else {
            select! {
                recv(term_rx) -> msg => {
                    if let Ok(ev) = msg {
                        handle_term_event(&mut app, ev);
                        dirty = true;
                    }
                }
                recv(bus_rx) -> msg => {
                    if let Ok(ev) = msg {
                        app.handle_app_event(ev);
                        dirty = true;
                    }
                }
                recv(work_rx) -> msg => {
                    if let Ok(res) = msg {
                        app.handle_work_result(res);
                        dirty = true;
                    }
                }
            }
        }

        while let Ok(ev) = term_rx.try_recv() {
            handle_term_event(&mut app, ev);
            dirty = true;
        }
        while let Ok(ev) = bus_rx.try_recv() {
            app.handle_app_event(ev);
            dirty = true;
        }
        while let Ok(res) = work_rx.try_recv() {
            app.handle_work_result(res);
            dirty = true;
        }
        if app.tick_timers(Instant::now()) {
            dirty = true;
        }
    }

    stop_reader.store(true, Ordering::SeqCst);
    app.players.shutdown_all();
    app.save_pinned_tabs();
    drop(guard);
    Ok(())
}

fn handle_term_event(app: &mut TuiApp, ev: TermEvent) {
    match ev {
        TermEvent::Key(k) => app.handle_key(k),
        TermEvent::Mouse(m) => app.handle_mouse(m),
        TermEvent::Paste(text) => app.handle_paste(text),
        TermEvent::Resize(_, _) | TermEvent::FocusGained | TermEvent::FocusLost => {}
    }
}

fn spawn_term_reader(
    tx: Sender<TermEvent>,
    stop: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("tui-input".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if pause.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                match event::poll(Duration::from_millis(250)) {
                    Ok(true) => {
                        if pause.load(Ordering::Relaxed) {
                            continue;
                        }
                        if let Ok(ev) = event::read()
                            && tx.send(ev).is_err()
                        {
                            break;
                        }
                    }
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api::types::{ChannelItem, ChannelTab, SortChip};
    use image::{DynamicImage, Rgb, RgbImage};
    use ratatui::backend::TestBackend;

    fn sample_video(id: &str, title: &str) -> VideoItem {
        VideoItem {
            id: id.into(),
            title: title.into(),
            channel_name: "Rustacean Channel".into(),
            channel_id: Some("UC1234567890123456789012".into()),
            views_text: Some("120K views".into()),
            published_text: Some("2 days ago".into()),
            duration_text: Some("14:20".into()),
            thumbnail: format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
            ..Default::default()
        }
    }

    #[test]
    fn background_tabs_preserve_opening_order_and_pin_incognito_behavior() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        app.tabs = vec![TabState::new(1, Route::Home, false, false)];
        app.active_tab = 0;
        app.next_tab_id = 2;

        app.open_tab(
            Route::Watch { id: "v1".into(), playlist: None, start: None },
            false,
            false,
        );
        app.open_tab(
            Route::Watch { id: "v2".into(), playlist: None, start: None },
            false,
            false,
        );
        app.open_tab(
            Route::Watch { id: "v3".into(), playlist: None, start: None },
            false,
            false,
        );
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs.len(), 4);
        assert!(matches!(&app.tabs[1].route, Route::Watch { id, .. } if id == "v1"));
        assert!(matches!(&app.tabs[2].route, Route::Watch { id, .. } if id == "v2"));
        assert!(matches!(&app.tabs[3].route, Route::Watch { id, .. } if id == "v3"));

        app.toggle_pin_tab(2);
        assert!(app.tabs[0].pinned);
        assert!(matches!(&app.tabs[0].route, Route::Watch { id, .. } if id == "v2"));

        let before = app.tabs.len();
        app.close_tab(0);
        assert_eq!(app.tabs.len(), before);

        app.open_tab(Route::Home, true, true);
        assert!(app.active_tab().incognito);
    }

    #[test]
    fn search_suggestions_merge_deduplicate_and_route_pasted_urls() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        app.focus_search();
        app.update_search_input("rust tui".into());
        let serial = app.suggestion_serial;
        app.merge_remote_suggestions(
            serial,
            "rust tui",
            vec![
                "rust tui ratatui".into(),
                "rust tui tutorial".into(),
                "RUST TUI RATATUI".into(),
            ],
        );
        assert!(app.show_suggestions);
        assert_eq!(
            app.suggestions
                .iter()
                .filter(|s| s.text.eq_ignore_ascii_case("rust tui ratatui"))
                .count(),
            1
        );

        app.search_query.clear();
        app.handle_paste("https://youtu.be/dQw4w9WgXcQ?t=42".into());
        app.submit_search();
        assert!(matches!(
            &app.active_tab().route,
            Route::Watch { id, start: Some(42.0), .. } if id == "dQw4w9WgXcQ"
        ));
    }

    #[test]
    fn renders_full_tui_shell_across_responsive_widths_with_sextant_thumbnails() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let v1 = sample_video("abc12345678", "Làm chủ Rust TUI trong 15 phút");
        let v2 = sample_video("def12345678", "Alacritty Sextant 2x3 TrueColor Demo");
        app.images.insert_decoded(
            v1.thumbnail.clone(),
            DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([20, 180, 120]))),
        );
        app.images.insert_decoded(
            v2.thumbnail.clone(),
            DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([40, 120, 240]))),
        );
        if let PageState::Home(st) = &mut app.active_tab_mut().page {
            st.set_items(vec![Item::Video(v1), Item::Video(v2)], Some("next-tok".into()));
        }
        app.open_tab(Route::Search("ratatui".into()), false, true);

        for (w, h, drawer) in [(130, 36, false), (95, 28, false), (70, 24, true)] {
            app.drawer_open = drawer;
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|f| app.draw(f)).unwrap();
            let buf = terminal.backend().buffer();
            assert_eq!(buf.area.width, w);
            assert_eq!(buf.area.height, h);
        }

        app.drawer_open = false;
        app.open_video_context_menu(0, 40, 12);
        app.push_toast(
            "Test actionable toast".into(),
            vec![ToastAction {
                label: "Undo".into(),
                kind: ToastActionKind::Custom("undo_hide:abc12345678".into()),
            }],
            Duration::from_secs(5),
        );
        let mut terminal = Terminal::new(TestBackend::new(120, 34)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();

        app.context_menu = None;
        for modal in [
            ModalState::Help { scroll: 0 },
            ModalState::Theme,
            ModalState::Language {
                selected: 6,
                quick_input: "Hello".into(),
                quick_result: Some("Xin chào".into()),
                translating: false,
            },
        ] {
            app.modal = Some(modal);
            terminal.draw(|f| app.draw(f)).unwrap();
        }
    }

    #[test]
    fn mouse_hover_tooltip_and_theme_language_switching_work() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(95, 28)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();

        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: 2,
            row: 2,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.tooltip.is_some());

        let orig = store::settings_snapshot();
        let start_mode = app.theme.mode;
        app.cycle_theme();
        assert_ne!(app.theme.mode, start_mode);
        let start_accent = app.theme.accent_hex;
        app.cycle_accent();
        assert_ne!(app.theme.accent_hex, start_accent);

        for &(lang, _) in AppLanguage::OPTIONS {
            app.set_language(lang);
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        store::update_settings(|s| {
            s.theme = orig.theme.clone();
            s.accent = orig.accent;
            s.app_language = orig.app_language;
        });
    }

    #[test]
    fn renders_all_phase4_pages_cleanly_in_test_backend() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(130, 36)).unwrap();

        // 1. SearchPage with full filter bar open + mixed video/channel/playlist results
        app.navigate(Route::Search("rust".into()));
        if let PageState::Search(st) = &mut app.active_tab_mut().page {
            st.show_filters = true;
            st.apply_filter(SearchFilterAction::ToggleFourK);
            st.apply_filter(SearchFilterAction::ToggleHdr);
            st.set_results(
                vec![
                    Item::Video(sample_video("vid00000001", "Rust 4K HDR Showcase")),
                    Item::Channel(ChannelItem {
                        id: "UC1234567890123456789012".into(),
                        name: "Rustacean".into(),
                        handle: Some("@rustacean".into()),
                        subscribers_text: Some("450K subscribers".into()),
                        ..Default::default()
                    }),
                    Item::Playlist(PlaylistItem {
                        id: "PL0001".into(),
                        title: "Systems Rust Series".into(),
                        video_count_text: Some("18 videos".into()),
                        ..Default::default()
                    }),
                ],
                Some("cont-token".into()),
            );
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 2. Subscriptions Feed + Manage Channels (Live, Upcoming, Inactive, Dead tabs)
        app.navigate(Route::Subscriptions);
        if let PageState::Subscriptions(st) = &mut app.active_tab_mut().page {
            st.videos = vec![sample_video("sub00000001", "New Sub Upload")];
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        app.navigate(Route::Channels);
        for &tab in ChannelFilterTab::ALL {
            app.handle_subs_action(SubsAction::SetChannelTab(tab));
            terminal.draw(|f| app.draw(f)).unwrap();
        }

        // 3. ChannelPage with header, tabs, Live/Upcoming special tabs, sort chips & search
        app.navigate(Route::Channel("UC1234567890123456789012".into()));
        if let PageState::Channel(st) = &mut app.active_tab_mut().page {
            st.info = Some(ChannelItem {
                id: "UC1234567890123456789012".into(),
                name: "Rustacean".into(),
                handle: Some("@rustacean".into()),
                subscribers_text: Some("450K".into()),
                description: Some("Systems programming in Rust.".into()),
                ..Default::default()
            });
            st.tabs = vec![
                ChannelTab { title: "Videos".into(), kind: "videos".into(), params: None, selected: true },
                ChannelTab { title: "Shorts".into(), kind: "shorts".into(), params: None, selected: false },
            ];
            st.sort_chips = vec![
                SortChip { title: "Latest".into(), token: "t1".into(), selected: true },
                SortChip { title: "Popular".into(), token: "t2".into(), selected: false },
            ];
            st.items = vec![Item::Video(sample_video("ch000000001", "Channel Video"))];
            st.live_videos = vec![sample_video("live0000001", "Live Coding Rust")];
            st.upcoming_videos = vec![sample_video("up000000001", "Upcoming Rust 2026")];
            st.about_open = true;
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 4. PlaylistPage (filter + sort + Play All / Shuffle)
        app.navigate(Route::Playlist("PLtest123".into()));
        if let PageState::Playlist(st) = &mut app.active_tab_mut().page {
            st.title = "Rust Favorites".into();
            st.videos = vec![
                sample_video("pl000000001", "First Episode"),
                sample_video("pl000000002", "Second Episode"),
            ];
            st.sort = 1;
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 5. Library ("You") & 3-tab History (Account / Device / Searches)
        app.navigate(Route::Library);
        terminal.draw(|f| app.draw(f)).unwrap();

        app.navigate(Route::History);
        for htab in [HistoryTab::Account, HistoryTab::Device, HistoryTab::Searches] {
            app.handle_history_action(HistoryAction::SetTab(htab));
            terminal.draw(|f| app.draw(f)).unwrap();
        }
    }

    #[test]
    fn renders_watch_page_across_all_4_modes_stats_and_miniplayer() {
        use crate::core::api::types::{Chapter, WatchInfo};
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(130, 36)).unwrap();

        let v1 = sample_video("watch000001", "4K60 Rust Video Player Demo");
        let v2 = sample_video("watch000002", "Next Queued Track");
        app.open_video(v1.clone(), false, false);

        if let Some(sess) = app.players.active_session_mut() {
            sess.duration = 600.0;
            sess.time = 125.0;
            sess.enqueue(v2);
            sess.watch_info = Some(WatchInfo {
                id: v1.id.clone(),
                title: v1.title.clone(),
                views_text: "120K views".into(),
                date_text: "Today".into(),
                description: "Line 1\nLine 2\nLine 3\nLine 4".into(),
                chapters: vec![
                    Chapter { title: "Intro".into(), start: 0.0, thumbnail: None },
                    Chapter { title: "Deep Dive".into(), start: 120.0, thumbnail: None },
                ],
                heatmap: vec![(0.0, 200.0, 0.2), (200.0, 200.0, 0.9), (400.0, 200.0, 0.5)],
                ..Default::default()
            });
            sess.show_stats = true;
            sess.refresh_stats();
        }

        // Render across all 4 display modes
        for mode in RenderMode::MANUAL_MODES {
            if let Some(sess) = app.players.active_session_mut() {
                sess.active_mode = *mode;
            }
            terminal.draw(|f| app.draw(f)).unwrap();
        }

        // Render side panel tabs (Queue, Chapters, UpNext, Details)
        for tab in [
            WatchSideTab::Queue,
            WatchSideTab::Chapters,
            WatchSideTab::UpNext,
            WatchSideTab::Details,
        ] {
            app.handle_watch_action(WatchAction::SetSideTab(tab));
            terminal.draw(|f| app.draw(f)).unwrap();
        }

        // Auto-scroll Mini-Player on WatchPage
        app.handle_watch_action(WatchAction::ScrollDown);
        terminal.draw(|f| app.draw(f)).unwrap();

        // Leave-to-Mini-Player on HomePage
        app.navigate(Route::Home);
        terminal.draw(|f| app.draw(f)).unwrap();
    }

    #[test]
    fn renders_phase6_bilingual_subs_comments_live_chat_premiere_shorts_shazam_and_cast() {
        use crate::core::api::types::{
            ChatMessage, ChatRole, Comment, MusicTrack, UpcomingSlate, WatchInfo,
        };
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(136, 38)).unwrap();

        let v = sample_video("p6demo00001", "Rust Systems Live & Music");
        app.open_video(v.clone(), false, false);

        store::update_settings(|s| {
            s.sub_translate = true;
            s.sub_bilingual = true;
            s.chat_bilingual = true;
        });

        if let Some(sess) = app.players.active_session_mut() {
            sess.active_mode = RenderMode::InlineTerminal;
            sess.captions_enabled = true;
            sess.sub_text = "Memory safety without garbage collection".into();
            sess.sub_translated = "An toàn bộ nhớ không cần bộ thu gom rác".into();
            sess.is_live = true;
            sess.live_viewers = Some("18.4K watching".into());
            sess.dislike_count = Some(42);
            sess.shazam_result = Some(MusicTrack {
                title: "Ferris Groove".into(),
                artist: "Rustaceans".into(),
                album: Some("Edition 2024".into()),
                thumbnail: None,
                video_id: Some("song0000001".into()),
            });
            sess.watch_info = Some(WatchInfo {
                id: v.id.clone(),
                title: v.title.clone(),
                views_text: "18K watching".into(),
                date_text: "Live".into(),
                likes_text: Some("2.1K".into()),
                description: "Intro 0:00\nRust 4:10\nDocs https://rust-lang.org".into(),
                live_chat: Some(("top_tok".into(), "all_tok".into())),
                music_tracks: vec![MusicTrack {
                    title: "Crab Rave".into(),
                    artist: "Noisestorm".into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }

        if let PageState::Watch(st) = &mut app.active_tab_mut().page {
            st.hydrated_watch_id = Some(v.id.clone());
            for i in 0..1200 {
                st.comments.items.push(Comment {
                    id: format!("cm_{i}"),
                    author: format!("@dev_{i}"),
                    text: format!("04:10 awesome explanation #{i}!"),
                    published: "2h ago".into(),
                    likes: "94".into(),
                    ..Default::default()
                });
            }
            st.comments
                .translations
                .insert("cm_0".into(), "04:10 giải thích cực dễ hiểu #0!".into());
            st.live_chat
                .reset_for_video(v.id.clone(), Some(("top_tok".into(), "all_tok".into())));
            st.live_chat.push_batch(
                vec![
                    ChatMessage {
                        id: "m1".into(),
                        author: "alex".into(),
                        text: "Great stream!".into(),
                        role: ChatRole::Moderator,
                        ..Default::default()
                    },
                    ChatMessage {
                        id: "m2".into(),
                        author: "yuki".into(),
                        text: "すごい！".into(),
                        paid: Some("$5.00".into()),
                        role: ChatRole::Member,
                        ..Default::default()
                    },
                ],
                Some("next_tok".into()),
                5000,
            );
            st.live_chat
                .translations
                .insert("m1".into(), "Tuyệt vời quá!".into());
        }

        // Render WatchPage across LiveChat, Comments (Top & Timed), Music (Content ID + Shazam), and Details
        for side in [
            WatchSideTab::LiveChat,
            WatchSideTab::Comments,
            WatchSideTab::Music,
            WatchSideTab::Details,
        ] {
            app.handle_watch_action(WatchAction::SetSideTab(side));
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        app.handle_comment_action(CommentAction::SetSort(CommentSort::Timed));
        terminal.draw(|f| app.draw(f)).unwrap();

        // Render Premiere Waiting Room slate
        if let Some(sess) = app.players.active_session_mut() {
            sess.upcoming_slate = Some(UpcomingSlate {
                start_time: Some(crate::core::api::json::now() + 7200),
                main_text: Some("Premieres in 2 hours".into()),
                subtitle_text: Some("Today at 8:00 PM".into()),
                thumbnail: String::new(),
                is_premiere: true,
            });
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // Render LAN Cast QR modal
        app.modal = Some(ModalState::LanCast {
            addresses: vec![std::net::Ipv4Addr::new(192, 168, 1, 50)],
            selected_ip: 0,
            url: Some("http://192.168.1.50:54321/deadbeef".into()),
            qr_text: crate::cli::output::render_qr_unicode("http://192.168.1.50:54321/deadbeef").ok(),
            error: None,
        });
        terminal.draw(|f| app.draw(f)).unwrap();
        app.modal = None;

        // Render Quick Translate 🌐 modal
        app.handle_mouse_click(
            MouseButton::Left,
            KeyModifiers::NONE,
            0,
            0,
            Some(HitAction::OpenTranslateMenu),
        );
        terminal.draw(|f| app.draw(f)).unwrap();
        app.modal = None;

        // Render vertical ShortsPage with channel context + side comments
        app.navigate(Route::Shorts(Some("sh000000001".into())));
        if let PageState::Shorts(sh) = &mut app.active_tab_mut().page {
            *sh = ShortsState::with_channel_context(
                "RustChannel".into(),
                vec![
                    sample_video("sh000000001", "Vertical Rust Short #1"),
                    sample_video("sh000000002", "Vertical Rust Short #2"),
                ],
                0,
            );
            sh.comments_open = true;
            sh.comments.items.push(Comment {
                id: "sc1".into(),
                author: "@ferris".into(),
                text: "Nice Short!".into(),
                ..Default::default()
            });
        }
        terminal.draw(|f| app.draw(f)).unwrap();
    }

    #[test]
    fn renders_phase7_downloads_offline_bar_donut_8section_settings_and_file_browser() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(136, 38)).unwrap();

        // 1. Downloads page (tools, multi-audio langs, transcripts, queue)
        app.navigate(Route::Downloads);
        app.handle_downloads_action(DownloadsAction::CycleFormat);
        app.handle_downloads_action(DownloadsAction::CycleCodec);
        app.handle_downloads_action(DownloadsAction::CycleAudioKbps);
        terminal.draw(|f| app.draw(f)).unwrap();

        // 2. Offline Library page (Bar + Donut disk charts + Warn/Lock thresholds)
        app.navigate(Route::Offline);
        app.handle_offline_action(OfflineAction::CycleQuality);
        terminal.draw(|f| app.draw(f)).unwrap();

        // 3. Settings page across all 8 sections + live search + 51-shortcut recorder
        app.navigate(Route::Settings);
        for &sec in SettingsSection::ALL {
            app.handle_settings_action(SettingsAction::SelectSection(sec));
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        if let PageState::Settings(st) = &mut app.active_tab_mut().page {
            st.search_query = "proxy".into();
        }
        terminal.draw(|f| app.draw(f)).unwrap();
        if let PageState::Settings(st) = &mut app.active_tab_mut().page {
            st.search_query.clear();
            st.section = SettingsSection::Shortcuts;
            st.recording_shortcut = Some(Action::PlayPause);
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 4. TUI File & Directory Browser modal
        app.open_file_browser(FileBrowserPurpose::ImportBackupOrData);
        terminal.draw(|f| app.draw(f)).unwrap();
        app.modal = None;
    }
}
