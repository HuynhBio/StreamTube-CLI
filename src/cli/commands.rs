//! Execution handlers for every CLI subcommand (`search`, `watch`, `listen`, `shorts`,
//! `subs`, `channel`, `playlist`, `dl`, `offline`, `music-id`, `translate`, `cast`,
//! `auth`, `import`, `export`, `config`, `completions`).
use super::output::{
    Column, OutputConfig, format_progress_bar, parse_timestamp, render_qr_unicode, render_table,
    truncate_display,
};
use super::player::{PlayMode, PlayOptions, QueueEntry, run_queue};
use super::{
    AudioRecvArgs, AuthAction, AuthArgs, CastArgs, ChannelArgs, ChannelTabArg, Cli, Command,
    ConfigAction, ConfigArgs, DownloadArgs, ExportArgs, ExportKind, ImportArgs, ImportFormat,
    InfoArgs, ListenArgs, MusicIdArgs, OfflineAction, OfflineArgs, PlaylistArgs, ProfileAction,
    SearchArgs, SearchDate, SearchDuration, SearchKind, SearchSort, ShortsArgs, SubsAction,
    SubsArgs, TranscriptFormat, TranslateArgs, WatchArgs,
};
use crate::core::ai_detect;
use crate::core::api::innertube::{self, ResolvedUrl, SearchFilter};
use crate::core::api::types::{Item, VideoItem};
use crate::core::api::{auth, json, music_id, streams, translate, web};
use crate::core::downloads;
use crate::core::feed;
use crate::core::import;
use crate::core::incognito;
use crate::core::lan_cast;
use crate::core::offline;
use crate::core::route::{Route, route_from_link};
use crate::core::store::{self, Settings};
use crate::events::{AppEvent, subscribe};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json as sjson};
use std::io::{IsTerminal, Read, Write};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Main CLI dispatcher called from `src/lib.rs`.
pub fn dispatch(cli: Cli) -> Result<()> {
    if cli.incognito {
        incognito::set(true);
    }
    let out = OutputConfig::new(cli.json, cli.no_color);

    let wants_bridge = cli.ssh_audio.is_some()
        && !matches!(
            cli.command,
            Some(Command::AudioRecv(_) | Command::Completions { .. })
        );
    if wants_bridge && let Some(port) = cli.ssh_audio {
        let bound = crate::core::ssh_audio::start(port)?;
        if !out.json && cli.command.is_some() {
            eprintln!(
                "🔊 SSH Audio Bridge active on http://127.0.0.1:{bound}/ (forward via `ssh -L {bound}:127.0.0.1:{bound} user@host`, then run `stube audio-recv -p {bound}`)"
            );
        }
    }

    let res = match cli.command {
        Some(Command::Search(args)) => cmd_search(args, out),
        Some(Command::Info(args)) => cmd_info(args, out),
        Some(Command::Watch(args)) => cmd_watch(args, out),
        Some(Command::Listen(args)) => cmd_listen(args, out),
        Some(Command::Shorts(args)) => cmd_shorts(args, out),
        Some(Command::Subs(args)) => cmd_subs(args, out),
        Some(Command::Channel(args)) => cmd_channel(args, out),
        Some(Command::Playlist(args)) => cmd_playlist(args, out),
        Some(Command::Dl(args)) => cmd_dl(args, out),
        Some(Command::Offline(args)) => cmd_offline(args, out),
        Some(Command::MusicId(args)) => cmd_music_id(args, out),
        Some(Command::Translate(args)) => cmd_translate(args, out),
        Some(Command::Cast(args)) => cmd_cast(args, out),
        Some(Command::AudioRecv(args)) => cmd_audio_recv(args, out),
        Some(Command::Auth(args)) => cmd_auth(args, out),
        Some(Command::Import(args)) => cmd_import(args, out),
        Some(Command::Export(args)) => cmd_export(args, out),
        Some(Command::Config(args)) => cmd_config(args, out),
        Some(Command::Completions { shell }) => {
            super::print_completions(shell);
            Ok(())
        }
        None => {
            if let Some(target) = cli.target {
                cmd_direct_target(&target, out)
            } else {
                crate::tui::run(cli.incognito)
            }
        }
    };
    if wants_bridge {
        crate::core::ssh_audio::shutdown();
    }
    res
}

/// `stube audio-recv [URL] [-p PORT]` — low-latency local audio receiver for a remote
/// `stube --ssh-audio` session forwarded via `ssh -L <port>:127.0.0.1:<port> user@host`.
fn cmd_audio_recv(args: AudioRecvArgs, out: OutputConfig) -> Result<()> {
    use crate::core::player::mpv::{Mpv, MpvEvent};
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

    if !crate::core::player::mpv::available() {
        bail!("libmpv is required for `stube audio-recv`. Install mpv / libmpv-2.dll, or open http://127.0.0.1:{}/ in your browser.", args.port);
    }

    let url = args
        .url
        .unwrap_or_else(|| crate::core::ssh_audio::stream_url_for_port(args.port));
    let mut volume = args.volume.clamp(0, 150) as f64;
    let mut muted = false;

    if out.json {
        return out.print_json(&sjson!({
            "mode": "audio-recv",
            "url": url,
            "port": args.port,
        }));
    }

    let (tx, rx) = crossbeam_channel::unbounded::<MpvEvent>();
    let vol_s = format!("{volume:.0}");
    let opts: Vec<(&str, &str)> = vec![
        ("vid", "no"),
        ("vo", "null"),
        ("terminal", "no"),
        ("idle", "yes"),
        ("cache", "no"),
        ("demuxer-lavf-probesize", "32768"),
        ("demuxer-lavf-analyzeduration", "0.1"),
        ("audio-buffer", "0.05"),
        ("network-timeout", "15"),
        ("audio-device", "auto"),
        ("audio-fallback-to-null", "yes"),
        ("volume", &vol_s),
        ("volume-max", "150"),
    ];
    let mpv = Mpv::new_native(&opts, move |ev| {
        let _ = tx.send(ev);
    })?;

    println!(
        "{} Connecting to SSH Audio Bridge: {}",
        out.bold("🔊"),
        out.cyan(&url)
    );
    println!("   Keys: [Space/m] Mute  [↑/↓] Volume  [r] Reconnect  [q / Ctrl+C] Quit");

    let raw_ok = std::io::stdin().is_terminal() && enable_raw_mode().is_ok();
    let _ = mpv.command(&["loadfile", &url, "replace"]);

    let mut reconnect_at: Option<std::time::Instant> = None;
    let mut connected = false;

    loop {
        while let Ok(ev) = rx.try_recv() {
            match ev {
                MpvEvent::FileLoaded => {
                    connected = true;
                    reconnect_at = None;
                    let mut stdout = std::io::stdout();
                    let _ = write!(
                        stdout,
                        "\r\x1b[2K{} Live audio connected (Vol: {:.0}%{})",
                        out.green("●"),
                        volume,
                        if muted { " MUTED" } else { "" }
                    );
                    let _ = stdout.flush();
                }
                MpvEvent::EndFile { .. } => {
                    connected = false;
                    reconnect_at = Some(std::time::Instant::now() + Duration::from_secs(2));
                    let mut stdout = std::io::stdout();
                    let _ = write!(
                        stdout,
                        "\r\x1b[2K{} Waiting for remote `stube --ssh-audio` stream… (retrying every 2s)",
                        out.dim("◌")
                    );
                    let _ = stdout.flush();
                }
                MpvEvent::Shutdown => break,
                _ => {}
            }
        }

        if let Some(at) = reconnect_at
            && std::time::Instant::now() >= at
        {
            reconnect_at = None;
            let _ = mpv.command(&["loadfile", &url, "replace"]);
        }

        if event::poll(Duration::from_millis(80)).unwrap_or(false)
            && let Ok(Event::Key(k)) = event::read()
            && k.kind == KeyEventKind::Press
        {
            match (k.code, k.modifiers) {
                (KeyCode::Char('q'), _)
                | (KeyCode::Esc, _)
                | (KeyCode::Char('c'), KeyModifiers::CONTROL) => break,
                (KeyCode::Char(' '), _) | (KeyCode::Char('m'), _) => {
                    muted = !muted;
                    mpv.set_flag("mute", muted);
                }
                (KeyCode::Up, _) => {
                    volume = (volume + 5.0).min(150.0);
                    mpv.set_f64("volume", volume);
                }
                (KeyCode::Down, _) => {
                    volume = (volume - 5.0).max(0.0);
                    mpv.set_f64("volume", volume);
                }
                (KeyCode::Char('r'), _) => {
                    reconnect_at = None;
                    let _ = mpv.command(&["loadfile", &url, "replace"]);
                }
                _ => {}
            }
            if connected {
                let mut stdout = std::io::stdout();
                let _ = write!(
                    stdout,
                    "\r\x1b[2K{} Live audio connected (Vol: {:.0}%{})",
                    out.green("●"),
                    volume,
                    if muted { " MUTED" } else { "" }
                );
                let _ = stdout.flush();
            }
        }
    }

    if raw_ok {
        let _ = disable_raw_mode();
    }
    println!();
    drop(mpv);
    Ok(())
}

