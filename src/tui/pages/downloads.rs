//! Full Downloads manager page (`Route::Downloads`).
//!
//! Features:
//! - Live `yt-dlp` + `FFmpeg` status bar with instant **Rescan** (detects newly installed
//!   tools without restarting) and one-click auto-download with progress
//! - Quick-queue bar: paste/type any YouTube URL or ID, select video quality/format,
//!   preferred codec (`VP9`/`AV1`/`H.264`), audio bitrate cap, and **multi-audio languages**
//!   (e.g. `vi,en`)
//! - **Transcript / Subtitle export** in `.srt`, `.vtt`, or `.txt`
//! - Real-time job queue with progress bars, **Cancel** (cleanly kills process tree & `.part`
//!   files), Retry, Open file, Delete file, Clear finished, and TUI folder picker.
use crate::core::api::{innertube, streams};
use crate::core::downloads::{self, Job, JobStatus, ToolFetch};
use crate::core::i18n::t;
use crate::core::store;
use crate::events;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

/// Active text field on the Downloads page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadsFocusField {
    None,
    UrlInput,
    AudioLangs,
}

/// Interactive actions emitted by [`render_downloads_page`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadsAction {
    FocusUrl,
    FocusAudioLangs,
    CycleFormat,
    CycleCodec,
    CycleAudioKbps,
    StartVideoDownload,
    StartTranscript(String), // "srt" | "vtt" | "txt"
    RescanTools,
    FetchYtDlp,
    FetchFfmpeg,
    PickDownloadDir,
    OpenDownloadDir,
    ClearFinished,
    SelectJob(usize),
    CancelJob(u64),
    RetryJob(u64),
    OpenJobFile(u64),
    DeleteJobFile(u64),
    RemoveJob(u64),
}

/// Per-tab UI state for `Route::Downloads`.
#[derive(Clone, Debug)]
pub struct DownloadsState {
    pub url_input: String,
    pub audio_langs_input: String,
    pub focus_field: DownloadsFocusField,
    pub format_idx: usize,
    pub audio_kbps_idx: usize,
    pub selected: usize,
    pub scroll: usize,
}

impl Default for DownloadsState {
    fn default() -> Self {
        let def_fmt = store::settings_snapshot().download_format.clone();
        let format_idx = downloads::FORMATS
            .iter()
            .position(|(id, _, _)| *id == def_fmt)
            .unwrap_or(0);
        Self {
            url_input: String::new(),
            audio_langs_input: String::new(),
            focus_field: DownloadsFocusField::None,
            format_idx,
            audio_kbps_idx: 0,
            selected: 0,
            scroll: 0,
        }
    }
}

impl DownloadsState {
    pub fn has_input_focused(&self) -> bool {
        self.focus_field != DownloadsFocusField::None
    }

    pub fn selected_format(&self) -> (&'static str, &'static str) {
        let (id, label, _) = downloads::FORMATS
            .get(self.format_idx)
            .copied()
            .unwrap_or(downloads::FORMATS[0]);
        (id, label)
    }

    pub fn selected_audio_kbps(&self) -> (u32, &'static str) {
        downloads::AUDIO_QUALITIES
            .get(self.audio_kbps_idx)
            .copied()
            .unwrap_or(downloads::AUDIO_QUALITIES[0])
    }

    pub fn parsed_audio_langs(&self) -> Vec<String> {
        self.audio_langs_input
            .split([',', ' ', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn build_format_spec(&self) -> String {
        let (fmt_id, _) = self.selected_format();
        let (kbps, _) = self.selected_audio_kbps();
        let langs = self.parsed_audio_langs();
        let audio_only = fmt_id == "audio";
        downloads::custom_format_with_langs(fmt_id, audio_only, kbps, &langs)
    }
}

/// Resolves a user-entered YouTube URL or 11-char video ID into a `VideoItem`.
pub fn resolve_download_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(innertube::ResolvedUrl::Video(id)) = innertube::parse_youtube_url(trimmed) {
        return Some(id);
    }
    if trimmed.len() == 11
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Some(trimmed.to_string());
    }
    None
}

/// Exports a `.vtt` WebVTT transcript directly into the configured `download_dir` on a worker thread.
pub fn export_vtt_transcript(video_id: String) {
    events::toast(format!("⬇ {} (.vtt)…", t("Downloading transcript")));
    std::thread::spawn(move || {
        let res = (|| -> anyhow::Result<String> {
            let info = streams::get_streams(&video_id)?;
            let track = info
                .captions
                .iter()
                .find(|c| !c.auto)
                .or_else(|| info.captions.first())
                .ok_or_else(|| anyhow::anyhow!("No caption tracks available for {video_id}"))?;
            let mut url = track.url.clone();
            if !url.contains("fmt=") {
                url.push_str(if url.contains('?') { "&fmt=vtt" } else { "?fmt=vtt" });
            }
            let body = crate::core::api::http::get_text(&url)?;
            let dir = std::path::PathBuf::from(&store::settings_snapshot().download_dir);
            std::fs::create_dir_all(&dir)?;
            let safe_title: String = info
                .title
                .chars()
                .map(|c| {
                    if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                        '_'
                    } else {
                        c
                    }
                })
                .take(80)
                .collect();
            let path = dir.join(format!("{safe_title} [{video_id}].{}.vtt", track.lang));
            std::fs::write(&path, body)?;
            Ok(path.to_string_lossy().into_owned())
        })();
        match res {
            Ok(p) => events::toast(format!("✓ Saved VTT: {p}")),
            Err(e) => events::toast(format!("⚠ VTT export failed: {e}")),
        }
        events::request_redraw();
    });
}

