//! Multi-mode TUI media player controller & per-tab independent playback pool.
//!
//! Supports hot-switching across all 4 display modes:
//! - **Mode A (`EmbeddedWid`)**: Native 4K60 GPU `libmpv --wid` embedded into terminal pixel bounds
//!   (Alacritty Windows `HWND` / Linux X11 `$WINDOWID`).
//! - **Mode B (`PipWindow`)**: Borderless always-on-top GPU window with 2-way TUI keyboard sync
//!   (+ Hyprland/Sway pin IPC on Wayland).
//! - **Mode C (`InlineTerminal`)**: Software `mpv_render_context` BGRA frames rendered into
//!   Sextant `2×3` / Quadrant `2×2` / Half-block `1×2` TrueColor cells + AutoCrop + Ambient RGB.
//! - **Mode D (`AudioOnly`)**: Headless audio-only (`vid=no`, `vo=null`, ~0% CPU Music Mode).
//!
//! Also implements Queue management (move, shuffle keeping current at index 0, auto-skip broken,
//! remove watched), A-B repeat, video rotation, aspect/crop, EQ + static loudness normalization,
//! Stats for Nerds, interactive SponsorBlock (`Unskip`/`Upvote`/`Downvote`), network/audio-device
//! auto-recovery, and independent per-tab playback with a 60-second background grace timer.
use super::image_pool::{ImageProtocol, detect_protocol_from_env};
use super::sextant::{BlockMode, CellGrid};
#[cfg(target_os = "linux")]
use super::video_embed::WAYLAND_PIP_APP_ID;
use super::video_embed::{
    EmbedSupport, EmbeddedSurface, capture_wayland_focused_window, detect_embed_support,
    side_window_target_for_active_monitor, snapshot_existing_side_windows,
    try_place_side_window_right,
};
use crate::core::api::music_id;
use crate::core::api::services::{self, Segment};
use crate::core::api::streams;
use crate::core::api::translate;
use crate::core::api::types::{
    CaptionTrack, MusicTrack, StreamInfo, UpcomingSlate, VideoItem, WatchInfo,
};
use crate::core::i18n::{t, tf};
use crate::core::media_session::{Snapshot as MediaSnapshot, State as MediaState};
use crate::core::player::aspect::{self, AutoCrop};
use crate::core::player::mpv::{Mpv, MpvEvent, PropValue};
use crate::core::player::playback_logic::{self, EQ_PRESETS, Rgb};
use crate::core::player::proxy;
use crate::core::{idle_inhibit, incognito, offline, store};
use crate::events::{self, AppEvent, MediaCommand, ToastAction, ToastActionKind};
use crossbeam_channel::{Receiver, Sender, unbounded};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Grace period (seconds) to keep background tab engines alive without audio stutter
/// before releasing idle/paused background engines to reclaim RAM.
pub const BACKGROUND_GRACE_SECS: u64 = 60;

/// Speed steps matching YouTube & Stream-Tube-Desktop (0.25x .. 4.0x).
pub const SPEED_STEPS: &[f64] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];

static NEXT_PLAYER_ID: AtomicU64 = AtomicU64::new(1);

/// The 4 adaptive playback display modes described in `PLAN.md` Section 3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RenderMode {
    #[default]
    Auto,
    /// Mode A: Native `libmpv --wid` overlay aligned to terminal cells (Windows/X11 Alacritty).
    EmbeddedWid,
    /// Mode B: Borderless PiP GPU window with 2-way TUI key sync (Wayland / multi-monitor).
    PipWindow,
    /// Mode C: Inline terminal video frames rendered via Sextant `2×3` / Quadrant / Half-block.
    InlineTerminal,
    /// Mode D: Headless audio-only / Music Mode (`vid=no`, `vo=null`).
    AudioOnly,
}

impl RenderMode {
    pub const MANUAL_MODES: &[Self] = &[
        Self::EmbeddedWid,
        Self::PipWindow,
        Self::InlineTerminal,
        Self::AudioOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::EmbeddedWid => "WID 4K",
            Self::PipWindow => "Side Win",
            Self::InlineTerminal => "Inline",
            Self::AudioOnly => "Audio",
        }
    }

    /// Resolves `Auto` into a concrete runtime mode based on settings & display environment.
    pub fn resolve(self, support: EmbedSupport, audio_only_setting: bool) -> Self {
        match self {
            Self::Auto => {
                if audio_only_setting {
                    Self::AudioOnly
                } else if support.can_embed_wid() {
                    Self::EmbeddedWid
                } else if support == EmbedSupport::WaylandPipOnly {
                    Self::PipWindow
                } else {
                    Self::InlineTerminal
                }
            }
            other => other,
        }
    }

    /// Protocol-aware `Auto` resolution: on Wayland terminals with Kitty Graphics Protocol
    /// (Kitty, Ghostty, WezTerm), prefers `InlineTerminal` (Kitty HD `/dev/shm` video inside
    /// the terminal viewport) instead of a separate floating PiP window.
    pub fn resolve_with_protocol(
        self,
        support: EmbedSupport,
        proto: ImageProtocol,
        audio_only_setting: bool,
    ) -> Self {
        match self {
            Self::Auto if !audio_only_setting
                && support == EmbedSupport::WaylandPipOnly
                && proto.supports_inline_hd_video() =>
            {
                Self::InlineTerminal
            }
            _ => self.resolve(support, audio_only_setting),
        }
    }

    pub fn next_manual(self, support: EmbedSupport) -> Self {
        let resolved = self.resolve(support, false);
        match resolved {
            Self::EmbeddedWid => Self::PipWindow,
            Self::PipWindow => Self::InlineTerminal,
            Self::InlineTerminal => Self::AudioOnly,
            Self::AudioOnly => {
                if support.can_embed_wid() {
                    Self::EmbeddedWid
                } else if support.can_open_native_window() {
                    Self::PipWindow
                } else {
                    Self::InlineTerminal
                }
            }
            Self::Auto => Self::InlineTerminal,
        }
    }
}

/// Live technical diagnostics displayed in the `Stats for nerds` overlay (`Shift+I`).
#[derive(Clone, Debug, Default)]
pub struct PlayerStats {
    pub video_id: String,
    pub render_mode: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub resolution: String,
    pub container_fps: f64,
    pub estimated_fps: f64,
    pub video_bitrate_kbps: f64,
    pub audio_bitrate_kbps: f64,
    pub hwdec: String,
    pub cache_secs: f64,
    pub dropped_frames: i64,
    pub current_vo: String,
    pub current_ao: String,
    pub loudness_db: Option<f64>,
    pub sponsor_segments: usize,
}

/// Metadata & playback snapshot for one tab's player session.
pub struct PlayerSession {
    pub player_id: u64,
    pub tab_id: u64,
    pub incognito: bool,
    pub mode: RenderMode,
    pub active_mode: RenderMode,
    pub video: Option<VideoItem>,
    pub watch_info: Option<WatchInfo>,
    pub stream_info: Option<StreamInfo>,
    pub offline_path: Option<String>,
    pub available_qualities: Vec<u32>,
    pub quality: u32,
    pub captions: Vec<CaptionTrack>,
    pub caption_index: Option<usize>,
    pub captions_enabled: bool,
    pub sub_text: String,
    pub sub_translated: String,
    sub_translate_cache: HashMap<String, String>,
    sub_translate_inflight: HashSet<String>,
    // Upcoming / Premiere waiting room, live viewers, RYD dislikes, Shazam
    pub upcoming_slate: Option<UpcomingSlate>,
    pub live_viewers: Option<String>,
    last_viewer_poll: Instant,
    pub dislike_count: Option<u64>,
    pub shazam_busy: bool,
    pub shazam_result: Option<MusicTrack>,
    pub shazam_error: Option<String>,
    pub eof_count: u64,
    eof_handled: bool,
    pub is_short_mode: bool,
    // Playback state
    pub loading: bool,
    pub error: Option<String>,
    pub paused: bool,
    pub buffering: bool,
    pub time: f64,
    pub duration: f64,
    pub cache_secs: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub loop_video: bool,
    pub is_live: bool,
    // Advanced video/audio tweaks
    pub ab_a: Option<f64>,
    pub ab_b: Option<f64>,
    pub rotation: u16,
    pub aspect_mode: String,
    pub auto_crop: AutoCrop,
    pub eq_preset: String,
    pub normalize_volume: bool,
    pub loudness_db: Option<f64>,
    pub show_stats: bool,
    pub stats: PlayerStats,
    pub ambient_rgb: Option<Rgb>,
    // Queue state
    pub queue: Vec<VideoItem>,
    pub queue_pos: Option<usize>,
    pub loop_queue: bool,
    pub failed_ids: HashSet<String>,
    // SponsorBlock state
    pub segments: Vec<Segment>,
    pub skipped_uuids: HashSet<String>,
    pub exempt_uuids: HashSet<String>,
    pub sb_muted_uuid: Option<String>,
    pub last_skipped: Option<(Segment, f64)>,
    // Inline frame cache & native overlay
    pub inline_grid: Option<CellGrid>,
    pub latest_kitty_frame: Option<crate::core::player::mpv::VideoFrame>,
    last_inline_size: (u16, u16),
    last_inline_serial: u64,
    last_embed_viewport: Option<(Rect, u16, u16)>,
    embed: Option<EmbeddedSurface>,
    // Live mpv handle
    mpv: Option<Arc<Mpv>>,
    // Recovery, redraw throttling & background grace tracking
    load_serial: u64,
    /// True after a new video/stream load begins until `libmpv` confirms `FileLoaded`.
    /// Prevents stale `time-pos`/`eof-reached`/`EndFile` events from the previous video
    /// from clobbering `load_serial` or triggering false error recovery.
    awaiting_file_load: bool,
    /// True once `loadfile` for the current `load_serial` has been dispatched to `libmpv`.
    load_dispatched: bool,
    recover_attempts: u8,
    fallback_tried: bool,
    live_rejoins: u8,
    ao_recovery_at: Option<Instant>,
    last_progress_save: Instant,
    last_prop_redraw: Instant,
    last_frame_redraw: Instant,
    backgrounded_at: Option<Instant>,
    pub is_foreground: bool,
    // Internal async worker channel
    async_tx: Sender<PlayerAsyncResult>,
    async_rx: Receiver<PlayerAsyncResult>,
}

enum PlayerAsyncResult {
    StreamResolved {
        serial: u64,
        video_id: String,
        result: Result<Box<StreamInfo>, String>,
        resume_at: f64,
    },
    WatchInfoLoaded {
        serial: u64,
        info: Box<WatchInfo>,
    },
    SponsorSegmentsLoaded {
        serial: u64,
        segments: Vec<Segment>,
    },
    SubtitleTranslated {
        serial: u64,
        cache_key: String,
        source_text: String,
        translated: String,
    },
    UpcomingSlateLoaded {
        serial: u64,
        slate: UpcomingSlate,
    },
    LiveViewersLoaded {
        serial: u64,
        text: String,
    },
    DislikesLoaded {
        serial: u64,
        dislikes: u64,
    },
    ShazamCompleted {
        serial: u64,
        result: Result<Option<MusicTrack>, String>,
    },
}

impl PlayerSession {
    pub fn new(tab_id: u64, incognito_tab: bool) -> Self {
        let s = store::settings_snapshot();
        let support = detect_embed_support();
        let active_mode = RenderMode::Auto.resolve_with_protocol(
            support,
            detect_protocol_from_env(),
            s.audio_only,
        );
        let (async_tx, async_rx) = unbounded();
        Self {
            player_id: NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed),
            tab_id,
            incognito: incognito_tab,
            mode: RenderMode::Auto,
            active_mode,
            video: None,
            watch_info: None,
            stream_info: None,
            offline_path: None,
            available_qualities: Vec::new(),
            quality: s.default_quality,
            captions: Vec::new(),
            caption_index: None,
            captions_enabled: s.captions_enabled,
            sub_text: String::new(),
            sub_translated: String::new(),
            sub_translate_cache: HashMap::new(),
            sub_translate_inflight: HashSet::new(),
            upcoming_slate: None,
            live_viewers: None,
            last_viewer_poll: Instant::now() - Duration::from_secs(60),
            dislike_count: None,
            shazam_busy: false,
            shazam_result: None,
            shazam_error: None,
            eof_count: 0,
            eof_handled: false,
            is_short_mode: false,
            loading: false,
            error: None,
            paused: false,
            buffering: false,
            time: 0.0,
            duration: 0.0,
            cache_secs: 0.0,
            volume: s.volume,
            muted: false,
            speed: s.default_speed,
            loop_video: s.loop_video,
            is_live: false,
            ab_a: None,
            ab_b: None,
            rotation: 0,
            aspect_mode: s.aspect_mode.clone(),
            auto_crop: AutoCrop::default(),
            eq_preset: s.eq_preset.clone(),
            normalize_volume: s.normalize_volume,
            loudness_db: None,
            show_stats: false,
            stats: PlayerStats::default(),
            ambient_rgb: None,
            queue: Vec::new(),
            queue_pos: None,
            loop_queue: false,
            failed_ids: HashSet::new(),
            segments: Vec::new(),
            skipped_uuids: HashSet::new(),
            exempt_uuids: HashSet::new(),
            sb_muted_uuid: None,
            last_skipped: None,
            inline_grid: None,
            latest_kitty_frame: None,
            last_inline_size: (0, 0),
            last_inline_serial: 0,
            last_embed_viewport: None,
            embed: None,
            mpv: None,
            load_serial: 0,
            awaiting_file_load: false,
            load_dispatched: false,
            recover_attempts: 0,
            fallback_tried: false,
            live_rejoins: 0,
            ao_recovery_at: None,
            last_progress_save: Instant::now(),
            last_prop_redraw: Instant::now() - Duration::from_secs(1),
            last_frame_redraw: Instant::now() - Duration::from_secs(1),
            backgrounded_at: None,
            is_foreground: true,
            async_tx,
            async_rx,
        }
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn is_actively_playing(&self) -> bool {
        self.mpv.is_some() && !self.paused && self.video.is_some()
    }