/// `stube info <URL_OR_ID> [--json]` — inspects full video metadata, streams, captions,
/// SponsorBlock segments, Return YouTube Dislike count, and DeArrow title.
fn cmd_info(args: InfoArgs, out: OutputConfig) -> Result<()> {
    let (id, _, _) = resolve_video_id(&args.target)?;
    let s = store::settings_snapshot();
    let stream_info = streams::get_streams(&id)?;
    let watch = innertube::watch_next(&id, None).ok();
    let segments = if s.sponsorblock {
        let cats: Vec<String> = s
            .sb_actions
            .iter()
            .filter(|(_, act)| act.as_str() != "off")
            .map(|(cat, _)| cat.clone())
            .collect();
        crate::core::api::services::sponsor_segments(&id, &s.sponsorblock_server, &cats)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let dislikes = if s.ryd {
        crate::core::api::services::ryd_votes(&id)
            .ok()
            .map(|v| v.dislikes)
    } else {
        None
    };
    let dearrow = if s.dearrow_titles {
        crate::core::api::services::dearrow_branding(&id)
    } else {
        None
    };
    let mut qualities: Vec<u32> = stream_info
        .video
        .iter()
        .chain(stream_info.muxed.iter())
        .filter(|f| f.height > 0)
        .map(|f| f.height)
        .collect();
    qualities.sort_unstable();
    qualities.dedup();

    if out.json {
        let segs_json: Vec<Value> = segments
            .iter()
            .map(|seg| {
                sjson!({
                    "category": seg.category,
                    "action": seg.action,
                    "start": seg.start,
                    "end": seg.end,
                    "uuid": seg.uuid,
                })
            })
            .collect();
        let caps_json: Vec<Value> = stream_info
            .captions
            .iter()
            .map(|c| {
                sjson!({
                    "lang": c.lang,
                    "name": c.name,
                    "auto": c.auto,
                })
            })
            .collect();
        let obj = sjson!({
            "id": id,
            "title": stream_info.title,
            "dearrow_title": dearrow.as_ref().and_then(|d| d.title.as_deref()),
            "author": stream_info.author,
            "length_secs": stream_info.length_secs,
            "is_live": stream_info.is_live,
            "qualities": qualities,
            "captions": caps_json,
            "dislikes": dislikes,
            "sponsorblock": segs_json,
            "chapters": watch.as_ref().map(|w| w.chapters.len()).unwrap_or(0),
            "offline": offline::info_for(&id).is_some(),
        });
        return out.print_json(&obj);
    }

    println!("ID:          {id}");
    println!("Title:       {}", stream_info.title);
    if let Some(t) = dearrow.as_ref().and_then(|d| d.title.as_deref()) {
        println!("DeArrow:     {t}");
    }
    println!("Channel:     {}", stream_info.author);
    println!("Duration:    {}s{}", stream_info.length_secs, if stream_info.is_live { " (LIVE)" } else { "" });
    println!(
        "Qualities:   {}",
        qualities
            .iter()
            .map(|q| format!("{q}p"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if let Some(d) = dislikes {
        println!("Dislikes:    {d} (RYD)");
    }
    println!("SponsorBlock: {} segments", segments.len());
    println!("Captions:    {} tracks", stream_info.captions.len());
    println!(
        "Offline:     {}",
        if offline::info_for(&id).is_some() { "Saved" } else { "No" }
    );
    Ok(())
}

/// Resolves a YouTube URL, bare 11-char video ID, channel ID, or playlist ID.
pub fn resolve_video_id(input: &str) -> Result<(String, Option<String>, Option<f64>)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Empty video ID or URL");
    }
    if let Some(route) = route_from_link(trimmed) {
        if let Route::Watch { id, playlist, start } = route {
            return Ok((id, playlist, start));
        }
        bail!("Target does not point to a YouTube video: {trimmed}");
    }
    if trimmed.len() == 11
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Ok((trimmed.to_string(), None, None));
    }
    if let Ok(ResolvedUrl::Video(id)) = innertube::resolve_url(trimmed) {
        return Ok((id, None, None));
    }
    bail!("Unrecognized YouTube video URL or ID: {trimmed}")
}

fn resolve_channel_id(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.len() == 24
        && trimmed.starts_with("UC")
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Ok(trimmed.to_string());
    }
    if let Some(Route::Channel(id)) = route_from_link(trimmed) {
        return Ok(id);
    }
    let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with('@') {
        format!("https://www.youtube.com/{trimmed}")
    } else {
        format!("https://www.youtube.com/@{trimmed}")
    };
    if let Ok(ResolvedUrl::Channel(id)) = innertube::resolve_url(&url) {
        return Ok(id);
    }
    if let Ok(Some((id, _))) = innertube::channel_by_name(trimmed) {
        return Ok(id);
    }
    bail!("Could not resolve channel: {trimmed}")
}

fn resolve_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if let Some(Route::Playlist(id)) = route_from_link(trimmed) {
        return Some(id);
    }
    if let Some(Route::Watch {
        playlist: Some(id), ..
    }) = route_from_link(trimmed)
    {
        return Some(id);
    }
    if (trimmed.starts_with("PL")
        || trimmed.starts_with("OLAK")
        || trimmed.starts_with("RD")
        || trimmed.starts_with("UU")
        || trimmed.starts_with("LL")
        || trimmed == "WL")
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Some(trimmed.to_string());
    }
    None
}

fn cmd_direct_target(target: &str, out: OutputConfig) -> Result<()> {
    if Path::new(target).is_file() {
        return cmd_watch(
            WatchArgs {
                target: target.to_string(),
                quality: None,
                inline: false,
                window: false,
                pip: false,
                external: false,
                audio_only: false,
                sub: None,
                sub_translate: false,
                sub_target: None,
                start: None,
                speed: None,
                eq: None,
                no_sponsorblock: false,
                r#loop: false,
                offline: false,
            },
            out,
        );
    }
    if let Some(route) = route_from_link(target) {
        return match route {
            Route::Watch { id, playlist, start } => cmd_watch(
                WatchArgs {
                    target: match playlist {
                        Some(pl) => format!("https://www.youtube.com/watch?v={id}&list={pl}"),
                        None => id,
                    },
                    quality: None,
                    inline: false,
                    window: false,
                    pip: false,
                    external: false,
                    audio_only: false,
                    sub: None,
                    sub_translate: false,
                    sub_target: None,
                    start: start.map(|s| format!("{s:.0}")),
                    speed: None,
                    eq: None,
                    no_sponsorblock: false,
                    r#loop: false,
                    offline: false,
                },
                out,
            ),
            Route::Channel(id) => cmd_channel(
                ChannelArgs {
                    target: id,
                    tab: ChannelTabArg::Videos,
                    search: None,
                    limit: 25,
                },
                out,
            ),
            Route::Playlist(id) => cmd_playlist(
                PlaylistArgs {
                    target: Some(id),
                    local: false,
                    play: false,
                    listen: false,
                    shuffle: false,
                    limit: 50,
                },
                out,
            ),
            Route::Search(q) => cmd_search(
                SearchArgs {
                    query: vec![q],
                    sort: SearchSort::Relevance,
                    date: SearchDate::Any,
                    kind: SearchKind::Any,
                    duration: SearchDuration::Any,
                    hd: false,
                    subtitles: false,
                    cc: false,
                    live: false,
                    four_k: false,
                    hdr: false,
                    limit: 20,
                    play: false,
                    listen: false,
                },
                out,
            ),
            _ => bail!("Unsupported link route: {target}"),
        };
    }
    // Bare 11-char video ID
    if resolve_video_id(target).is_ok() {
        return cmd_watch(
            WatchArgs {
                target: target.to_string(),
                quality: None,
                inline: false,
                window: false,
                pip: false,
                external: false,
                audio_only: false,
                sub: None,
                sub_translate: false,
                sub_target: None,
                start: None,
                speed: None,
                eq: None,
                no_sponsorblock: false,
                r#loop: false,
                offline: false,
            },
            out,
        );
    }
    bail!("Unrecognized target `{target}`. Use `stube search \"{target}\"` or `stube --help`.")
}

// ───────────────────────── search ─────────────────────────

pub fn build_search_filter(args: &SearchArgs) -> SearchFilter {
    SearchFilter {
        sort: match args.sort {
            SearchSort::Relevance => 0,
            SearchSort::Rating => 1,
            SearchSort::Date => 2,
            SearchSort::Views => 3,
        },
        date: match args.date {
            SearchDate::Any => 0,
            SearchDate::Hour => 1,
            SearchDate::Today => 2,
            SearchDate::Week => 3,
            SearchDate::Month => 4,
            SearchDate::Year => 5,
        },
        kind: match args.kind {
            SearchKind::Any => 0,
            SearchKind::Video => 1,
            SearchKind::Channel => 2,
            SearchKind::Playlist => 3,
            SearchKind::Movie => 4,
        },
        duration: match args.duration {
            SearchDuration::Any => 0,
            SearchDuration::Short => 1,
            SearchDuration::Long => 2,
            SearchDuration::Medium => 3,
        },
        hd: args.hd,
        subtitles: args.subtitles,
        creative_commons: args.cc,
        live: args.live,
        four_k: args.four_k,
        hdr: args.hdr,
    }
}

