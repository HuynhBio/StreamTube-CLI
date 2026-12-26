//! Central EventBus decoupled from any GUI framework.
//!
//! Background workers (downloads, offline library, LAN Cast, media controls,
//! libmpv event thread, network monitor) emit [`AppEvent`]s onto the bus;
//! the CLI or TUI event loop subscribes and reacts without needing GPUI `cx`.
use crate::core::api::types::VideoItem;
use crate::core::player::mpv::MpvEvent;
use crate::core::route::Route;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use std::sync::OnceLock;
use std::time::Duration;

/// Actionable button attached to a notification toast.
#[derive(Clone, Debug, PartialEq)]
pub enum ToastActionKind {
    FetchYtDlp,
    FetchFfmpeg,
    Download360p(Box<VideoItem>),
    Custom(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToastAction {
    pub label: String,
    pub kind: ToastActionKind,
}

/// System media key / MPRIS / Windows SMTC command delivered to the active player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    /// Seek to an absolute timestamp in seconds.
    Seek(f64),
    /// Seek by a relative delta in seconds.
    SeekBy(f64),
    /// Focus / raise the application.
    Raise,
}

/// High-level events broadcast from `src/core/` to CLI / TUI consumers.
#[derive(Clone, Debug)]
pub enum AppEvent {
    /// Request a UI redraw.
    Redraw,
    /// Notification toast with optional interactive actions.
    Toast {
        message: String,
        actions: Vec<ToastAction>,
        duration: Duration,
    },
    /// Navigate to a route (e.g. from LAN Cast or single-instance link handoff).
    Navigate(Route),
    /// Download queue or job progress changed.
    DownloadsChanged,
    /// Download requested before the user chose a download directory.
    NeedDownloadDir {
        pending_count: usize,
    },
    /// Offline library state or progress changed.
    OfflineChanged,
    /// Network connectivity changed (detected by background probe).
    NetworkStatusChanged {
        offline: bool,
    },
    /// Media control button pressed via OS (SMTC / MPRIS).
    MediaCommand(MediaCommand),
    /// Raw libmpv event forwarded for a player instance.
    Mpv {
        player_id: u64,
        event: MpvEvent,
    },
}

/// Thread-safe multi-subscriber event bus backed by `crossbeam-channel`.
#[derive(Default)]
pub struct EventBus {
    subscribers: Mutex<Vec<Sender<AppEvent>>>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new receiver that will receive all subsequent events.
    pub fn subscribe(&self) -> Receiver<AppEvent> {
        let (tx, rx) = unbounded();
        self.subscribers.lock().push(tx);
        rx
    }

    /// Broadcasts `event` to all connected subscribers, pruning disconnected ones.
    pub fn emit(&self, event: AppEvent) {
        let mut subs = self.subscribers.lock();
        if subs.is_empty() {
            return;
        }
        subs.retain(|tx| tx.send(event.clone()).is_ok());
    }

    /// Number of currently active subscribers.
    pub fn subscriber_count(&self) -> usize {
        self.subscribers.lock().len()
    }
}

/// Global application event bus.
pub fn bus() -> &'static EventBus {
    static BUS: OnceLock<EventBus> = OnceLock::new();
    BUS.get_or_init(EventBus::new)
}

/// Subscribes to the global [`EventBus`].
pub fn subscribe() -> Receiver<AppEvent> {
    bus().subscribe()
}

/// Emits an [`AppEvent`] on the global [`EventBus`].
pub fn emit(event: AppEvent) {
    bus().emit(event);
}

/// Emits a [`AppEvent::Redraw`] signal.
pub fn request_redraw() {
    emit(AppEvent::Redraw);
}

/// Emits a plain 4-second toast message.
pub fn toast(message: impl Into<String>) {
    toast_with_actions_for(message, Vec::new(), Duration::from_secs(4));
}

/// Emits a 4-second toast message with interactive actions.
pub fn toast_with_actions(message: impl Into<String>, actions: Vec<ToastAction>) {
    toast_with_actions_for(message, actions, Duration::from_secs(4));
}

/// Emits a toast message with custom lifetime and actions.
pub fn toast_with_actions_for(
    message: impl Into<String>,
    actions: Vec<ToastAction>,
    duration: Duration,
) {
    emit(AppEvent::Toast {
        message: message.into(),
        actions,
        duration,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_bus_broadcasts_and_prunes_dropped_subscribers() {
        let local = EventBus::new();
        let rx1 = local.subscribe();
        let rx2 = local.subscribe();
        assert_eq!(local.subscriber_count(), 2);

        local.emit(AppEvent::Redraw);
        assert!(matches!(rx1.try_recv(), Ok(AppEvent::Redraw)));
        assert!(matches!(rx2.try_recv(), Ok(AppEvent::Redraw)));

        drop(rx1);
        local.emit(AppEvent::NetworkStatusChanged { offline: true });
        assert_eq!(local.subscriber_count(), 1);
        assert!(matches!(
            rx2.try_recv(),
            Ok(AppEvent::NetworkStatusChanged { offline: true })
        ));
    }
}