    /// Immediately stops the active stream and clears stale frames/metadata before loading
    /// a different route (e.g. switching from a regular Watch video into Shorts).
    pub fn stop_for_switch(&mut self) {
        self.save_progress(true);
        self.load_serial += 1;
        self.awaiting_file_load = true;
        self.load_dispatched = false;
        if let Some(mpv) = &self.mpv {
            let _ = mpv.command(&["stop"]);
        }
        self.video = None;
        self.watch_info = None;
        self.stream_info = None;
        self.inline_grid = None;
        self.latest_kitty_frame = None;
        self.last_inline_serial = 0;
        self.loading = true;
        self.error = None;
        events::request_redraw();
    }

    /// Loads `video` into this player session (preserving queue if called via queue navigation).
    pub fn play_video(
        &mut self,
        video: VideoItem,
        playlist_id: Option<String>,
        start_secs: Option<f64>,
        spawn_network: bool,
    ) {
        self.save_progress(true);
        self.load_serial += 1;
        let serial = self.load_serial;
        // Immediately stop the previous stream and fence off stale `libmpv` events
        // while the new video's streams resolve in the background.
        self.awaiting_file_load = true;
        self.load_dispatched = false;
        if let Some(mpv) = &self.mpv {
            let _ = mpv.command(&["stop"]);
        }

        let s = store::settings_snapshot();
        let vid_id = video.id.clone();
        self.video = Some(video.clone());
        self.watch_info = None;
        self.stream_info = None;
        self.loading = true;
        self.error = None;
        self.buffering = false;
        self.time = start_secs.unwrap_or(0.0);
        self.duration = video.duration_secs.unwrap_or(0) as f64;
        self.is_live = video.is_live;
        self.inline_grid = None;
        self.latest_kitty_frame = None;
        self.last_inline_serial = 0;
        events::request_redraw();
        self.sub_text.clear();
        self.sub_translated.clear();
        self.sub_translate_cache.clear();
        self.sub_translate_inflight.clear();
        self.caption_index = None;
        self.upcoming_slate = None;
        self.live_viewers = None;
        self.dislike_count = None;
        self.shazam_busy = false;
        self.shazam_result = None;
        self.shazam_error = None;
        self.ab_a = None;
        self.ab_b = None;
        self.segments.clear();
        self.skipped_uuids.clear();
        self.exempt_uuids.clear();
        self.sb_muted_uuid = None;
        self.last_skipped = None;
        self.recover_attempts = 0;
        self.fallback_tried = false;
        self.live_rejoins = 0;
        self.eof_handled = false;
        self.inline_grid = None;
        self.last_inline_serial = 0;
        self.auto_crop = AutoCrop::default();

        if self.queue.is_empty() || !self.queue.iter().any(|q| q.id == vid_id) {
            self.queue = vec![video.clone()];
            self.queue_pos = Some(0);
        } else if let Some(pos) = self.queue.iter().position(|q| q.id == vid_id) {
            self.queue_pos = Some(pos);
        }

        let resume_at = start_secs.unwrap_or_else(|| {
            if s.resume_playback && !self.incognito && !incognito::active() {
                store::resume_position(&vid_id).unwrap_or(0.0)
            } else {
                0.0
            }
        });

        if !self.incognito && !incognito::active() && s.history_enabled {
            store::history_add(&video);
        }

        // Offline fast path if saved locally and either offline or preferred.
        if let Some((path, _, offline_vid)) = offline::info_for(&vid_id)
            && offline::is_network_offline()
        {
            self.offline_path = Some(path.clone());
            self.video = Some(offline_vid);
            self.loading = false;
            if spawn_network {
                self.start_mpv_local(&path, resume_at, false);
            }
            return;
        }
        self.offline_path = None;

        if !spawn_network {
            self.loading = false;
            return;
        }

        let incog = self.incognito || incognito::global_active();

        // 1. Resolve playable streams in background.
        let tx_stream = self.async_tx.clone();
        let id_stream = vid_id.clone();
        std::thread::spawn(move || {
            let res = incognito::with_scope(incog, || streams::get_streams(&id_stream))
                .map(Box::new)
                .map_err(|e| e.to_string());
            let _ = tx_stream.send(PlayerAsyncResult::StreamResolved {
                serial,
                video_id: id_stream,
                result: res,
                resume_at,
            });
            events::request_redraw();
        });

        // 2. Fetch WatchInfo (chapters, heatmap, related, description) in parallel.
        let tx_watch = self.async_tx.clone();
        let id_watch = vid_id.clone();
        std::thread::spawn(move || {
            if let Ok(info) =
                incognito::with_scope(incog, || crate::core::api::innertube::watch_next(&id_watch, playlist_id.as_deref()))
            {
                let _ = tx_watch.send(PlayerAsyncResult::WatchInfoLoaded {
                    serial,
                    info: Box::new(info),
                });
                events::request_redraw();
            }
        });

        // 3. Fetch SponsorBlock segments in parallel.
        if s.sponsorblock {
            let cats: Vec<String> = s
                .sb_actions
                .iter()
                .filter(|(_, act)| act.as_str() != "off")
                .map(|(cat, _)| cat.clone())
                .collect();
            let server = s.sponsorblock_server.clone();
            let tx_sb = self.async_tx.clone();
            let id_sb = vid_id.clone();
            std::thread::spawn(move || {
                if let Ok(segs) = services::sponsor_segments(&id_sb, &server, &cats) {
                    let _ = tx_sb.send(PlayerAsyncResult::SponsorSegmentsLoaded {
                        serial,
                        segments: segs,
                    });
                    events::request_redraw();
                }
            });
        }

        // 4. Fetch Return YouTube Dislike count if enabled.
        if s.ryd {
            let tx_ryd = self.async_tx.clone();
            let id_ryd = vid_id;
            std::thread::spawn(move || {
                if let Ok(votes) = services::ryd_votes(&id_ryd) {
                    let _ = tx_ryd.send(PlayerAsyncResult::DislikesLoaded {
                        serial,
                        dislikes: votes.dislikes,
                    });
                    events::request_redraw();
                }
            });
        }
    }

    /// Plays a queue starting at `start_idx`.
    pub fn play_queue(&mut self, videos: Vec<VideoItem>, start_idx: usize, spawn_network: bool) {
        if videos.is_empty() {
            return;
        }
        let idx = start_idx.min(videos.len() - 1);
        let first = videos[idx].clone();
        self.queue = videos;
        self.queue_pos = Some(idx);
        self.failed_ids.clear();
        self.play_video(first, None, None, spawn_network);
    }

    /// Appends a video to the queue (deduplicating by video ID).
    pub fn enqueue(&mut self, video: VideoItem) {
        if !self.queue.iter().any(|v| v.id == video.id) {
            self.queue.push(video);
        }
    }

    /// Moves a queue item from `from` to `to`, keeping `queue_pos` aligned to the active track.
    pub fn move_queue_item(&mut self, from: usize, to: usize) {
        if from >= self.queue.len() || to >= self.queue.len() || from == to {
            return;
        }
        let active_id = self
            .queue_pos
            .and_then(|p| self.queue.get(p))
            .map(|v| v.id.clone());
        let item = self.queue.remove(from);
        self.queue.insert(to, item);
        if let Some(id) = active_id {
            self.queue_pos = self.queue.iter().position(|v| v.id == id);
        }
    }

    /// Shuffles the queue while keeping the currently playing item pinned at index `0`
    /// (matching Desktop's shuffle semantics).
    pub fn shuffle_queue_keeping_current(&mut self) {
        use rand::seq::SliceRandom;
        if self.queue.len() <= 1 {
            return;
        }
        if let Some(pos) = self.queue_pos
            && pos < self.queue.len()
        {
            self.queue.swap(0, pos);
            self.queue_pos = Some(0);
            self.queue[1..].shuffle(&mut rand::rng());
        } else {
            self.queue.shuffle(&mut rand::rng());
        }
    }

    /// Removes already-watched items from the queue (keeping the currently playing item).
    pub fn remove_watched_from_queue(&mut self) -> usize {
        let watched = store::watched_ids();
        let active_id = self
            .queue_pos
            .and_then(|p| self.queue.get(p))
            .map(|v| v.id.clone());
        let before = self.queue.len();
        self.queue
            .retain(|v| active_id.as_deref() == Some(v.id.as_str()) || !watched.contains(&v.id));
        if let Some(id) = active_id {
            self.queue_pos = self.queue.iter().position(|v| v.id == id);
        }
        before - self.queue.len()
    }

    pub fn remove_queue_item(&mut self, idx: usize) {
        if idx >= self.queue.len() {
            return;
        }
        if self.queue_pos == Some(idx) {
            return;
        }
        let active_id = self
            .queue_pos
            .and_then(|p| self.queue.get(p))
            .map(|v| v.id.clone());
        self.queue.remove(idx);
        if let Some(id) = active_id {
            self.queue_pos = self.queue.iter().position(|v| v.id == id);
        }
    }

    pub fn play_queue_index(&mut self, idx: usize, spawn_network: bool) {
        if let Some(v) = self.queue.get(idx).cloned() {
            self.queue_pos = Some(idx);
            self.play_video(v, None, None, spawn_network);
        }
    }

    pub fn play_next(&mut self, spawn_network: bool) -> bool {
        if let Some(pos) = self.queue_pos {
            // Skip past any previously failed videos.
            let len = self.queue.len();
            for offset in 1..=len {
                let next_idx = pos + offset;
                let idx = if next_idx < len {
                    next_idx
                } else if self.loop_queue && len > 0 {
                    next_idx % len
                } else {
                    break;
                };
                if idx == pos && !self.loop_queue {
                    break;
                }
                if !self.failed_ids.contains(&self.queue[idx].id) {
                    self.play_queue_index(idx, spawn_network);
                    return true;
                }
            }
        }
        // Fallback: autoplay first related video from WatchInfo.
        if store::settings_snapshot().autoplay_next
            && let Some(next_vid) = self
                .watch_info
                .as_ref()
                .and_then(|w| w.related.iter().find_map(|i| i.as_video().cloned()))
        {
            self.enqueue(next_vid.clone());
            self.play_video(next_vid, None, None, spawn_network);
            return true;
        }
        false
    }

    pub fn play_prev(&mut self, spawn_network: bool) -> bool {
        if self.time > 4.0 {
            self.seek_to(0.0);
            return true;
        }
        if let Some(pos) = self.queue_pos
            && pos > 0
        {
            self.play_queue_index(pos - 1, spawn_network);
            return true;
        }
        self.seek_to(0.0);
        false
    }

    // ───────────────────────── Hot-Switching All 4 Display Modes ─────────────────────────

    /// Hot-switches to `mode`, preserving exact playback timestamp and settings.
    pub fn set_render_mode(&mut self, mode: RenderMode, spawn_network: bool) {
        let support = detect_embed_support();
        let resolved = mode.resolve_with_protocol(support, detect_protocol_from_env(), false);
        self.mode = mode;
        if self.active_mode == resolved {
            return;
        }
        let resume_at = self.time;
        let was_paused = self.paused;
        self.active_mode = resolved;
        self.error = None;
        self.eof_handled = false;
        self.inline_grid = None;
        self.latest_kitty_frame = None;
        self.last_inline_size = (0, 0);
        self.last_inline_serial = 0;

        // Destroy old mpv & embedded surface before recreating for the new mode.
        self.teardown_engine();

        if !spawn_network {
            return;
        }
        if let Some(path) = self.offline_path.clone() {
            self.start_mpv_local(&path, resume_at, was_paused);
        } else if let Some(info) = self.stream_info.clone() {
            self.start_mpv_stream(&info, resume_at, was_paused);
            if self.captions_enabled && !self.captions.is_empty() {
                let idx = self.caption_index.or_else(|| self.pick_preferred_caption_index());
                self.select_caption_track(idx);
            }
        }
        events::request_redraw();
    }

    pub fn cycle_render_mode(&mut self, spawn_network: bool) -> RenderMode {
        let support = detect_embed_support();
        let next = self.active_mode.next_manual(support);
        self.set_render_mode(next, spawn_network);
        self.active_mode
    }

    /// Synchronizes the native `--wid` overlay (Windows/X11) with the exact TUI video rectangle.
    pub fn sync_embed_bounds(&mut self, rect: Option<Rect>, term_cols: u16, term_rows: u16) {
        if let Some(r) = rect
            && term_cols > 0
            && term_rows > 0
        {
            self.last_embed_viewport = Some((r, term_cols, term_rows));
        }
        if self.active_mode != RenderMode::EmbeddedWid {
            if let Some(embed) = &mut self.embed {
                embed.set_visible(false);
            }
            return;
        }
        if let Some(embed) = &mut self.embed {
            match rect {
                Some(r) if self.is_foreground && self.mpv.is_some() => {
                    embed.sync_bounds(r, term_cols, term_rows, true);
                }
                _ => embed.set_visible(false),
            }
        }
    }