fn video_badges(v: &VideoItem, settings: &Settings, out: OutputConfig) -> String {
    let mut parts = Vec::new();
    if v.is_live {
        parts.push(out.red("LIVE"));
    } else if v.is_upcoming {
        parts.push(out.yellow("UPCOMING"));
    } else if v.is_short {
        parts.push(out.magenta("SHORT"));
    }
    if settings.mark_ai_videos
        && let Some(det) = ai_detect::detect_video(v)
    {
        parts.push(out.yellow(det.status.short_label()));
    }
    if let Some((_, qual, _)) = offline::info_for(&v.id) {
        parts.push(out.green(&format!("Off·{}", offline::quality_short_label(&qual))));
    }
    parts.join(" ")
}

fn item_to_json(item: &Item, mark_ai: bool) -> Value {
    match item {
        Item::Video(v) => {
            let ai = mark_ai.then(|| ai_detect::detect_video(v)).flatten();
            sjson!({
                "type": "video",
                "id": v.id,
                "url": format!("https://www.youtube.com/watch?v={}", v.id),
                "title": v.title,
                "channel": v.channel_name,
                "channel_id": v.channel_id,
                "duration": v.duration_text,
                "duration_secs": v.duration_secs,
                "views": v.views_text,
                "published": v.published_text,
                "is_live": v.is_live,
                "is_short": v.is_short,
                "is_upcoming": v.is_upcoming,
                "ai_status": ai.as_ref().map(|d| d.status.short_label()),
                "ai_signal": ai.as_ref().map(|d| d.signal.as_str()),
                "offline": offline::info_for(&v.id).is_some(),
            })
        }
        Item::Channel(c) => sjson!({
            "type": "channel",
            "id": c.id,
            "url": format!("https://www.youtube.com/channel/{}", c.id),
            "name": c.name,
            "handle": c.handle,
            "subscribers": c.subscribers_text,
            "videos": c.video_count_text,
        }),
        Item::Playlist(p) => sjson!({
            "type": "playlist",
            "id": p.id,
            "url": format!("https://www.youtube.com/playlist?list={}", p.id),
            "title": p.title,
            "channel": p.channel_name,
            "count": p.video_count_text,
        }),
    }
}

fn render_items_table(items: &[Item], out: OutputConfig) -> String {
    let settings = store::settings_snapshot();
    let cols = vec![
        Column::right("#", 3),
        Column::left("ID", 14),
        Column::left("Title", 52),
        Column::left("Channel", 22),
        Column::right("Len", 8),
        Column::left("Info", 18),
    ];
    let mut rows = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        match item {
            Item::Video(v) => {
                let len = if v.is_live {
                    out.red("LIVE")
                } else {
                    v.duration_text.clone().unwrap_or_else(|| "-".into())
                };
                let badge = video_badges(v, &settings, out);
                let info = if !badge.is_empty() {
                    badge
                } else {
                    v.views_text
                        .clone()
                        .or_else(|| v.published_text.clone())
                        .unwrap_or_default()
                };
                rows.push(vec![
                    (idx + 1).to_string(),
                    out.cyan(&v.id),
                    v.title.clone(),
                    v.channel_name.clone(),
                    len,
                    info,
                ]);
            }
            Item::Channel(c) => {
                rows.push(vec![
                    (idx + 1).to_string(),
                    out.cyan(&truncate_display(&c.id, 14)),
                    format!("{} {}", out.bold("[CH]"), c.name),
                    c.handle.clone().unwrap_or_default(),
                    "-".into(),
                    c.subscribers_text.clone().unwrap_or_default(),
                ]);
            }
            Item::Playlist(p) => {
                rows.push(vec![
                    (idx + 1).to_string(),
                    out.cyan(&truncate_display(&p.id, 14)),
                    format!("{} {}", out.bold("[PL]"), p.title),
                    p.channel_name.clone().unwrap_or_default(),
                    p.video_count_text.clone().unwrap_or_else(|| "-".into()),
                    "Playlist".into(),
                ]);
            }
        }
    }
    render_table(&cols, &rows, out)
}

fn cmd_search(args: SearchArgs, out: OutputConfig) -> Result<()> {
    offline::load_library();
    let query = args.query.join(" ");
    store::search_history_add(&query);
    let filter = build_search_filter(&args);
    let page = innertube::search(&query, &filter)?;
    let settings = store::settings_snapshot();
    let items: Vec<Item> = page
        .items
        .into_iter()
        .filter(|it| match it {
            Item::Video(v) => !store::is_filtered(v, &settings),
            Item::Channel(c) => !store::is_blocked_channel(&c.id, &settings),
            Item::Playlist(_) => true,
        })
        .take(args.limit)
        .collect();

    if args.play || args.listen {
        let first = items
            .iter()
            .find_map(|it| it.as_video().cloned())
            .ok_or_else(|| anyhow!("No playable video found for \"{query}\""))?;
        let popts = PlayOptions {
            mode: if args.listen {
                PlayMode::AudioOnly
            } else {
                PlayMode::Window
            },
            color: out.color,
            ..PlayOptions::default()
        };
        return run_queue(vec![QueueEntry::Online(first)], popts);
    }

    if out.json {
        let arr: Vec<Value> = items
            .iter()
            .map(|i| item_to_json(i, settings.mark_ai_videos))
            .collect();
        return out.print_json(&sjson!({ "query": query, "count": arr.len(), "items": arr }));
    }

    if items.is_empty() {
        println!("No results for \"{query}\".");
        return Ok(());
    }
    print!("{}", render_items_table(&items, out));
    Ok(())
}

// ───────────────────────── watch / listen / shorts ─────────────────────────

fn cmd_watch(args: WatchArgs, out: OutputConfig) -> Result<()> {
    offline::load_library();
    let settings = store::settings_snapshot();
    let start = args
        .start
        .as_deref()
        .map(|s| parse_timestamp(s).ok_or_else(|| anyhow!("Invalid timestamp: {s}")))
        .transpose()?;

    if Path::new(&args.target).is_file() {
        let p = Path::new(&args.target);
        let title = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| args.target.clone());
        let entry = QueueEntry::LocalFile {
            path: args.target.clone(),
            video: VideoItem {
                id: downloads::safe_file_id(&title),
                title,
                channel_name: "Local file".into(),
                ..Default::default()
            },
        };
        let mode = if args.audio_only {
            PlayMode::AudioOnly
        } else if args.pip {
            PlayMode::Pip
        } else if args.inline {
            PlayMode::Inline
        } else {
            PlayMode::Window
        };
        return run_queue(
            vec![entry],
            PlayOptions {
                mode,
                quality: args.quality.unwrap_or(settings.default_quality),
                start,
                speed: args.speed,
                eq: args.eq,
                sub_lang: args.sub,
                sub_translate: args.sub_translate || settings.sub_translate,
                sub_target: args.sub_target,
                sponsorblock: !args.no_sponsorblock && settings.sponsorblock,
                loop_video: args.r#loop || settings.loop_video,
                prefer_offline: true,
                color: out.color,
            },
        );
    }

    // Playlist URL without video ID
    if let Some(Route::Playlist(pl_id)) = route_from_link(&args.target) {
        let pl = innertube::playlist(&pl_id)?;
        let queue: Vec<QueueEntry> = pl.videos.into_iter().map(QueueEntry::Online).collect();
        let mode = if args.audio_only {
            PlayMode::AudioOnly
        } else if args.pip {
            PlayMode::Pip
        } else if args.inline {
            PlayMode::Inline
        } else {
            PlayMode::Window
        };
        return run_queue(
            queue,
            PlayOptions {
                mode,
                quality: args.quality.unwrap_or(settings.default_quality),
                start,
                speed: args.speed,
                eq: args.eq,
                sub_lang: args.sub,
                sub_translate: args.sub_translate || settings.sub_translate,
                sub_target: args.sub_target,
                sponsorblock: !args.no_sponsorblock && settings.sponsorblock,
                loop_video: args.r#loop || settings.loop_video,
                prefer_offline: args.offline,
                color: out.color,
            },
        );
    }

    let (id, playlist_opt, link_start) = resolve_video_id(&args.target)?;
    let effective_start = start.or(link_start);

    if args.external {
        downloads::open_external_at(&id, effective_start.unwrap_or(0.0));
        println!("Launching external player for {id} (keep this terminal open while it streams)…");
        // Wait briefly so the background launcher spawns and streams start
        std::thread::sleep(Duration::from_secs(2));
        return Ok(());
    }

    let mut queue = Vec::new();
    if let Some(pl_id) = playlist_opt
        && let Ok(pl) = innertube::playlist(&pl_id)
    {
        let start_idx = pl.videos.iter().position(|v| v.id == id).unwrap_or(0);
        for v in pl.videos.into_iter().skip(start_idx) {
            queue.push(QueueEntry::Online(v));
        }
    }
    if queue.is_empty() {
        queue.push(QueueEntry::Online(VideoItem {
            id,
            ..Default::default()
        }));
    }

    let mode = if args.audio_only {
        PlayMode::AudioOnly
    } else if args.pip {
        PlayMode::Pip
    } else if args.inline {
        PlayMode::Inline
    } else {
        PlayMode::Window
    };

    run_queue(
        queue,
        PlayOptions {
            mode,
            quality: args.quality.unwrap_or(settings.default_quality),
            start: effective_start,
            speed: args.speed,
            eq: args.eq,
            sub_lang: args.sub,
            sub_translate: args.sub_translate || settings.sub_translate,
            sub_target: args.sub_target,
            sponsorblock: !args.no_sponsorblock && settings.sponsorblock,
            loop_video: args.r#loop || settings.loop_video,
            prefer_offline: args.offline,
            color: out.color,
        },
    )
}

