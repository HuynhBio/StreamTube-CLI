//! Linux MPRIS: exposes the active playback state on D-Bus (`org.mpris.MediaPlayer2`)
//! for GNOME/KDE media widgets, lock screens, and `playerctl`, routing commands
//! onto the central `EventBus` without any GUI dependency.
#![cfg(target_os = "linux")]

use crate::core::media_session::{self, Clock, Command, Snapshot, State};
use crate::events::{AppEvent, emit};
use futures::{StreamExt, channel::mpsc};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use zbus::object_server::{InterfaceRef, SignalEmitter};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, connection, fdo, interface};

const PATH: &str = "/org/mpris/MediaPlayer2";
const NAME: &str = "org.mpris.MediaPlayer2.streamtube";
/// Microseconds per second: MPRIS positions and lengths are in µs.
const US: f64 = 1_000_000.0;

#[derive(Default)]
struct Shared {
    snapshot: Option<Snapshot>,
    clock: Clock,
    /// The video id and a file:// URL of its thumbnail.
    art: Option<(String, String)>,
}

type SharedRef = Arc<Mutex<Shared>>;

enum Emit {
    Changed,
    Seeked(f64),
}

struct MprisRuntime {
    shared: SharedRef,
    emit_send: mpsc::UnboundedSender<Emit>,
}

static RUNTIME: OnceLock<MprisRuntime> = OnceLock::new();

fn track_id(video: &str) -> OwnedObjectPath {
    let hex: String = video.bytes().map(|b| format!("{b:02x}")).collect();
    OwnedObjectPath::try_from(format!("/org/streamtube/video/v{hex}"))
        .expect("hex is a valid object path element")
}

fn owned<'a>(v: impl Into<Value<'a>>) -> Option<OwnedValue> {
    v.into().try_into_owned().ok()
}

