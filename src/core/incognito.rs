//! In-memory Incognito mode: masks the signed-in YouTube account and optional
//! browser session, and pauses local history/search writes without touching
//! stored credentials. Supports both app-wide Incognito mode and per-tab
//! Incognito tabs (propagated into background worker threads). Always resets
//! to off on app restart.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

static GLOBAL_ACTIVE: AtomicBool = AtomicBool::new(false);
static TAB_ACTIVE: AtomicBool = AtomicBool::new(false);

std::thread_local! {
    static THREAD_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

pub fn active() -> bool {
    if let Some(value) = THREAD_OVERRIDE.with(Cell::get) {
        return value;
    }
    GLOBAL_ACTIVE.load(Ordering::Acquire) || TAB_ACTIVE.load(Ordering::Acquire)
}

pub fn global_active() -> bool {
    GLOBAL_ACTIVE.load(Ordering::Acquire)
}

/// Switches app-wide Incognito mode on or off. Returns `true` when the state changed.
pub fn set(on: bool) -> bool {
    if GLOBAL_ACTIVE.swap(on, Ordering::AcqRel) == on {
        return false;
    }
    crate::core::store::bump_history_recording_revision();
    crate::core::api::streams::clear_cache();
    crate::core::player::proxy::clear_all_for_incognito();
    #[cfg(target_os = "linux")]
    crate::core::mpris::clear_art_cache();
    true
}

/// Syncs whether the currently focused tab is an Incognito tab.
/// Returns `true` when the effective incognito state changed.
pub fn set_tab(on: bool) -> bool {
    let before = active();
    if TAB_ACTIVE.swap(on, Ordering::AcqRel) == on {
        return false;
    }
    let after = active();
    if before != after {
        crate::core::store::bump_history_recording_revision();
        true
    } else {
        false
    }
}

/// Runs `f` on the current thread with a captured incognito state, so background
/// work spawned by an Incognito tab stays anonymous even if the user switches
/// back to a normal tab before the work finishes (and vice versa).
pub fn with_scope<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            THREAD_OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let prev = THREAD_OVERRIDE.with(|cell| cell.replace(Some(on)));
    let _reset = Reset(prev);
    f()
}

#[cfg(test)]
pub(crate) struct TestGuard {
    previous: Option<bool>,
}

#[cfg(test)]
impl TestGuard {
    pub(crate) fn enable() -> Self {
        let previous = THREAD_OVERRIDE.with(|cell| cell.replace(Some(true)));
        Self { previous }
    }
}

#[cfg(test)]
impl Drop for TestGuard {
    fn drop(&mut self) {
        THREAD_OVERRIDE.with(|cell| cell.set(self.previous));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api::types::VideoItem;

    #[test]
    fn incognito_masks_sessions_and_pauses_recording() {
        let _guard = TestGuard::enable();
        assert!(active());
        assert!(!crate::core::api::auth::signed_in());
        assert!(crate::core::api::auth::account().is_none());
        assert!(crate::core::api::auth::session_identity().is_none());
        assert!(crate::core::api::auth::access_token().is_none());
        assert!(!crate::core::api::web::connected());
        assert!(crate::core::api::web::account_name().is_none());
        assert!(crate::core::api::web::session_identity().is_none());
        assert!(crate::core::api::web::write_cookies_file().is_none());
        assert!(crate::core::api::history::Account::current().is_none());
        assert!(crate::core::store::history_recording_revision().is_none());
        assert!(!crate::core::recommend::available());
    }

    #[test]
    fn incognito_blocks_local_writes_and_reads() {
        let vid = "incog_test_vid_1";
        let ch = "UCincog_test_chan_1";
        let q = "incog_test_query_1";
        let _guard = TestGuard::enable();

        crate::core::store::history_add(&VideoItem { id: vid.into(), title: "Secret".into(), ..Default::default() });
        crate::core::store::history_progress(vid, 42.0, 200.0);
        assert!(crate::core::store::resume_position(vid).is_none());

        crate::core::store::search_history_add(q);
        assert!(!crate::core::store::search_history_merge_remote(q, 100));

        crate::core::store::set_channel_speed(ch, 1.75);
        assert!(crate::core::store::channel_speed(ch).is_none());

        crate::core::store::set_rating(vid, 1);
        assert_eq!(crate::core::store::rating(vid), 0);

        drop(_guard);
        assert!(crate::core::store::history_list(vid, 10).iter().all(|h| h.video.id != vid));
        assert!(!crate::core::store::search_history(q, 10).iter().any(|s| s == q));
        assert!(crate::core::store::channel_speed(ch).is_none());
        assert_eq!(crate::core::store::rating(vid), 0);
    }

    #[test]
    fn with_scope_isolates_incognito_tab_threads() {
        let saw_incognito = std::thread::spawn(|| with_scope(true, || active() && !crate::core::api::auth::signed_in()))
            .join()
            .unwrap();
        assert!(saw_incognito);
        let saw_normal = std::thread::spawn(|| with_scope(false, active))
            .join()
            .unwrap();
        assert!(!saw_normal);
    }
}