fn cmd_listen(args: ListenArgs, out: OutputConfig) -> Result<()> {
    offline::load_library();
    let settings = store::settings_snapshot();
    let joined = args.target.join(" ");
    let start = args
        .start
        .as_deref()
        .map(|s| parse_timestamp(s).ok_or_else(|| anyhow!("Invalid timestamp: {s}")))
        .transpose()?;

    let (video, link_start) = if args.target.len() == 1
        && let Ok((id, _, ls)) = resolve_video_id(&joined)
    {
        (VideoItem { id, ..Default::default() }, ls)
    } else {
        let page = innertube::search(&joined, &SearchFilter { kind: 1, ..Default::default() })?;
        let first = page
            .items
            .into_iter()
            .find_map(|i| i.as_video().cloned())
            .ok_or_else(|| anyhow!("No video found for \"{joined}\""))?;
        (first, None)
    };

    run_queue(
        vec![QueueEntry::Online(video)],
        PlayOptions {
            mode: PlayMode::AudioOnly,
            quality: settings.default_quality,
            start: start.or(link_start),
            speed: args.speed,
            eq: args.eq,
            sub_lang: args.sub,
            sub_translate: args.sub_translate || settings.sub_translate,
            sub_target: None,
            sponsorblock: !args.no_sponsorblock && settings.sponsorblock,
            loop_video: args.r#loop || settings.loop_video,
            prefer_offline: false,
            color: out.color,
        },
    )
}

fn cmd_shorts(args: ShortsArgs, out: OutputConfig) -> Result<()> {
    let videos: Vec<VideoItem> = if let Some(ref ch) = args.channel {
        let cid = resolve_channel_id(ch)?;
        let cp = innertube::channel(&cid, Some(feed::SHORTS_TAB))?;
        cp.page
            .items
            .into_iter()
            .filter_map(|i| match i {
                Item::Video(v) => Some(v),
                _ => None,
            })
            .collect()
    } else {
        let seed = args
            .target
            .as_deref()
            .map(resolve_video_id)
            .transpose()?
            .map(|(id, _, _)| id);
        let (vids, _) = innertube::shorts_feed(None, seed.as_deref())?;
        vids
    };

    if out.json || args.list {
        let sliced: Vec<Item> = videos
            .into_iter()
            .take(args.limit)
            .map(Item::Video)
            .collect();
        if out.json {
            let mark_ai = store::settings_snapshot().mark_ai_videos;
            let arr: Vec<Value> = sliced.iter().map(|i| item_to_json(i, mark_ai)).collect();
            return out.print_json(&sjson!({ "count": arr.len(), "shorts": arr }));
        }
        print!("{}", render_items_table(&sliced, out));
        return Ok(());
    }

    if videos.is_empty() {
        println!("No Shorts available.");
        return Ok(());
    }
    let queue: Vec<QueueEntry> = videos.into_iter().map(QueueEntry::Online).collect();
    let popts = PlayOptions {
        mode: if args.audio_only {
            PlayMode::AudioOnly
        } else {
            PlayMode::Window
        },
        color: out.color,
        ..PlayOptions::default()
    };
    run_queue(queue, popts)
}

// ───────────────────────── subs ─────────────────────────

fn cmd_subs(args: SubsArgs, out: OutputConfig) -> Result<()> {
    if let Some(action) = args.action {
        return match action {
            SubsAction::Add { target } => {
                let cid = resolve_channel_id(&target)?;
                let cp = innertube::channel(&cid, None)?;
                let name = if cp.info.name.is_empty() {
                    cid.clone()
                } else {
                    cp.info.name.clone()
                };
                store::subscribe(&cid, &name, cp.info.avatar.as_deref());
                if out.json {
                    out.print_json(&sjson!({ "subscribed": true, "channel_id": cid, "name": name }))
                } else {
                    println!("{} Subscribed to {} ({})", out.green("✓"), out.bold(&name), cid);
                    Ok(())
                }
            }
            SubsAction::Remove { channel_id } => {
                store::unsubscribe(&channel_id);
                feed::forget_dead_channel(&channel_id);
                if out.json {
                    out.print_json(&sjson!({ "unsubscribed": true, "channel_id": channel_id }))
                } else {
                    println!("Unsubscribed from {channel_id}");
                    Ok(())
                }
            }
            SubsAction::PruneDead => {
                let statuses = feed::channel_statuses();
                let dead: Vec<String> = statuses
                    .into_iter()
                    .filter(|(_, st)| st.is_dead)
                    .map(|(cid, _)| cid)
                    .collect();
                for cid in &dead {
                    store::unsubscribe(cid);
                    feed::forget_dead_channel(cid);
                }
                if out.json {
                    out.print_json(&sjson!({ "pruned": dead.len(), "channel_ids": dead }))
                } else {
                    println!("Pruned {} dead channels.", dead.len());
                    Ok(())
                }
            }
        };
    }

    if args.scan {
        if !out.json {
            eprintln!("Scanning subscribed channels for activity and dead channels…");
        }
        let (ok, failed) = feed::scan_channel_activity(|done, total| {
            if !std::io::stderr().is_terminal() {
                return;
            }
            let _ = write!(std::io::stderr(), "\rScanning {done}/{total}…");
            let _ = std::io::stderr().flush();
        });
        if std::io::stderr().is_terminal() && !out.json {
            eprintln!("\rScanned {ok} channels ({failed} failed).");
        }
    } else if args.refresh {
        if !out.json {
            eprintln!("Refreshing subscription feeds & probing live channels…");
        }
        let _ = feed::refresh_channel_statuses(true);
    }

    let channel_view = args.live
        || args.upcoming
        || args.new
        || args.inactive.is_some()
        || args.dead
        || args.channels;

    if channel_view {
        let mut subs = store::subscriptions();
        let statuses = feed::channel_statuses();
        feed::sort_subscriptions_by_status(&mut subs, &statuses);
        let now = json::now();

        let filtered: Vec<_> = subs
            .into_iter()
            .filter(|sub| {
                let st = statuses.get(&sub.channel_id);
                if args.live {
                    return st.is_some_and(|s| s.is_live);
                }
                if args.upcoming {
                    return st.is_some_and(|s| s.has_upcoming());
                }
                if args.new {
                    return st.is_some_and(|s| s.has_new());
                }
                if args.dead {
                    return st.is_some_and(|s| s.is_dead);
                }
                if let Some(days) = args.inactive {
                    let cutoff = now - (days as i64) * 86400;
                    return st.is_some_and(|s| {
                        !s.is_dead
                            && s.latest_checked
                            && s.latest_video_ts.is_none_or(|ts| ts < cutoff)
                    });
                }
                true
            })
            .take(args.limit)
            .collect();

        if out.json {
            let arr: Vec<Value> = filtered
                .iter()
                .map(|sub| {
                    let st = statuses.get(&sub.channel_id);
                    sjson!({
                        "channel_id": sub.channel_id,
                        "name": sub.name,
                        "is_live": st.is_some_and(|s| s.is_live),
                        "live_video_id": st.and_then(|s| s.live_video_id.clone()),
                        "live_title": st.and_then(|s| s.live_title.clone()),
                        "live_viewers": st.and_then(|s| s.live_viewers.clone()),
                        "new_videos": st.map_or(0, |s| s.new_videos),
                        "upcoming_count": st.map_or(0, |s| s.upcoming_count),
                        "upcoming_ts": st.and_then(|s| s.upcoming_ts),
                        "latest_video_ts": st.and_then(|s| s.latest_video_ts),
                        "is_dead": st.is_some_and(|s| s.is_dead),
                        "dead_reason": st.and_then(|s| s.dead_reason.clone()),
                    })
                })
                .collect();
            return out.print_json(&sjson!({ "count": arr.len(), "channels": arr }));
        }

        if filtered.is_empty() {
            println!("No matching subscribed channels.");
            return Ok(());
        }
        let cols = vec![
            Column::left("Channel ID", 24),
            Column::left("Name", 28),
            Column::left("Status", 16),
            Column::left("Detail", 36),
        ];
        let rows: Vec<Vec<String>> = filtered
            .iter()
            .map(|sub| {
                let st = statuses.get(&sub.channel_id);
                let (badge, detail) = match st {
                    Some(s) if s.is_dead => (
                        out.red("DEAD"),
                        s.dead_reason.clone().unwrap_or_else(|| "Deleted/terminated".into()),
                    ),
                    Some(s) if s.is_live => (
                        out.red("● LIVE"),
                        format!(
                            "{} {}",
                            s.live_title.as_deref().unwrap_or(""),
                            s.live_viewers
                                .as_deref()
                                .and_then(feed::compact_viewers)
                                .map(|v| format!("({v})"))
                                .unwrap_or_default()
                        )
                        .trim()
                        .to_string(),
                    ),
                    Some(s) if s.has_upcoming() => (
                        out.yellow(&format!("UPCOMING ({})", s.upcoming_count)),
                        s.upcoming_title.clone().unwrap_or_default(),
                    ),
                    Some(s) if s.has_new() => (
                        out.green(&format!("+{} new", s.new_videos)),
                        s.latest_video_ts.map(json::relative_from_ts).unwrap_or_default(),
                    ),
                    Some(s) => (
                        out.dim("idle"),
                        s.latest_video_ts
                            .map(json::relative_from_ts)
                            .unwrap_or_else(|| "no uploads".into()),
                    ),
                    None => (out.dim("unchecked"), String::new()),
                };
                vec![out.cyan(&sub.channel_id), sub.name.clone(), badge, detail]
            })
            .collect();
        print!("{}", render_table(&cols, &rows, out));
        return Ok(());
    }

    // Default: recent videos from subscriptions feed
    let (vids, _) = feed::cached_feed(None);
    let settings = store::settings_snapshot();
    let items: Vec<Item> = vids
        .into_iter()
        .filter(|v| !store::is_filtered(v, &settings))
        .take(args.limit)
        .map(Item::Video)
        .collect();
    if out.json {
        let arr: Vec<Value> = items
            .iter()
            .map(|i| item_to_json(i, settings.mark_ai_videos))
            .collect();
        return out.print_json(&sjson!({ "count": arr.len(), "videos": arr }));
    }
    if items.is_empty() {
        println!("No cached subscription feed videos. Try `stube subs --refresh`.");
        return Ok(());
    }
    print!("{}", render_items_table(&items, out));
    Ok(())
}