    /// Updates the cached HD BGRA frame for Kitty Graphics Protocol (`t=s` SHM / `t=d`) inline playback.
    /// Requests exact 1:1 terminal cell pixel resolution (`cols * cell_w × rows * cell_h`, up to `1280×720`)
    /// so `libmpv` letterboxes cleanly with zero aspect-ratio distortion.
    pub fn update_inline_frame_kitty(&mut self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) {
        if self.active_mode != RenderMode::InlineTerminal || cols < 4 || rows < 2 {
            return;
        }
        let Some(mpv) = &self.mpv else {
            return;
        };
        let (max_w, max_h) = crate::tui::kitty_video::max_kitty_video_pixels();
        let target_w = ((cols as u32) * (cell_w.max(4) as u32)).clamp(160, max_w);
        let target_h = ((rows as u32) * (cell_h.max(8) as u32)).clamp(90, max_h);
        if self.last_inline_size != (cols, rows) {
            mpv.set_render_size(target_w, target_h);
            self.last_inline_size = (cols, rows);
        }
        if let Some(frame) = mpv.take_frame()
            && (frame.picture_serial != self.last_inline_serial || self.latest_kitty_frame.is_none())
        {
            self.last_inline_serial = frame.picture_serial;
            self.latest_kitty_frame = Some(frame);
        }
    }

    /// Updates the inline Sextant/Quadrant/Half-block `CellGrid` from `libmpv`'s latest BGRA frame.
    pub fn update_inline_frame(&mut self, cols: u16, rows: u16, block_mode: BlockMode) {
        if self.active_mode != RenderMode::InlineTerminal || cols < 4 || rows < 2 {
            return;
        }
        let Some(mpv) = &self.mpv else {
            return;
        };
        let target_w = ((cols as u32) * block_mode.subpixels_x()).clamp(32, 640);
        let target_h = ((rows as u32) * block_mode.subpixels_y()).clamp(24, 360);
        if self.last_inline_size != (cols, rows) {
            mpv.set_render_size(target_w, target_h);
            self.last_inline_size = (cols, rows);
        }
        if let Some(frame) = mpv.take_frame()
            && (frame.picture_serial != self.last_inline_serial || self.inline_grid.is_none())
        {
            self.last_inline_serial = frame.picture_serial;
            self.inline_grid = Some(CellGrid::from_bgra_frame(
                &frame.data,
                frame.width,
                frame.height,
                cols,
                rows,
                block_mode,
            ));
        }
    }

    // ───────────────────────── Playback Controls ─────────────────────────

    pub fn toggle_pause(&mut self) {
        self.set_paused(!self.paused);
    }

    pub fn set_paused(&mut self, paused: bool) {
        // If the user closed the Mode B Side Window (X) or VO shut down earlier,
        // pressing Play (`paused == false`) seamlessly reopens playback at `self.time`.
        if !paused && self.mpv.is_none() && !self.loading && self.video.is_some() {
            let resume_at = self.time;
            if let Some(path) = self.offline_path.clone() {
                self.start_mpv_local(&path, resume_at, false);
                return;
            }
            if let Some(info) = self.stream_info.clone() {
                self.start_mpv_stream(&info, resume_at, false);
                if self.captions_enabled && !self.captions.is_empty() {
                    let idx = self.caption_index.or_else(|| self.pick_preferred_caption_index());
                    self.select_caption_track(idx);
                }
                return;
            }
        }
        self.paused = paused;
        if let Some(mpv) = &self.mpv {
            mpv.set_flag("pause", paused);
        }
        self.sync_os_media();
    }

    pub fn seek_to(&mut self, seconds: f64) {
        let clamped = if self.duration > 0.0 {
            seconds.clamp(0.0, self.duration)
        } else {
            seconds.max(0.0)
        };
        self.time = clamped;
        self.eof_handled = false;
        if let Some(mpv) = &self.mpv {
            let s = format!("{clamped:.3}");
            let _ = mpv.command(&["seek", &s, "absolute"]);
        }
    }

    pub fn seek_by(&mut self, delta: f64) {
        self.seek_to(self.time + delta);
    }

    pub fn set_volume(&mut self, vol: f64) {
        self.volume = vol.clamp(0.0, 150.0);
        if let Some(mpv) = &self.mpv {
            mpv.set_f64("volume", self.volume);
        }
        store::update_settings(|s| s.volume = self.volume);
    }

    pub fn adjust_volume(&mut self, delta: f64) {
        self.set_volume(self.volume + delta);
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(mpv) = &self.mpv {
            mpv.set_flag("mute", self.muted);
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.clamp(0.25, 4.0);
        if let Some(mpv) = &self.mpv {
            mpv.set_f64("speed", self.speed);
            mpv.set_high_speed_pacing(self.speed > 1.05);
        }
    }

    pub fn step_speed(&mut self, faster: bool) {
        let next = if faster {
            SPEED_STEPS
                .iter()
                .copied()
                .find(|&s| s > self.speed + 0.01)
                .unwrap_or(*SPEED_STEPS.last().unwrap_or(&4.0))
        } else {
            SPEED_STEPS
                .iter()
                .rev()
                .copied()
                .find(|&s| s < self.speed - 0.01)
                .unwrap_or(SPEED_STEPS[0])
        };
        self.set_speed(next);
    }

    pub fn reset_speed(&mut self) {
        self.set_speed(1.0);
    }

    pub fn toggle_loop(&mut self) {
        self.loop_video = !self.loop_video;
        if let Some(mpv) = &self.mpv {
            mpv.set("loop-file", if self.loop_video { "inf" } else { "no" });
        }
    }

    pub fn toggle_captions(&mut self) {
        self.captions_enabled = !self.captions_enabled;
        store::update_settings(|s| s.captions_enabled = self.captions_enabled);
        if self.captions_enabled && self.caption_index.is_none() && !self.captions.is_empty() {
            let idx = self.pick_preferred_caption_index();
            self.select_caption_track(idx);
        } else if !self.captions_enabled {
            self.sub_text.clear();
            self.sub_translated.clear();
            self.clear_mpv_osd();
        }
        self.apply_caption_visibility();
    }

    fn pick_preferred_caption_index(&self) -> Option<usize> {
        if self.captions.is_empty() {
            return None;
        }
        let pref = store::settings_snapshot().captions_lang.to_ascii_lowercase();
        if !pref.is_empty()
            && let Some(idx) = self
                .captions
                .iter()
                .position(|c| c.lang.to_ascii_lowercase().starts_with(&pref))
        {
            return Some(idx);
        }
        if let Some(def) = self
            .stream_info
            .as_ref()
            .and_then(|s| s.default_caption_index)
            .filter(|&i| i < self.captions.len())
        {
            return Some(def);
        }
        self.captions
            .iter()
            .position(|c| !c.auto)
            .or(Some(0))
    }

    /// Selects a YouTube caption track and loads it through StreamTube's normalizing caption proxy.
    pub fn select_caption_track(&mut self, index: Option<usize>) {
        self.caption_index = index.filter(|&i| i < self.captions.len());
        self.sub_text.clear();
        self.sub_translated.clear();
        self.clear_mpv_osd();
        let Some(mpv) = &self.mpv else { return };
        if let Some(i) = self.caption_index
            && let Some(track) = self.captions.get(i)
        {
            let url = proxy::local_caption(track, false);
            let _ = mpv.command(&["sub-remove"]);
            let _ = mpv.command(&["sub-add", &url, "select"]);
            self.captions_enabled = true;
            self.apply_caption_visibility();
        } else {
            let _ = mpv.command(&["sub-remove"]);
            self.captions_enabled = false;
            self.apply_caption_visibility();
        }
    }

    /// Cycles across available caption tracks (`Off` -> track 0 -> track 1 -> ... -> `Off`).
    pub fn cycle_caption_track(&mut self) -> String {
        if self.captions.is_empty() {
            self.toggle_captions();
            return if self.captions_enabled {
                t("Captions on").to_string()
            } else {
                t("No captions available").to_string()
            };
        }
        let next = match (self.captions_enabled, self.caption_index) {
            (false, _) => Some(0),
            (true, None) => Some(0),
            (true, Some(i)) if i + 1 < self.captions.len() => Some(i + 1),
            (true, Some(_)) => None,
        };
        self.select_caption_track(next);
        match self.caption_index.and_then(|i| self.captions.get(i)) {
            Some(c) => format!("CC: {} ({})", c.name, c.lang),
            None => format!("CC: {}", t("Off")),
        }
    }

    /// Toggles real-time subtitle translation and refreshes OSD / inline lines immediately.
    pub fn toggle_sub_translate(&mut self) -> bool {
        let next = !store::settings_snapshot().sub_translate;
        store::update_settings(|s| s.sub_translate = next);
        self.apply_caption_visibility();
        if next {
            let cur = self.sub_text.clone();
            if !cur.is_empty() {
                self.request_subtitle_translation(&cur);
            }
        } else {
            self.sub_translated.clear();
            self.clear_mpv_osd();
        }
        self.sync_mpv_bilingual_osd();
        next
    }

    /// Toggles bilingual display (original + translated subtitle together).
    pub fn toggle_sub_bilingual(&mut self) -> bool {
        let next = !store::settings_snapshot().sub_bilingual;
        store::update_settings(|s| s.sub_bilingual = next);
        self.sync_mpv_bilingual_osd();
        next
    }

    /// Re-evaluates subtitle translation when settings change from the `🌐` Quick Translate modal.
    pub fn on_translation_settings_changed(&mut self) {
        self.sub_translate_cache.clear();
        self.sub_translate_inflight.clear();
        self.sub_translated.clear();
        self.apply_caption_visibility();
        let cur = self.sub_text.clone();
        if store::settings_snapshot().sub_translate && !cur.is_empty() {
            self.request_subtitle_translation(&cur);
        } else {
            self.clear_mpv_osd();
        }
    }

    fn apply_caption_visibility(&self) {
        let Some(mpv) = &self.mpv else { return };
        let sub_tr = store::settings_snapshot().sub_translate;
        // When real-time translation is active on a native GPU window (EmbeddedWid / PipWindow),
        // hide libmpv's raw untranslated subtitle layer and render our bilingual OSD instead
        // so the two layers never collide.
        let use_osd = sub_tr
            && matches!(
                self.active_mode,
                RenderMode::EmbeddedWid | RenderMode::PipWindow
            );
        mpv.set_flag("sub-visibility", self.captions_enabled && !use_osd);
        if use_osd {
            mpv.set("osd-align-x", "center");
            mpv.set("osd-align-y", "bottom");
            mpv.set("osd-bar", "no");
            mpv.set("osd-margin-y", "36");
            mpv.set("osd-font-size", "36");
        }
    }

    fn clear_mpv_osd(&self) {
        if let Some(mpv) = &self.mpv
            && matches!(
                self.active_mode,
                RenderMode::EmbeddedWid | RenderMode::PipWindow
            )
        {
            let _ = mpv.command(&["show-text", "", "0"]);
        }
    }

    /// Synchronizes the bilingual subtitle overlay onto native `libmpv` windows (`EmbeddedWid` / `PipWindow`).
    pub fn sync_mpv_bilingual_osd(&self) {
        let s = store::settings_snapshot();
        if !self.captions_enabled
            || !s.sub_translate
            || !matches!(
                self.active_mode,
                RenderMode::EmbeddedWid | RenderMode::PipWindow
            )
        {
            return;
        }
        let Some(mpv) = &self.mpv else { return };
        let lines = self.bilingual_subtitle_lines();
        if lines.is_empty() {
            let _ = mpv.command(&["show-text", "", "0"]);
        } else {
            let joined: String = lines
                .into_iter()
                .map(|(txt, _)| txt)
                .collect::<Vec<_>>()
                .join("\n");
            let _ = mpv.command(&["show-text", &joined, "7000"]);
        }
    }

    /// Returns `(line_text, is_translated)` pairs for aligned bilingual display in both TUI & mpv OSD.
    pub fn bilingual_subtitle_lines(&self) -> Vec<(String, bool)> {
        if !self.captions_enabled {
            return Vec::new();
        }
        let orig = self.sub_text.trim();
        if orig.is_empty() {
            return Vec::new();
        }
        let s = store::settings_snapshot();
        let trans = self.sub_translated.trim();
        let mut out = Vec::new();
        if s.sub_translate && !trans.is_empty() && trans != orig {
            if s.sub_bilingual {
                for l in orig.lines().filter(|l| !l.trim().is_empty()) {
                    out.push((l.trim().to_string(), false));
                }
            }
            for l in trans.lines().filter(|l| !l.trim().is_empty()) {
                out.push((l.trim().to_string(), true));
            }
        } else {
            for l in orig.lines().filter(|l| !l.trim().is_empty()) {
                out.push((l.trim().to_string(), false));
            }
        }
        out
    }

    fn request_subtitle_translation(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !translate::is_translatable(trimmed) {
            self.sub_translated.clear();
            return;
        }
        let s = store::settings_snapshot();
        if !s.sub_translate {
            return;
        }
        let (target_code, _) = translate::configured_sub_target();
        let engine = s.sub_translate_engine.clone();
        let source_lang = self
            .caption_index
            .and_then(|i| self.captions.get(i))
            .map(|c| translate::normalize_source_code(&c.lang))
            .unwrap_or_else(|| "auto".to_string());
        if source_lang == target_code {
            self.sub_translated.clear();
            return;
        }
        let cache_key = format!("{source_lang}:{target_code}:{engine}:{trimmed}");
        if let Some(cached) = self.sub_translate_cache.get(&cache_key) {
            self.sub_translated = cached.clone();
            self.sync_mpv_bilingual_osd();
            return;
        }
        if !self.sub_translate_inflight.insert(cache_key.clone()) {
            return;
        }
        let serial = self.load_serial;
        let tx = self.async_tx.clone();
        let text = trimmed.to_string();
        let target = target_code.to_string();
        std::thread::spawn(move || {
            if let Ok(translated) =
                translate::translate_with_source_and_engine(&text, &source_lang, &target, &engine)
            {
                let _ = tx.send(PlayerAsyncResult::SubtitleTranslated {
                    serial,
                    cache_key,
                    source_text: text,
                    translated,
                });
                events::request_redraw();
            }
        });
    }

    /// Triggers pure-Rust Shazam v2 audio recognition at the current playback timestamp.
    pub fn identify_music_shazam(&mut self) {
        if self.shazam_busy {
            return;
        }
        let Some(info) = self.stream_info.clone() else {
            self.shazam_error = Some(t("Stream not loaded yet").to_string());
            return;
        };
        self.shazam_busy = true;
        self.shazam_error = None;
        let at = self.time;
        let serial = self.load_serial;
        let tx = self.async_tx.clone();
        events::toast(t("Listening for music (Shazam v2)…").to_string());
        std::thread::spawn(move || {
            let res = music_id::recognize_from_stream(&info, at).map_err(|e| e.to_string());
            let _ = tx.send(PlayerAsyncResult::ShazamCompleted {
                serial,
                result: res,
            });
            events::request_redraw();
        });
    }

    /// Periodically refreshes concurrent live viewer count (every 30s).
    pub fn poll_live_viewers(&mut self) {
        if !self.is_live
            || !store::settings_snapshot().show_live_viewers
            || self.last_viewer_poll.elapsed() < Duration::from_secs(30)
        {
            return;
        }
        let Some(vid_id) = self.video.as_ref().map(|v| v.id.clone()) else {
            return;
        };
        self.last_viewer_poll = Instant::now();
        let serial = self.load_serial;
        let tx = self.async_tx.clone();
        std::thread::spawn(move || {
            if let Some(text) = crate::core::api::innertube::live_viewer_count(&vid_id) {
                let _ = tx.send(PlayerAsyncResult::LiveViewersLoaded { serial, text });
                events::request_redraw();
            }
        });
    }

    /// Re-checks whether an upcoming premiere or scheduled live stream has started.
    pub fn check_upcoming_live(&mut self, spawn_network: bool) {
        let Some(v) = self.video.clone() else { return };
        streams::clear_upcoming_slate(&v.id);
        streams::invalidate(&v.id);
        self.upcoming_slate = None;
        self.play_video(v, None, None, spawn_network);
    }

    pub fn jump_to_live(&mut self) {
        if !self.is_live {
            return;
        }
        if let Some(mpv) = &self.mpv {
            if self.duration > 2.0 {
                let target = format!("{:.2}", (self.duration - 1.0).max(0.0));
                let _ = mpv.command(&["seek", &target, "absolute"]);
            } else {
                let _ = mpv.command(&["seek", "100", "absolute-percent"]);
            }
        }
    }

    pub fn frame_step(&mut self, forward: bool) {
        if let Some(mpv) = &self.mpv {
            self.paused = true;
            let _ = mpv.command(&[if forward { "frame-step" } else { "frame-back-step" }]);
        }
    }

    pub fn next_chapter(&mut self) {
        let Some(info) = &self.watch_info else { return };
        if let Some(ch) = info.chapters.iter().find(|c| c.start > self.time + 1.0) {
            let target = ch.start;
            self.seek_to(target);
        }
    }

    pub fn prev_chapter(&mut self) {
        let Some(info) = &self.watch_info else { return };
        if let Some(ch) = info
            .chapters
            .iter()
            .rev()
            .find(|c| c.start < self.time - 2.0)
        {
            let target = ch.start;
            self.seek_to(target);
        } else {
            self.seek_to(0.0);
        }
    }

    // ───────────────────────── A-B Repeat, Rotation, Aspect, EQ, Quality ─────────────────────────

    pub fn mark_a(&mut self) {
        self.ab_a = Some(self.time);
        if let Some(b) = self.ab_b
            && b <= self.time
        {
            self.ab_b = None;
        }
    }

    pub fn mark_b(&mut self) {
        if let Some(a) = self.ab_a
            && self.time > a + 0.2
        {
            self.ab_b = Some(self.time);
            self.seek_to(a);
        } else {
            self.ab_a = Some(self.time);
        }
    }

    pub fn clear_ab(&mut self) {
        self.ab_a = None;
        self.ab_b = None;
    }

    pub fn rotate_next(&mut self) {
        self.rotation = (self.rotation + 90) % 360;
        if let Some(mpv) = &self.mpv {
            mpv.set("video-rotate", &self.rotation.to_string());
        }
    }

    pub fn cycle_aspect_mode(&mut self) -> &'static str {
        let next = aspect::next_mode(&self.aspect_mode);
        self.aspect_mode = next.to_string();
        store::update_settings(|s| s.aspect_mode = next.to_string());
        self.apply_aspect_to_mpv();
        aspect::label(next)
    }