/// Renders the complete Downloads page and returns visible job rows for list navigation.
#[allow(clippy::too_many_arguments)]
pub fn render_downloads_page(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &DownloadsState,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 28 || area.height < 10 {
        return 1;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Tool status & directory actions
            Constraint::Length(6), // Quick-queue form (URL, Format/Codec/Audio/Langs, Transcript)
            Constraint::Min(4),    // Jobs queue list
        ])
        .split(area);

    render_tools_header(frame, chunks[0], theme, hits);
    render_quick_add_box(frame, chunks[1], state, theme, hits);

    let jobs: Vec<Job> = downloads::jobs().lock().clone();
    render_jobs_list(frame, chunks[2], state, &jobs, theme, hits)
}

fn render_tools_header(
    frame: &mut Frame<'_>,
    area: Rect,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let settings = store::settings_snapshot();
    let ytdlp_ok = streams::ytdlp_path().is_some();
    let ffmpeg_ok = downloads::ffmpeg_path().is_some();

    let block = Block::default()
        .title(format!(" ⬇ {} ", t("Downloads")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 {
        return;
    }

    let mut x = inner.x;
    let yt_lbl = match downloads::ytdlp_fetch() {
        Some(ToolFetch::Downloading(p)) => format!(" ◌ yt-dlp {p}% "),
        Some(ToolFetch::Unpacking) => " ◌ yt-dlp… ".into(),
        None if ytdlp_ok => " ✓ yt-dlp ".into(),
        None => format!(" ⬇ yt-dlp ({}) ", downloads::YTDLP_SIZE),
    };
    let ff_lbl = match downloads::ffmpeg_fetch() {
        Some(ToolFetch::Downloading(p)) => format!(" ◌ FFmpeg {p}% "),
        Some(ToolFetch::Unpacking) => " ◌ FFmpeg… ".into(),
        None if ffmpeg_ok => " ✓ FFmpeg ".into(),
        None => format!(" ⬇ FFmpeg ({}) ", downloads::FFMPEG_SIZE),
    };

    let dir_short = fit_text(&settings.download_dir, 24);
    let pills: Vec<(String, Style, DownloadsAction)> = vec![
        (
            yt_lbl,
            if ytdlp_ok {
                Style::default().fg(theme.members).bg(theme.chip)
            } else {
                Style::default().fg(theme.bg).bg(theme.warning).add_modifier(Modifier::BOLD)
            },
            DownloadsAction::FetchYtDlp,
        ),
        (
            ff_lbl,
            if ffmpeg_ok {
                Style::default().fg(theme.members).bg(theme.chip)
            } else {
                Style::default().fg(theme.bg).bg(theme.warning).add_modifier(Modifier::BOLD)
            },
            DownloadsAction::FetchFfmpeg,
        ),
        (
            format!(" ↻ {} ", t("Rescan")),
            theme.chip_style(false),
            DownloadsAction::RescanTools,
        ),
        (
            format!(" 📁 {dir_short} "),
            theme.chip_style(false),
            DownloadsAction::PickDownloadDir,
        ),
        (
            format!(" 📂 {} ", t("Open")),
            theme.chip_style(false),
            DownloadsAction::OpenDownloadDir,
        ),
        (
            format!(" 🧹 {} ", t("Clear finished")),
            theme.chip_style(false),
            DownloadsAction::ClearFinished,
        ),
    ];

    for (lbl, style, act) in pills {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if x + w > inner.x + inner.width {
            break;
        }
        let r = Rect::new(x, inner.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(style), r);
        hits.push(r, HitAction::Downloads(act));
        x += w + 1;
    }
}

fn render_quick_add_box(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &DownloadsState,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let block = Block::default()
        .title(format!(" + {} ", t("Add download / Transcript")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if state.has_input_focused() {
            theme.accent
        } else {
            theme.border
        }))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 3 {
        return;
    }

    // Row 0: URL / Video ID input + [⬇ Download] button
    let dl_btn = format!(" ⬇ {} ", t("Download"));
    let dl_w = UnicodeWidthStr::width(dl_btn.as_str()) as u16;
    let url_w = inner.width.saturating_sub(dl_w + 1);
    let url_focused = state.focus_field == DownloadsFocusField::UrlInput;
    let url_txt = if url_focused {
        format!(" URL/ID: {}▏", state.url_input)
    } else if state.url_input.is_empty() {
        format!(" URL/ID: {} ([a])", t("Paste YouTube link or video ID…"))
    } else {
        format!(" URL/ID: {}", state.url_input)
    };
    let url_r = Rect::new(inner.x, inner.y, url_w, 1);
    frame.render_widget(
        Paragraph::new(fit_text(&url_txt, url_w as usize)).style(if url_focused {
            Style::default().fg(theme.text).bg(theme.bg)
        } else {
            theme.muted()
        }),
        url_r,
    );
    hits.push(url_r, HitAction::Downloads(DownloadsAction::FocusUrl));

    let dl_r = Rect::new(inner.x + url_w + 1, inner.y, dl_w, 1);
    frame.render_widget(Paragraph::new(dl_btn).style(theme.accent_pill()), dl_r);
    hits.push(dl_r, HitAction::Downloads(DownloadsAction::StartVideoDownload));

    // Row 1: Quality/Format + Codec + Audio kbps + Multi-audio langs
    let (_, fmt_label) = state.selected_format();
    let (_, kbps_label) = state.selected_audio_kbps();
    let codec = store::settings_snapshot().codec_pref.to_uppercase();
    let lang_focused = state.focus_field == DownloadsFocusField::AudioLangs;
    let lang_disp = if lang_focused {
        format!(" Audio langs: {}▏ ", state.audio_langs_input)
    } else if state.audio_langs_input.is_empty() {
        " Audio langs: default [l] ".into()
    } else {
        format!(" Audio langs: {} ", state.audio_langs_input)
    };

    let mut x1 = inner.x;
    let y1 = inner.y + 1;
    for (lbl, active, act) in [
        (format!(" Quality: {} ", fit_text(fmt_label, 18)), true, DownloadsAction::CycleFormat),
        (format!(" Codec: {codec} "), false, DownloadsAction::CycleCodec),
        (format!(" Audio: {} ", fit_text(kbps_label, 14)), false, DownloadsAction::CycleAudioKbps),
        (lang_disp, lang_focused, DownloadsAction::FocusAudioLangs),
    ] {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if x1 + w > inner.x + inner.width {
            break;
        }
        let r = Rect::new(x1, y1, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(active)), r);
        hits.push(r, HitAction::Downloads(act));
        x1 += w + 1;
    }

    // Row 2: Transcript export buttons (.srt / .vtt / .txt)
    if inner.height >= 3 {
        let y2 = inner.y + 2;
        let lbl = format!(" {}: ", t("Transcript"));
        let lw = UnicodeWidthStr::width(lbl.as_str()) as u16;
        frame.render_widget(
            Paragraph::new(lbl).style(theme.subtle()),
            Rect::new(inner.x, y2, lw.min(inner.width), 1),
        );
        let mut x2 = inner.x + lw;
        for (tag, text) in [
            ("srt", " 📄 .srt "),
            ("vtt", " 📄 .vtt "),
            ("txt", " 📄 .txt "),
        ] {
            let w = UnicodeWidthStr::width(text) as u16;
            if x2 + w > inner.x + inner.width {
                break;
            }
            let r = Rect::new(x2, y2, w, 1);
            frame.render_widget(Paragraph::new(text).style(theme.chip_style(false)), r);
            hits.push(r, HitAction::Downloads(DownloadsAction::StartTranscript(tag.into())));
            x2 += w + 1;
        }
    }
}

fn render_jobs_list(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &DownloadsState,
    jobs: &[Job],
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let active_count = jobs
        .iter()
        .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
        .count();
    let block = Block::default()
        .title(format!(
            " {} ({} active / {} total) ",
            t("Queue"),
            active_count,
            jobs.len()
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if jobs.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(
                "  {}",
                t("No downloads yet. Paste a URL above or right-click any video card.")
            ))
            .style(theme.muted()),
            inner,
        );
        return 1;
    }

    let row_h = 2u16;
    let vis = (inner.height / row_h).max(1) as usize;

    for (idx, job) in jobs.iter().enumerate().skip(state.scroll).take(vis) {
        let y = inner.y + ((idx - state.scroll) as u16) * row_h;
        let is_sel = idx == state.selected;
        let bg = if is_sel { theme.hover } else { theme.surface };

        let (badge, badge_col) = match &job.status {
            JobStatus::Queued => ("QUEUED", theme.text3),
            JobStatus::Running => ("ACTIVE", theme.link),
            JobStatus::Done(_) => ("DONE  ", theme.members),
            JobStatus::Failed(_) => ("FAILED", theme.error),
            JobStatus::Cancelled => ("CANCEL", theme.warning),
        };
        let fmt = downloads::format_display(&job.format);

        // Action buttons on right side of row 0
        let mut rx = inner.x + inner.width;
        let mut actions: Vec<(&str, DownloadsAction)> = Vec::new();
        match &job.status {
            JobStatus::Queued | JobStatus::Running => {
                actions.push((" ✕ Cancel ", DownloadsAction::CancelJob(job.id)));
            }
            JobStatus::Done(_) => {
                actions.push((" × ", DownloadsAction::RemoveJob(job.id)));
                actions.push((" 🗑 ", DownloadsAction::DeleteJobFile(job.id)));
                actions.push((" ▶ Open ", DownloadsAction::OpenJobFile(job.id)));
            }
            JobStatus::Failed(_) | JobStatus::Cancelled => {
                actions.push((" × ", DownloadsAction::RemoveJob(job.id)));
                actions.push((" ↻ Retry ", DownloadsAction::RetryJob(job.id)));
            }
        }
        for (lbl, act) in actions {
            let w = UnicodeWidthStr::width(lbl) as u16;
            if rx < inner.x + w + 18 {
                break;
            }
            rx -= w;
            let r = Rect::new(rx, y, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
            hits.push(r, HitAction::Downloads(act));
            rx = rx.saturating_sub(1);
        }

        let title_w = rx.saturating_sub(inner.x);
        let head = Line::from(vec![
            Span::styled(
                format!(" [{badge}] "),
                Style::default()
                    .fg(badge_col)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                fit_text(&job.video.title, title_w.saturating_sub(24) as usize),
                Style::default().fg(theme.text).bg(bg).add_modifier(if is_sel {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            ),
            Span::styled(format!("  ({fmt})"), Style::default().fg(theme.text3).bg(bg)),
        ]);
        let r0 = Rect::new(inner.x, y, title_w, 1);
        frame.render_widget(Paragraph::new(head).style(Style::default().bg(bg)), r0);
        hits.push(r0, HitAction::Downloads(DownloadsAction::SelectJob(idx)));

        // Row 1: Progress bar + detail / error message
        let bar_w = 24usize.min(inner.width.saturating_sub(20) as usize);
        let bar = crate::cli::output::format_progress_bar(job.progress, bar_w);
        let pct = (job.progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let detail = match &job.status {
            JobStatus::Failed(e) => e.as_str(),
            JobStatus::Done(path) => path.as_str(),
            _ => job.detail.as_str(),
        };
        let row1 = Line::from(vec![
            Span::styled(format!("  {bar} {pct:>3}%  "), Style::default().fg(badge_col).bg(bg)),
            Span::styled(
                fit_text(detail, inner.width.saturating_sub(bar_w as u16 + 12) as usize),
                Style::default().fg(theme.text2).bg(bg),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(row1).style(Style::default().bg(bg)),
            Rect::new(inner.x, y + 1, inner.width, 1),
        );
    }

    vis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_ids_and_builds_multi_audio_download_specs() {
        assert_eq!(
            resolve_download_video_id("https://youtu.be/dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            resolve_download_video_id("dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(resolve_download_video_id("not-valid"), None);

        let st = DownloadsState {
            format_idx: 0, // 1080
            audio_kbps_idx: 1, // 160 kbps
            audio_langs_input: "vi, en".into(),
            ..DownloadsState::default()
        };
        assert_eq!(st.parsed_audio_langs(), vec!["vi", "en"]);
        assert_eq!(st.build_format_spec(), "1080@160+lang=vi,en");
    }
}