// ───────────────────────── channel / playlist ─────────────────────────

fn cmd_channel(args: ChannelArgs, out: OutputConfig) -> Result<()> {
    let cid = resolve_channel_id(&args.target)?;
    if let Some(ref q) = args.search {
        let page = innertube::channel_search(&cid, q)?;
        let items: Vec<Item> = page.items.into_iter().take(args.limit).collect();
        if out.json {
            let mark_ai = store::settings_snapshot().mark_ai_videos;
            let arr: Vec<Value> = items.iter().map(|i| item_to_json(i, mark_ai)).collect();
            return out.print_json(&sjson!({ "channel_id": cid, "query": q, "items": arr }));
        }
        print!("{}", render_items_table(&items, out));
        return Ok(());
    }

    let tab_param = match args.tab {
        ChannelTabArg::Videos => Some(feed::VIDEOS_TAB),
        ChannelTabArg::Shorts => Some(feed::SHORTS_TAB),
        ChannelTabArg::Live => Some(feed::LIVE_TAB),
        ChannelTabArg::Playlists => Some("EglwbGF5bGlzdHPyBgQKAkIA"),
        ChannelTabArg::Featured => None,
    };
    let cp = innertube::channel(&cid, tab_param)?;
    feed::update_channel_from_items(&cid, &cp.page.items);
    let items: Vec<Item> = cp.page.items.into_iter().take(args.limit).collect();
    if out.json {
        let mark_ai = store::settings_snapshot().mark_ai_videos;
        let arr: Vec<Value> = items.iter().map(|i| item_to_json(i, mark_ai)).collect();
        return out.print_json(&sjson!({
            "channel": {
                "id": cp.info.id,
                "name": cp.info.name,
                "handle": cp.info.handle,
                "subscribers": cp.info.subscribers_text,
                "subscribed": store::is_subscribed(&cid),
            },
            "items": arr,
        }));
    }
    println!(
        "{} {} {}",
        out.bold(&cp.info.name),
        cp.info.handle.as_deref().unwrap_or(""),
        out.dim(cp.info.subscribers_text.as_deref().unwrap_or(""))
    );
    print!("{}", render_items_table(&items, out));
    Ok(())
}

fn cmd_playlist(args: PlaylistArgs, out: OutputConfig) -> Result<()> {
    if args.local && args.target.is_none() {
        let pls = store::playlists();
        if out.json {
            let arr: Vec<Value> = pls
                .iter()
                .map(|p| {
                    sjson!({
                        "id": p.id,
                        "name": p.name,
                        "protected": p.protected,
                        "count": p.count,
                    })
                })
                .collect();
            return out.print_json(&sjson!({ "playlists": arr }));
        }
        let cols = vec![
            Column::right("ID", 5),
            Column::left("Name", 34),
            Column::right("Videos", 8),
        ];
        let rows: Vec<Vec<String>> = pls
            .iter()
            .map(|p| vec![p.id.to_string(), p.name.clone(), p.count.to_string()])
            .collect();
        print!("{}", render_table(&cols, &rows, out));
        return Ok(());
    }

    let target = args
        .target
        .as_deref()
        .ok_or_else(|| anyhow!("Specify a playlist ID/URL or pass `--local`"))?;

    let (title, mut videos): (String, Vec<VideoItem>) = if args.local {
        let pls = store::playlists();
        let found = pls
            .into_iter()
            .find(|p| p.id.to_string() == target || p.name.eq_ignore_ascii_case(target))
            .ok_or_else(|| anyhow!("Local playlist not found: {target}"))?;
        (found.name, store::playlist_items(found.id))
    } else if let Some(pl_id) = resolve_playlist_id(target) {
        let pl = innertube::playlist(&pl_id)?;
        (pl.info.title, pl.videos)
    } else {
        // Fallback: try matching local playlist by name/ID
        let pls = store::playlists();
        let found = pls
            .into_iter()
            .find(|p| p.id.to_string() == target || p.name.eq_ignore_ascii_case(target))
            .ok_or_else(|| anyhow!("Unrecognized playlist: {target}"))?;
        (found.name, store::playlist_items(found.id))
    };

    if args.play || args.listen {
        if args.shuffle {
            use rand::seq::SliceRandom;
            videos.shuffle(&mut rand::rng());
        }
        let queue: Vec<QueueEntry> = videos.into_iter().map(QueueEntry::Online).collect();
        let popts = PlayOptions {
            mode: if args.listen {
                PlayMode::AudioOnly
            } else {
                PlayMode::Window
            },
            color: out.color,
            ..PlayOptions::default()
        };
        return run_queue(queue, popts);
    }

    let items: Vec<Item> = videos
        .into_iter()
        .take(args.limit)
        .map(Item::Video)
        .collect();
    if out.json {
        let mark_ai = store::settings_snapshot().mark_ai_videos;
        let arr: Vec<Value> = items.iter().map(|i| item_to_json(i, mark_ai)).collect();
        return out.print_json(&sjson!({ "title": title, "count": arr.len(), "videos": arr }));
    }
    println!("{}", out.bold(&title));
    print!("{}", render_items_table(&items, out));
    Ok(())
}

// ───────────────────────── dl (downloads & transcripts) ─────────────────────────

fn cmd_dl(args: DownloadArgs, out: OutputConfig) -> Result<()> {
    let (id, _, _) = resolve_video_id(&args.target)?;
    let settings = store::settings_snapshot();
    let dir = args.dir.unwrap_or_else(|| {
        if settings.download_dir.trim().is_empty() {
            std::path::PathBuf::from(".")
        } else {
            std::path::PathBuf::from(&settings.download_dir)
        }
    });
    let cancel = Arc::new(AtomicBool::new(false));

    // Fetch minimal metadata for filename
    let video = match streams::get_streams(&id) {
        Ok(info) => VideoItem {
            id: id.clone(),
            title: info.title,
            channel_name: info.author,
            channel_id: Some(info.channel_id),
            duration_secs: Some(info.length_secs),
            ..Default::default()
        },
        Err(_) => VideoItem {
            id: id.clone(),
            title: id.clone(),
            ..Default::default()
        },
    };

    if let Some(tfmt) = args.transcript {
        let ext = match tfmt {
            TranscriptFormat::Txt => "txt",
            TranscriptFormat::Srt => "srt",
            TranscriptFormat::Vtt => "vtt",
        };
        let choices = downloads::transcript::available(&id)?;
        let selected = if args.lang.eq_ignore_ascii_case("original") {
            choices.first().map(|c| c.track.clone())
        } else {
            choices
                .iter()
                .find(|c| c.matches(&args.lang))
                .or_else(|| choices.first())
                .map(|c| c.track.clone())
        };
        let path = downloads::transcript::export_to_dir(
            &video,
            ext,
            &dir,
            selected.as_ref(),
            &cancel,
        )?;
        if out.json {
            return out.print_json(&sjson!({ "video_id": id, "format": ext, "path": path }));
        }
        println!("{} Saved transcript: {}", out.green("✓"), path);
        return Ok(());
    }

    let base_fmt = args
        .format
        .unwrap_or_else(|| settings.download_format.clone());
    let fmt = downloads::custom_format_with_langs(
        &base_fmt,
        args.audio_only,
        args.audio_kbps,
        &args.audio_langs,
    );

    if !out.json {
        println!(
            "Downloading {} [{}] → {}",
            out.bold(&video.title),
            downloads::format_display(&fmt),
            dir.display()
        );
    }
    let show_bar = !out.json && std::io::stderr().is_terminal();
    let path = downloads::download_media_to_dir(&video, &fmt, &dir, &cancel, &|p, detail| {
        if show_bar {
            let bar = format_progress_bar(p, 24);
            let _ = write!(
                std::io::stderr(),
                "\r\x1b[2K[{bar}] {:>3}%  {detail}",
                (p.clamp(0.0, 1.0) * 100.0).round() as u32
            );
            let _ = std::io::stderr().flush();
        }
    })?;
    if show_bar {
        let _ = writeln!(std::io::stderr());
    }
    if out.json {
        return out.print_json(&sjson!({ "video_id": id, "format": fmt, "path": path }));
    }
    println!("{} Saved: {}", out.green("✓"), path);
    Ok(())
}