    fn apply_aspect_to_mpv(&self) {
        let Some(mpv) = &self.mpv else { return };
        match self.aspect_mode.as_str() {
            "fill" => {
                mpv.set("video-aspect-override", "-1");
                mpv.set_f64("panscan", 1.0);
                mpv.set("keepaspect", "yes");
            }
            "stretch" => {
                mpv.set_f64("panscan", 0.0);
                mpv.set("keepaspect", "no");
            }
            "21:9" => {
                mpv.set("keepaspect", "yes");
                mpv.set_f64("panscan", 0.0);
                mpv.set("video-aspect-override", "2.39");
            }
            "18:9" => {
                mpv.set("keepaspect", "yes");
                mpv.set_f64("panscan", 0.0);
                mpv.set("video-aspect-override", "2.0");
            }
            "32:9" => {
                mpv.set("keepaspect", "yes");
                mpv.set_f64("panscan", 0.0);
                mpv.set("video-aspect-override", "3.555");
            }
            "auto" => {
                mpv.set("keepaspect", "yes");
                mpv.set("video-aspect-override", "-1");
                let (tx, ty) = self.auto_crop.trim;
                if ty > 0.01 || tx > 0.01 {
                    mpv.set_f64("panscan", ((ty.max(tx)) * 2.0).clamp(0.0, 1.0) as f64);
                } else {
                    mpv.set_f64("panscan", 0.0);
                }
            }
            _ => {
                mpv.set("keepaspect", "yes");
                mpv.set("video-aspect-override", "-1");
                mpv.set_f64("panscan", 0.0);
            }
        }
    }

