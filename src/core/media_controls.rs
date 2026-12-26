//! Windows System Media Transport Controls (SMTC) integration decoupled from GPUI.
//! Uses `GetConsoleWindow()` (or a provided `HWND`) and routes hardware media keys
//! onto the central `EventBus` as `AppEvent::MediaCommand`.
#![cfg(windows)]

use crate::core::media_session::{Command, Snapshot, State};
use crate::events::{AppEvent, emit};
use parking_lot::Mutex;
use std::sync::OnceLock;
use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Console::GetConsoleWindow;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, factory};

struct SmtcState {
    transport: SystemMediaTransportControls,
    token: i64,
    video: Option<(String, String)>,
    playback: Option<(MediaPlaybackStatus, bool, bool)>,
}

// SAFETY: WinRT SMTC COM pointer is agile / marshaled through WinRT interop.
unsafe impl Send for SmtcState {}

fn state() -> &'static Mutex<Option<SmtcState>> {
    static STATE: OnceLock<Mutex<Option<SmtcState>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

/// Initializes Windows SMTC attached to `hwnd` (or `GetConsoleWindow()` if `None`).
pub fn init(hwnd: Option<isize>) -> bool {
    let mut slot = state().lock();
    if slot.is_some() {
        return true;
    }
    let target = match hwnd {
        Some(h) if h != 0 => HWND(h as *mut _),
        _ => {
            // SAFETY: Win32 query returning the console HWND (may be null in headless processes).
            let c = unsafe { GetConsoleWindow() };
            if c.0.is_null() {
                return false;
            }
            c
        }
    };
    let Ok(interop) =
        factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()
    else {
        return false;
    };
    // SAFETY: `target` is a valid top-level console/application window handle.
    let Ok(transport) =
        (unsafe { interop.GetForWindow::<SystemMediaTransportControls>(target) })
    else {
        return false;
    };
    let handler = TypedEventHandler::<
        SystemMediaTransportControls,
        SystemMediaTransportControlsButtonPressedEventArgs,
    >::new(move |_, event| {
        if let Some(event) = event.as_ref()
            && let Ok(button) = event.Button()
        {
            let cmd = match button {
                Button::Play => Some(Command::Play),
                Button::Pause => Some(Command::Pause),
                Button::Stop => Some(Command::Stop),
                Button::Next => Some(Command::Next),
                Button::Previous => Some(Command::Previous),
                _ => None,
            };
            if let Some(cmd) = cmd {
                emit(AppEvent::MediaCommand(cmd));
            }
        }
        Ok(())
    });
    let Ok(token) = transport.ButtonPressed(&handler) else {
        return false;
    };
    *slot = Some(SmtcState {
        transport,
        token,
        video: None,
        playback: None,
    });
    true
}

/// Publishes the active player's metadata & playback status to Windows SMTC.
pub fn update(snapshot: Option<&Snapshot>) {
    let mut slot = state().lock();
    let Some(s) = slot.as_mut() else {
        return;
    };
    let _ = apply_update(s, snapshot);
}

fn apply_update(s: &mut SmtcState, snapshot: Option<&Snapshot>) -> windows::core::Result<()> {
    let video = snapshot.map(|sn| {
        if sn.incognito {
            ("Stream Tube", "")
        } else {
            (sn.title.as_str(), sn.channel.as_str())
        }
    });
    let previous = s
        .video
        .as_ref()
        .map(|(title, artist)| (title.as_str(), artist.as_str()));
    if video != previous {
        let display = s.transport.DisplayUpdater()?;
        if let Some((title, channel)) = video {
            display.SetType(MediaPlaybackType::Video)?;
            let properties = display.VideoProperties()?;
            properties.SetTitle(&HSTRING::from(title))?;
            properties.SetSubtitle(&HSTRING::from(channel))?;
            display.Update()?;
        } else {
            display.ClearAll()?;
        }
        s.video = video.map(|(t, c)| (t.to_owned(), c.to_owned()));
    }
    let status = match snapshot {
        None => MediaPlaybackStatus::Closed,
        Some(sn) => match sn.state {
            State::Playing => MediaPlaybackStatus::Playing,
            State::Paused => MediaPlaybackStatus::Paused,
            State::Stopped => MediaPlaybackStatus::Stopped,
        },
    };
    let next = snapshot.is_some_and(|sn| sn.can_next);
    let previous = snapshot.is_some_and(|sn| sn.can_previous);
    if s.playback != Some((status, next, previous)) {
        let enabled = status != MediaPlaybackStatus::Closed;
        s.transport.SetIsEnabled(enabled)?;
        s.transport.SetIsPlayEnabled(enabled)?;
        s.transport.SetIsPauseEnabled(enabled)?;
        s.transport.SetIsNextEnabled(next)?;
        s.transport.SetIsPreviousEnabled(previous)?;
        s.transport.SetPlaybackStatus(status)?;
        s.playback = Some((status, next, previous));
    }
    Ok(())
}

/// Detaches Windows SMTC cleanly on shutdown.
pub fn shutdown() {
    if let Some(s) = state().lock().take() {
        let _ = s.transport.RemoveButtonPressed(s.token);
        let _ = s.transport.SetIsEnabled(false);
    }
}