// ───────────────────────── offline ─────────────────────────

fn cmd_offline(args: OfflineArgs, out: OutputConfig) -> Result<()> {
    offline::load_library();
    match args.action.unwrap_or(OfflineAction::List) {
        OfflineAction::List => {
            let items = offline::ready_videos();
            if out.json {
                let arr: Vec<Value> = items
                    .iter()
                    .map(|(v, path)| {
                        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                        let qual = offline::info_for(&v.id)
                            .map(|(_, q, _)| q)
                            .unwrap_or_default();
                        sjson!({
                            "id": v.id,
                            "title": v.title,
                            "channel": v.channel_name,
                            "quality": qual,
                            "size_bytes": size,
                            "path": path,
                        })
                    })
                    .collect();
                return out.print_json(&sjson!({ "count": arr.len(), "videos": arr }));
            }
            if items.is_empty() {
                println!("Offline library is empty. Save a video with `stube offline save <URL>`.");
                return Ok(());
            }
            let cols = vec![
                Column::left("ID", 13),
                Column::left("Title", 44),
                Column::left("Quality", 8),
                Column::right("Size", 10),
            ];
            let rows: Vec<Vec<String>> = items
                .iter()
                .map(|(v, path)| {
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    let qual = offline::info_for(&v.id)
                        .map(|(_, q, _)| offline::quality_short_label(&q).to_string())
                        .unwrap_or_else(|| "-".into());
                    vec![
                        out.cyan(&v.id),
                        v.title.clone(),
                        out.green(&qual),
                        offline::format_bytes(size),
                    ]
                })
                .collect();
            print!("{}", render_table(&cols, &rows, out));
            Ok(())
        }
        OfflineAction::Save { target, quality } => {
            let (id, _, _) = resolve_video_id(&target)?;
            let video = match streams::get_streams(&id) {
                Ok(info) => VideoItem {
                    id: id.clone(),
                    title: info.title,
                    channel_name: info.author,
                    channel_id: Some(info.channel_id),
                    thumbnail: innertube::default_thumb(&id),
                    duration_secs: Some(info.length_secs),
                    is_live: info.is_live,
                    ..Default::default()
                },
                Err(_) => VideoItem {
                    id: id.clone(),
                    title: id.clone(),
                    thumbnail: innertube::default_thumb(&id),
                    ..Default::default()
                },
            };
            let cancel = AtomicBool::new(false);
            let show_bar = !out.json && std::io::stderr().is_terminal();
            let item = offline::save_video_sync(video, quality, &cancel, &|p, detail| {
                if show_bar {
                    let bar = format_progress_bar(p, 24);
                    let _ = write!(
                        std::io::stderr(),
                        "\r\x1b[2K[{bar}] {:>3}%  {detail}",
                        (p.clamp(0.0, 1.0) * 100.0).round() as u32
                    );
                    let _ = std::io::stderr().flush();
                }
            })?;
            if show_bar {
                let _ = writeln!(std::io::stderr());
            }
            let path = match &item.status {
                offline::OfflineStatus::Ready(p) => p.clone(),
                _ => String::new(),
            };
            if out.json {
                return out.print_json(&sjson!({
                    "id": item.video.id,
                    "title": item.video.title,
                    "quality": item.quality,
                    "size_bytes": item.size_bytes,
                    "path": path,
                }));
            }
            println!(
                "{} Saved offline ({}) → {}",
                out.green("✓"),
                offline::format_bytes(item.size_bytes),
                path
            );
            Ok(())
        }
        OfflineAction::Play { id, audio_only } => {
            let (path, video) = offline::local_media_for(&id)
                .ok_or_else(|| anyhow!("Video `{id}` is not saved in your offline library"))?;
            let popts = PlayOptions {
                mode: if audio_only {
                    PlayMode::AudioOnly
                } else {
                    PlayMode::Window
                },
                prefer_offline: true,
                color: out.color,
                ..PlayOptions::default()
            };
            run_queue(vec![QueueEntry::LocalFile { path, video }], popts)
        }
        OfflineAction::Status => {
            // Trigger synchronous prime if cache is still empty
            let _ = offline::storage_stats();
            std::thread::sleep(Duration::from_millis(60));
            let stats = offline::storage_stats();
            let s = store::settings_snapshot();
            let dir = offline::offline_dir();
            if out.json {
                return out.print_json(&sjson!({
                    "enabled": s.offline_enabled,
                    "dir": dir,
                    "quality": s.offline_quality,
                    "offline_bytes": stats.offline_bytes,
                    "disk_total_bytes": stats.disk_total_bytes,
                    "disk_free_bytes": stats.disk_free_bytes,
                    "disk_other_used_bytes": stats.disk_other_used_bytes,
                    "used_percent": stats.used_percent(),
                    "warn_percent": s.offline_warn_percent,
                    "lock_percent": s.offline_lock_percent,
                    "locked": stats.is_disk_locked(s.offline_lock_percent),
                }));
            }
            let used_pct = stats.used_percent();
            let bar = format_progress_bar((used_pct / 100.0) as f32, 30);
            println!("{} {}", out.bold("Offline Directory:"), dir.display());
            println!(
                "{} {}  (warn: {}%, lock: {}%)",
                out.bold("Quality preset:   "),
                offline::quality_label(&s.offline_quality),
                s.offline_warn_percent,
                s.offline_lock_percent
            );
            println!(
                "{} [{bar}] {:.1}% used ({} free / {} total)",
                out.bold("Drive Usage:      "),
                used_pct,
                offline::format_gb(stats.disk_free_bytes),
                offline::format_gb(stats.disk_total_bytes)
            );
            println!(
                "{} {}",
                out.bold("Offline Videos:   "),
                offline::format_bytes(stats.offline_bytes)
            );
            Ok(())
        }
        OfflineAction::Delete { id } => {
            let item_id = offline::items()
                .lock()
                .iter()
                .find(|it| it.video.id == id)
                .map(|it| it.id)
                .ok_or_else(|| anyhow!("Offline video `{id}` not found"))?;
            offline::delete(item_id);
            if out.json {
                out.print_json(&sjson!({ "deleted": true, "video_id": id }))
            } else {
                println!("Deleted offline copy of {id}.");
                Ok(())
            }
        }
        OfflineAction::Clean { all } => {
            if all {
                offline::clear_all();
                if out.json {
                    out.print_json(&sjson!({ "cleared_all": true }))
                } else {
                    println!("Deleted all offline videos.");
                    Ok(())
                }
            } else {
                let ids: Vec<u64> = offline::items()
                    .lock()
                    .iter()
                    .filter(|it| {
                        matches!(
                            it.status,
                            offline::OfflineStatus::Failed(_) | offline::OfflineStatus::Cancelled
                        )
                    })
                    .map(|it| it.id)
                    .collect();
                let count = ids.len();
                for id in ids {
                    offline::remove(id);
                }
                if out.json {
                    out.print_json(&sjson!({ "cleaned": count }))
                } else {
                    println!("Cleaned {count} failed/cancelled offline entries.");
                    Ok(())
                }
            }
        }
    }
}

// ───────────────────────── music-id ─────────────────────────