    pub fn cycle_eq_preset(&mut self) -> &'static str {
        let idx = EQ_PRESETS
            .iter()
            .position(|(k, _, _)| *k == self.eq_preset)
            .unwrap_or(0);
        let (next_id, next_label, _) = EQ_PRESETS[(idx + 1) % EQ_PRESETS.len()];
        self.eq_preset = next_id.to_string();
        store::update_settings(|s| s.eq_preset = next_id.to_string());
        self.apply_audio_filter();
        next_label
    }

    pub fn toggle_normalize_volume(&mut self) -> bool {
        self.normalize_volume = !self.normalize_volume;
        store::update_settings(|s| s.normalize_volume = self.normalize_volume);
        self.apply_audio_filter();
        self.normalize_volume
    }

    fn apply_audio_filter(&self) {
        if let Some(mpv) = &self.mpv {
            let af =
                playback_logic::audio_filter(&self.eq_preset, self.normalize_volume, self.loudness_db);
            mpv.set("af", &af);
        }
    }

    pub fn step_quality(&mut self, higher: bool, spawn_network: bool) -> Option<u32> {
        if self.available_qualities.is_empty() {
            return None;
        }
        let next = if higher {
            self.available_qualities
                .iter()
                .copied()
                .find(|&q| q > self.quality)
        } else {
            self.available_qualities
                .iter()
                .rev()
                .copied()
                .find(|&q| q < self.quality)
        }?;
        self.set_quality(next, spawn_network);
        Some(next)
    }

    pub fn set_quality(&mut self, height: u32, spawn_network: bool) {
        self.quality = height;
        store::update_settings(|s| s.default_quality = height);
        if spawn_network
            && let Some(info) = self.stream_info.clone()
        {
            let resume = self.time;
            let was_paused = self.paused;
            self.start_mpv_stream(&info, resume, was_paused);
        }
    }

    pub fn refresh_stats(&mut self) {
        let mut st = PlayerStats {
            video_id: self
                .video
                .as_ref()
                .map(|v| v.id.clone())
                .unwrap_or_default(),
            render_mode: self.active_mode.label().to_string(),
            loudness_db: self.loudness_db,
            sponsor_segments: self.segments.len(),
            cache_secs: self.cache_secs,
            ..Default::default()
        };
        if let Some(mpv) = &self.mpv {
            st.video_codec = mpv.get_string("video-codec").unwrap_or_default();
            st.audio_codec = mpv.get_string("audio-codec").unwrap_or_default();
            let w = mpv.get_f64("video-params/w").unwrap_or(0.0) as u32;
            let h = mpv.get_f64("video-params/h").unwrap_or(0.0) as u32;
            if w > 0 && h > 0 {
                st.resolution = format!("{w}×{h}");
            }
            st.container_fps = mpv.get_f64("container-fps").unwrap_or(0.0);
            st.estimated_fps = mpv.get_f64("estimated-vf-fps").unwrap_or(0.0);
            st.video_bitrate_kbps = mpv.get_f64("video-bitrate").unwrap_or(0.0) / 1000.0;
            st.audio_bitrate_kbps = mpv.get_f64("audio-bitrate").unwrap_or(0.0) / 1000.0;
            st.hwdec = mpv.get_string("hwdec-current").unwrap_or_else(|| "sw".into());
            st.dropped_frames = mpv.get_f64("frame-drop-count").unwrap_or(0.0) as i64;
            st.current_vo = mpv.get_string("current-vo").unwrap_or_default();
            st.current_ao = mpv.get_string("current-ao").unwrap_or_default();
            if let Some(c) = mpv.get_f64("demuxer-cache-duration") {
                st.cache_secs = c;
            }
        }
        self.stats = st;
    }

    // ───────────────────────── SponsorBlock Evaluation & Voting ─────────────────────────

    fn evaluate_sponsorblock(&mut self) {
        let settings = store::settings_snapshot();
        if !settings.sponsorblock || self.segments.is_empty() {
            return;
        }
        let t = self.time;

        // Check active mute segment release.
        if let Some(muted_uuid) = self.sb_muted_uuid.clone() {
            let still_inside = self
                .segments
                .iter()
                .any(|s| s.uuid == muted_uuid && t >= s.start && t < s.end);
            if !still_inside {
                self.sb_muted_uuid = None;
                if !self.muted
                    && let Some(mpv) = &self.mpv
                {
                    mpv.set_flag("mute", false);
                }
            }
        }

        let candidate = self
            .segments
            .iter()
            .find(|seg| {
                t >= seg.start
                    && t < seg.end - 0.35
                    && (seg.end - seg.start) >= settings.sb_min_duration
                    && !self.skipped_uuids.contains(&seg.uuid)
                    && !self.exempt_uuids.contains(&seg.uuid)
            })
            .cloned();

        let Some(seg) = candidate else {
            return;
        };
        let action = settings
            .sb_actions
            .get(&seg.category)
            .map(String::as_str)
            .unwrap_or("off");

        if seg.action == "mute" {
            self.sb_muted_uuid = Some(seg.uuid.clone());
            if let Some(mpv) = &self.mpv {
                mpv.set_flag("mute", true);
            }
            return;
        }

        match action {
            "skip" => {
                let from_time = t;
                self.skipped_uuids.insert(seg.uuid.clone());
                self.last_skipped = Some((seg.clone(), from_time));
                self.seek_to(seg.end);

                let server = settings.sponsorblock_server.clone();
                let uuid = seg.uuid.clone();
                std::thread::spawn(move || services::sponsor_viewed(&server, &uuid));

                if settings.sb_notify {
                    let cat_name = services::sponsor_category_name(&seg.category);
                    events::toast_with_actions_for(
                        tf!("Skipped {0}", cat_name),
                        vec![
                            ToastAction {
                                label: crate::core::i18n::t("Unskip").to_string(),
                                kind: ToastActionKind::Custom(format!(
                                    "sb_unskip:{}:{}",
                                    self.player_id, seg.uuid
                                )),
                            },
                            ToastAction {
                                label: "👍".to_string(),
                                kind: ToastActionKind::Custom(format!("sb_vote_up:{}", seg.uuid)),
                            },
                            ToastAction {
                                label: "👎".to_string(),
                                kind: ToastActionKind::Custom(format!("sb_vote_down:{}", seg.uuid)),
                            },
                        ],
                        Duration::from_secs(7),
                    );
                }
            }
            "ask" => {
                self.skipped_uuids.insert(seg.uuid.clone());
                let cat_name = services::sponsor_category_name(&seg.category);
                events::toast_with_actions_for(
                    format!("SponsorBlock: {cat_name}"),
                    vec![
                        ToastAction {
                            label: crate::core::i18n::t("Skip").to_string(),
                            kind: ToastActionKind::Custom(format!(
                                "sb_skip:{}:{:.2}",
                                self.player_id, seg.end
                            )),
                        },
                        ToastAction {
                            label: "👍".to_string(),
                            kind: ToastActionKind::Custom(format!("sb_vote_up:{}", seg.uuid)),
                        },
                        ToastAction {
                            label: "👎".to_string(),
                            kind: ToastActionKind::Custom(format!("sb_vote_down:{}", seg.uuid)),
                        },
                    ],
                    Duration::from_secs(8),
                );
            }
            _ => {}
        }
    }

    /// Votes up (`+`) or down (`-`) on the most recently skipped SponsorBlock segment.
    pub fn vote_last_sponsor(&self, up: bool) -> bool {
        let Some((seg, _)) = &self.last_skipped else {
            return false;
        };
        let s = store::settings_snapshot();
        let server = s.sponsorblock_server.clone();
        let uid = if s.sb_user_id.is_empty() {
            let new_id = services::new_sb_user_id();
            store::update_settings(|st| st.sb_user_id = new_id.clone());
            new_id
        } else {
            s.sb_user_id.clone()
        };
        let uuid = seg.uuid.clone();
        std::thread::spawn(move || {
            let _ = services::sponsor_vote(&server, &uuid, &uid, up);
        });
        true
    }

    /// Reverses the most recent SponsorBlock auto-skip and exempts that segment from re-skipping.
    pub fn unskip_last(&mut self) -> bool {
        let Some((seg, from_time)) = self.last_skipped.take() else {
            return false;
        };
        self.exempt_uuids.insert(seg.uuid);
        self.seek_to(from_time);
        true
    }

    /// Submits a SponsorBlock Upvote (`true`) or Downvote (`false`) in the background.
    pub fn vote_segment(uuid: String, up: bool) {
        let mut settings = store::settings_snapshot().as_ref().clone();
        if settings.sb_user_id.trim().is_empty() {
            let fresh = services::new_sb_user_id();
            store::update_settings(|s| s.sb_user_id = fresh.clone());
            settings.sb_user_id = fresh;
        }
        let server = settings.sponsorblock_server;
        let uid = settings.sb_user_id;
        std::thread::spawn(move || match services::sponsor_vote(&server, &uuid, &uid, up) {
            Ok(()) => events::toast(if up {
                "SponsorBlock: Upvoted 👍"
            } else {
                "SponsorBlock: Downvoted 👎"
            }),
            Err(e) => events::toast(format!("SponsorBlock vote failed: {e}")),
        });
    }

    /// Captures a screenshot via `libmpv` (including subtitles) into the current directory or mpv's configured folder.
    pub fn take_screenshot(&self) -> bool {
        let Some(mpv) = &self.mpv else {
            return false;
        };
        mpv.command(&["screenshot", "subtitles"]).is_ok()
    }

    // ───────────────────────── Internal mpv Engine Construction ─────────────────────────

    fn start_mpv_local(&mut self, file_path: &str, resume_at: f64, start_paused: bool) {
        let Some(mpv) = self.ensure_mpv() else {
            return;
        };
        self.apply_playback_props(&mpv);
        mpv.set(
            "vid",
            if self.active_mode == RenderMode::AudioOnly {
                "no"
            } else {
                "auto"
            },
        );
        if self.active_mode == RenderMode::PipWindow {
            let title_str = self
                .video
                .as_ref()
                .map(|v| format!("StreamTube Video — {}", v.title))
                .unwrap_or_else(|| "StreamTube Video".to_string());
            mpv.set("title", &title_str);
        }
        mpv.set_flag("pause", start_paused);
        if resume_at > 1.0 {
            mpv.set("start", &format!("{resume_at:.2}"));
        } else {
            mpv.set("start", "none");
        }
        self.eof_handled = false;
        self.awaiting_file_load = true;
        self.load_dispatched = true;
        let _ = mpv.command(&["loadfile", file_path, "replace"]);
        self.paused = start_paused;
        self.sync_os_media();
        events::request_redraw();
    }

    fn start_mpv_stream(&mut self, info: &StreamInfo, resume_at: f64, start_paused: bool) {
        let s = store::settings_snapshot();
        let audio_only = self.active_mode == RenderMode::AudioOnly;
        let is_short = self.is_short_mode && !info.is_live;
        let selected = streams::playback_stream(
            info,
            self.quality,
            &s.codec_pref,
            None,
            audio_only,
            false,
        );
        // Use single EDL / proxied URL + 2-arg `loadfile <url> replace` (matching Stream-Tube-Desktop)
        // so playback works identically across ALL libmpv versions (0.32..0.42+ on Linux & Windows).
        let source_url = match selected {
            Some(streams::PlaybackStream::Hls(url)) => {
                let audio = streams::hls_audio_choice(info, None);
                let src = proxy::local_hls(url, self.quality, audio.as_deref());
                if !is_short && !info.is_live && src != url {
                    proxy::prefetch_opening(url, self.quality, audio.as_deref(), false, resume_at);
                }
                Some(src)
            }
            Some(streams::PlaybackStream::Muxed(fmt)) => {
                if !is_short && !info.is_live {
                    proxy::prefetch_adaptive_opening(&[(&fmt.url, fmt.content_length)]);
                }
                Some(proxy::local_url(&fmt.url, fmt.content_length, &fmt.mime))
            }
            Some(streams::PlaybackStream::Adaptive(video, audio)) => {
                if !is_short && !info.is_live {
                    let mut targets: Vec<(&str, Option<u64>)> = Vec::with_capacity(2);
                    if let Some(vf) = video {
                        targets.push((&vf.url, vf.content_length));
                    }
                    if let Some(af) = audio {
                        targets.push((&af.url, af.content_length));
                    }
                    if !targets.is_empty() {
                        proxy::prefetch_adaptive_opening(&targets);
                    }
                }
                streams::mpv_source(video, audio, info.length_secs)
            }
            None => None,
        };
        let Some(source_url) = source_url else {
            self.error = Some("No compatible media stream found".into());
            self.loading = false;
            return;
        };

        let Some(mpv) = self.ensure_mpv() else {
            return;
        };
        self.apply_playback_props(&mpv);
        mpv.set("vid", if audio_only { "no" } else { "auto" });
        // Cap lavf probe duration so HLS/DASH/EDL streams open promptly (matches Desktop).
        if !info.is_live {
            mpv.set(
                "demuxer-lavf-analyzeduration",
                if info.hls_only { "0.8" } else { "1.0" },
            );
            mpv.set("cache-secs", "40");
        } else {
            mpv.set("cache-secs", "30");
        }
        if self.active_mode == RenderMode::PipWindow {
            let title_str = self
                .video
                .as_ref()
                .map(|v| format!("StreamTube Video — {}", v.title))
                .unwrap_or_else(|| "StreamTube Video".to_string());
            mpv.set("title", &title_str);
        }
        mpv.set_flag("pause", start_paused);

        if resume_at > 1.0 && !info.is_live {
            mpv.set("start", &format!("{resume_at:.2}"));
        } else {
            mpv.set("start", "none");
        }
        self.eof_handled = false;
        self.awaiting_file_load = true;
        self.load_dispatched = true;
        let _ = mpv.command(&["loadfile", &source_url, "replace"]);
        self.paused = start_paused;
        self.loading = false;
        self.sync_os_media();
        events::request_redraw();
    }

    /// Re-resolves the active video's stream (optionally via `yt-dlp` fallback) without resetting
    /// `recover_attempts` / `fallback_tried` / `live_rejoins` counters.
    fn recover_stream_at(&mut self, resume_at: f64, use_ytdlp: bool, spawn_network: bool) {
        if !spawn_network {
            return;
        }
        let Some(vid_id) = self.video.as_ref().map(|v| v.id.clone()) else {
            return;
        };
        streams::invalidate(&vid_id);
        self.load_serial += 1;
        let serial = self.load_serial;
        self.awaiting_file_load = true;
        self.load_dispatched = false;
        self.loading = true;
        self.error = None;
        self.eof_handled = false;
        let incog = self.incognito || incognito::global_active();
        let tx = self.async_tx.clone();
        std::thread::spawn(move || {
            let res = incognito::with_scope(incog, || {
                if use_ytdlp {
                    streams::ytdlp_streams(&vid_id)
                } else {
                    streams::get_streams(&vid_id)
                }
            })
            .map(Box::new)
            .map_err(|e| e.to_string());
            let _ = tx.send(PlayerAsyncResult::StreamResolved {
                serial,
                video_id: vid_id,
                result: res,
                resume_at,
            });
            events::request_redraw();
        });
    }

    fn base_mpv_options(s: &store::Settings, vol_str: &str) -> Vec<(String, String)> {
        let playback_cache = store::data_dir().join("playback-cache");
        let playback_cache = match std::fs::create_dir_all(&playback_cache) {
            Ok(()) => playback_cache,
            Err(_) => std::env::temp_dir(),
        };
        let shader_cache = store::data_dir().join("shader-cache");
        let shader_cache = match std::fs::create_dir_all(&shader_cache) {
            Ok(()) => shader_cache,
            Err(_) => std::env::temp_dir(),
        };
        let mut opts: Vec<(String, String)> = vec![
            // Never let libmpv read/write the terminal or spawn unused built-in Lua hooks.
            ("terminal".into(), "no".into()),
            ("load-scripts".into(), "no".into()),
            ("load-auto-profiles".into(), "no".into()),
            ("load-stats-overlay".into(), "no".into()),
            ("load-console".into(), "no".into()),
            ("load-select".into(), "no".into()),
            ("load-positioning".into(), "no".into()),
            ("load-commands".into(), "no".into()),
            ("ytdl".into(), "no".into()),
            ("keep-open".into(), "yes".into()),
            ("idle".into(), "yes".into()),
            // Proven Stream-Tube-Desktop network/demuxer resilience against YouTube TCP drops.
            ("cache".into(), "yes".into()),
            ("demuxer-max-bytes".into(), "48MiB".into()),
            ("demuxer-max-back-bytes".into(), "12MiB".into()),
            ("demuxer-readahead-secs".into(), "40".into()),
            ("demuxer-cache-dir".into(), playback_cache.to_string_lossy().into_owned()),
            ("gpu-shader-cache-dir".into(), shader_cache.to_string_lossy().into_owned()),
            ("network-timeout".into(), "20".into()),
            (
                "demuxer-lavf-o".into(),
                "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5".into(),
            ),
            (
                "stream-lavf-o".into(),
                "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5".into(),
            ),
            ("user-agent".into(), crate::core::api::http::BROWSER_UA.into()),
            // Audio, seeking, and A/V sync stability.
            ("volume".into(), vol_str.into()),
            ("volume-max".into(), "150".into()),
            ("hr-seek".into(), "yes".into()),
            ("force-seekable".into(), "yes".into()),
            ("audio-client-name".into(), "Stream Tube".into()),
            ("audio-device".into(), "auto".into()),
            ("audio-fallback-to-null".into(), "yes".into()),
            ("audio-pitch-correction".into(), "yes".into()),
            ("sub-auto".into(), "no".into()),
            ("video-sync".into(), "audio".into()),
            ("framedrop".into(), "decoder+vo".into()),
        ];
        if store::mpv_http_proxy(&s.proxy) {
            opts.push(("http-proxy".into(), s.proxy.clone()));
        }
        if let Ok(log_path) = std::env::var("STREAMTUBE_MPV_LOG")
            && !log_path.trim().is_empty()
        {
            opts.push(("log-file".into(), log_path));
        }
        opts
    }

    fn ensure_mpv(&mut self) -> Option<Arc<Mpv>> {
        if let Some(mpv) = &self.mpv {
            return Some(Arc::clone(mpv));
        }

        let s = store::settings_snapshot();
        let pid = self.player_id;
        let hwdec = if s.hwdec { "auto-safe" } else { "no" };
        let vol_str = format!("{}", self.volume.round());
        let title_str = self
            .video
            .as_ref()
            .map(|v| format!("StreamTube Video — {}", v.title))
            .unwrap_or_else(|| "StreamTube Video".to_string());

        let emit_ev = move |ev: MpvEvent| {
            events::emit(AppEvent::Mpv {
                player_id: pid,
                event: ev,
            });
        };

        let mut opts_owned = Self::base_mpv_options(&s, &vol_str);

        let res = match self.active_mode {
            RenderMode::EmbeddedWid => {
                // Pre-position the native window on the active monitor & exact Watch viewport
                // BEFORE libmpv initializes D3D11/OpenGL so DXGI picks the right display/DPI.
                let surface = match EmbeddedSurface::create_with_initial(self.last_embed_viewport) {
                    Ok(surf) => surf,
                    Err(e) => {
                        events::toast(format!("WID embed unavailable ({e}) — using Inline"));
                        self.active_mode = RenderMode::InlineTerminal;
                        return self.ensure_mpv();
                    }
                };
                let wid = surface.wid_string();
                self.embed = Some(surface);
                #[cfg(target_os = "windows")]
                {
                    let win_hwdec = if s.hwdec { "d3d11va-copy" } else { "no" };
                    opts_owned.extend([
                        ("vo".into(), "gpu,direct3d".into()),
                        ("gpu-api".into(), "d3d11".into()),
                        ("d3d11-flip".into(), "no".into()),
                        ("target-colorspace-hint".into(), "no".into()),
                        ("wid".into(), wid),
                        ("hwdec".into(), win_hwdec.into()),
                        ("osc".into(), "no".into()),
                        ("input-default-bindings".into(), "no".into()),
                        ("input-vo-keyboard".into(), "no".into()),
                    ]);
                }
                #[cfg(not(target_os = "windows"))]
                {
                    opts_owned.extend([
                        ("vo".into(), "gpu,x11".into()),
                        ("wid".into(), wid),
                        ("hwdec".into(), hwdec.into()),
                        ("osc".into(), "no".into()),
                        ("input-default-bindings".into(), "no".into()),
                        ("input-vo-keyboard".into(), "no".into()),
                    ]);
                }
                let refs: Vec<(&str, &str)> = opts_owned
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                Mpv::new_native(&refs, emit_ev)
            }
            RenderMode::PipWindow => {
                // Opens a 2nd side-by-side companion window on the right half of the SAME monitor
                // hosting the terminal. Lock `auto-window-resize=no` & `keepaspect-window=no` so
                // resolution changes, Shorts, and queue transitions never jump/resize the window.
                let prev_focus = capture_wayland_focused_window();
                let exclude_hwnds = snapshot_existing_side_windows();
                let target = side_window_target_for_active_monitor();
                let autofit_val = target
                    .as_ref()
                    .map(|t| t.autofit.clone())
                    .unwrap_or_else(|| "50%x90%".to_string());
                #[cfg(target_os = "windows")]
                let vo_str = "gpu,direct3d";
                #[cfg(not(target_os = "windows"))]
                let vo_str = "gpu,wlshm,x11";

                opts_owned.extend([
                    ("vo".into(), vo_str.into()),
                    ("hwdec".into(), hwdec.into()),
                    ("border".into(), "yes".into()),
                    ("ontop".into(), "no".into()),
                    ("force-window".into(), "immediate".into()),
                    ("auto-window-resize".into(), "no".into()),
                    ("keepaspect-window".into(), "no".into()),
                    ("autofit".into(), autofit_val),
                    ("title".into(), title_str.clone()),
                    ("osc".into(), "yes".into()),
                    ("input-default-bindings".into(), "yes".into()),
                    ("input-vo-keyboard".into(), "yes".into()),
                ]);
                #[cfg(target_os = "linux")]
                opts_owned.push(("wayland-app-id".into(), WAYLAND_PIP_APP_ID.into()));
                if let Some(sc) = target.as_ref().and_then(|t| t.screen_index) {
                    opts_owned.push(("screen".into(), sc.to_string()));
                }
                if let Some(t) = &target {
                    opts_owned.push(("geometry".into(), t.geometry.clone()));
                }
                let refs: Vec<(&str, &str)> = opts_owned
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                let mpv_res = Mpv::new_native(&refs, emit_ev);
                if mpv_res.is_ok() {
                    try_place_side_window_right(&title_str, prev_focus, target, exclude_hwnds);
                }
                mpv_res
            }
            RenderMode::AudioOnly => {
                opts_owned.extend([
                    ("vid".into(), "no".into()),
                    ("vo".into(), "null".into()),
                    ("osc".into(), "no".into()),
                    ("input-default-bindings".into(), "no".into()),
                    ("input-vo-keyboard".into(), "no".into()),
                ]);
                let refs: Vec<(&str, &str)> = opts_owned
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                Mpv::new_native(&refs, emit_ev)
            }
            RenderMode::InlineTerminal | RenderMode::Auto => {
                // Fast software BGRA conversion matching Stream-Tube-Desktop (~4x faster CPU path).
                opts_owned.extend([
                    ("vo".into(), "libmpv".into()),
                    ("hwdec".into(), "no".into()),
                    ("osc".into(), "no".into()),
                    ("input-default-bindings".into(), "no".into()),
                    ("input-vo-keyboard".into(), "no".into()),
                    ("zimg-fast".into(), "yes".into()),
                    ("zimg-scaler".into(), "bilinear".into()),
                    ("zimg-dither".into(), "no".into()),
                    ("zimg-threads".into(), "auto".into()),
                    ("sws-scaler".into(), "fast-bilinear".into()),
                    ("sws-allow-zimg".into(), "no".into()),
                    ("sws-fast".into(), "yes".into()),
                ]);
                let refs: Vec<(&str, &str)> = opts_owned
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                Mpv::new(&refs, emit_ev)
            }
        };

        match res {
            Ok(mpv) => {
                self.mpv = Some(Arc::clone(&mpv));
                Some(mpv)
            }
            Err(_)
                if matches!(
                    self.active_mode,
                    RenderMode::EmbeddedWid | RenderMode::PipWindow
                ) =>
            {
                // Graceful fallback to software InlineTerminal (`vo=libmpv`) if GPU/window VO fails
                // on a Linux DE or VM without compatible OpenGL/Vulkan context.
                self.embed = None;
                self.active_mode = RenderMode::InlineTerminal;
                self.ensure_mpv()
            }
            Err(e) => {
                self.error = Some(format!("libmpv init failed: {e}"));
                self.loading = false;
                None
            }
        }
    }

    fn apply_playback_props(&self, mpv: &Mpv) {
        mpv.set_f64("volume", self.volume);
        mpv.set_flag("mute", self.muted);
        mpv.set_f64("speed", self.speed);
        mpv.set_high_speed_pacing(self.speed > 1.05);
        mpv.set("loop-file", if self.loop_video { "inf" } else { "no" });
        self.apply_caption_visibility();
        mpv.set("video-rotate", &self.rotation.to_string());
        self.apply_aspect_to_mpv();
        self.apply_audio_filter();
    }

    // ───────────────────────── Async Results & Mpv Event Handling ─────────────────────────

    /// Drains background stream/WatchInfo/SponsorBlock worker responses.
    pub fn drain_async(&mut self, spawn_network: bool) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.async_rx.try_recv() {
            changed = true;
            match msg {
                PlayerAsyncResult::StreamResolved {
                    serial,
                    video_id,
                    result,
                    resume_at,
                } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    match result {
                        Ok(info) => {
                            let mut heights: Vec<u32> = info
                                .video
                                .iter()
                                .chain(info.muxed.iter())
                                .filter(|f| f.height > 0)
                                .map(|f| f.height)
                                .collect();
                            heights.sort_unstable();
                            heights.dedup();
                            self.available_qualities = heights;
                            self.captions = info.captions.clone();
                            self.loudness_db = info.loudness_db;
                            self.is_live = info.is_live;
                            if info.length_secs > 0 {
                                self.duration = info.length_secs as f64;
                            }
                            if let Some(v) = &mut self.video {
                                if v.title.is_empty() && !info.title.is_empty() {
                                    v.title = info.title.clone();
                                }
                                if v.channel_name.is_empty() && !info.author.is_empty() {
                                    v.channel_name = info.author.clone();
                                }
                            }
                            self.stream_info = Some((*info).clone());
                            self.upcoming_slate = None;
                            if spawn_network {
                                self.start_mpv_stream(&info, resume_at, false);
                                if self.captions_enabled && !self.captions.is_empty() {
                                    let idx = self.pick_preferred_caption_index();
                                    self.select_caption_track(idx);
                                }
                                if self.is_live {
                                    self.last_viewer_poll = Instant::now() - Duration::from_secs(60);
                                    self.poll_live_viewers();
                                }
                            }
                        }
                        Err(err) => {
                            // Check if this video is an upcoming Premiere or scheduled livestream!
                            if let Some(slate) = streams::upcoming_slate(&video_id) {
                                self.upcoming_slate = Some(slate);
                                self.loading = false;
                                self.error = None;
                                continue;
                            }
                            if self.video.as_ref().is_some_and(|v| v.is_upcoming || v.is_premiere)
                                || err.to_ascii_lowercase().contains("upcoming")
                                || err.to_ascii_lowercase().contains("premiere")
                            {
                                let tx_up = self.async_tx.clone();
                                let id_up = video_id.clone();
                                std::thread::spawn(move || {
                                    if let Some(slate) = streams::fetch_web_upcoming_slate(&id_up) {
                                        let _ = tx_up.send(PlayerAsyncResult::UpcomingSlateLoaded {
                                            serial,
                                            slate,
                                        });
                                        events::request_redraw();
                                    }
                                });
                            }
                            // Network fallback to saved offline copy if present!
                            if let Some((path, _, offline_vid)) = offline::info_for(&video_id) {
                                self.offline_path = Some(path.clone());
                                self.video = Some(offline_vid);
                                self.loading = false;
                                events::toast(t("Playing saved offline copy").to_string());
                                if spawn_network {
                                    self.start_mpv_local(&path, resume_at, false);
                                }
                            } else {
                                self.loading = false;
                                self.error = Some(err);
                                self.failed_ids.insert(video_id);
                                if self.queue.len() > 1 && self.upcoming_slate.is_none() {
                                    events::toast(t("Skipping unavailable video").to_string());
                                    let _ = self.play_next(spawn_network);
                                }
                            }
                        }
                    }
                }
                PlayerAsyncResult::WatchInfoLoaded { serial, info } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    if let Some(v) = &mut self.video {
                        if !info.title.is_empty() {
                            v.title = info.title.clone();
                        }
                        if !info.channel.name.is_empty() {
                            v.channel_name = info.channel.name.clone();
                        }
                    }
                    self.watch_info = Some(*info);
                }
                PlayerAsyncResult::SponsorSegmentsLoaded { serial, segments } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    self.segments = segments;
                }
                PlayerAsyncResult::SubtitleTranslated {
                    serial,
                    cache_key,
                    source_text,
                    translated,
                } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    self.sub_translate_inflight.remove(&cache_key);
                    if self.sub_translate_cache.len() > 512 {
                        self.sub_translate_cache.clear();
                    }
                    self.sub_translate_cache
                        .insert(cache_key, translated.clone());
                    if self.sub_text.trim() == source_text {
                        self.sub_translated = translated;
                        self.sync_mpv_bilingual_osd();
                    }
                }
                PlayerAsyncResult::UpcomingSlateLoaded { serial, slate } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    self.upcoming_slate = Some(slate);
                    self.error = None;
                    self.loading = false;
                }
                PlayerAsyncResult::LiveViewersLoaded { serial, text } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    self.live_viewers = Some(text);
                }
                PlayerAsyncResult::DislikesLoaded { serial, dislikes } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    self.dislike_count = Some(dislikes);
                }
                PlayerAsyncResult::ShazamCompleted { serial, result } => {
                    if serial != self.load_serial {
                        continue;
                    }
                    self.shazam_busy = false;
                    match result {
                        Ok(Some(track)) => {
                            let label = format!("🎵 {} — {}", track.artist, track.title);
                            self.shazam_result = Some(track);
                            self.shazam_error = None;
                            events::toast(label);
                        }
                        Ok(None) => {
                            self.shazam_error = Some(t("No matching song found").to_string());
                            events::toast(t("No matching song found").to_string());
                        }
                        Err(e) => {
                            self.shazam_error = Some(e.clone());
                            events::toast(e);
                        }
                    }
                }
            }
        }
        changed
    }

    fn handle_eof(&mut self, spawn_network: bool) {
        if self.eof_handled || self.loop_video {
            return;
        }
        // Live HLS playlists occasionally stall/expire mid-broadcast; rejoin cleanly.
        if self.is_live && self.live_rejoins < 5 && spawn_network {
            self.live_rejoins += 1;
            events::toast(t("Reconnecting live stream…").to_string());
            self.recover_stream_at(0.0, false, spawn_network);
            return;
        }
        // YouTube can cut a stream prematurely before the real end of the video;
        // invalidate the stale stream URL and resume seamlessly at `self.time`.
        if !self.is_live
            && self.offline_path.is_none()
            && self.duration > 15.0
            && self.time > 1.0
            && self.time + 5.0 < self.duration
            && self.recover_attempts < 3
            && spawn_network
        {
            self.recover_attempts += 1;
            events::toast(t("Reconnecting stream…").to_string());
            self.recover_stream_at(self.time, false, spawn_network);
            return;
        }
        self.eof_handled = true;
        self.save_progress(true);
        self.eof_count += 1;
        if !self.is_short_mode {
            let _ = self.play_next(spawn_network);
        }
    }

    /// Processes a raw [`MpvEvent`] routed for this player session.
    /// Returns `true` when the TUI should redraw (high-frequency `time-pos`/`Frame` events are
    /// paced cleanly so playback never causes a 60 Hz terminal/SQLite redraw storm).
    pub fn handle_mpv_event(&mut self, event: MpvEvent, spawn_network: bool) -> bool {
        match event {
            MpvEvent::Frame => {
                if self.active_mode != RenderMode::InlineTerminal || self.awaiting_file_load {
                    return false;
                }
                if self.last_frame_redraw.elapsed() >= Duration::from_millis(30) {
                    self.last_frame_redraw = Instant::now();
                    true
                } else {
                    false
                }
            }
            MpvEvent::FileLoaded => {
                if self.awaiting_file_load && !self.load_dispatched {
                    return false;
                }
                self.awaiting_file_load = false;
                self.loading = false;
                self.error = None;
                self.recover_attempts = 0;
                self.live_rejoins = 0;
                self.eof_handled = false;
                self.sync_os_media();
                true
            }
            MpvEvent::PlaybackRestart => {
                if self.awaiting_file_load {
                    return false;
                }
                self.buffering = false;
                true
            }
            MpvEvent::Prop(name, val) => {
                if self.awaiting_file_load
                    && matches!(
                        name,
                        "time-pos"
                            | "duration"
                            | "eof-reached"
                            | "paused-for-cache"
                            | "sub-text"
                            | "demuxer-cache-time"
                            | "demuxer-cache-state"
                    )
                {
                    return false;
                }
                let mut urgent = true;
                match (name, val) {
                    ("time-pos", PropValue::Double(t)) if t.is_finite() => {
                        self.time = t;
                        if let (Some(a), Some(b)) = (self.ab_a, self.ab_b)
                            && t >= b
                        {
                            self.seek_to(a);
                        }
                        self.evaluate_sponsorblock();
                        if self.last_progress_save.elapsed() >= Duration::from_secs(5) {
                            self.save_progress(false);
                        }
                        urgent = false;
                    }
                    ("duration", PropValue::Double(d)) if d.is_finite() && d > 0.0 => {
                        self.duration = d;
                    }
                    ("pause", PropValue::Flag(p)) => {
                        self.paused = p;
                        self.sync_os_media();
                    }
                    ("eof-reached", PropValue::Flag(true)) => {
                        self.handle_eof(spawn_network);
                    }
                    ("volume", PropValue::Double(v)) if v.is_finite() => {
                        self.volume = v.clamp(0.0, 200.0);
                    }
                    ("mute", PropValue::Flag(m)) => {
                        self.muted = m;
                    }
                    ("speed", PropValue::Double(sp)) if sp.is_finite() && sp > 0.0 => {
                        self.speed = sp;
                    }
                    ("paused-for-cache", PropValue::Flag(b)) => {
                        self.buffering = b;
                    }
                    ("sub-text", PropValue::Str(s)) => {
                        if self.sub_text != s {
                            self.sub_text = s.clone();
                            self.sub_translated.clear();
                            if s.trim().is_empty() {
                                self.clear_mpv_osd();
                            } else if store::settings_snapshot().sub_translate {
                                self.request_subtitle_translation(&s);
                                self.sync_mpv_bilingual_osd();
                            }
                        } else {
                            urgent = false;
                        }
                    }
                    ("demuxer-cache-time", PropValue::Double(c)) if c.is_finite() => {
                        self.cache_secs = (c - self.time).max(0.0);
                        urgent = false;
                    }
                    ("demuxer-cache-state", _) => {
                        urgent = false;
                    }
                    ("current-ao", PropValue::Str(ao)) => {
                        // Auto-recover when audio device disappears (e.g. headphones unplugged).
                        if ao.is_empty()
                            && !self.paused
                            && self.video.is_some()
                            && self
                                .ao_recovery_at
                                .is_none_or(|at| at.elapsed() > Duration::from_secs(5))
                        {
                            self.ao_recovery_at = Some(Instant::now());
                            if let Some(mpv) = &self.mpv {
                                mpv.set("audio-device", "auto");
                                let _ = mpv.command(&["ao-reload"]);
                            }
                        }
                    }
                    _ => {
                        urgent = false;
                    }
                }
                let should_redraw = urgent
                    || self.last_prop_redraw.elapsed() >= Duration::from_millis(250);
                if should_redraw {
                    self.last_prop_redraw = Instant::now();
                    if self.show_stats {
                        self.refresh_stats();
                    }
                }
                should_redraw
            }
            MpvEvent::EndFile { eof, error } => {
                // Ignore stale `EndFile` emitted while stopping/replacing a previous video.
                if self.awaiting_file_load && (!self.load_dispatched || error.is_none()) {
                    return false;
                }
                self.save_progress(true);
                if let Some(err) = error {
                    // 1. Initial stream open failed -> try yt-dlp fallback once (matches Desktop).
                    if !self.fallback_tried
                        && self.offline_path.is_none()
                        && self.time <= 1.5
                        && spawn_network
                        && self.video.is_some()
                    {
                        self.fallback_tried = true;
                        events::toast(t("Retrying stream via yt-dlp…").to_string());
                        self.recover_stream_at(self.time, true, spawn_network);
                        return true;
                    }
                    // 2. Network drop mid-playback -> invalidate stale URL and resume at `self.time`.
                    if self.recover_attempts < 3
                        && self.offline_path.is_none()
                        && self.time > 1.5
                        && (self.duration <= 0.0 || self.duration - self.time > 5.0)
                        && spawn_network
                        && self.video.is_some()
                    {
                        self.recover_attempts += 1;
                        events::toast(t("Reconnecting stream…").to_string());
                        self.recover_stream_at(self.time, false, spawn_network);
                        return true;
                    }
                    self.error = Some(err);
                    if let Some(v) = &self.video {
                        self.failed_ids.insert(v.id.clone());
                    }
                    let _ = self.play_next(spawn_network);
                } else if eof {
                    self.handle_eof(spawn_network);
                }
                true
            }
            MpvEvent::Shutdown => {
                // Handle user closing the Mode B Side Window (X) or an unexpected VO teardown
                // without stalling the TUI thread or leaving a stuck black Mode A overlay.
                let was_pip = self.active_mode == RenderMode::PipWindow;
                self.paused = true;
                self.teardown_engine();
                self.sync_os_media();
                if was_pip && self.video.is_some() {
                    events::toast(t("Video window closed — press Space to reopen or [v] to switch mode").to_string());
                }
                true
            }
        }
    }

    pub fn save_progress(&mut self, flush: bool) {
        self.last_progress_save = Instant::now();
        if self.incognito || incognito::active() || !store::settings_snapshot().history_enabled {
            return;
        }
        if let Some(v) = &self.video
            && self.time > 1.0
            && self.duration > 1.0
            && !self.is_live
        {
            store::history_progress_queued(&v.id, self.time, self.duration, flush);
        }
    }

    fn sync_os_media(&self) {
        let playing = self.is_actively_playing();
        let is_video = self.active_mode != RenderMode::AudioOnly;
        let is_pip = self.active_mode == RenderMode::PipWindow;
        if playing && is_video {
            idle_inhibit::set_playing(Some(!is_pip), Some(is_pip));
        } else {
            idle_inhibit::release();
        }
        if let Some(v) = &self.video {
            let snap = MediaSnapshot {
                id: v.id.clone(),
                title: v.title.clone(),
                channel: v.channel_name.clone(),
                duration: if self.is_live { 0.0 } else { self.duration },
                rate: if playing { self.speed } else { 0.0 },
                speed: self.speed,
                state: if playing {
                    MediaState::Playing
                } else if self.mpv.is_some() {
                    MediaState::Paused
                } else {
                    MediaState::Stopped
                },
                live: self.is_live,
                incognito: self.incognito || incognito::active(),
                can_next: self.queue.len() > 1,
                can_previous: self.queue_pos.is_some_and(|p| p > 0) || self.time > 4.0,
            };
            #[cfg(windows)]
            {
                let _ = crate::core::media_controls::init(None);
                crate::core::media_controls::update(Some(&snap));
            }
            #[cfg(target_os = "linux")]
            {
                crate::core::mpris::init();
                crate::core::mpris::update(Some(snap), self.time);
            }
            #[cfg(not(any(windows, target_os = "linux")))]
            let _ = snap;
        }
    }

    /// Stops playback and frees `libmpv` and native `--wid` overlay cleanly.
    /// Rotates `player_id` so any in-flight `MpvEvent::Shutdown` / `EndFile` from the
    /// previous engine can never kill a newly recreated engine during mode hot-switching.
    pub fn teardown_engine(&mut self) {
        self.save_progress(true);
        self.player_id = NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed);
        self.awaiting_file_load = false;
        self.load_dispatched = false;
        if let Some(embed) = &mut self.embed {
            embed.set_visible(false);
        }
        let old_mpv = self.mpv.take();
        let old_embed = self.embed.take();
        self.inline_grid = None;
        self.latest_kitty_frame = None;
        self.last_inline_size = (0, 0);
        self.last_inline_serial = 0;
        idle_inhibit::release();

        if old_mpv.is_some() || old_embed.is_some() {
            // Drop old mpv first, then its native surface, on a background thread so
            // tearing down a GPU/Wayland window never stalls the TUI event loop.
            let _ = std::thread::Builder::new()
                .name("mpv-teardown".into())
                .spawn(move || {
                    drop(old_mpv);
                    drop(old_embed);
                });
        }
    }

    /// Synchronously stops playback and destroys `libmpv` before its native `--wid` surface.
    /// Used during app exit (`PlayerManager::shutdown_all`) so the process never terminates
    /// mid-GPU/Win32 teardown.
    pub fn teardown_engine_sync(&mut self) {
        self.save_progress(true);
        self.player_id = NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed);
        self.awaiting_file_load = false;
        self.load_dispatched = false;
        if let Some(embed) = &mut self.embed {
            embed.set_visible(false);
        }
        let old_mpv = self.mpv.take();
        let old_embed = self.embed.take();
        self.inline_grid = None;
        self.latest_kitty_frame = None;
        self.last_inline_size = (0, 0);
        self.last_inline_serial = 0;
        idle_inhibit::release();
        drop(old_mpv);
        drop(old_embed);
    }
}

