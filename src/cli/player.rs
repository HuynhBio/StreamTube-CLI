//! Interactive CLI media player for `stube watch`, `stube listen`, `stube shorts`,
//! `stube playlist --play`, and `stube offline play`.
//!
//! Uses `core::player::mpv` + `core::player::proxy` (local streaming proxy),
//! SponsorBlock auto-skip/mute/unskip, live bilingual subtitle translation,
//! watch progress persistence, `idle_inhibit`, Windows SMTC, and Linux MPRIS.
use crate::cli::output::{format_progress_bar, format_time, truncate_display};
use crate::core::api::services::{self, Segment};
use crate::core::api::streams::{self, PlaybackStream};
use crate::core::api::translate;
use crate::core::api::types::{Chapter, StreamInfo, VideoItem};
use crate::core::api::innertube;
use crate::core::idle_inhibit;
use crate::core::media_session::{self, Command as MediaCmd, Snapshot, State as MediaState};
use crate::core::offline;
use crate::core::player::mpv::{Mpv, MpvEvent, PropValue};
use crate::core::player::playback_logic::{
    audio_filter, chapter_target, clamp_seek, mpv_media_title_option, pick_caption,
    prune_skipped_segments, start_position_for_play,
};
use crate::core::player::proxy;
use crate::core::store;
use crate::events::{AppEvent, subscribe};
use anyhow::{Result, anyhow};
use crossbeam_channel::{Receiver, Sender, unbounded};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{self, disable_raw_mode, enable_raw_mode};
use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayMode {
    Window,
    Pip,
    Inline,
    AudioOnly,
}

#[derive(Clone, Debug)]
pub struct PlayOptions {
    pub mode: PlayMode,
    pub quality: u32,
    pub start: Option<f64>,
    pub speed: Option<f64>,
    pub eq: Option<String>,
    pub sub_lang: Option<String>,
    pub sub_translate: bool,
    pub sub_target: Option<String>,
    pub sponsorblock: bool,
    pub loop_video: bool,
    pub prefer_offline: bool,
    pub color: bool,
}

impl Default for PlayOptions {
    fn default() -> Self {
        let s = store::settings_snapshot();
        Self {
            mode: PlayMode::Window,
            quality: s.default_quality,
            start: None,
            speed: None,
            eq: None,
            sub_lang: None,
            sub_translate: s.sub_translate,
            sub_target: None,
            sponsorblock: s.sponsorblock,
            loop_video: s.loop_video,
            prefer_offline: false,
            color: std::io::stdout().is_terminal(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum QueueEntry {
    Online(VideoItem),
    LocalFile { path: String, video: VideoItem },
}

impl QueueEntry {
    pub fn video(&self) -> &VideoItem {
        match self {
            Self::Online(v) | Self::LocalFile { video: v, .. } => v,
        }
    }
}

struct RawModeGuard {
    active: bool,
}

impl RawModeGuard {
    fn enter() -> Self {
        let active = std::io::stdin().is_terminal() && enable_raw_mode().is_ok();
        Self { active }
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = disable_raw_mode();
        }
        let _ = write!(std::io::stdout(), "\r\n");
        let _ = std::io::stdout().flush();
    }
}

fn install_panic_restore_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = disable_raw_mode();
            idle_inhibit::release();
            #[cfg(windows)]
            crate::core::media_controls::shutdown();
            prev(info);
        }));
    });
}