struct Root {
    send: mpsc::UnboundedSender<Command>,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        let _ = self.send.unbounded_send(Command::Raise);
    }

    fn quit(&self) {}

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn identity(&self) -> &str {
        "StreamTube CLI"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn desktop_entry(&self) -> &str {
        "streamtube-cli"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player {
    shared: SharedRef,
    send: mpsc::UnboundedSender<Command>,
}

impl Player {
    fn with<T>(&self, f: impl FnOnce(Option<&Snapshot>) -> T) -> T {
        f(self.shared.lock().snapshot.as_ref())
    }

    fn command(&self, command: Command) {
        let _ = self.send.unbounded_send(command);
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.command(Command::Next);
    }

    fn previous(&self) {
        self.command(Command::Previous);
    }

    fn pause(&self) {
        self.command(Command::Pause);
    }

    fn play_pause(&self) {
        self.command(Command::Toggle);
    }

    fn stop(&self) {
        self.command(Command::Stop);
    }

    fn play(&self) {
        self.command(Command::Play);
    }

    fn seek(&self, offset: i64) {
        if self.with(|s| s.is_some_and(Snapshot::can_seek)) {
            self.command(Command::SeekBy(offset as f64 / US));
        }
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        let ok = self.with(|s| {
            s.is_some_and(|s| {
                s.can_seek()
                    && *self::track_id(&s.id) == track_id
                    && (0..=(s.duration * US) as i64).contains(&position)
            })
        });
        if ok {
            self.command(Command::Seek(position as f64 / US));
        }
    }

    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "StreamTube CLI doesn't open URIs over MPRIS".into(),
        ))
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match self.with(|s| s.map(|s| s.state)) {
            Some(State::Playing) => "Playing",
            Some(State::Paused) => "Paused",
            Some(State::Stopped) | None => "Stopped",
        }
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.with(|s| s.map_or(1.0, |s| s.speed))
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn minimum_rate(&self) -> f64 {
        0.1
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn maximum_rate(&self) -> f64 {
        5.0
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let shared = self.shared.lock();
        let Some(s) = &shared.snapshot else {
            return HashMap::new();
        };
        let mut m = HashMap::new();
        let mut put = |k: &str, v: Option<OwnedValue>| {
            if let Some(v) = v {
                m.insert(k.to_string(), v);
            }
        };
        put("mpris:trackid", owned(track_id(&s.id)));
        put("xesam:title", owned(s.title.as_str()));
        put("xesam:artist", owned(vec![s.channel.as_str()]));
        if !s.incognito {
            put(
                "xesam:url",
                owned(format!("https://www.youtube.com/watch?v={}", s.id)),
            );
        }
        if s.duration > 0.0 {
            put("mpris:length", owned((s.duration * US) as i64));
        }
        if !s.incognito
            && let Some((_, url)) = shared.art.as_ref().filter(|(id, _)| *id == s.id)
        {
            put("mpris:artUrl", owned(url.as_str()));
        }
        m
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn volume(&self) -> f64 {
        1.0
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        let shared = self.shared.lock();
        let Some(s) = &shared.snapshot else {
            return 0;
        };
        let at = shared.clock.position(s.rate);
        let at = if s.duration > 0.0 {
            at.clamp(0.0, s.duration)
        } else {
            at.max(0.0)
        };
        (at * US) as i64
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.with(|s| s.is_some_and(|s| s.can_next))
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.with(|s| s.is_some_and(|s| s.can_previous))
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.with(|s| s.is_some())
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.with(|s| s.is_some())
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.with(|s| s.is_some_and(Snapshot::can_seek))
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

async fn serve(
    shared: SharedRef,
    send: mpsc::UnboundedSender<Command>,
    name: &str,
) -> zbus::Result<(Connection, InterfaceRef<Player>)> {
    let build = |name: String| {
        let (shared, send) = (shared.clone(), send.clone());
        async move {
            connection::Builder::session()?
                .name(name)?
                .serve_at(PATH, Root { send: send.clone() })?
                .serve_at(PATH, Player { shared, send })?
                .build()
                .await
        }
    };
    let conn = match build(name.to_string()).await {
        Ok(c) => c,
        Err(_) => build(format!("{name}.instance{}", std::process::id())).await?,
    };
    let player = conn.object_server().interface::<_, Player>(PATH).await?;
    Ok((conn, player))
}

async fn emit_signal(player: &InterfaceRef<Player>, what: Emit) -> zbus::Result<()> {
    let to = player.signal_emitter();
    match what {
        Emit::Seeked(at) => Player::seeked(to, (at.max(0.0) * US) as i64).await,
        Emit::Changed => {
            let p = player.get().await;
            p.playback_status_changed(to).await?;
            p.metadata_changed(to).await?;
            p.rate_changed(to).await?;
            p.can_go_next_changed(to).await?;
            p.can_go_previous_changed(to).await?;
            p.can_play_changed(to).await?;
            p.can_pause_changed(to).await?;
            p.can_seek_changed(to).await
        }
    }
}

fn art_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("streamtube").join("mpris"))
}

pub fn clear_art_cache() {
    if let Some(dir) = art_dir() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn fetch_art(id: &str) -> Option<String> {
    let dir = art_dir()?;
    let bytes = crate::core::api::http::get_image_bytes(&media_session::thumbnail_url(id)).ok()?;
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("{}.jpg", crate::core::downloads::safe_file_id(id)));
    std::fs::write(&path, bytes).ok()?;
    url::Url::from_file_path(&path).ok().map(String::from)
}

pub fn init() {
    let _ = RUNTIME.get_or_init(|| {
        let shared = SharedRef::default();
        let (send, mut received) = mpsc::unbounded();
        let (emit_send, mut to_emit) = mpsc::unbounded::<Emit>();

        let bus_shared = shared.clone();
        let _ = std::thread::Builder::new().name("mpris".into()).spawn(move || {
            futures::executor::block_on(async move {
                let player = match serve(bus_shared, send, NAME).await {
                    Ok((conn, player)) => {
                        std::mem::forget(conn);
                        player
                    }
                    Err(e) => {
                        eprintln!("[mpris] not on the session bus: {e}");
                        return;
                    }
                };
                while let Some(what) = to_emit.next().await {
                    if let Err(e) = emit_signal(&player, what).await {
                        eprintln!("[mpris] {e}");
                    }
                }
            })
        });

        let _ = std::thread::Builder::new()
            .name("mpris-commands".into())
            .spawn(move || {
                futures::executor::block_on(async move {
                    while let Some(cmd) = received.next().await {
                        emit(AppEvent::MediaCommand(cmd));
                    }
                })
            });

        MprisRuntime { shared, emit_send }
    });
}

/// Pushes a new playback snapshot and timestamp to the Linux MPRIS D-Bus interface.
pub fn update(snap: Option<Snapshot>, time: f64) {
    let Some(rt) = RUNTIME.get() else {
        return;
    };
    let mut state = rt.shared.lock();
    let rate = snap.as_ref().map_or(0.0, |s| s.rate);
    let changed = snap != state.snapshot;
    let same_video =
        snap.as_ref().map(|s| &s.id) == state.snapshot.as_ref().map(|s| &s.id);
    let drifted = state.clock.drifted(rate, time);
    if !changed && !drifted {
        return;
    }
    let is_incog = snap.as_ref().is_some_and(|s| s.incognito);
    let new_video = snap
        .as_ref()
        .filter(|s| !s.incognito)
        .map(|s| s.id.clone())
        .filter(|_| !same_video);
    if is_incog {
        state.art = None;
        clear_art_cache();
    }
    state.clock.set(time);
    state.snapshot = snap;
    drop(state);
    if changed {
        let _ = rt.emit_send.unbounded_send(Emit::Changed);
    }
    if drifted && same_video {
        let _ = rt.emit_send.unbounded_send(Emit::Seeked(time));
    }
    if let Some(id) = new_video {
        let shared = rt.shared.clone();
        let emit_send = rt.emit_send.clone();
        std::thread::spawn(move || {
            let Some(url) = fetch_art(&id) else {
                return;
            };
            let mut state = shared.lock();
            if state.snapshot.as_ref().is_some_and(|s| s.id == id) {
                state.art = Some((id, url));
                drop(state);
                let _ = emit_send.unbounded_send(Emit::Changed);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_ids_are_object_paths() {
        assert_eq!(
            track_id("dQw4w9WgXcQ").as_str(),
            "/org/streamtube/video/v6451773477395767586351"
        );
        assert!(track_id("a-_b").as_str().ends_with("/v612d5f62"));
    }
}

