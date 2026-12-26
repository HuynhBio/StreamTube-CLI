//! Reusable ratatui widgets for the StreamTube TUI shell:
//! - [`chrome`]: Responsive top bar, search suggestions dropdown, multi-tab bar,
//!   collapsible/drawer sidebar, and bottom status bar.
//! - [`video_card`]: Responsive thumbnail grid cards with Sextant/Kitty/Sixel artwork,
//!   watched progress bars, AI/LIVE/Offline badges, and mouse hitboxes.
//! - [`overlays`]: Right-click context menu, actionable toast stack, language/translate
//!   switcher, theme/accent/protocol picker, and 51-shortcut help modal.
pub mod chrome;
pub mod file_browser;
pub mod overlays;
pub mod video_card;

use crate::core::route::Route;
use crate::tui::pages::channel::ChannelAction;
use crate::tui::pages::comments::CommentAction;
use crate::tui::pages::downloads::DownloadsAction;
use crate::tui::pages::library::{HistoryAction, LibraryAction};
use crate::tui::pages::offline::OfflineAction;
use crate::tui::pages::playlist::PlaylistAction;
use crate::tui::pages::search::SearchFilterAction;
use crate::tui::pages::settings::SettingsAction;
use crate::tui::pages::shorts::ShortsAction;
use crate::tui::pages::subscriptions::SubsAction;
use crate::tui::pages::watch::WatchAction;
use crate::tui::widgets::file_browser::FileBrowserAction;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Block;

/// Interactive UI target recorded during layout/rendering for mouse hit testing.
#[derive(Clone, Debug, PartialEq)]
pub enum HitAction {
    ToggleSidebar,
    NavBack,
    NavForward,
    Refresh,
    BrandHome,
    FocusSearch,
    ClearSearch,
    PickSuggestion(usize),
    OpenTranslateMenu,
    OpenThemeMenu,
    NewTab,
    ToggleIncognito,
    OpenSettings,
    ToggleHelp,
    CycleImageProtocol,
    SelectTab(usize),
    CloseTab(usize),
    SidebarRoute(Route),
    ExploreChip(usize),
    OpenCard(usize),
    LoadMore,
    SearchFilter(SearchFilterAction),
    Subs(SubsAction),
    Channel(ChannelAction),
    Playlist(PlaylistAction),
    Library(LibraryAction),
    History(HistoryAction),
    Watch(WatchAction),
    Comment(CommentAction),
    Shorts(ShortsAction),
    Downloads(DownloadsAction),
    Offline(OfflineAction),
    Settings(SettingsAction),
    FileBrowser(FileBrowserAction),
    ContextMenuItem(usize),
    ToastAction { toast_id: u64, action_idx: usize },
    DismissToast(u64),
    CloseModal,
    SelectLanguage(usize),
    ToggleSubTranslate,
    ToggleSubBilingual,
    CycleSubTranslateLang,
    CycleSubTranslateEngine,
    ToggleChatBilingual,
    CycleChatTranslateLang,
    CycleGeneralTranslateLang,
    CycleGeneralTranslateEngine,
    OpenLanCastModal,
    LanCastSelectIp(usize),
    LanCastToggle,
    LanCastCopyUrl,
    SelectThemeMode(usize),
    SelectAccent(usize),
    SelectImageProtocol(usize),
    ToggleVimMode,
}

/// Ordered list of mouse hit regions collected during each rendered frame.
/// Checked in reverse order so topmost overlays capture clicks first.
#[derive(Default)]
pub struct HitMap {
    entries: Vec<(Rect, HitAction)>,
}

impl HitMap {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn push(&mut self, rect: Rect, action: HitAction) {
        if rect.width > 0 && rect.height > 0 {
            self.entries.push((rect, action));
        }
    }

    pub fn hit_test(&self, col: u16, row: u16) -> Option<&HitAction> {
        self.entries
            .iter()
            .rev()
            .find(|(rect, _)| {
                col >= rect.x
                    && col < rect.x.saturating_add(rect.width)
                    && row >= rect.y
                    && row < rect.y.saturating_add(rect.height)
            })
            .map(|(_, action)| action)
    }
}

/// Computes a centered rectangle of `(width, height)` clamped to `bounds`.
pub fn centered_rect(width: u16, height: u16, bounds: Rect) -> Rect {
    let w = width.min(bounds.width);
    let h = height.min(bounds.height);
    let x = bounds.x + (bounds.width.saturating_sub(w)) / 2;
    let y = bounds.y + (bounds.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

/// Anchors a popup of `(width, height)` near `(x, y)`, flipping/clamping cleanly inside `bounds`.
pub fn clamped_popup_rect(x: u16, y: u16, width: u16, height: u16, bounds: Rect) -> Rect {
    let w = width.min(bounds.width);
    let h = height.min(bounds.height);
    let max_x = bounds.x + bounds.width.saturating_sub(w);
    let max_y = bounds.y + bounds.height.saturating_sub(h);
    let px = if x <= max_x {
        x.max(bounds.x)
    } else {
        x.saturating_sub(w).clamp(bounds.x, max_x)
    };
    let py = if y <= max_y {
        y.max(bounds.y)
    } else {
        y.saturating_sub(h).clamp(bounds.y, max_y)
    };
    Rect::new(px, py, w, h)
}

/// Paints a dimmed backdrop scrim behind drawer/modal overlays.
pub fn render_scrim(frame: &mut Frame<'_>, area: Rect, style: Style) {
    frame.render_widget(Block::default().style(style), area);
}