impl Drop for PlayerSession {
    fn drop(&mut self) {
        self.teardown_engine();
    }
}

// ───────────────────────── Independent Per-Tab Player Pool ─────────────────────────

/// Manages one or more [`PlayerSession`] instances across TUI tabs.
///
/// When `settings.independent_tab_playback` is enabled, each Watch tab keeps its own
/// session and backgrounded tabs enjoy a **60-second grace window** so switching tabs
/// never causes audio stutter, while idle/paused background engines are released after 60s.
pub struct PlayerManager {
    sessions: HashMap<u64, PlayerSession>,
    /// Shared fallback session ID used when `independent_tab_playback == false`.
    shared_owner: Option<u64>,
    active_tab_id: u64,
}

impl PlayerManager {
    pub fn new(initial_tab_id: u64) -> Self {
        Self {
            sessions: HashMap::new(),
            shared_owner: None,
            active_tab_id: initial_tab_id,
        }
    }

    fn key_for_tab(&self, tab_id: u64) -> u64 {
        if store::settings_snapshot().independent_tab_playback {
            tab_id
        } else {
            self.shared_owner.unwrap_or(0)
        }
    }

    pub fn active_session(&self) -> Option<&PlayerSession> {
        let k = self.key_for_tab(self.active_tab_id);
        self.sessions.get(&k)
    }