fn build_mpv_options(mode: PlayMode, hwdec: bool, volume: f64, speed: f64, af: &str) -> Vec<(String, String)> {
    let mut opts: Vec<(String, String)> = vec![
        ("keep-open".into(), "yes".into()),
        ("idle".into(), "yes".into()),
        ("ytdl".into(), "no".into()),
        ("terminal".into(), "no".into()),
        ("cache".into(), "yes".into()),
        (
            "demuxer-lavf-o".into(),
            "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5"
                .into(),
        ),
        (
            "stream-lavf-o".into(),
            "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5"
                .into(),
        ),
        ("audio-device".into(), "auto".into()),
        ("audio-fallback-to-null".into(), "yes".into()),
        ("audio-pitch-correction".into(), "yes".into()),
        ("volume".into(), format!("{volume:.0}")),
        ("speed".into(), format!("{speed:.2}")),
    ];
    if crate::core::ssh_audio::is_active() {
        let ssh_ao = crate::core::ssh_audio::mpv_ao_options();
        if !ssh_ao.is_empty() {
            opts.retain(|(k, _)| k != "audio-device" && k != "audio-fallback-to-null");
            opts.extend(ssh_ao);
        }
    }
    if !af.is_empty() {
        opts.push(("af".into(), af.to_string()));
    }
    if let Some(p) = store::proxy_setting().filter(|p| store::mpv_http_proxy(p)) {
        opts.push(("http-proxy".into(), p));
    }
    match mode {
        PlayMode::AudioOnly => {
            opts.push(("vid".into(), "no".into()));
            opts.push(("vo".into(), "null".into()));
        }
        PlayMode::Inline => {
            opts.push(("vo".into(), "libmpv".into()));
            opts.push(("hwdec".into(), "no".into()));
            opts.push(("framedrop".into(), "decoder+vo".into()));
        }
        PlayMode::Window => {
            #[cfg(target_os = "linux")]
            opts.push(("vo".into(), "gpu,wlshm,x11".into()));
            #[cfg(not(target_os = "linux"))]
            opts.push(("vo".into(), "gpu".into()));
            opts.push(("hwdec".into(), if hwdec { "auto-safe" } else { "no" }.into()));
            opts.push(("force-window".into(), "yes".into()));
            // Allow full direct mouse (OSC seekbar/play/vol) & keyboard control on the video window itself.
            opts.push(("osc".into(), "yes".into()));
            opts.push(("osd-bar".into(), "yes".into()));
            opts.push(("load-scripts".into(), "yes".into()));
            opts.push(("input-default-bindings".into(), "yes".into()));
            opts.push(("input-builtin-bindings".into(), "yes".into()));
            opts.push(("input-vo-keyboard".into(), "yes".into()));
            opts.push(("title".into(), "StreamTube Video".into()));
            #[cfg(target_os = "linux")]
            opts.push(("wayland-app-id".into(), "streamtube-video".into()));
        }
        PlayMode::Pip => {
            #[cfg(target_os = "linux")]
            opts.push(("vo".into(), "gpu,wlshm,x11".into()));
            #[cfg(not(target_os = "linux"))]
            opts.push(("vo".into(), "gpu".into()));
            opts.push(("hwdec".into(), if hwdec { "auto-safe" } else { "no" }.into()));
            opts.push(("force-window".into(), "yes".into()));
            opts.push(("border".into(), "no".into()));
            opts.push(("ontop".into(), "yes".into()));
            opts.push(("autofit".into(), "480x270".into()));
            opts.push(("geometry".into(), "-24-24".into()));
            opts.push(("osc".into(), "yes".into()));
            opts.push(("osd-bar".into(), "yes".into()));
            opts.push(("load-scripts".into(), "yes".into()));
            opts.push(("input-default-bindings".into(), "yes".into()));
            opts.push(("input-builtin-bindings".into(), "yes".into()));
            opts.push(("input-vo-keyboard".into(), "yes".into()));
            opts.push(("title".into(), "StreamTube Video".into()));
            #[cfg(target_os = "linux")]
            opts.push(("wayland-app-id".into(), "streamtube-video".into()));
        }
    }
    opts
}

struct PreparedTrack {
    video: VideoItem,
    source_url: String,
    audio_url: Option<String>,
    caption_url: Option<String>,
    caption_lang: Option<String>,
    duration: f64,
    is_live: bool,
    chapters: Vec<Chapter>,
    segments: Vec<Segment>,
    loudness_db: Option<f64>,
    quality_tag: String,
    start_pos: Option<f64>,
}

