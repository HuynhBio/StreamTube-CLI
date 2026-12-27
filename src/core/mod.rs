//! GUI-independent backend engine inherited from Stream-Tube-Desktop.
pub mod ai_detect;
pub mod api;
pub mod downloads;
pub mod feed;
pub mod i18n;
pub mod idle_inhibit;
pub mod import;
pub mod incognito;
pub mod lan_cast;
pub mod links;
pub mod locale;
#[cfg(windows)]
pub mod media_controls;
pub mod media_session;
#[cfg(target_os = "linux")]
pub mod mpris;
pub mod offline;
pub mod perf;
pub mod player;
pub mod recommend;
pub mod route;
pub mod shortcuts;
pub mod ssh_audio;
pub mod store;