fn cmd_music_id(args: MusicIdArgs, out: OutputConfig) -> Result<()> {
    let (id, _, link_start) = resolve_video_id(&args.target)?;
    let at_secs = match args.at.as_deref() {
        Some(raw) => Some(parse_timestamp(raw).ok_or_else(|| anyhow!("Invalid --at timestamp: {raw}"))?),
        None => link_start,
    };

    let content_id = if args.shazam_only {
        Vec::new()
    } else {
        innertube::watch_next(&id, None)
            .map(|w| w.music_tracks)
            .unwrap_or_default()
    };

    let run_shazam = args.shazam_only || at_secs.is_some() || content_id.is_empty();
    let shazam_track = if run_shazam {
        let listen_at = at_secs.unwrap_or(30.0);
        if !out.json {
            eprintln!("Listening at {} with Shazam v2…", super::output::format_time(listen_at));
        }
        let info = streams::get_streams(&id)?;
        music_id::recognize_from_stream(&info, listen_at)?
    } else {
        None
    };

    if out.json {
        let cid_json: Vec<Value> = content_id
            .iter()
            .map(|t| {
                sjson!({
                    "title": t.title,
                    "artist": t.artist,
                    "album": t.album,
                    "video_id": t.video_id,
                })
            })
            .collect();
        let shazam_json = shazam_track.as_ref().map(|t| {
            sjson!({
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "video_id": t.video_id,
            })
        });
        return out.print_json(&sjson!({
            "video_id": id,
            "content_id": cid_json,
            "shazam": shazam_json,
        }));
    }

    if !content_id.is_empty() {
        println!("{}", out.bold("Music in this video (YouTube Content ID):"));
        let cols = vec![
            Column::left("Title", 36),
            Column::left("Artist", 28),
            Column::left("Album", 24),
        ];
        let rows: Vec<Vec<String>> = content_id
            .iter()
            .map(|t| {
                vec![
                    t.title.clone(),
                    t.artist.clone(),
                    t.album.clone().unwrap_or_default(),
                ]
            })
            .collect();
        print!("{}", render_table(&cols, &rows, out));
    }
    if let Some(t) = shazam_track {
        println!("{}", out.bold("Shazam v2 Recognition:"));
        println!(
            "  {} {} — {} {}",
            out.green("♪"),
            out.bold(&t.title),
            t.artist,
            t.album
                .as_deref()
                .map(|a| format!("({a})"))
                .unwrap_or_default()
        );
    } else if content_id.is_empty() {
        println!("No matching music track detected.");
    }
    Ok(())
}

// ───────────────────────── translate ─────────────────────────

fn cmd_translate(args: TranslateArgs, out: OutputConfig) -> Result<()> {
    let text = if !args.text.is_empty() {
        args.text.join(" ")
    } else if !std::io::stdin().is_terminal() {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        bail!("Provide text to translate or pipe via stdin (e.g. `echo hello | stube translate --to vi`)");
    };

    let target = args
        .to
        .unwrap_or_else(|| translate::configured_target().0.to_string());
    let engine = args
        .engine
        .unwrap_or_else(|| store::settings_snapshot().translate_engine.clone());
    let translated = translate::translate_with_source_and_engine(&text, &args.from, &target, &engine)?;

    if out.json {
        return out.print_json(&sjson!({
            "source_lang": args.from,
            "target_lang": target,
            "engine": engine,
            "original": text,
            "translated": translated,
        }));
    }
    println!("{translated}");
    Ok(())
}

// ───────────────────────── cast ─────────────────────────

fn cmd_cast(args: CastArgs, out: OutputConfig) -> Result<()> {
    let ip: Ipv4Addr = if let Some(raw) = args.ip {
        raw.parse().context("Invalid IPv4 address for --ip")?
    } else {
        lan_cast::addresses()?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("No active private LAN IPv4 interface found"))?
    };

    let receiver_url = lan_cast::start(ip)?;
    let direct_url = match args.target.as_deref() {
        Some(t) => {
            let (id, _, _) = resolve_video_id(t)?;
            Some(format!("https://youtu.be/{id}"))
        }
        None => None,
    };

    if out.json {
        let res = out.print_json(&sjson!({
            "receiver_url": receiver_url,
            "direct_url": direct_url,
            "ip": ip.to_string(),
        }));
        lan_cast::stop();
        return res;
    }

    if let Some(ref direct) = direct_url {
        println!("{} {}", out.bold("Direct Video Link:"), out.cyan(direct));
        println!("{}", render_qr_unicode(direct)?);
    }

    println!("{} {}", out.bold("LAN Cast Receiver:"), out.cyan(&receiver_url));
    println!("{}", render_qr_unicode(&receiver_url)?);

    if args.no_wait {
        lan_cast::stop();
        return Ok(());
    }

    println!("Scan the QR code from a phone/device on the same LAN to cast links (Ctrl+C to stop)…");
    let rx = subscribe();
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(AppEvent::Navigate(Route::Watch { id, start, .. })) => {
                println!("Received cast video: {id}");
                let popts = PlayOptions {
                    start,
                    color: out.color,
                    ..PlayOptions::default()
                };
                let _ = run_queue(
                    vec![QueueEntry::Online(VideoItem {
                        id,
                        ..Default::default()
                    })],
                    popts,
                );
            }
            Ok(_) => {}
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }
    lan_cast::stop();
    Ok(())
}

// ───────────────────────── auth ─────────────────────────

fn cmd_auth(args: AuthArgs, out: OutputConfig) -> Result<()> {
    match args.action.unwrap_or(AuthAction::Status) {
        AuthAction::Status => {
            let tv = auth::account();
            let web_name = web::account_name();
            let profiles = store::profiles();
            if out.json {
                return out.print_json(&sjson!({
                    "incognito": incognito::active(),
                    "tv_signed_in": auth::signed_in(),
                    "tv_account": tv.as_ref().map(|a| sjson!({"name": a.name, "handle": a.handle})),
                    "browser_connected": web::connected(),
                    "browser_expired": web::expired(),
                    "browser_account": web_name,
                    "profiles": profiles.iter().map(|p| sjson!({"id": p.id, "name": p.name, "channels": p.channels.len()})).collect::<Vec<_>>(),
                }));
            }
            println!(
                "{} {}",
                out.bold("TV Account:      "),
                match tv {
                    Some(a) => format!("{} ({})", out.green(&a.name), a.handle.as_deref().unwrap_or("")),
                    None => out.dim("Not signed in"),
                }
            );
            println!(
                "{} {}",
                out.bold("Browser Session: "),
                if web::connected() {
                    let lbl = web_name.unwrap_or_else(|| "Connected".into());
                    if web::expired() {
                        out.yellow(&format!("{lbl} (expired — reconnect)"))
                    } else {
                        out.green(&lbl)
                    }
                } else {
                    out.dim("Not connected")
                }
            );
            println!("{} {} configured", out.bold("Profiles:        "), profiles.len());
            Ok(())
        }
        AuthAction::Login { no_browser } => {
            let dc = auth::start_login()?;
            let url = dc.sign_in_url();
            if !out.json {
                println!("Open {} and enter code: {}", out.cyan(url.as_str()), out.bold(&dc.user_code));
                if let Ok(qr) = render_qr_unicode(url.as_str()) {
                    println!("{qr}");
                }
            }
            if !no_browser {
                let _ = open::that(url.as_str());
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(dc.expires_in.min(600));
            let mut interval = Duration::from_secs(dc.interval.max(3));
            while std::time::Instant::now() < deadline {
                std::thread::sleep(interval);
                match auth::poll_login(&dc)? {
                    auth::PollResult::Pending => continue,
                    auth::PollResult::SlowDown => {
                        interval += Duration::from_secs(5);
                        continue;
                    }
                    auth::PollResult::Approved(grant) => {
                        let account = grant.activate();
                        let name = if account.name.is_empty() {
                            "YouTube Account".into()
                        } else {
                            account.name.clone()
                        };
                        if out.json {
                            return out.print_json(&sjson!({ "signed_in": true, "account": name }));
                        }
                        println!("{} Signed in as {}", out.green("✓"), out.bold(&name));
                        return Ok(());
                    }
                }
            }
            bail!("Device login timed out")
        }
        AuthAction::Browser => {
            let cancel = Arc::new(AtomicBool::new(false));
            let ready = Arc::new(AtomicBool::new(false));
            let confirmed = Arc::new(AtomicBool::new(true));
            if !out.json {
                println!(
                    "Opening {} for YouTube sign-in…",
                    web::browser_name().unwrap_or_else(|| "browser".into())
                );
            }
            let name = web::browser_sign_in(cancel, ready, confirmed)?;
            if out.json {
                return out.print_json(&sjson!({ "connected": true, "account": name }));
            }
            println!("{} Connected browser session ({})", out.green("✓"), out.bold(&name));
            Ok(())
        }
        AuthAction::Cookies { path } => {
            let name = web::import_cookies_txt(&path)?;
            if out.json {
                return out.print_json(&sjson!({ "connected": true, "account": name }));
            }
            println!("{} Imported cookies for {}", out.green("✓"), out.bold(&name));
            Ok(())
        }
        AuthAction::Logout { browser, all } => {
            if all {
                auth::sign_out();
                web::disconnect();
            } else if browser {
                web::disconnect();
            } else {
                auth::sign_out();
            }
            if out.json {
                out.print_json(&sjson!({ "signed_out": true }))
            } else {
                println!("Signed out.");
                Ok(())
            }
        }
        AuthAction::Profile { action } => match action.unwrap_or(ProfileAction::List) {
            ProfileAction::List => {
                let ps = store::profiles();
                if out.json {
                    let arr: Vec<Value> = ps
                        .iter()
                        .map(|p| {
                            sjson!({
                                "id": p.id,
                                "name": p.name,
                                "color": format!("#{:06x}", p.color),
                                "channels": p.channels,
                            })
                        })
                        .collect();
                    return out.print_json(&sjson!({ "profiles": arr }));
                }
                if ps.is_empty() {
                    println!("No profiles configured. Create one with `stube auth profile create <name>`.");
                    return Ok(());
                }
                let cols = vec![
                    Column::right("ID", 5),
                    Column::left("Name", 28),
                    Column::right("Channels", 10),
                ];
                let rows: Vec<Vec<String>> = ps
                    .iter()
                    .map(|p| vec![p.id.to_string(), p.name.clone(), p.channels.len().to_string()])
                    .collect();
                print!("{}", render_table(&cols, &rows, out));
                Ok(())
            }
            ProfileAction::Create { name, color } => {
                let hex = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0x3ea6ff);
                let id = store::create_profile(&name, hex);
                if out.json {
                    out.print_json(&sjson!({ "id": id, "name": name }))
                } else {
                    println!("{} Created profile \"{}\" (id={id})", out.green("✓"), name);
                    Ok(())
                }
            }
            ProfileAction::Delete { id } => {
                store::delete_profile(id);
                if out.json {
                    out.print_json(&sjson!({ "deleted": true, "id": id }))
                } else {
                    println!("Deleted profile id={id}.");
                    Ok(())
                }
            }
        },
    }
}

