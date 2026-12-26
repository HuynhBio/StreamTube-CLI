//! TUI content browsing pages with 1:1 Desktop feature parity:
//! - [`home`]: Home / Recently uploaded / Explore chips + local recommendations + deduplication
//! - [`search`]: Full YouTube search filter bar (Sort, Date, Type, Duration, HD, 4K, HDR, Live, Subtitles, CC)
//! - [`subscriptions`]: Subscriptions Feed + Manage Channels (Pinned Favorites, Live, Upcoming countdown, Inactive, Dead bulk cleanup)
//! - [`channel`]: Channel page (banner, tabs + Live/Upcoming, sort chips, in-channel search, subscribe & pin)
//! - [`playlist`]: Remote & local playlists (filter, 5 sorts, Play all, Shuffle, Download all, Save offline, reorder)
//! - [`library`]: Library ("You") & 3-tab History (Account / Device / Searches with filter, delete & clear)
pub mod channel;
pub mod comments;
pub mod downloads;
pub mod home;
pub mod library;
pub mod offline;
pub mod playlist;
pub mod search;
pub mod settings;
pub mod shorts;
pub mod subscriptions;
pub mod watch;

use crate::core::route::Route;

/// Concrete per-tab page state corresponding to a [`Route`].
#[derive(Clone, Debug)]
pub enum PageState {
    Home(home::HomeState),
    Search(search::SearchState),
    Subscriptions(subscriptions::SubscriptionsState),
    Channels(subscriptions::ChannelsState),
    Channel(channel::ChannelState),
    Playlist(playlist::PlaylistState),
    Library(library::LibraryState),
    History(library::HistoryState),
    Watch(Box<watch::WatchState>),
    Shorts(Box<shorts::ShortsState>),
    Downloads(downloads::DownloadsState),
    Offline(offline::OfflineState),
    Settings(Box<settings::SettingsState>),
    Generic,
}

impl PageState {
    pub fn for_route(route: &Route) -> Self {
        match route {
            Route::Home => Self::Home(home::HomeState::new(home::HomeChip::All)),
            Route::Explore(idx) => Self::Home(home::HomeState::new(home::HomeChip::Explore(*idx))),
            Route::Search(q) => Self::Search(search::SearchState::new(q.clone())),
            Route::Subscriptions => Self::Subscriptions(subscriptions::SubscriptionsState::new()),
            Route::Channels => {
                Self::Channels(subscriptions::ChannelsState::new(subscriptions::ChannelFilterTab::All))
            }
            Route::Channel(id) => Self::Channel(channel::ChannelState::new(id.clone())),
            Route::Playlist(id) => Self::Playlist(playlist::PlaylistState::remote(id.clone())),
            Route::LocalPlaylist(id) => Self::Playlist(playlist::PlaylistState::local(*id)),
            Route::Library => Self::Library(library::LibraryState::new()),
            Route::History => Self::History(library::HistoryState::new()),
            Route::Watch { id, .. } => Self::Watch(Box::new(watch::WatchState::new(id.clone()))),
            Route::Shorts(id) => Self::Shorts(Box::new(shorts::ShortsState::new(id.clone()))),
            Route::Downloads => Self::Downloads(downloads::DownloadsState::default()),
            Route::Offline => Self::Offline(offline::OfflineState::default()),
            Route::Settings => Self::Settings(Box::default()),
        }
    }
}

