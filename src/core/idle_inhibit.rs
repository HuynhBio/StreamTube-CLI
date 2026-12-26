//! Keeps the display awake while video plays in the terminal or external mpv window.
//! Completely independent of any GUI toolkit (uses Win32 Power Requests on Windows,
//! X11 screensaver suspend on Linux X11).
use parking_lot::Mutex;
use std::sync::OnceLock;

#[derive(Default)]
struct IdleState {
    main_hidden: bool,
    main_playing: bool,
    pip_playing: bool,
    #[cfg(windows)]
    guard: Option<display::AssertionGuard>,
    #[cfg(target_os = "linux")]
    x11_guard: Option<x11rb::rust_connection::RustConnection>,
    #[cfg(target_os = "linux")]
    failed: bool,
}

impl IdleState {
    fn visible_main_playing(&self) -> bool {
        self.main_playing && !self.main_hidden
    }

    fn should_inhibit(&self) -> bool {
        self.pip_playing || self.visible_main_playing()
    }
}

fn state() -> &'static Mutex<IdleState> {
    static STATE: OnceLock<Mutex<IdleState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(IdleState::default()))
}

pub fn set_visible(visible: bool) {
    let mut s = state().lock();
    let hidden = !visible;
    if s.main_hidden != hidden {
        s.main_hidden = hidden;
        apply(&mut s);
    }
}

/// Updates playback state for the main player and/or PiP player.
pub fn set_playing(main: Option<bool>, pip: Option<bool>) {
    let mut s = state().lock();
    let main = main.unwrap_or(s.main_playing);
    let pip = pip.unwrap_or(s.pip_playing);
    if (s.main_playing, s.pip_playing) != (main, pip) {
        s.main_playing = main;
        s.pip_playing = pip;
        apply(&mut s);
    }
}

/// Explicit release, used when the app is about to quit.
pub fn release() {
    let mut s = state().lock();
    s.main_playing = false;
    s.pip_playing = false;
    apply(&mut s);
}

#[cfg(not(any(target_os = "linux", windows)))]
fn apply(_: &mut IdleState) {}

#[cfg(windows)]
mod display {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Power::{
        PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired,
        PowerRequestSystemRequired, PowerSetRequest,
    };
    use windows::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
    };
    use windows::core::{Owned, PWSTR, Result, w};

    pub(super) struct AssertionGuard(Owned<HANDLE>);
    // SAFETY: Win32 power request handles are process-wide kernel objects safe to send across threads.
    unsafe impl Send for AssertionGuard {}

    impl AssertionGuard {
        pub(super) fn new() -> Result<Self> {
            let context = REASON_CONTEXT {
                Version: 0,
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 {
                    SimpleReasonString: PWSTR(
                        w!("StreamTube CLI video playback").as_ptr().cast_mut(),
                    ),
                },
            };
            // SAFETY: `context` and its static UTF-16 reason string outlive `PowerCreateRequest`.
            unsafe {
                let request = Owned::new(PowerCreateRequest(&context)?);
                PowerSetRequest(*request, PowerRequestSystemRequired)?;
                PowerSetRequest(*request, PowerRequestDisplayRequired)?;
                Ok(Self(request))
            }
        }
    }

    impl Drop for AssertionGuard {
        fn drop(&mut self) {
            // SAFETY: handle is valid for the lifetime of `Owned<HANDLE>`.
            unsafe {
                let _ = PowerClearRequest(*self.0, PowerRequestDisplayRequired);
                let _ = PowerClearRequest(*self.0, PowerRequestSystemRequired);
            }
        }
    }
}

#[cfg(windows)]
fn apply(s: &mut IdleState) {
    if !s.should_inhibit() {
        s.guard = None;
        return;
    }
    if s.guard.is_some() {
        return;
    }
    match display::AssertionGuard::new() {
        Ok(g) => s.guard = Some(g),
        Err(e) => eprintln!("streamtube-cli: display idle inhibit unavailable: {e}"),
    }
}

#[cfg(target_os = "linux")]
fn apply(s: &mut IdleState) {
    if !s.should_inhibit() {
        s.x11_guard = None;
        s.failed = false;
        return;
    }
    if s.x11_guard.is_none() && !s.failed {
        match inhibit_x11() {
            Ok(connection) => s.x11_guard = Some(connection),
            Err(e) => {
                s.failed = true;
                eprintln!("streamtube-cli: X11 idle inhibit unavailable: {e}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn inhibit_x11() -> anyhow::Result<x11rb::rust_connection::RustConnection> {
    use x11rb::protocol::screensaver::ConnectionExt;
    let (connection, _) = x11rb::connect(None)?;
    connection.screensaver_suspend(1)?.check()?;
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_playback_in_either_window_keeps_the_display_awake() {
        let mut state = IdleState::default();
        assert!(!state.should_inhibit());

        state.main_playing = true;
        assert!(state.should_inhibit());
        state.main_hidden = true;
        assert!(!state.should_inhibit());

        state.pip_playing = true;
        assert!(state.should_inhibit());
        state.main_playing = false;
        assert!(state.should_inhibit());
        state.pip_playing = false;
        assert!(!state.should_inhibit());

        state.main_hidden = false;
        state.main_playing = true;
        assert!(state.should_inhibit());
        state.main_playing = false;
        assert!(!state.should_inhibit());
    }
}