// ───────────────────────── import / export ─────────────────────────

fn cmd_import(args: ImportArgs, out: OutputConfig) -> Result<()> {
    if args.format == ImportFormat::FreetubeBlocked {
        let added = import::import_freetube_blocked_channels(&args.path)?;
        if out.json {
            return out.print_json(&sjson!({ "blocked_channels_added": added }));
        }
        println!("{} Imported {added} blocked channels from FreeTube.", out.green("✓"));
        return Ok(());
    }
    let report = import::import_file(&args.path)?;
    if out.json {
        return out.print_json(&sjson!({
            "subscriptions": report.subscriptions,
            "history": report.history,
            "playlists": report.playlists,
            "playlist_videos": report.playlist_videos,
        }));
    }
    println!("{} {report}", out.green("✓"));
    Ok(())
}

fn cmd_export(args: ExportArgs, out: OutputConfig) -> Result<()> {
    let ext = args
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let kind = args.kind.unwrap_or({
        if matches!(ext.as_str(), "csv" | "opml" | "xml") {
            ExportKind::Subscriptions
        } else {
            ExportKind::Backup
        }
    });
    match kind {
        ExportKind::Backup => import::export_backup(&args.path)?,
        ExportKind::Subscriptions => import::export_subscriptions(&args.path)?,
    }
    if out.json {
        return out.print_json(&sjson!({ "exported": true, "path": args.path }));
    }
    println!("{} Exported to {}", out.green("✓"), args.path.display());
    Ok(())
}

// ───────────────────────── config ─────────────────────────

/// Updates a single JSON key on [`Settings`] safely, validating its type before persisting.
pub fn set_config_key(key: &str, raw_value: &str) -> Result<Value> {
    let mut map = serde_json::to_value(&*store::settings_snapshot())?
        .as_object()
        .cloned()
        .ok_or_else(|| anyhow!("Settings serialization failed"))?;
    if !map.contains_key(key) {
        bail!("Unknown setting key: `{key}`");
    }
    let parsed: Value = serde_json::from_str(raw_value).unwrap_or_else(|_| Value::String(raw_value.to_string()));
    map.insert(key.to_string(), parsed.clone());
    let validated: Settings = serde_json::from_value(Value::Object(map))
        .with_context(|| format!("Invalid value `{raw_value}` for setting `{key}`"))?;
    store::update_settings(|s| *s = validated);
    Ok(parsed)
}

fn cmd_config(args: ConfigArgs, out: OutputConfig) -> Result<()> {
    match args.action.unwrap_or(ConfigAction::Show) {
        ConfigAction::Show => {
            let s = store::settings_snapshot();
            let val = serde_json::to_value(&*s)?;
            if out.json {
                return out.print_json(&val);
            }
            let obj = val.as_object().ok_or_else(|| anyhow!("invalid settings"))?;
            let mut entries: Vec<(&String, &Value)> = obj.iter().collect();
            entries.sort_by_key(|(k, _)| *k);
            let cols = vec![Column::left("Key", 30), Column::left("Value", 52)];
            let rows: Vec<Vec<String>> = entries
                .into_iter()
                .map(|(k, v)| vec![out.cyan(k), v.to_string()])
                .collect();
            print!("{}", render_table(&cols, &rows, out));
            Ok(())
        }
        ConfigAction::Get { key } => {
            let val = serde_json::to_value(&*store::settings_snapshot())?;
            let field = val
                .get(&key)
                .ok_or_else(|| anyhow!("Unknown setting key: `{key}`"))?;
            if out.json {
                return out.print_json(&sjson!({ "key": key, "value": field }));
            }
            match field {
                Value::String(s) => println!("{s}"),
                other => println!("{other}"),
            }
            Ok(())
        }
        ConfigAction::Set { key, value } => {
            let stored = set_config_key(&key, &value)?;
            if out.json {
                return out.print_json(&sjson!({ "key": key, "value": stored }));
            }
            println!("{} {key} = {stored}", out.green("✓"));
            Ok(())
        }
        ConfigAction::Path => {
            let data = store::data_dir();
            let off = offline::offline_dir();
            let portable = store::is_portable();
            if out.json {
                return out.print_json(&sjson!({
                    "data_dir": data,
                    "database": data.join("streamtube.db"),
                    "settings": data.join("settings.json"),
                    "offline_dir": off,
                    "portable": portable,
                }));
            }
            println!("{} {}", out.bold("Data dir:   "), data.display());
            println!("{} {}", out.bold("Database:   "), data.join("streamtube.db").display());
            println!("{} {}", out.bold("Settings:   "), data.join("settings.json").display());
            println!("{} {}", out.bold("Offline dir:"), off.display());
            println!("{} {}", out.bold("Portable:   "), portable);
            Ok(())
        }
        ConfigAction::Reset => {
            store::update_settings(|s| *s = Settings::default());
            if out.json {
                out.print_json(&sjson!({ "reset": true }))
            } else {
                println!("{} Settings reset to defaults.", out.green("✓"));
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_video_urls_and_bare_ids() {
        assert_eq!(
            resolve_video_id("dQw4w9WgXcQ").unwrap(),
            ("dQw4w9WgXcQ".into(), None, None)
        );
        let (id, pl, start) = resolve_video_id(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLtest&t=1m30s",
        )
        .unwrap();
        assert_eq!(id, "dQw4w9WgXcQ");
        assert_eq!(pl.as_deref(), Some("PLtest"));
        assert_eq!(start, Some(90.0));
        assert!(resolve_video_id("not-a-valid-video").is_err());
    }

    #[test]
    fn resolves_playlist_ids_and_urls() {
        assert_eq!(resolve_playlist_id("PL12345_abc").as_deref(), Some("PL12345_abc"));
        assert_eq!(
            resolve_playlist_id("https://www.youtube.com/playlist?list=PLxyz999").as_deref(),
            Some("PLxyz999")
        );
        assert_eq!(resolve_playlist_id("not a playlist"), None);
    }

    #[test]
    fn builds_search_filter_from_cli_flags() {
        let args = SearchArgs {
            query: vec!["rust".into()],
            sort: SearchSort::Views,
            date: SearchDate::Week,
            kind: SearchKind::Video,
            duration: SearchDuration::Long,
            hd: true,
            subtitles: true,
            cc: false,
            live: true,
            four_k: true,
            hdr: true,
            limit: 15,
            play: false,
            listen: false,
        };
        let f = build_search_filter(&args);
        assert_eq!(f.sort, 3);
        assert_eq!(f.date, 3);
        assert_eq!(f.kind, 1);
        assert_eq!(f.duration, 2);
        assert!(f.hd && f.subtitles && !f.creative_commons && f.live && f.four_k && f.hdr);
        assert!(f.encode().is_some());
    }

    #[test]
    fn config_set_validates_types_and_rejects_unknown_keys() {
        let orig = (*store::settings_snapshot()).clone();
        assert!(set_config_key("nonexistent_key_xyz", "123").is_err());
        assert!(set_config_key("default_quality", "\"not_a_number\"").is_err());

        let val = set_config_key("default_quality", "1440").unwrap();
        assert_eq!(val, sjson!(1440));
        assert_eq!(store::settings_snapshot().default_quality, 1440);

        let lang = set_config_key("app_language", "vi").unwrap();
        assert_eq!(lang, sjson!("vi"));
        assert_eq!(
            store::settings_snapshot().app_language,
            crate::core::i18n::AppLanguage::Vietnamese
        );

        store::update_settings(|s| *s = orig);
    }
}