    pub fn active_session_mut(&mut self) -> Option<&mut PlayerSession> {
        let k = self.key_for_tab(self.active_tab_id);
        self.sessions.get_mut(&k)
    }

    pub fn session_for_tab(&self, tab_id: u64) -> Option<&PlayerSession> {
        let k = self.key_for_tab(tab_id);
        self.sessions.get(&k)
    }

    pub fn ensure_session_for_tab(&mut self, tab_id: u64, incognito_tab: bool) -> &mut PlayerSession {
        let independent = store::settings_snapshot().independent_tab_playback;
        let key = if independent {
            tab_id
        } else {
            *self.shared_owner.get_or_insert(0)
        };
        self.sessions
            .entry(key)
            .or_insert_with(|| PlayerSession::new(tab_id, incognito_tab))
    }

    /// Notifies the manager when the user switches to `new_tab_id`.
    /// Marks previous tab's session as backgrounded (starting the 60s grace window) and hides
    /// any background `--wid` overlay while preserving smooth background audio.
    pub fn on_tab_switched(&mut self, new_tab_id: u64) {
        self.active_tab_id = new_tab_id;
        let active_key = self.key_for_tab(new_tab_id);
        let now = Instant::now();
        for (&key, sess) in &mut self.sessions {
            if key == active_key {
                sess.is_foreground = true;
                sess.backgrounded_at = None;
            } else {
                sess.is_foreground = false;
                sess.backgrounded_at.get_or_insert(now);
                sess.sync_embed_bounds(None, 0, 0);
            }
        }
    }

    /// Releases a closed tab's dedicated engine cleanly (if independent playback is active).
    pub fn on_tab_closed(&mut self, tab_id: u64) {
        if store::settings_snapshot().independent_tab_playback {
            self.sessions.remove(&tab_id);
        }
    }

    /// Releases paused/idle background tab engines that have exceeded the 60-second grace window.
    pub fn sweep_expired_background(&mut self, now: Instant) -> usize {
        let grace = Duration::from_secs(BACKGROUND_GRACE_SECS);
        let active_key = self.key_for_tab(self.active_tab_id);
        let mut released = 0usize;
        for (&key, sess) in &mut self.sessions {
            if key == active_key {
                continue;
            }
            if let Some(bg_at) = sess.backgrounded_at
                && now.saturating_duration_since(bg_at) >= grace
                && sess.paused
                && sess.mpv.is_some()
            {
                sess.teardown_engine();
                released += 1;
            }
        }
        released
    }

    pub fn is_tab_playing(&self, tab_id: u64) -> bool {
        self.sessions
            .get(&tab_id)
            .is_some_and(|s| s.is_actively_playing())
    }

    /// Drains async worker results across all live player sessions.
    pub fn drain_all(&mut self, spawn_network: bool) -> bool {
        let mut any = false;
        for sess in self.sessions.values_mut() {
            if sess.drain_async(spawn_network) {
                any = true;
            }
        }
        any
    }

    /// Refreshes subtitle translation caches & OSD across all live sessions when settings change.
    pub fn notify_translation_settings_changed(&mut self) {
        for sess in self.sessions.values_mut() {
            sess.on_translation_settings_changed();
        }
    }

    /// Periodically refreshes live viewer counts on any active livestream session.
    pub fn poll_all_live_viewers(&mut self) {
        for sess in self.sessions.values_mut() {
            sess.poll_live_viewers();
        }
    }

    /// Routes an incoming `AppEvent::Mpv` to the matching session by `player_id`.
    pub fn route_mpv_event(
        &mut self,
        player_id: u64,
        event: MpvEvent,
        spawn_network: bool,
    ) -> bool {
        for sess in self.sessions.values_mut() {
            if sess.player_id == player_id {
                return sess.handle_mpv_event(event, spawn_network);
            }
        }
        false
    }

    /// Routes an OS media control command (`Play`/`Pause`/`Next`/`Seek`) to the active session.
    pub fn handle_media_command(&mut self, cmd: MediaCommand, spawn_network: bool) -> bool {
        let Some(sess) = self.active_session_mut() else {
            return false;
        };
        match cmd {
            MediaCommand::Play => sess.set_paused(false),
            MediaCommand::Pause => sess.set_paused(true),
            MediaCommand::Toggle => sess.toggle_pause(),
            MediaCommand::Stop => sess.teardown_engine(),
            MediaCommand::Next => {
                let _ = sess.play_next(spawn_network);
            }
            MediaCommand::Previous => {
                let _ = sess.play_prev(spawn_network);
            }
            MediaCommand::Seek(t) => sess.seek_to(t),
            MediaCommand::SeekBy(d) => sess.seek_by(d),
            MediaCommand::Raise => {}
        }
        true
    }