fn prepare_entry(entry: &QueueEntry, opts: &PlayOptions) -> Result<PreparedTrack> {
    let settings = store::settings_snapshot();
    match entry {
        QueueEntry::LocalFile { path, video } => {
            let subs = offline::local_subtitles_for(path);
            let start_pos = start_position_for_play(
                false,
                opts.start,
                settings.resume_playback,
                || store::resume_position(&video.id),
            );
            Ok(PreparedTrack {
                video: video.clone(),
                source_url: path.clone(),
                audio_url: None,
                caption_url: subs.into_iter().next(),
                caption_lang: None,
                duration: video.duration_secs.unwrap_or(0) as f64,
                is_live: false,
                chapters: Vec::new(),
                segments: Vec::new(),
                loudness_db: None,
                quality_tag: "Offline".into(),
                start_pos,
            })
        }
        QueueEntry::Online(vid_hint) => {
            // Automatic offline fallback if preferred or network is down
            if (opts.prefer_offline || offline::is_network_offline())
                && let Some((path, qual, off_vid)) = offline::info_for(&vid_hint.id)
            {
                let subs = offline::local_subtitles_for(&path);
                let start_pos = start_position_for_play(
                    false,
                    opts.start,
                    settings.resume_playback,
                    || store::resume_position(&off_vid.id),
                );
                return Ok(PreparedTrack {
                    video: off_vid,
                    source_url: path,
                    audio_url: None,
                    caption_url: subs.into_iter().next(),
                    caption_lang: None,
                    duration: vid_hint.duration_secs.unwrap_or(0) as f64,
                    is_live: false,
                    chapters: Vec::new(),
                    segments: Vec::new(),
                    loudness_db: None,
                    quality_tag: format!("Offline·{}", offline::quality_short_label(&qual)),
                    start_pos,
                });
            }

            let video_id = vid_hint.id.clone();
            let sb_enabled = opts.sponsorblock && !vid_hint.is_live;
            let sb_server = settings.sponsorblock_server.clone();
            let sb_cats: Vec<String> = settings
                .sb_actions
                .iter()
                .filter(|(_, act)| matches!(act.as_str(), "skip" | "mute" | "ask" | "show"))
                .map(|(cat, _)| cat.clone())
                .collect();

            // Fetch streams, watch_next metadata, and SponsorBlock segments in parallel
            let id_watch = video_id.clone();
            let id_sb = video_id.clone();
            let (stream_res, watch_opt, segments) = std::thread::scope(|s| {
                let h_stream = s.spawn(|| streams::get_streams(&video_id));
                let h_watch = s.spawn(move || innertube::watch_next(&id_watch, None).ok());
                let h_sb = s.spawn(move || {
                    if sb_enabled && !sb_cats.is_empty() {
                        services::sponsor_segments(&id_sb, &sb_server, &sb_cats).unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                });
                (
                    h_stream.join().unwrap_or_else(|_| Err(anyhow!("stream thread panicked"))),
                    h_watch.join().ok().flatten(),
                    h_sb.join().unwrap_or_default(),
                )
            });

            let info: StreamInfo = stream_res?;
            let audio_only = opts.mode == PlayMode::AudioOnly;
            let codec = settings.codec_pref.clone();
            let chosen = streams::playback_stream(&info, opts.quality, &codec, None, audio_only, false)
                .ok_or_else(|| anyhow!("No playable stream found for {}", info.id))?;

            let (source_url, audio_url, quality_tag) = match chosen {
                PlaybackStream::Hls(url) => {
                    let hls_audio = streams::hls_audio_choice(&info, None);
                    let proxied = proxy::local_hls(url, opts.quality, hls_audio.as_deref());
                    let tag = if info.is_live {
                        format!("LIVE·{}p", opts.quality)
                    } else if audio_only {
                        "Audio·HLS".into()
                    } else {
                        format!("HLS·{}p", opts.quality)
                    };
                    (proxied, None, tag)
                }
                PlaybackStream::Muxed(fmt) => {
                    let proxied = proxy::local_url(&fmt.url, fmt.content_length, &fmt.mime);
                    let tag = if audio_only {
                        "Audio".into()
                    } else if !fmt.quality_label.is_empty() {
                        fmt.quality_label.clone()
                    } else {
                        format!("{}p", fmt.height)
                    };
                    (proxied, None, tag)
                }
                PlaybackStream::Adaptive(v_opt, a_opt) => {
                    if audio_only {
                        let a = a_opt
                            .or(v_opt)
                            .ok_or_else(|| anyhow!("No audio stream available"))?;
                        let proxied = proxy::local_url(&a.url, a.content_length, &a.mime);
                        let kbps = a.bitrate / 1000;
                        let tag = if kbps > 0 {
                            format!("Audio·{kbps}k")
                        } else {
                            "Audio".into()
                        };
                        (proxied, None, tag)
                    } else {
                        let v = v_opt.ok_or_else(|| anyhow!("No video stream available"))?;
                        let v_proxied = proxy::local_url(&v.url, v.content_length, &v.mime);
                        let a_proxied = a_opt.map(|a| proxy::local_url(&a.url, a.content_length, &a.mime));
                        let fps_s = if v.fps >= 50 { format!("{}", v.fps) } else { String::new() };
                        let tag = format!("{}p{fps_s}", streams::fmt_class(v));
                        (v_proxied, a_proxied, tag)
                    }
                }
            };

            let mut video = vid_hint.clone();
            if video.title.is_empty() {
                video.title = info.title.clone();
            }
            if video.channel_name.is_empty() {
                video.channel_name = info.author.clone();
            }
            if video.channel_id.is_none() && !info.channel_id.is_empty() {
                video.channel_id = Some(info.channel_id.clone());
            }
            if video.duration_secs.is_none() && info.length_secs > 0 {
                video.duration_secs = Some(info.length_secs);
            }
            video.is_live = info.is_live;

            let chapters = watch_opt.as_ref().map(|w| w.chapters.clone()).unwrap_or_default();

            let want_caps = opts.sub_lang.is_some() || opts.sub_translate || settings.captions_enabled;
            let cap_pref = opts
                .sub_lang
                .as_deref()
                .unwrap_or(&settings.captions_lang);
            let (caption_url, caption_lang) = if want_caps {
                if let Some(idx) = pick_caption(&info, cap_pref) {
                    let tr = &info.captions[idx];
                    (Some(proxy::local_caption(tr, false)), Some(tr.lang.clone()))
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

            let start_pos = start_position_for_play(
                info.is_live,
                opts.start,
                settings.resume_playback,
                || store::resume_position(&video.id),
            );

            Ok(PreparedTrack {
                video,
                source_url,
                audio_url,
                caption_url,
                caption_lang,
                duration: info.length_secs as f64,
                is_live: info.is_live,
                chapters,
                segments,
                loudness_db: info.loudness_db,
                quality_tag,
                start_pos,
            })
        }
    }
}

/// Renders a compact half-block (24-bit TrueColor `▀`) inline frame preview into stdout.
fn render_inline_preview(frame: &crate::core::player::mpv::VideoFrame, cols: u16, rows: u16) -> String {
    let w = cols.clamp(24, 96) as usize;
    let h_cells = rows.clamp(6, 22) as usize;
    let h_px = h_cells * 2;
    let mut out = String::with_capacity(w * h_cells * 22);
    let fw = frame.width as usize;
    let fh = frame.height as usize;
    if fw == 0 || fh == 0 || frame.data.len() < fw * fh * 4 {
        return out;
    }
    for cy in 0..h_cells {
        let y_top = ((cy * 2) * fh) / h_px;
        let y_bot = ((cy * 2 + 1).min(h_px - 1) * fh) / h_px;
        for cx in 0..w {
            let x = (cx * fw) / w;
            let it = (y_top * fw + x) * 4;
            let ib = (y_bot * fw + x) * 4;
            let (tb, tg, tr) = (frame.data[it], frame.data[it + 1], frame.data[it + 2]);
            let (bb, bg, br) = (frame.data[ib], frame.data[ib + 1], frame.data[ib + 2]);
            out.push_str(&format!(
                "\x1b[38;2;{tr};{tg};{tb};48;2;{br};{bg};{bb}m▀"
            ));
        }
        out.push_str("\x1b[0m\r\n");
    }
    out
}

/// Runs the interactive CLI playback session for one or more queued videos.
pub fn run_queue(queue: Vec<QueueEntry>, opts: PlayOptions) -> Result<()> {
    if queue.is_empty() {
        return Err(anyhow!("Nothing to play"));
    }
    if !crate::core::player::mpv::available() {
        return Err(anyhow!(
            "libmpv is not available on this system. Install mpv / libmpv-2.dll (or use --external)."
        ));
    }

    install_panic_restore_hook();
    let settings = store::settings_snapshot();
    let eq_key = opts.eq.clone().unwrap_or_else(|| settings.eq_preset.clone());
    let initial_speed = opts.speed.unwrap_or(settings.default_speed).clamp(0.25, 4.0);
    let initial_volume = settings.volume.clamp(0.0, 150.0);

    // Initialize OS media controls
    #[cfg(windows)]
    let _ = crate::core::media_controls::init(None);
    #[cfg(target_os = "linux")]
    crate::core::mpris::init();

    let bus_rx = subscribe();
    let (mpv_tx, mpv_rx): (Sender<MpvEvent>, Receiver<MpvEvent>) = unbounded();
    let base_af = audio_filter(&eq_key, false, None);
    let owned_opts = build_mpv_options(opts.mode, settings.hwdec, initial_volume, initial_speed, &base_af);
    let ref_opts: Vec<(&str, &str)> = owned_opts
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let mpv = if opts.mode == PlayMode::Inline {
        let m = Mpv::new(&ref_opts, move |ev| {
            let _ = mpv_tx.send(ev);
        })?;
        m.set_render_size(320, 180);
        m
    } else {
        Mpv::new_native(&ref_opts, move |ev| {
            let _ = mpv_tx.send(ev);
        })?
    };

    // Background subtitle translation worker
    let (tr_req_tx, tr_req_rx) = unbounded::<(String, String, String, String)>();
    let (tr_res_tx, tr_res_rx) = unbounded::<(String, String)>();
    std::thread::Builder::new()
        .name("cli-sub-translate".into())
        .spawn(move || {
            let mut cache: HashMap<(String, String), String> = HashMap::new();
            while let Ok((text, src, dst, engine)) = tr_req_rx.recv() {
                let key = (text.clone(), dst.clone());
                if let Some(hit) = cache.get(&key) {
                    let _ = tr_res_tx.send((text, hit.clone()));
                    continue;
                }
                if let Ok(translated) =
                    translate::translate_with_source_and_engine(&text, &src, &dst, &engine)
                {
                    if cache.len() > 256 {
                        cache.clear();
                    }
                    cache.insert(key, translated.clone());
                    let _ = tr_res_tx.send((text, translated));
                }
            }
        })
        .ok();

    let mut idx = 0usize;
    let mut muted = false;
    let mut volume = initial_volume;
    let mut speed = initial_speed;
    let mut loop_video = opts.loop_video;
    let mut captions_on = opts.sub_lang.is_some() || opts.sub_translate || settings.captions_enabled;
    let mut sub_translate = opts.sub_translate;
    let sub_target = opts
        .sub_target
        .clone()
        .unwrap_or_else(|| translate::configured_sub_target().0.to_string());
    let sub_engine = settings.sub_translate_engine.clone();

    let _raw_guard = RawModeGuard::enter();

    'playlist: while idx < queue.len() {
        let entry = &queue[idx];
        {
            let mut out = std::io::stdout();
            let _ = write!(
                out,
                "\r\x1b[2KLoading {}…",
                truncate_display(&entry.video().title, 60)
            );
            let _ = out.flush();
        }
        let track = match prepare_entry(entry, &opts) {
            Ok(t) => t,
            Err(e) => {
                let mut out = std::io::stdout();
                let _ = write!(out, "\r\x1b[2K[error] {}: {e}\r\n", entry.video().id);
                let _ = out.flush();
                if idx + 1 < queue.len() {
                    idx += 1;
                    continue;
                }
                idle_inhibit::release();
                #[cfg(windows)]
                crate::core::media_controls::shutdown();
                return Err(e);
            }
        };

        // Record history entry
        store::history_add(&track.video);

        // Apply per-track EQ + static loudness normalization
        let af = audio_filter(&eq_key, settings.normalize_volume, track.loudness_db);
        mpv.set("af", &af);
        mpv.set_flag("loop-file", loop_video);
        if matches!(opts.mode, PlayMode::Window | PlayMode::Pip) {
            mpv.set("title", &format!("StreamTube — {}", track.video.title));
        }

        // Build loadfile options
        let mut load_opts = vec![
            format!("speed={speed:.2}"),
            mpv_media_title_option(&track.video.title),
        ];
        if let Some(start) = track.start_pos.filter(|t| *t > 1.0) {
            load_opts.push(format!("start={start:.2}"));
        }
        let load_opts_str = load_opts.join(",");
        mpv.command_sync(&["loadfile", &track.source_url, "replace", "-1", &load_opts_str])
            .or_else(|_| mpv.command_sync(&["loadfile", &track.source_url, "replace", &load_opts_str]))?;
        if let Some(ref audio) = track.audio_url {
            let _ = mpv.command(&["audio-add", audio, "select"]);
        }
        if let Some(ref cap) = track.caption_url {
            let _ = mpv.command(&["sub-add", cap, if captions_on { "select" } else { "auto" }]);
        }
        mpv.set_flag("sub-visibility", captions_on);
        mpv.set_flag("pause", false);
        let mut paused = false;

        idle_inhibit::set_playing(Some(opts.mode != PlayMode::AudioOnly), None);

        let mut time = track.start_pos.unwrap_or(0.0);
        let mut duration = track.duration;
        let mut eof = false;
        let mut buffering = false;
        let mut sub_text = String::new();
        let mut sub_translated = String::new();
        let mut status_notice: Option<(String, Instant)> = None;
        let mut skipped: HashSet<String> = HashSet::new();
        let mut last_skipped: Option<(String, f64)> = None;
        let mut muted_by_sb = false;
        let mut last_progress_save = Instant::now();
        let mut last_draw = Instant::now() - Duration::from_secs(1);
        let mut last_inline_draw = Instant::now() - Duration::from_secs(1);
        let mut inline_rendered = false;

        let push_media_snapshot = |paused: bool, eof: bool, time: f64, duration: f64, speed: f64| {
            let incog = crate::core::incognito::active();
            let snap = Snapshot {
                id: if incog { "incognito".into() } else { track.video.id.clone() },
                title: if incog { "StreamTube CLI".into() } else { track.video.title.clone() },
                channel: if incog { String::new() } else { track.video.channel_name.clone() },
                duration: if track.is_live { 0.0 } else { duration.max(0.0).round() },
                rate: if !paused && !eof { speed } else { 0.0 },
                speed,
                state: if eof {
                    MediaState::Stopped
                } else if paused {
                    MediaState::Paused
                } else {
                    MediaState::Playing
                },
                live: track.is_live,
                incognito: incog,
                can_next: idx + 1 < queue.len(),
                can_previous: idx > 0,
            };
            #[cfg(windows)]
            crate::core::media_controls::update(Some(&snap));
            #[cfg(target_os = "linux")]
            crate::core::mpris::update(Some(snap), time);
            let _ = (time, media_session::thumbnail_url(&track.video.id));
        };

        push_media_snapshot(paused, eof, time, duration, speed);

        // Print track header once
        {
            let mut out = std::io::stdout();
            let mode_lbl = match opts.mode {
                PlayMode::AudioOnly => "AUDIO",
                PlayMode::Window => "WINDOW",
                PlayMode::Pip => "PiP",
                PlayMode::Inline => "INLINE",
            };
            let queue_lbl = if queue.len() > 1 {
                format!(" [{}/{}]", idx + 1, queue.len())
            } else {
                String::new()
            };
            let _ = write!(
                out,
                "\r\x1b[2K▶ {}{queue_lbl} — {}  [{} · {}]\r\n",
                truncate_display(&track.video.title, 72),
                truncate_display(&track.video.channel_name, 28),
                mode_lbl,
                track.quality_tag,
            );
            let _ = write!(
                out,
                "  Keys: [Space] Pause  [←/→] ±5s  [j/l] ±10s  [↑/↓] Vol  [m] Mute  [</>] Speed  [c/C] Sub/Trans  [u] Unskip  [n/p] Track  [q] Quit\r\n"
            );
            let _ = out.flush();
        }

        let mut next_action: Option<isize> = None; // Some(1)=next, Some(-1)=prev, Some(0)=quit

        while next_action.is_none() {
            // 1. Drain mpv events
            while let Ok(ev) = mpv_rx.try_recv() {
                match ev {
                    MpvEvent::Shutdown => {
                        next_action = Some(0);
                        break;
                    }
                    MpvEvent::EndFile { eof: is_eof, error } => {
                        if let Some(err) = error {
                            status_notice = Some((format!("Playback error: {err}"), Instant::now()));
                        }
                        if is_eof {
                            eof = true;
                            if !loop_video {
                                next_action = Some(if idx + 1 < queue.len() { 1 } else { 0 });
                            }
                        }
                    }
                    MpvEvent::Prop(name, val) => match (name, val) {
                        ("time-pos", PropValue::Double(t)) if t.is_finite() => {
                            time = t;
                            // SponsorBlock auto-skip & mute handling
                            if opts.sponsorblock && !track.segments.is_empty() {
                                let mut in_mute = false;
                                for seg in &track.segments {
                                    if time >= seg.start && time < seg.end - 0.3 {
                                        let action = settings
                                            .sb_actions
                                            .get(&seg.category)
                                            .map(String::as_str)
                                            .unwrap_or("off");
                                        if seg.action == "mute" {
                                            in_mute = true;
                                        } else if action == "skip" && !skipped.contains(&seg.uuid) {
                                            skipped.insert(seg.uuid.clone());
                                            last_skipped = Some((seg.uuid.clone(), seg.start));
                                            let target = clamp_seek(seg.end, duration);
                                            let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                                            let srv = settings.sponsorblock_server.clone();
                                            let uuid = seg.uuid.clone();
                                            std::thread::spawn(move || services::sponsor_viewed(&srv, &uuid));
                                            let cat_name = services::sponsor_category_name(&seg.category);
                                            status_notice = Some((
                                                format!("Skipped {cat_name} (press 'u' to unskip)"),
                                                Instant::now(),
                                            ));
                                            break;
                                        }
                                    }
                                }
                                if in_mute && !muted_by_sb {
                                    muted_by_sb = true;
                                    mpv.set_flag("mute", true);
                                } else if !in_mute && muted_by_sb {
                                    muted_by_sb = false;
                                    mpv.set_flag("mute", muted);
                                }
                            }
                        }
                        ("duration", PropValue::Double(d)) if d.is_finite() && d > 0.0 => {
                            duration = d;
                        }
                        ("pause", PropValue::Flag(p)) => {
                            paused = p;
                            idle_inhibit::set_playing(
                                Some(!paused && opts.mode != PlayMode::AudioOnly),
                                None,
                            );
                            push_media_snapshot(paused, eof, time, duration, speed);
                        }
                        ("paused-for-cache", PropValue::Flag(b)) => buffering = b,
                        ("speed", PropValue::Double(s)) if s.is_finite() => speed = s,
                        ("volume", PropValue::Double(v)) if v.is_finite() => volume = v,
                        ("mute", PropValue::Flag(m)) => {
                            if !muted_by_sb {
                                muted = m;
                            }
                        }
                        ("sub-text", PropValue::Str(s)) => {
                            let cleaned = s.trim().replace('\n', " ");
                            if cleaned != sub_text {
                                sub_text = cleaned;
                                sub_translated.clear();
                                if sub_translate && translate::is_translatable(&sub_text) {
                                    let src = track
                                        .caption_lang
                                        .as_deref()
                                        .map(translate::normalize_source_code)
                                        .unwrap_or_else(|| "auto".into());
                                    let _ = tr_req_tx.send((
                                        sub_text.clone(),
                                        src,
                                        sub_target.clone(),
                                        sub_engine.clone(),
                                    ));
                                }
                            }
                        }
                        _ => {}
                    },
                    MpvEvent::Frame if opts.mode == PlayMode::Inline => {
                        if last_inline_draw.elapsed() >= Duration::from_millis(120)
                            && let Some(frame) = mpv.take_frame()
                        {
                            let (tw, th) = terminal::size().unwrap_or((80, 24));
                            let preview = render_inline_preview(
                                &frame,
                                tw.saturating_sub(2),
                                th.saturating_sub(6),
                            );
                            if !preview.is_empty() {
                                let mut out = std::io::stdout();
                                if inline_rendered {
                                    let _ = write!(out, "\x1b[H");
                                } else {
                                    let _ = write!(out, "\x1b[2J\x1b[H");
                                    inline_rendered = true;
                                }
                                let _ = write!(out, "{preview}");
                                let _ = out.flush();
                                last_inline_draw = Instant::now();
                            }
                        }
                    }
                    _ => {}
                }
            }

            // 2. Drain translated subtitle responses
            while let Ok((orig, trans)) = tr_res_rx.try_recv() {
                if orig == sub_text {
                    sub_translated = trans;
                    if matches!(opts.mode, PlayMode::Window | PlayMode::Pip) && !sub_translated.is_empty() {
                        let _ = mpv.command(&["show-text", &sub_translated, "3500"]);
                    }
                }
            }

            // 3. Drain OS media control commands from EventBus
            while let Ok(ev) = bus_rx.try_recv() {
                if let AppEvent::MediaCommand(cmd) = ev {
                    match cmd {
                        MediaCmd::Play => mpv.set_flag("pause", false),
                        MediaCmd::Pause | MediaCmd::Stop => mpv.set_flag("pause", true),
                        MediaCmd::Toggle => mpv.set_flag("pause", !paused),
                        MediaCmd::Next if idx + 1 < queue.len() => next_action = Some(1),
                        MediaCmd::Previous if idx > 0 => next_action = Some(-1),
                        MediaCmd::Seek(t) => {
                            let target = clamp_seek(t, duration);
                            prune_skipped_segments(&mut skipped, &track.segments, target, None);
                            let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                        }
                        MediaCmd::SeekBy(delta) => {
                            let target = clamp_seek(time + delta, duration);
                            prune_skipped_segments(&mut skipped, &track.segments, target, None);
                            let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                        }
                        _ => {}
                    }
                }
            }

            // 4. Poll keyboard events (non-blocking up to 80ms — keeps idle CPU near 0%)
            if std::io::stdin().is_terminal() && event::poll(Duration::from_millis(80)).unwrap_or(false)
                && let Ok(Event::Key(key)) = event::read()
                && key.kind == KeyEventKind::Press
            {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => next_action = Some(0),
                    KeyCode::Char('c') if ctrl => next_action = Some(0),
                    KeyCode::Char(' ') | KeyCode::Char('k') => {
                        mpv.set_flag("pause", !paused);
                    }
                    KeyCode::Left => {
                        let target = clamp_seek(time - settings.seek_step, duration);
                        prune_skipped_segments(&mut skipped, &track.segments, target, None);
                        let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                    }
                    KeyCode::Right => {
                        let target = clamp_seek(time + settings.seek_step, duration);
                        prune_skipped_segments(&mut skipped, &track.segments, target, None);
                        let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                    }
                    KeyCode::Char('j') => {
                        let target = clamp_seek(time - 10.0, duration);
                        prune_skipped_segments(&mut skipped, &track.segments, target, None);
                        let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                    }
                    KeyCode::Char('l') => {
                        let target = clamp_seek(time + 10.0, duration);
                        prune_skipped_segments(&mut skipped, &track.segments, target, None);
                        let _ = mpv.command(&["seek", &format!("{target:.2}"), "absolute"]);
                    }
                    KeyCode::Up => {
                        volume = (volume + 5.0).clamp(0.0, 150.0);
                        mpv.set_f64("volume", volume);
                    }
                    KeyCode::Down => {
                        volume = (volume - 5.0).clamp(0.0, 150.0);
                        mpv.set_f64("volume", volume);
                    }
                    KeyCode::Char('m') => {
                        muted = !muted;
                        mpv.set_flag("mute", muted);
                    }
                    KeyCode::Char('<') | KeyCode::Char('-') => {
                        speed = (speed - 0.25).clamp(0.25, 4.0);
                        mpv.set_f64("speed", speed);
                    }
                    KeyCode::Char('>') | KeyCode::Char('+') => {
                        speed = (speed + 0.25).clamp(0.25, 4.0);
                        mpv.set_f64("speed", speed);
                    }
                    KeyCode::Backspace => {
                        speed = 1.0;
                        mpv.set_f64("speed", speed);
                    }
                    KeyCode::Char('c') => {
                        captions_on = !captions_on;
                        mpv.set_flag("sub-visibility", captions_on);
                        status_notice = Some((
                            if captions_on { "Captions: ON" } else { "Captions: OFF" }.into(),
                            Instant::now(),
                        ));
                    }
                    KeyCode::Char('C') => {
                        sub_translate = !sub_translate;
                        if sub_translate && !captions_on {
                            captions_on = true;
                            mpv.set_flag("sub-visibility", true);
                        }
                        status_notice = Some((
                            if sub_translate {
                                format!("Subtitle translation: ON ({sub_target})")
                            } else {
                                "Subtitle translation: OFF".into()
                            },
                            Instant::now(),
                        ));
                    }
                    KeyCode::Char('L') => {
                        loop_video = !loop_video;
                        mpv.set_flag("loop-file", loop_video);
                        status_notice = Some((
                            if loop_video { "Loop: ON" } else { "Loop: OFF" }.into(),
                            Instant::now(),
                        ));
                    }
                    KeyCode::Char('u') => {
                        if let Some((uuid, start)) = last_skipped.take() {
                            prune_skipped_segments(&mut skipped, &track.segments, start, Some(&uuid));
                            let _ = mpv.command(&["seek", &format!("{start:.2}"), "absolute"]);
                            status_notice = Some(("Unskipped segment".into(), Instant::now()));
                        }
                    }
                    KeyCode::Char('[') => {
                        let starts: Vec<f64> = track.chapters.iter().map(|c| c.start).collect();
                        if let Some(t) = chapter_target(&starts, time, -1) {
                            let _ = mpv.command(&["seek", &format!("{t:.2}"), "absolute"]);
                        }
                    }
                    KeyCode::Char(']') => {
                        let starts: Vec<f64> = track.chapters.iter().map(|c| c.start).collect();
                        if let Some(t) = chapter_target(&starts, time, 1) {
                            let _ = mpv.command(&["seek", &format!("{t:.2}"), "absolute"]);
                        }
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') if idx + 1 < queue.len() => {
                        next_action = Some(1);
                    }
                    KeyCode::Char('p') | KeyCode::Char('P') if idx > 0 => {
                        next_action = Some(-1);
                    }
                    _ => {}
                }
            } else if !std::io::stdin().is_terminal() {
                std::thread::sleep(Duration::from_millis(80));
            }

            // 5. Periodic progress save every 5 seconds
            if !track.is_live && duration > 0.0 && last_progress_save.elapsed() >= Duration::from_secs(5) {
                store::history_progress_queued(&track.video.id, time, duration, false);
                last_progress_save = Instant::now();
            }

            // 6. Redraw single-line terminal status bar (and live subtitle if enabled)
            if last_draw.elapsed() >= Duration::from_millis(180) {
                last_draw = Instant::now();
                let icon = if buffering {
                    "⟳"
                } else if paused {
                    "⏸"
                } else {
                    "▶"
                };
                let frac = if duration > 0.0 {
                    (time / duration) as f32
                } else {
                    0.0
                };
                let bar = format_progress_bar(frac, 22);
                let vol_str = if muted || muted_by_sb {
                    "MUTE".to_string()
                } else {
                    format!("{}%", volume.round() as u32)
                };
                let time_str = if track.is_live {
                    format!("LIVE {}", format_time(time))
                } else {
                    format!("{} / {}", format_time(time), format_time(duration))
                };
                let notice_str = status_notice
                    .as_ref()
                    .filter(|(_, at)| at.elapsed() < Duration::from_secs(3))
                    .map(|(m, _)| format!(" | {m}"))
                    .unwrap_or_default();
                let sub_preview = if captions_on && !sub_text.is_empty() {
                    if sub_translate && !sub_translated.is_empty() {
                        format!(" | CC: {} → {}", truncate_display(&sub_text, 28), truncate_display(&sub_translated, 28))
                    } else {
                        format!(" | CC: {}", truncate_display(&sub_text, 44))
                    }
                } else {
                    String::new()
                };
                let line = format!(
                    "{icon} {time_str} [{bar}] Vol:{vol_str} {speed:.2}x{notice_str}{sub_preview}"
                );
                let max_cols = terminal::size().map(|(w, _)| w as usize).unwrap_or(100).saturating_sub(1);
                let mut out = std::io::stdout();
                let _ = write!(out, "\r\x1b[2K{}", truncate_display(&line, max_cols));
                let _ = out.flush();
            }
        }

        // Flush final watch position synchronously before advancing or exiting
        if !track.is_live && duration > 0.0 {
            store::history_progress_queued(&track.video.id, time, duration, true);
        }
        store::update_settings(|s| {
            s.volume = volume;
            if s.remember_speed {
                s.last_speed = Some(speed);
            }
        });

        match next_action {
            Some(1) if idx + 1 < queue.len() => idx += 1,
            Some(-1) if idx > 0 => idx -= 1,
            _ => break 'playlist,
        }
    }

    idle_inhibit::release();
    #[cfg(windows)]
    crate::core::media_controls::shutdown();
    drop(mpv);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_correct_mpv_options_for_each_play_mode() {
        let audio = build_mpv_options(PlayMode::AudioOnly, true, 80.0, 1.0, "");
        assert!(audio.iter().any(|(k, v)| k == "vid" && v == "no"));
        assert!(audio.iter().any(|(k, v)| k == "vo" && v == "null"));

        let win = build_mpv_options(PlayMode::Window, true, 100.0, 1.0, "");
        assert!(win.iter().any(|(k, v)| k == "osc" && v == "yes"));
        assert!(win.iter().any(|(k, v)| k == "input-default-bindings" && v == "yes"));
        assert!(win.iter().any(|(k, v)| k == "input-vo-keyboard" && v == "yes"));

        let pip = build_mpv_options(PlayMode::Pip, true, 90.0, 1.25, "volume=-3.00dB");
        assert!(pip.iter().any(|(k, v)| k == "border" && v == "no"));
        assert!(pip.iter().any(|(k, v)| k == "ontop" && v == "yes"));
        assert!(pip.iter().any(|(k, v)| k == "osc" && v == "yes"));
        assert!(pip.iter().any(|(k, v)| k == "input-vo-keyboard" && v == "yes"));
        assert!(pip.iter().any(|(k, v)| k == "af" && v == "volume=-3.00dB"));

        let inline = build_mpv_options(PlayMode::Inline, true, 80.0, 1.0, "");
        assert!(inline.iter().any(|(k, v)| k == "vo" && v == "libmpv"));
    }
}