    /// Handles a SponsorBlock interactive toast button (`sb_unskip:...`, `sb_skip:...`, `sb_vote_up:...`).
    pub fn handle_sponsorblock_toast(&mut self, tag: &str) -> bool {
        if let Some(rest) = tag.strip_prefix("sb_unskip:") {
            let pid: Option<u64> = rest.split(':').next().and_then(|s| s.parse().ok());
            for sess in self.sessions.values_mut() {
                if pid.is_none_or(|id| id == sess.player_id) && sess.unskip_last() {
                    events::toast(t("Returned to skipped segment").to_string());
                    return true;
                }
            }
            return false;
        }
        if let Some(rest) = tag.strip_prefix("sb_skip:") {
            let mut parts = rest.split(':');
            let pid: Option<u64> = parts.next().and_then(|s| s.parse().ok());
            let end_t: Option<f64> = parts.next().and_then(|s| s.parse().ok());
            if let (Some(pid), Some(end_t)) = (pid, end_t) {
                for sess in self.sessions.values_mut() {
                    if sess.player_id == pid {
                        sess.seek_to(end_t);
                        return true;
                    }
                }
            }
            return false;
        }
        if let Some(uuid) = tag.strip_prefix("sb_vote_up:") {
            PlayerSession::vote_segment(uuid.to_string(), true);
            return true;
        }
        if let Some(uuid) = tag.strip_prefix("sb_vote_down:") {
            PlayerSession::vote_segment(uuid.to_string(), false);
            return true;
        }
        false
    }

    /// Stops and cleans up every running engine synchronously on app exit.
    pub fn shutdown_all(&mut self) {
        for sess in self.sessions.values_mut() {
            sess.teardown_engine_sync();
        }
        self.sessions.clear();
        #[cfg(windows)]
        crate::core::media_controls::shutdown();
        #[cfg(target_os = "linux")]
        crate::core::mpris::update(None, 0.0);
        idle_inhibit::release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_vid(id: &str) -> VideoItem {
        VideoItem {
            id: id.into(),
            title: format!("Track {id}"),
            channel_name: "Channel".into(),
            ..Default::default()
        }
    }

    #[test]
    fn bilingual_subtitle_lines_respect_toggle_and_bilingual_setting() {
        let mut sess = PlayerSession::new(1, false);
        sess.captions_enabled = true;
        sess.sub_text = "What makes Rust memory-safe?".into();
        sess.sub_translated = "Điều gì giúp Rust an toàn bộ nhớ?".into();

        store::update_settings(|s| {
            s.sub_translate = true;
            s.sub_bilingual = true;
        });
        let both = sess.bilingual_subtitle_lines();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0], ("What makes Rust memory-safe?".into(), false));
        assert_eq!(both[1], ("Điều gì giúp Rust an toàn bộ nhớ?".into(), true));

        store::update_settings(|s| s.sub_bilingual = false);
        let trans_only = sess.bilingual_subtitle_lines();
        assert_eq!(trans_only.len(), 1);
        assert!(trans_only[0].1);

        store::update_settings(|s| {
            s.sub_translate = false;
            s.sub_bilingual = true;
        });
        let orig_only = sess.bilingual_subtitle_lines();
        assert_eq!(orig_only.len(), 1);
        assert!(!orig_only[0].1);
    }

    #[test]
    fn resolves_all_four_render_modes_adaptively() {
        assert_eq!(
            RenderMode::Auto.resolve(EmbedSupport::WindowsHwnd, false),
            RenderMode::EmbeddedWid
        );
        assert_eq!(
            RenderMode::Auto.resolve(EmbedSupport::LinuxX11WindowId, false),
            RenderMode::EmbeddedWid
        );
        assert_eq!(
            RenderMode::Auto.resolve(EmbedSupport::WaylandPipOnly, false),
            RenderMode::PipWindow
        );
        assert_eq!(
            RenderMode::Auto.resolve(EmbedSupport::TerminalOnly, false),
            RenderMode::InlineTerminal
        );
        assert_eq!(
            RenderMode::Auto.resolve(EmbedSupport::WindowsHwnd, true),
            RenderMode::AudioOnly
        );
        // On Wayland + Kitty/Ghostty/WezTerm, Auto prefers InlineTerminal (Kitty HD SHM).
        assert_eq!(
            RenderMode::Auto.resolve_with_protocol(
                EmbedSupport::WaylandPipOnly,
                ImageProtocol::Kitty,
                false
            ),
            RenderMode::InlineTerminal
        );
        assert_eq!(
            RenderMode::Auto.resolve_with_protocol(
                EmbedSupport::WaylandPipOnly,
                ImageProtocol::Sextant,
                false
            ),
            RenderMode::PipWindow
        );
    }

    #[test]
    fn queue_move_shuffle_keeping_current_and_ab_repeat_work() {
        let mut sess = PlayerSession::new(1, false);
        sess.play_queue(
            vec![mk_vid("a"), mk_vid("b"), mk_vid("c"), mk_vid("d")],
            2,
            false,
        );
        assert_eq!(sess.queue_pos, Some(2));
        assert_eq!(sess.video.as_ref().unwrap().id, "c");

        // Move active track from index 2 to index 1 -> queue_pos follows it.
        sess.move_queue_item(2, 1);
        assert_eq!(sess.queue_pos, Some(1));
        assert_eq!(sess.queue[1].id, "c");

        // Shuffle keeps currently playing track ("c") pinned at index 0.
        sess.shuffle_queue_keeping_current();
        assert_eq!(sess.queue_pos, Some(0));
        assert_eq!(sess.queue[0].id, "c");

        // A-B repeat marks and clears cleanly.
        sess.time = 10.0;
        sess.mark_a();
        sess.time = 25.0;
        sess.mark_b();
        assert_eq!(sess.ab_a, Some(10.0));
        assert_eq!(sess.ab_b, Some(25.0));
        sess.clear_ab();
        assert_eq!(sess.ab_a, None);
        assert_eq!(sess.ab_b, None);
    }

    #[test]
    fn two_way_mpv_props_sync_volume_mute_speed_and_pause() {
        let mut sess = PlayerSession::new(1, false);
        assert!(sess.handle_mpv_event(MpvEvent::Prop("volume", PropValue::Double(65.0)), false));
        assert!((sess.volume - 65.0).abs() < 1e-6);
        assert!(sess.handle_mpv_event(MpvEvent::Prop("mute", PropValue::Flag(true)), false));
        assert!(sess.muted);
        assert!(sess.handle_mpv_event(MpvEvent::Prop("speed", PropValue::Double(1.5)), false));
        assert!((sess.speed - 1.5).abs() < 1e-6);
        assert!(sess.handle_mpv_event(MpvEvent::Prop("pause", PropValue::Flag(true)), false));
        assert!(sess.paused);
    }

    #[test]
    fn mode_switch_rotates_player_id_so_stale_shutdown_is_ignored() {
        let mut mgr = PlayerManager::new(1);
        let old_pid = mgr.ensure_session_for_tab(1, false).player_id;
        mgr.ensure_session_for_tab(1, false)
            .set_render_mode(RenderMode::AudioOnly, false);
        let new_pid = mgr.ensure_session_for_tab(1, false).player_id;
        assert_ne!(old_pid, new_pid);
        // Stale Shutdown event from the torn-down engine must be ignored!
        assert!(!mgr.route_mpv_event(old_pid, MpvEvent::Shutdown, false));
    }

    #[test]
    fn keep_open_eof_reached_advances_once_and_shutdown_pauses_cleanly() {
        let mut sess = PlayerSession::new(1, false);
        sess.active_mode = RenderMode::PipWindow;
        sess.is_short_mode = true;
        sess.paused = false;

        // With `keep-open=yes`, `eof-reached=true` increments `eof_count` once; a trailing
        // `EndFile { eof: true }` must not double-count.
        assert!(sess.handle_mpv_event(MpvEvent::Prop("eof-reached", PropValue::Flag(true)), false));
        assert_eq!(sess.eof_count, 1);
        assert!(sess.handle_mpv_event(MpvEvent::EndFile { eof: true, error: None }, false));
        assert_eq!(sess.eof_count, 1);

        // Seeking clears `eof_handled` so a subsequent EOF counts normally.
        sess.seek_to(0.0);
        assert!(sess.handle_mpv_event(MpvEvent::Prop("eof-reached", PropValue::Flag(true)), false));
        assert_eq!(sess.eof_count, 2);

        // Closing the Mode B window (`MpvEvent::Shutdown`) marks session paused and rotates ID.
        let before_pid = sess.player_id;
        assert!(sess.handle_mpv_event(MpvEvent::Shutdown, false));
        assert!(sess.paused);
        assert_ne!(sess.player_id, before_pid);
    }

    #[test]
    fn redraw_throttling_and_demuxer_cache_time_work() {
        let mut sess = PlayerSession::new(1, false);
        sess.active_mode = RenderMode::EmbeddedWid;
        // Mode A ignores software Frame events completely (zero redraw storm).
        assert!(!sess.handle_mpv_event(MpvEvent::Frame, false));
        // First time-pos triggers redraw; an immediate second one within 250ms is throttled.
        assert!(sess.handle_mpv_event(MpvEvent::Prop("time-pos", PropValue::Double(12.0)), false));
        assert!(!sess.handle_mpv_event(MpvEvent::Prop("time-pos", PropValue::Double(12.05)), false));
        // demuxer-cache-time updates relative `cache_secs` cleanly.
        let _ = sess.handle_mpv_event(
            MpvEvent::Prop("demuxer-cache-time", PropValue::Double(35.5)),
            false,
        );
        assert!((sess.cache_secs - 23.45).abs() < 0.01);
        // Urgent state changes (pause) always request an immediate redraw.
        assert!(sess.handle_mpv_event(MpvEvent::Prop("pause", PropValue::Flag(true)), false));
    }

    #[test]
    fn base_mpv_options_include_desktop_stability_and_shader_cache() {
        let s = store::settings_snapshot();
        let opts = PlayerSession::base_mpv_options(&s, "100");
        let has = |k: &str, v: &str| opts.iter().any(|(ok, ov)| ok == k && ov == v);
        assert!(has("terminal", "no"));
        assert!(has("keep-open", "yes"));
        assert!(has("idle", "yes"));
        assert!(has("hr-seek", "yes"));
        assert!(has("force-seekable", "yes"));
        assert!(has("audio-fallback-to-null", "yes"));
        assert!(has("video-sync", "audio"));
        assert!(has("framedrop", "decoder+vo"));
        assert!(opts.iter().any(|(k, v)| k == "gpu-shader-cache-dir" && !v.is_empty()));
        assert!(opts.iter().any(|(k, v)| k == "demuxer-cache-dir" && !v.is_empty()));
        assert!(opts.iter().any(|(k, v)| k == "demuxer-lavf-o" && v.contains("reconnect=1")));
    }

    #[test]
    fn rotation_speed_and_sponsorblock_unskip_work() {
        let mut sess = PlayerSession::new(1, false);
        sess.rotate_next();
        assert_eq!(sess.rotation, 90);
        sess.rotate_next();
        assert_eq!(sess.rotation, 180);
        sess.rotate_next();
        assert_eq!(sess.rotation, 270);
        sess.rotate_next();
        assert_eq!(sess.rotation, 0);

        sess.step_speed(true);
        assert!((sess.speed - 1.25).abs() < 0.01);
        sess.reset_speed();
        assert!((sess.speed - 1.0).abs() < 0.01);

        // SponsorBlock unskip restores pre-skip position and exempts segment UUID.
        let seg = Segment {
            category: "sponsor".into(),
            action: "skip".into(),
            start: 30.0,
            end: 60.0,
            uuid: "uuid-123".into(),
        };
        sess.last_skipped = Some((seg, 30.5));
        sess.time = 60.0;
        assert!(sess.unskip_last());
        assert!((sess.time - 30.5).abs() < 0.01);
        assert!(sess.exempt_uuids.contains("uuid-123"));
    }

    #[test]
    fn stale_mpv_events_ignored_while_switching_videos() {
        let mut sess = PlayerSession::new(1, false);
        sess.play_video(
            VideoItem {
                id: "new_video_id".into(),
                title: "New Video".into(),
                duration_secs: Some(300),
                ..Default::default()
            },
            None,
            None,
            false,
        );
        let serial_before = sess.load_serial;
        assert!(sess.awaiting_file_load);
        assert!(!sess.load_dispatched);

        // Stale events from the old video must NOT overwrite time, trigger EOF, or bump load_serial.
        assert!(!sess.handle_mpv_event(MpvEvent::Prop("time-pos", PropValue::Double(142.5)), false));
        assert!((sess.time - 0.0).abs() < 0.001);
        assert!(!sess.handle_mpv_event(
            MpvEvent::EndFile {
                eof: false,
                error: Some("stale abort".into()),
            },
            false,
        ));
        assert_eq!(sess.load_serial, serial_before);
        assert!(sess.error.is_none());

        // Once the new loadfile is dispatched and FileLoaded fires, events resume normally.
        sess.load_dispatched = true;
        assert!(sess.handle_mpv_event(MpvEvent::FileLoaded, false));
        assert!(!sess.awaiting_file_load);
        assert!(sess.handle_mpv_event(MpvEvent::Prop("time-pos", PropValue::Double(5.0)), false));
        assert!((sess.time - 5.0).abs() < 0.001);
    }

    #[test]
    fn independent_tab_pool_tracks_foreground_and_60s_grace() {
        let mut mgr = PlayerManager::new(1);
        mgr.ensure_session_for_tab(1, false);
        mgr.on_tab_switched(2);
        // Switching to tab 2 marks tab 1 backgrounded without dropping it before 60s.
        assert_eq!(mgr.sweep_expired_background(Instant::now()), 0);
    }
}

