//! Full interactive `WatchPage` and auto-scroll / background Terminal Mini-Player.
//!
//! Features:
//! - 4 hot-switchable display modes (`EmbeddedWid` 4K60 for Alacritty, `PipWindow` with
//!   2-way TUI sync, `InlineTerminal` Sextant `2×3`/Quadrant/Half-block, and `AudioOnly` Music Mode)
//! - Unicode/ASCII **Heatmap** (`▁▂▃▄▅▆▇█`) + SponsorBlock-colored scrubbable progress bar + A-B markers
//! - Side panel tabs: **Queue** (move up/down, shuffle keeping current at top, remove watched, loop),
//!   **Chapters** (live active highlight & direct seek), **Up Next** (related videos + enqueue), and **Info**
//! - **A-B repeat**, **Video rotation**, **Aspect/Black-bar crop**, **EQ + Loudness normalization**
//! - **`Stats for nerds`** live diagnostic overlay (`Shift+I`)
//! - **Auto-scroll Mini-Player** docked bottom-right (works for BOTH Alacritty `EmbeddedWid` & `InlineTerminal`!)
use super::comments::{
    CommentsState, render_comments_panel, render_interactive_description,
};
use super::subscriptions::format_local_countdown;
use crate::core::ai_detect::{self, AiStatus};
use crate::core::api::services;
use crate::core::api::types::{ChatMessage, ChatRole, MusicTrack, UpcomingSlate, VideoItem};
use crate::core::i18n::t;
use crate::core::player::playback_logic;
use crate::core::store;
use crate::tui::image_pool::ImagePool;
use crate::tui::player::{PlayerSession, RenderMode};
use crate::tui::sextant::BlockMode;
use crate::tui::theme::{Theme, fit_text, rgb_color};
use crate::tui::widgets::{HitAction, HitMap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

const MAX_CHAT_MESSAGES: usize = 500;

/// Active tab inside WatchPage's side panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WatchSideTab {
    #[default]
    Queue,
    Chapters,
    UpNext,
    Comments,
    LiveChat,
    Music,
    Details,
}

/// Top Chat vs All Chat mode for live streams.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveChatMode {
    #[default]
    Top,
    All,
}

/// Real-time Live Chat panel state (polling, auto-translate batch + per-message, send composer).
#[derive(Clone, Debug)]
pub struct LiveChatState {
    pub video_id: String,
    pub mode: LiveChatMode,
    pub top_token: Option<String>,
    pub all_token: Option<String>,
    pub next_token: Option<String>,
    pub send_params: Option<String>,
    pub account: Option<Arc<()>>,
    pub messages: VecDeque<ChatMessage>,
    pub seen_ids: HashSet<String>,
    pub translations: HashMap<String, String>,
    pub translating: HashSet<String>,
    pub auto_translate: bool,
    pub scroll_from_bottom: usize,
    pub input: String,
    pub input_focused: bool,
    pub sending: bool,
    pub polling: bool,
    pub next_poll_at: Instant,
    pub ended: bool,
    pub serial: u64,
}

impl Default for LiveChatState {
    fn default() -> Self {
        Self {
            video_id: String::new(),
            mode: LiveChatMode::Top,
            top_token: None,
            all_token: None,
            next_token: None,
            send_params: None,
            account: None,
            messages: VecDeque::new(),
            seen_ids: HashSet::new(),
            translations: HashMap::new(),
            translating: HashSet::new(),
            auto_translate: false,
            scroll_from_bottom: 0,
            input: String::new(),
            input_focused: false,
            sending: false,
            polling: false,
            next_poll_at: Instant::now(),
            ended: false,
            serial: 0,
        }
    }
}

impl LiveChatState {
    pub fn reset_for_video(&mut self, video_id: String, tokens: Option<(String, String)>) {
        self.serial += 1;
        self.video_id = video_id;
        self.mode = LiveChatMode::Top;
        self.top_token = tokens.as_ref().map(|(t, _)| t.clone());
        self.all_token = tokens.as_ref().map(|(_, a)| a.clone());
        self.next_token = self.top_token.clone().or_else(|| self.all_token.clone());
        self.send_params = None;
        self.account = None;
        self.messages.clear();
        self.seen_ids.clear();
        self.translations.clear();
        self.translating.clear();
        self.scroll_from_bottom = 0;
        self.input.clear();
        self.input_focused = false;
        self.sending = false;
        self.polling = false;
        self.next_poll_at = Instant::now();
        self.ended = false;
    }

    pub fn switch_mode(&mut self, mode: LiveChatMode) {
        if self.mode == mode {
            return;
        }
        self.serial += 1;
        self.mode = mode;
        self.next_token = match mode {
            LiveChatMode::Top => self.top_token.clone().or_else(|| self.all_token.clone()),
            LiveChatMode::All => self.all_token.clone().or_else(|| self.top_token.clone()),
        };
        self.messages.clear();
        self.seen_ids.clear();
        self.scroll_from_bottom = 0;
        self.polling = false;
        self.ended = false;
        self.next_poll_at = Instant::now();
    }

    pub fn push_batch(&mut self, incoming: Vec<ChatMessage>, next: Option<String>, timeout_ms: u64) -> Vec<ChatMessage> {
        let mut added = Vec::new();
        for msg in incoming {
            let key = if msg.id.is_empty() {
                format!("{}:{}", msg.author, msg.text)
            } else {
                msg.id.clone()
            };
            if self.seen_ids.insert(key) {
                added.push(msg.clone());
                self.messages.push_back(msg);
                while self.messages.len() > MAX_CHAT_MESSAGES {
                    if let Some(old) = self.messages.pop_front() {
                        self.translations.remove(&old.id);
                    }
                }
            }
        }
        self.next_token = next;
        self.polling = false;
        self.next_poll_at = Instant::now() + Duration::from_millis(timeout_ms.clamp(1500, 15000));
        if self.next_token.is_none() {
            self.ended = true;
        }
        added
    }

    pub fn is_available(&self) -> bool {
        self.top_token.is_some() || self.all_token.is_some()
    }

    pub fn due_for_poll(&self) -> bool {
        self.is_available()
            && !self.ended
            && !self.polling
            && self.next_token.is_some()
            && Instant::now() >= self.next_poll_at
    }
}

/// Interactive button actions on [`WatchState`] and the Terminal Mini-Player.
#[derive(Clone, Debug, PartialEq)]
pub enum WatchAction {
    TogglePause,
    PrevVideo,
    NextVideo,
    SeekRatio(f64),
    SeekTo(f64),
    CycleRenderMode,
    CycleQuality,
    StepSpeed,
    CycleAspect,
    RotateVideo,
    MarkA,
    MarkB,
    ClearAb,
    CycleEq,
    ToggleNormalize,
    ToggleLoop,
    ToggleCaptions,
    CycleCaptionTrack,
    ToggleSubTranslate,
    ToggleStats,
    JumpToLive,
    CheckUpcomingLive,
    IdentifyMusicShazam,
    OpenMusicVideo(String),
    SearchMusicQuery(String),
    CopyMusicText(String),
    OpenLanCast,
    SetChatMode(LiveChatMode),
    ToggleChatAutoTranslate,
    TranslateChatMessage(String),
    FocusChatInput,
    SendChatMessage,
    ScrollChatUp,
    ScrollChatDown,
    SetSideTab(WatchSideTab),
    PlayQueueIndex(usize),
    MoveQueueUp(usize),
    MoveQueueDown(usize),
    RemoveQueueIndex(usize),
    ShuffleQueue,
    RemoveWatchedQueue,
    ToggleLoopQueue,
    EnqueueRelated(usize),
    PlayRelated(usize),
    ScrollDown,
    ScrollUp,
    ExpandMiniPlayer,
    DismissMiniPlayer,
}

/// Per-tab UI state for `Route::Watch`.
#[derive(Clone, Debug, Default)]
pub struct WatchState {
    pub video_id: String,
    pub side_tab: WatchSideTab,
    pub side_selected: usize,
    pub side_scroll: usize,
    /// Vertical page scroll offset (`> 0` scrolls past the full video viewport and activates Mini-Player).
    pub page_scroll: usize,
    pub mini_dismissed: bool,
    /// Virtualized comments & interactive description state for this Watch tab.
    pub comments: CommentsState,
    /// Real-time Live Chat state for livestreams & premieres.
    pub live_chat: LiveChatState,
    /// Tracks which `WatchInfo` video_id we last hydrated `comments` & `live_chat` from.
    pub hydrated_watch_id: Option<String>,
}

impl WatchState {
    pub fn new(video_id: String) -> Self {
        Self {
            video_id,
            side_tab: WatchSideTab::Queue,
            side_selected: 0,
            side_scroll: 0,
            page_scroll: 0,
            mini_dismissed: false,
            comments: CommentsState::default(),
            live_chat: LiveChatState::default(),
            hydrated_watch_id: None,
        }
    }

    pub fn has_text_input_focused(&self) -> bool {
        self.comments.composer.is_some() || self.live_chat.input_focused
    }

    /// True when the user has scrolled down past the main video viewport so the
    /// auto-scroll mini-player should dock in the bottom-right corner.
    pub fn scroll_mini_active(&self) -> bool {
        self.page_scroll > 0
            && !self.mini_dismissed
            && store::settings_snapshot().miniplayer_while_scrolling
    }
}

/// Output geometry returned by [`render_watch_page`] so `TuiApp` can sync native `--wid` bounds.
#[derive(Clone, Copy, Debug, Default)]
pub struct WatchRenderOutput {
    /// Pixel-sync target rect for `EmbeddedWid` (either full player or scroll mini-player).
    pub embed_rect: Option<Rect>,
    /// Visible rows inside the active side panel list.
    pub side_visible_rows: usize,
}

/// Formats seconds as `MM:SS` or `H:MM:SS`.
pub fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".into();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Builds an 8-level Unicode sparkline string for YouTube's `heatmap` across `width` terminal columns.
pub fn render_heatmap_bars(heatmap: &[(f64, f64, f32)], duration: f64, width: usize) -> String {
    const BARS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if width == 0 || heatmap.is_empty() || duration <= 0.0 {
        return String::new();
    }
    let mut buckets = vec![0.0f32; width];
    for &(start, seg_dur, intensity) in heatmap {
        let mid = start + seg_dur * 0.5;
        let idx = ((mid / duration).clamp(0.0, 0.9999) * width as f64) as usize;
        if idx < width && intensity > buckets[idx] {
            buckets[idx] = intensity.clamp(0.0, 1.0);
        }
    }
    buckets
        .into_iter()
        .map(|v| {
            let level = (v * 8.0).round().clamp(0.0, 8.0) as usize;
            BARS[level]
        })
        .collect()
}

/// Renders the complete `WatchPage` (video viewport / scrolled details + heatmap seekbar +
/// controls strip + side panel + optional Stats overlay + auto-scroll mini-player).
#[allow(clippy::too_many_arguments)]
pub fn render_watch_page(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &WatchState,
    sess: &mut PlayerSession,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> WatchRenderOutput {
    if area.width < 24 || area.height < 10 {
        return WatchRenderOutput::default();
    }

    let wide = area.width >= 104;
    let (left_area, side_area) = if wide {
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(66), Constraint::Percentage(34)])
            .split(area);
        (split[0], split[1])
    } else {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area);
        (split[0], split[1])
    };

    let mut embed_rect = None;
    let block_mode = images
        .protocol()
        .block_mode()
        .unwrap_or(BlockMode::Sextant);

    if state.scroll_mini_active() {
        // User scrolled down: main left column shows interactive description + virtualized comments.
        render_scrolled_details(frame, left_area, state, sess, theme, hits);
    } else {
        // Normal watch layout: Video viewport + Heatmap/Seekbar + 1-line Status/Controls + Compact Title.
        let left_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(8),
                Constraint::Length(2),
                Constraint::Length(1),
                Constraint::Length(2),
            ])
            .split(left_area);

        let video_area = left_chunks[0];
        let seek_area = left_chunks[1];
        let ctrl_area = left_chunks[2];
        let meta_area = left_chunks[3];

        // ── Video Viewport ──
        let is_kitty_inline = sess.active_mode == RenderMode::InlineTerminal
            && images.protocol().supports_inline_hd_video();
        let mode_badge = if is_kitty_inline {
            if images.protocol() == crate::tui::image_pool::ImageProtocol::Kitty {
                "Inline (Kitty HD)"
            } else {
                "Inline (HD)"
            }
        } else {
            sess.active_mode.label()
        };
        let vid_block = Block::default()
            .title(format!(
                " {} [{mode_badge}] ",
                if sess.paused { "⏸" } else { "▶" },
            ))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.border))
            .style(if is_kitty_inline {
                Style::default().bg(Color::Reset)
            } else {
                Style::default().bg(Color::Rgb(0, 0, 0))
            });
        let inner = vid_block.inner(video_area);
        frame.render_widget(vid_block, video_area);

        if let Some(slate) = sess.upcoming_slate.clone() {
            render_premiere_waiting_room(frame, inner, &slate, images, theme, hits);
        } else {
            match sess.active_mode {
                RenderMode::EmbeddedWid => {
                    embed_rect = Some(inner);
                    let hint = format!(
                        "▶ {} ({}×{} cells) — {}",
                        t("Embedded 4K60 GPU Video"),
                        inner.width,
                        inner.height,
                        t("Press [v] to switch mode")
                    );
                    let cy = inner.y + inner.height / 2;
                    frame.render_widget(
                        Paragraph::new(fit_text(&hint, inner.width as usize))
                            .style(Style::default().fg(theme.text3).bg(Color::Rgb(0, 0, 0))),
                        Rect::new(inner.x, cy, inner.width, 1),
                    );
                }
                RenderMode::InlineTerminal => {
                    if is_kitty_inline {
                        // Keep a rock-stable video rect height (never jump up/down on subtitle cues!)
                        // and avoid rendering a separate ratatui-image Kitty thumbnail inside `vid_rect`
                        // so two Kitty image IDs never collide or leave ghost placements.
                        let sub_h: u16 = if sess.captions_enabled && inner.height >= 8 { 2 } else { 0 };
                        let vid_rect = Rect::new(
                            inner.x,
                            inner.y,
                            inner.width,
                            inner.height.saturating_sub(sub_h).max(2),
                        );
                        let (cw, ch) = images.font_size();
                        sess.update_inline_frame_kitty(vid_rect.width, vid_rect.height, cw, ch);
                        embed_rect = Some(vid_rect);
                        if sess.latest_kitty_frame.is_none() {
                            let cy = vid_rect.y + vid_rect.height / 2;
                            let msg = format!(" ◌ {}… ", t("Loading HD video"));
                            frame.render_widget(
                                Paragraph::new(fit_text(&msg, vid_rect.width as usize))
                                    .style(theme.muted()),
                                Rect::new(vid_rect.x, cy, vid_rect.width, 1),
                            );
                        }
                        if sub_h > 0 {
                            let sub_rect = Rect::new(
                                inner.x,
                                vid_rect.y + vid_rect.height,
                                inner.width,
                                sub_h,
                            );
                            render_bilingual_subtitle_overlay(frame, sub_rect, sess, theme);
                        }
                    } else {
                        sess.update_inline_frame(inner.width, inner.height, block_mode);
                        if let Some(grid) = &sess.inline_grid {
                            frame.render_widget(grid, inner);
                        } else {
                            let thumb = sess
                                .video
                                .as_ref()
                                .map(|v| v.thumbnail.clone())
                                .unwrap_or_default();
                            images.render_url(&thumb, frame, inner, Style::default().bg(Color::Rgb(0, 0, 0)));
                        }
                        // Centered bilingual subtitle overlay box at bottom of inline viewport
                        render_bilingual_subtitle_overlay(frame, inner, sess, theme);
                    }
                }
                RenderMode::PipWindow => {
                    let thumb = sess
                        .video
                        .as_ref()
                        .map(|v| v.thumbnail.clone())
                        .unwrap_or_default();
                    let art_w = (inner.height.saturating_mul(32) / 9).min(inner.width);
                    let art_x = inner.x + (inner.width.saturating_sub(art_w)) / 2;
                    images.render_url(
                        &thumb,
                        frame,
                        Rect::new(art_x, inner.y, art_w, inner.height.saturating_sub(1).max(1)),
                        Style::default().bg(theme.surface),
                    );
                    render_bilingual_subtitle_overlay(frame, inner, sess, theme);
                    let banner = format!(
                        " ⧉ {} — {}",
                        t("Side video window active (right)"),
                        t("2-way TUI shortcuts synced ([v] switch mode)")
                    );
                    frame.render_widget(
                        Paragraph::new(fit_text(&banner, inner.width as usize))
                            .style(Style::default().fg(theme.link).bg(theme.surface2)),
                        Rect::new(inner.x, inner.y + inner.height.saturating_sub(1), inner.width, 1),
                    );
                }
                RenderMode::AudioOnly | RenderMode::Auto => {
                    render_music_mode_viewport(frame, inner, sess, images, theme);
                }
            }
        }

        // Loading / Buffering / Error indicator banner inside viewport
        if let Some(err) = &sess.error {
            frame.render_widget(
                Paragraph::new(fit_text(&format!(" ⚠ {err} "), inner.width as usize))
                    .style(Style::default().fg(theme.accent_fg).bg(theme.error)),
                Rect::new(inner.x, inner.y, inner.width, 1),
            );
        } else if sess.loading || sess.buffering {
            let msg = if sess.loading {
                format!(" ◌ {}… ", t("Loading stream"))
            } else {
                format!(" ◌ {}… ", t("Buffering"))
            };
            frame.render_widget(
                Paragraph::new(msg).style(Style::default().fg(theme.accent_fg).bg(theme.link)),
                Rect::new(inner.x, inner.y, inner.width.min(24), 1),
            );
        }

        // Stats for Nerds overlay (`Shift+I`)
        if sess.show_stats && inner.width >= 34 && inner.height >= 9 {
            render_stats_overlay(frame, inner, sess, theme);
        }

        // ── Heatmap + Scrubbable Progress Bar ──
        render_heatmap_and_seekbar(frame, seek_area, sess, theme, hits);

        // ── Controls Strip ──
        render_controls_strip(frame, ctrl_area, sess, mode_badge, theme, hits);

        // ── Compact Title / Channel / Scroll-to-details Strip ──
        render_compact_meta(frame, meta_area, sess, theme, hits);
    }

    // ── Side Panel: Queue / Chapters / Up Next / Details ──
    let side_visible_rows = render_side_panel(frame, side_area, state, sess, theme, hits);

    WatchRenderOutput {
        embed_rect,
        side_visible_rows,
    }
}

fn render_music_mode_viewport(
    frame: &mut Frame<'_>,
    inner: Rect,
    sess: &PlayerSession,
    images: &mut ImagePool,
    theme: &Theme,
) {
    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(inner);
    let thumb = sess
        .video
        .as_ref()
        .map(|v| v.thumbnail.clone())
        .unwrap_or_default();
    images.render_url(&thumb, frame, split[0], Style::default().bg(theme.chip));

    let title = sess
        .video
        .as_ref()
        .map(|v| v.title.as_str())
        .unwrap_or("Audio Mode");
    let ch = sess
        .video
        .as_ref()
        .map(|v| v.channel_name.as_str())
        .unwrap_or("");
    let eq = playback_logic::eq_label(&sess.eq_preset);
    let norm = if sess.normalize_volume { "ON" } else { "OFF" };
    let mut lines = vec![
        Line::from(Span::styled(
            format!(" ♪ {}", t("Music / Audio-only mode (0% video CPU)")),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            title.to_string(),
            Style::default()
                .fg(theme.text)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(ch.to_string(), theme.muted())),
        Line::from(""),
        Line::from(Span::styled(
            format!(" EQ: {eq}  •  Normalize: {norm}  •  Speed: {:.2}x", sess.speed),
            Style::default().fg(theme.link),
        )),
        Line::from(""),
    ];
    let sub_lines = sess.bilingual_subtitle_lines();
    if sub_lines.is_empty() {
        lines.push(Line::from(Span::styled(
            t("Press [v] to switch back to Video").to_string(),
            theme.subtle(),
        )));
    } else {
        for (txt, is_trans) in sub_lines {
            lines.push(Line::from(Span::styled(
                txt,
                if is_trans {
                    Style::default()
                        .fg(Color::Rgb(255, 230, 120))
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text)
                },
            )));
        }
    }
    let text_rect = Rect::new(
        split[1].x + 1,
        split[1].y,
        split[1].width.saturating_sub(2),
        split[1].height,
    );
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), text_rect);
}

/// Renders a framed, centered bilingual subtitle box at the bottom of the inline video frame.
pub fn render_bilingual_subtitle_overlay(
    frame: &mut Frame<'_>,
    inner: Rect,
    sess: &PlayerSession,
    theme: &Theme,
) {
    let lines = sess.bilingual_subtitle_lines();
    if lines.is_empty() || inner.height < 4 || inner.width < 12 {
        return;
    }
    let max_lines = (inner.height.saturating_sub(2) as usize).min(4);
    let shown: Vec<(String, bool)> = lines
        .into_iter()
        .take(max_lines)
        .map(|(txt, tr)| (fit_text(&txt, inner.width.saturating_sub(6) as usize), tr))
        .collect();
    let max_w = shown
        .iter()
        .map(|(s, _)| UnicodeWidthStr::width(s.as_str()))
        .max()
        .unwrap_or(8) as u16;
    let box_w = (max_w + 4).min(inner.width);
    let box_h = (shown.len() as u16 + 2).min(inner.height);
    let bx = inner.x + (inner.width.saturating_sub(box_w)) / 2;
    let by = inner.y + inner.height.saturating_sub(box_h);
    let rect = Rect::new(bx, by, box_w, box_h);

    let bg = Color::Rgb(12, 12, 16);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border).bg(bg))
        .style(Style::default().bg(bg));
    let sub_inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rendered: Vec<Line<'_>> = shown
        .into_iter()
        .map(|(txt, is_trans)| {
            let sw = UnicodeWidthStr::width(txt.as_str()) as u16;
            let pad = (sub_inner.width.saturating_sub(sw) / 2) as usize;
            Line::from(vec![
                Span::raw(" ".repeat(pad)),
                Span::styled(
                    txt,
                    if is_trans {
                        Style::default()
                            .fg(Color::Rgb(255, 232, 118))
                            .bg(bg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::Rgb(240, 240, 245)).bg(bg)
                    },
                ),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(rendered), sub_inner);
}

/// Renders the Premiere / Scheduled Livestream Waiting Room inside the video viewport.
fn render_premiere_waiting_room(
    frame: &mut Frame<'_>,
    inner: Rect,
    slate: &UpcomingSlate,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
        .split(inner);

    images.render_url(&slate.thumbnail, frame, split[0], Style::default().bg(theme.chip));

    let badge = if slate.is_premiere {
        format!(" 🎬 {} ", t("PREMIERE WAITING ROOM"))
    } else {
        format!(" 📡 {} ", t("SCHEDULED LIVESTREAM"))
    };
    let countdown = slate
        .start_time
        .map(|ts| format_local_countdown(ts, crate::core::api::json::now()))
        .unwrap_or_else(|| slate.main_text.clone().unwrap_or_else(|| t("Starting soon").to_string()));
    let headline = slate.main_text.as_deref().unwrap_or(t("Waiting for broadcast"));
    let sub = slate.subtitle_text.as_deref().unwrap_or("");

    let right = Rect::new(
        split[1].x + 1,
        split[1].y + 1,
        split[1].width.saturating_sub(2),
        split[1].height.saturating_sub(2),
    );
    let lines = vec![
        Line::from(Span::styled(
            badge,
            Style::default()
                .fg(theme.accent_fg)
                .bg(theme.live)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            format!("⏱ {countdown}"),
            Style::default()
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            headline.to_string(),
            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(sub.to_string(), theme.muted())),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), right);

    if right.height >= 7 {
        let btn = format!(" ↻ {} ", t("Check if live"));
        let bw = (UnicodeWidthStr::width(btn.as_str()) as u16).min(right.width);
        let br = Rect::new(right.x, right.y + right.height - 1, bw, 1);
        frame.render_widget(Paragraph::new(btn).style(theme.accent_pill()), br);
        hits.push(br, HitAction::Watch(WatchAction::CheckUpcomingLive));
    }
}

fn render_heatmap_and_seekbar(
    frame: &mut Frame<'_>,
    area: Rect,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.width < 16 || area.height < 2 {
        return;
    }

    let time_lbl = if sess.is_live {
        if let Some(viewers) = sess
            .live_viewers
            .as_deref()
            .filter(|_| store::settings_snapshot().show_live_viewers)
        {
            format!(" 🔴 LIVE · {viewers} ")
        } else {
            format!(" 🔴 LIVE  {} ", format_time(sess.time))
        }
    } else {
        format!(" {} / {} ", format_time(sess.time), format_time(sess.duration))
    };
    let time_w = UnicodeWidthStr::width(time_lbl.as_str()) as u16;
    let bar_w = area.width.saturating_sub(time_w + 1);
    if bar_w < 8 {
        return;
    }

    // Row 0: Heatmap sparkline (`▁▂▃▄▅▆▇█`)
    if store::settings_snapshot().show_heatmap
        && let Some(info) = &sess.watch_info
        && !info.heatmap.is_empty()
        && sess.duration > 0.0
    {
        let bars = render_heatmap_bars(&info.heatmap, sess.duration, bar_w as usize);
        frame.render_widget(
            Paragraph::new(bars).style(Style::default().fg(theme.text3)),
            Rect::new(area.x, area.y, bar_w, 1),
        );
    }

    // Row 1: Scrubbable seekbar with SponsorBlock segment colors & A-B markers
    let bar_y = area.y + 1;
    let ratio = if sess.duration > 0.0 {
        (sess.time / sess.duration).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let knob_col = ((bar_w as f64 - 1.0).max(0.0) * ratio).round() as usize;
    let cache_end_col = if sess.duration > 0.0 {
        (((sess.time + sess.cache_secs) / sess.duration).clamp(0.0, 1.0) * (bar_w as f64)) as usize
    } else {
        knob_col
    };

    let ab_a_col = sess
        .ab_a
        .filter(|_| sess.duration > 0.0)
        .map(|a| ((a / sess.duration).clamp(0.0, 1.0) * (bar_w as f64 - 1.0)) as usize);
    let ab_b_col = sess
        .ab_b
        .filter(|_| sess.duration > 0.0)
        .map(|b| ((b / sess.duration).clamp(0.0, 1.0) * (bar_w as f64 - 1.0)) as usize);

    let mut spans: Vec<Span<'static>> = Vec::with_capacity(bar_w as usize);
    for col in 0..(bar_w as usize) {
        let sec = if sess.duration > 0.0 {
            (col as f64 / bar_w as f64) * sess.duration
        } else {
            0.0
        };
        let sb_color = sess
            .segments
            .iter()
            .find(|seg| sec >= seg.start && sec <= seg.end)
            .map(|seg| rgb_color(services::sponsor_category_color(&seg.category)));

        if col == knob_col {
            spans.push(Span::styled(
                "●",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if ab_a_col == Some(col) {
            spans.push(Span::styled("A", Style::default().fg(theme.warning).add_modifier(Modifier::BOLD)));
        } else if ab_b_col == Some(col) {
            spans.push(Span::styled("B", Style::default().fg(theme.warning).add_modifier(Modifier::BOLD)));
        } else if let Some(sc) = sb_color {
            spans.push(Span::styled("━", Style::default().fg(sc)));
        } else if col < knob_col {
            spans.push(Span::styled("━", Style::default().fg(theme.accent)));
        } else if col < cache_end_col {
            spans.push(Span::styled("─", Style::default().fg(theme.text2)));
        } else {
            spans.push(Span::styled("─", Style::default().fg(theme.border)));
        }
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(area.x, bar_y, bar_w, 1),
    );
    // Register scrub click zones in 2-col increments across the bar.
    let step = 2u16;
    let mut cx = 0u16;
    while cx < bar_w {
        let w = step.min(bar_w - cx);
        let r = ((cx as f64 + (w as f64) * 0.5) / bar_w as f64).clamp(0.0, 1.0);
        hits.push(
            Rect::new(area.x + cx, bar_y, w, 1),
            HitAction::Watch(WatchAction::SeekRatio(r)),
        );
        cx += step;
    }

    frame.render_widget(
        Paragraph::new(time_lbl).style(Style::default().fg(theme.text2)),
        Rect::new(area.x + bar_w + 1, bar_y, time_w, 1),
    );
}

fn render_controls_strip(
    frame: &mut Frame<'_>,
    area: Rect,
    sess: &PlayerSession,
    mode_label: &str,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.height == 0 || area.width < 12 {
        return;
    }

    let play_glyph = if sess.paused { "▶ Paused" } else { "⏸ Playing" };
    let vol_lbl = if sess.muted {
        "🔇 0%".to_string()
    } else {
        format!("🔊 {:.0}%", sess.volume)
    };
    let mut parts: Vec<String> = vec![
        play_glyph.to_string(),
        mode_label.to_string(),
        format!("{}p", sess.quality),
        format!("{:.2}x", sess.speed),
        vol_lbl,
    ];
    if sess.captions_enabled {
        if store::settings_snapshot().sub_translate {
            parts.push("CC+Tr".into());
        } else {
            parts.push("CC".into());
        }
    }
    if sess.loop_video {
        parts.push("Loop".into());
    }
    if let (Some(a), Some(b)) = (sess.ab_a, sess.ab_b) {
        parts.push(format!("A-B {}-{}", format_time(a), format_time(b)));
    } else if let Some(a) = sess.ab_a {
        parts.push(format!("A:{}", format_time(a)));
    }
    if sess.eq_preset != "flat" {
        parts.push(format!("EQ:{}", playback_logic::eq_label(&sess.eq_preset)));
    }
    if sess.is_live {
        parts.push("● LIVE".into());
    }

    let hint = " Space:Play  v:Mode  c:CC  ::Cmd ";
    let hint_w = UnicodeWidthStr::width(hint) as u16;
    let show_hint = area.width > hint_w + 26;
    let left_w = if show_hint {
        area.width.saturating_sub(hint_w)
    } else {
        area.width
    };

    let status_line = format!(" {}", parts.join(" • "));
    let left_rect = Rect::new(area.x, area.y, left_w, 1);
    frame.render_widget(
        Paragraph::new(fit_text(&status_line, left_w as usize))
            .style(Style::default().fg(theme.text2).bg(theme.surface)),
        left_rect,
    );
    hits.push(left_rect, HitAction::Watch(WatchAction::TogglePause));

    if show_hint {
        frame.render_widget(
            Paragraph::new(hint).style(Style::default().fg(theme.text3).bg(theme.surface)),
            Rect::new(area.x + left_w, area.y, hint_w, 1),
        );
    }
}

fn render_compact_meta(
    frame: &mut Frame<'_>,
    area: Rect,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.height == 0 {
        return;
    }
    let title = sess
        .video
        .as_ref()
        .map(|v| v.title.as_str())
        .unwrap_or("");
    let channel = sess
        .video
        .as_ref()
        .map(|v| v.channel_name.as_str())
        .unwrap_or("");
    let mut title_spans = vec![Span::styled(
        fit_text(title, area.width.saturating_sub(18) as usize),
        Style::default()
            .fg(theme.text)
            .add_modifier(Modifier::BOLD),
    )];
    if store::settings_snapshot().mark_ai_videos
        && let Some(v) = &sess.video
        && let Some(det) = ai_detect::detect_video(v)
    {
        let (lbl, col) = match det.status {
            AiStatus::Ai => (" AI ", theme.ai_badge),
            AiStatus::UsesAi => (" AI+ ", theme.link),
            AiStatus::Suspected => (" AI? ", theme.warning),
        };
        title_spans.push(Span::raw(" "));
        title_spans.push(Span::styled(
            lbl,
            Style::default()
                .fg(theme.bg)
                .bg(col)
                .add_modifier(Modifier::BOLD),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(title_spans)),
        Rect::new(area.x, area.y, area.width, 1),
    );

    if area.height >= 2 {
        let scroll_hint = format!(" [↓ {} · Mini-player] ", t("Details"));
        let sw = UnicodeWidthStr::width(scroll_hint.as_str()) as u16;
        let info_w = area.width.saturating_sub(sw + 1);
        let views = sess
            .watch_info
            .as_ref()
            .map(|w| {
                let mut parts = vec![w.views_text.clone(), w.date_text.clone()];
                if let Some(likes) = &w.likes_text {
                    parts.push(format!("👍 {likes}"));
                }
                if let Some(dislikes) = sess.dislike_count {
                    parts.push(format!("👎 {dislikes}"));
                }
                parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" • ")
            })
            .unwrap_or_default();
        let sub_line = format!("👤 {channel}  {views}");
        frame.render_widget(
            Paragraph::new(fit_text(&sub_line, info_w as usize)).style(theme.muted()),
            Rect::new(area.x, area.y + 1, info_w, 1),
        );
        if area.width > sw + 4 {
            let sr = Rect::new(area.x + area.width - sw, area.y + 1, sw, 1);
            frame.render_widget(Paragraph::new(scroll_hint).style(theme.chip_style(false)), sr);
            hits.push(sr, HitAction::Watch(WatchAction::ScrollDown));
        }
    }
}

fn render_scrolled_details(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &WatchState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let top_btn = format!(" ↑ {} ", t("Back to video player"));
    let bw = (UnicodeWidthStr::width(top_btn.as_str()) as u16).min(area.width);
    let br = Rect::new(area.x, area.y, bw, 1);
    frame.render_widget(Paragraph::new(top_btn).style(theme.accent_pill()), br);
    hits.push(br, HitAction::Watch(WatchAction::ScrollUp));

    let body = Rect::new(area.x, area.y + 2, area.width, area.height.saturating_sub(2));
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
        .split(body);

    let desc = sess
        .watch_info
        .as_ref()
        .map(|w| w.description.as_str())
        .unwrap_or("");
    let api_links = sess
        .watch_info
        .as_ref()
        .map(|w| w.description_links.as_slice())
        .unwrap_or(&[]);
    render_interactive_description(
        frame,
        split[0],
        desc,
        api_links,
        &state.comments,
        state.page_scroll.saturating_sub(1),
        theme,
        hits,
    );
    render_comments_panel(frame, split[1], &state.comments, sess.time, theme, hits);
}

fn render_stats_overlay(
    frame: &mut Frame<'_>,
    viewport: Rect,
    sess: &PlayerSession,
    theme: &Theme,
) {
    let w = 44u16.min(viewport.width.saturating_sub(2));
    let h = 11u16.min(viewport.height.saturating_sub(1));
    let rect = Rect::new(viewport.x + 1, viewport.y + 1, w, h);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .title(format!(" {} ", t("Stats for nerds")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.link))
        .style(Style::default().fg(theme.text).bg(Color::Rgb(16, 16, 20)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let st = &sess.stats;
    let lines = vec![
        Line::from(format!("Video ID : {}  [{}]", st.video_id, st.render_mode)),
        Line::from(format!("Res / FPS: {} @ {:.1} / {:.1} fps", st.resolution, st.container_fps, st.estimated_fps)),
        Line::from(format!("Codecs   : {} / {}", st.video_codec, st.audio_codec)),
        Line::from(format!("Bitrate  : {:.0}k V / {:.0}k A", st.video_bitrate_kbps, st.audio_bitrate_kbps)),
        Line::from(format!("HWDec/VO : {} / {}  AO: {}", st.hwdec, st.current_vo, st.current_ao)),
        Line::from(format!("Cache    : {:.1}s  Dropped: {}", st.cache_secs, st.dropped_frames)),
        Line::from(format!(
            "Loudness : {}  SB segs: {}",
            st.loudness_db
                .map(|d| format!("{d:+.1} dB"))
                .unwrap_or_else(|| "n/a".into()),
            st.sponsor_segments
        )),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_side_panel(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &WatchState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 12 || inner.height < 4 {
        return 1;
    }

    let chapters_len = sess
        .watch_info
        .as_ref()
        .map(|w| w.chapters.len())
        .unwrap_or(0);
    let related_len = sess
        .watch_info
        .as_ref()
        .map(|w| w.related.iter().filter(|i| i.as_video().is_some()).count())
        .unwrap_or(0);

    let music_len = sess
        .watch_info
        .as_ref()
        .map(|w| w.music_tracks.len())
        .unwrap_or(0)
        + usize::from(sess.shazam_result.is_some());

    // Row 0..1: Side Panel Tabs (wraps cleanly onto 2 rows when panel is narrow)
    let mut tabs: Vec<(WatchSideTab, String)> = Vec::new();
    if state.live_chat.is_available() {
        tabs.push((WatchSideTab::LiveChat, " 💬Chat ".into()));
    }
    tabs.push((WatchSideTab::Comments, format!(" 💬({}) ", state.comments.items.len())));
    tabs.push((WatchSideTab::Queue, format!(" Q({}) ", sess.queue.len())));
    tabs.push((WatchSideTab::Chapters, format!(" Ch({chapters_len}) ")));
    tabs.push((WatchSideTab::UpNext, format!(" Next({related_len}) ")));
    tabs.push((WatchSideTab::Music, format!(" 🎵({music_len}) ")));
    tabs.push((WatchSideTab::Details, format!(" {} ", t("Info"))));

    let mut tx = inner.x + 1;
    let mut ty = inner.y;
    for (tab, lbl) in tabs {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if tx + w > inner.x + inner.width && ty == inner.y && inner.height > 6 {
            ty += 1;
            tx = inner.x + 1;
        }
        if tx + w > inner.x + inner.width {
            break;
        }
        let r = Rect::new(tx, ty, w, 1);
        frame.render_widget(
            Paragraph::new(lbl).style(theme.chip_style(state.side_tab == tab)),
            r,
        );
        hits.push(r, HitAction::Watch(WatchAction::SetSideTab(tab)));
        tx += w + 1;
    }

    let body_y = ty + 2;
    let body = Rect::new(
        inner.x + 1,
        body_y,
        inner.width.saturating_sub(2),
        inner.y + inner.height - body_y.min(inner.y + inner.height),
    );
    if body.height < 2 {
        return 1;
    }

    match state.side_tab {
        WatchSideTab::Queue => render_queue_panel(frame, body, state, sess, theme, hits),
        WatchSideTab::Chapters => render_chapters_panel(frame, body, state, sess, theme, hits),
        WatchSideTab::UpNext => render_up_next_panel(frame, body, state, sess, theme, hits),
        WatchSideTab::Comments => {
            render_comments_panel(frame, body, &state.comments, sess.time, theme, hits)
        }
        WatchSideTab::LiveChat => render_live_chat_panel(frame, body, &state.live_chat, theme, hits),
        WatchSideTab::Music => render_music_panel(frame, body, sess, theme, hits),
        WatchSideTab::Details => {
            let desc = sess
                .watch_info
                .as_ref()
                .map(|w| w.description.as_str())
                .unwrap_or(t("No description available."));
            let links = sess
                .watch_info
                .as_ref()
                .map(|w| w.description_links.as_slice())
                .unwrap_or(&[]);
            render_interactive_description(
                frame,
                body,
                desc,
                links,
                &state.comments,
                state.side_scroll,
                theme,
                hits,
            );
            body.height as usize
        }
    }
}

fn render_live_chat_panel(
    frame: &mut Frame<'_>,
    body: Rect,
    chat: &LiveChatState,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if !chat.is_available() {
        frame.render_widget(
            Paragraph::new(t("Live chat is not available for this video.")).style(theme.muted()),
            body,
        );
        return 1;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(2), Constraint::Length(3)])
        .split(body);

    // Row 0: [Top chat] [All chat] [🌐 Auto-tr]
    let mut x = chunks[0].x;
    for (lbl, active, act) in [
        (
            format!(" {} ", t("Top chat")),
            chat.mode == LiveChatMode::Top,
            WatchAction::SetChatMode(LiveChatMode::Top),
        ),
        (
            format!(" {} ", t("All chat")),
            chat.mode == LiveChatMode::All,
            WatchAction::SetChatMode(LiveChatMode::All),
        ),
        (
            format!(" 🌐 {} ", if chat.auto_translate { "ON" } else { "OFF" }),
            chat.auto_translate,
            WatchAction::ToggleChatAutoTranslate,
        ),
    ] {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if x + w > chunks[0].x + chunks[0].width {
            break;
        }
        let r = Rect::new(x, chunks[0].y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(active)), r);
        hits.push(r, HitAction::Watch(act));
        x += w + 1;
    }

    // Middle: Scrollable live messages (newest at bottom)
    let list = chunks[1];
    let bilingual = store::settings_snapshot().chat_bilingual;
    let mut rendered_rows: Vec<(Line<'static>, Option<String>)> = Vec::new();
    for msg in &chat.messages {
        let (role_badge, author_col) = match msg.role {
            ChatRole::Owner => ("👑", theme.warning),
            ChatRole::Moderator => ("🔧", theme.link),
            ChatRole::Member => ("★", theme.members),
            ChatRole::Viewer => ("", theme.text2),
        };
        let mut spans = Vec::new();
        if let Some(paid) = &msg.paid {
            spans.push(Span::styled(
                format!("💰{paid} "),
                Style::default()
                    .fg(theme.bg)
                    .bg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if !role_badge.is_empty() {
            spans.push(Span::styled(role_badge.to_string(), Style::default().fg(author_col)));
        }
        spans.push(Span::styled(
            format!("{}: ", msg.author),
            Style::default().fg(author_col).add_modifier(Modifier::BOLD),
        ));
        let translated = chat.translations.get(&msg.id);
        let main_txt = if let Some(tr) = translated && !bilingual {
            tr.as_str()
        } else {
            msg.text.as_str()
        };
        spans.push(Span::styled(
            fit_text(main_txt, list.width.saturating_sub(14) as usize),
            Style::default().fg(theme.text),
        ));
        rendered_rows.push((Line::from(spans), Some(msg.id.clone())));
        if bilingual && let Some(tr) = translated && tr.trim() != msg.text.trim() {
            rendered_rows.push((
                Line::from(Span::styled(
                    format!("  ↳ {}", fit_text(tr, list.width.saturating_sub(4) as usize)),
                    Style::default().fg(Color::Rgb(255, 232, 118)),
                )),
                Some(msg.id.clone()),
            ));
        }
    }

    let vis = list.height as usize;
    let total = rendered_rows.len();
    let end = total.saturating_sub(chat.scroll_from_bottom);
    let start = end.saturating_sub(vis);
    for (offset, (line, msg_id)) in rendered_rows[start..end].iter().enumerate() {
        let r = Rect::new(list.x, list.y + offset as u16, list.width, 1);
        frame.render_widget(Paragraph::new(line.clone()), r);
        if let Some(id) = msg_id {
            hits.push(r, HitAction::Watch(WatchAction::TranslateChatMessage(id.clone())));
        }
    }

    // Bottom: Live chat message composer
    let comp = chunks[2];
    let border_col = if chat.input_focused { theme.accent } else { theme.border };
    let block = Block::default()
        .title(if chat.send_params.is_some() {
            format!(" 💬 {} ", t("Chat"))
        } else {
            format!(" 💬 {} ", t("Sign in via Browser to chat"))
        })
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(theme.bg));
    let inner_comp = block.inner(comp);
    frame.render_widget(block, comp);
    let send_w = 7u16.min(inner_comp.width);
    let input_w = inner_comp.width.saturating_sub(send_w + 1);
    let input_r = Rect::new(inner_comp.x, inner_comp.y, input_w, 1);
    let text = if chat.input_focused {
        format!("{}▏", chat.input)
    } else if chat.input.is_empty() {
        t("Click or press [i] to chat…").to_string()
    } else {
        chat.input.clone()
    };
    frame.render_widget(
        Paragraph::new(fit_text(&text, input_w as usize)).style(if chat.input_focused {
            Style::default().fg(theme.text)
        } else {
            theme.subtle()
        }),
        input_r,
    );
    hits.push(input_r, HitAction::Watch(WatchAction::FocusChatInput));

    if send_w >= 5 {
        let sr = Rect::new(inner_comp.x + input_w + 1, inner_comp.y, send_w, 1);
        frame.render_widget(Paragraph::new(" Send ").style(theme.accent_pill()), sr);
        hits.push(sr, HitAction::Watch(WatchAction::SendChatMessage));
    }

    vis.max(1)
}

fn render_music_panel(
    frame: &mut Frame<'_>,
    body: Rect,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let mut y = body.y;
    let max_y = body.y + body.height;

    // Shazam v2 Identify Music button
    let shazam_lbl = if sess.shazam_busy {
        format!(" ◌ {} ", t("Listening (Shazam v2 · 12s)…"))
    } else {
        format!(" 🎙 {} ", t("Identify Music (Shazam v2)"))
    };
    let bw = (UnicodeWidthStr::width(shazam_lbl.as_str()) as u16).min(body.width);
    let br = Rect::new(body.x, y, bw, 1);
    frame.render_widget(Paragraph::new(shazam_lbl).style(theme.accent_pill()), br);
    hits.push(br, HitAction::Watch(WatchAction::IdentifyMusicShazam));
    y += 2;

    // Recognized Shazam track card
    if let Some(track) = &sess.shazam_result {
        y = render_music_track_card(frame, body.x, y, body.width, max_y, "Shazam v2", track, theme, hits);
        y += 1;
    } else if let Some(err) = &sess.shazam_error
        && y < max_y
    {
        frame.render_widget(
            Paragraph::new(fit_text(&format!("⚠ {err}"), body.width as usize))
                .style(Style::default().fg(theme.error)),
            Rect::new(body.x, y, body.width, 1),
        );
        y += 2;
    }

    // YouTube Content ID ("Music in this video")
    let tracks = sess
        .watch_info
        .as_ref()
        .map(|w| w.music_tracks.as_slice())
        .unwrap_or(&[]);
    if y < max_y {
        frame.render_widget(
            Paragraph::new(format!("♪ {} ({})", t("Music in this video"), tracks.len()))
                .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
            Rect::new(body.x, y, body.width, 1),
        );
        y += 1;
    }
    if tracks.is_empty() && y < max_y {
        frame.render_widget(
            Paragraph::new(t("No Content ID tracks listed. Try Shazam v2 above!"))
                .style(theme.muted()),
            Rect::new(body.x, y, body.width, 1),
        );
    } else {
        for track in tracks {
            if y + 3 > max_y {
                break;
            }
            y = render_music_track_card(
                frame,
                body.x,
                y,
                body.width,
                max_y,
                "Content ID",
                track,
                theme,
                hits,
            );
            y += 1;
        }
    }
    body.height as usize
}

#[allow(clippy::too_many_arguments)]
fn render_music_track_card(
    frame: &mut Frame<'_>,
    x: u16,
    mut y: u16,
    width: u16,
    max_y: u16,
    source: &str,
    track: &MusicTrack,
    theme: &Theme,
    hits: &mut HitMap,
) -> u16 {
    if y + 3 > max_y {
        return y;
    }
    let query = format!("{} - {}", track.artist, track.title);
    frame.render_widget(
        Paragraph::new(format!(
            "🎵 {} [{}]",
            fit_text(&track.title, width.saturating_sub(14) as usize),
            source
        ))
        .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(x, y, width, 1),
    );
    y += 1;
    let sub = if let Some(alb) = &track.album {
        format!("   {} • {alb}", track.artist)
    } else {
        format!("   {}", track.artist)
    };
    frame.render_widget(
        Paragraph::new(fit_text(&sub, width as usize)).style(theme.muted()),
        Rect::new(x, y, width, 1),
    );
    y += 1;

    let mut bx = x + 3;
    let mut actions: Vec<(&str, WatchAction)> = vec![
        (" 🔍 Search ", WatchAction::SearchMusicQuery(query.clone())),
        (" 📋 Copy ", WatchAction::CopyMusicText(query)),
    ];
    if let Some(vid) = &track.video_id {
        actions.insert(0, (" ▶ Play ", WatchAction::OpenMusicVideo(vid.clone())));
    }
    for (lbl, act) in actions {
        let w = UnicodeWidthStr::width(lbl) as u16;
        if bx + w > x + width {
            break;
        }
        let r = Rect::new(bx, y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
        hits.push(r, HitAction::Watch(act));
        bx += w + 1;
    }
    y + 1
}

fn render_queue_panel(
    frame: &mut Frame<'_>,
    body: Rect,
    state: &WatchState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    // Row 0: Queue toolbar ([Shuffle] [Remove watched] [Loop queue])
    let mut bx = body.x;
    for (lbl, active, act) in [
        (" 🔀 Shuffle ", false, WatchAction::ShuffleQueue),
        (" 🧹 Watched ", false, WatchAction::RemoveWatchedQueue),
        (" ↻ Loop ", sess.loop_queue, WatchAction::ToggleLoopQueue),
    ] {
        let w = UnicodeWidthStr::width(lbl) as u16;
        if bx + w > body.x + body.width {
            break;
        }
        let r = Rect::new(bx, body.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(active)), r);
        hits.push(r, HitAction::Watch(act));
        bx += w + 1;
    }

    let list_y = body.y + 2;
    let list_h = body.height.saturating_sub(2);
    let vis = list_h as usize;

    for (slot, vid) in sess
        .queue
        .iter()
        .enumerate()
        .skip(state.side_scroll)
        .take(vis)
    {
        let y = list_y + (slot - state.side_scroll) as u16;
        let is_cur = sess.queue_pos == Some(slot);
        let is_sel = state.side_selected == slot;
        let is_failed = sess.failed_ids.contains(&vid.id);

        let mut rx = body.x + body.width;
        if !is_cur && body.width > 24 {
            for (lbl, act) in [
                ("×", WatchAction::RemoveQueueIndex(slot)),
                ("↓", WatchAction::MoveQueueDown(slot)),
                ("↑", WatchAction::MoveQueueUp(slot)),
            ] {
                rx -= 2;
                let r = Rect::new(rx, y, 2, 1);
                frame.render_widget(Paragraph::new(format!("{lbl} ")).style(theme.subtle()), r);
                hits.push(r, HitAction::Watch(act));
            }
        }
        let text_w = rx.saturating_sub(body.x);
        let prefix = if is_cur {
            "▶ "
        } else if is_failed {
            "✕ "
        } else {
            "  "
        };
        let style = if is_cur {
            Style::default()
                .fg(theme.accent)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD)
        } else if is_sel {
            Style::default().fg(theme.text).bg(theme.hover)
        } else if is_failed {
            Style::default().fg(theme.error)
        } else {
            theme.surface_style()
        };
        let r = Rect::new(body.x, y, text_w, 1);
        frame.render_widget(
            Paragraph::new(format!("{prefix}{}", fit_text(&vid.title, text_w.saturating_sub(2) as usize)))
                .style(style),
            r,
        );
        hits.push(r, HitAction::Watch(WatchAction::PlayQueueIndex(slot)));
    }

    vis.max(1)
}

fn render_chapters_panel(
    frame: &mut Frame<'_>,
    body: Rect,
    state: &WatchState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let chapters = sess
        .watch_info
        .as_ref()
        .map(|w| w.chapters.as_slice())
        .unwrap_or(&[]);
    if chapters.is_empty() {
        frame.render_widget(Paragraph::new(t("No chapters")).style(theme.muted()), body);
        return 1;
    }
    let active_idx = chapters
        .iter()
        .rposition(|c| sess.time >= c.start - 0.2);
    let vis = body.height as usize;

    for (slot, ch) in chapters.iter().enumerate().skip(state.side_scroll).take(vis) {
        let y = body.y + (slot - state.side_scroll) as u16;
        let is_cur = active_idx == Some(slot);
        let is_sel = state.side_selected == slot;
        let style = if is_cur {
            Style::default()
                .fg(theme.accent)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD)
        } else if is_sel {
            Style::default().fg(theme.text).bg(theme.hover)
        } else {
            theme.surface_style()
        };
        let ts = format_time(ch.start);
        let line = format!(
            "{:>6}  {}",
            ts,
            fit_text(&ch.title, body.width.saturating_sub(8) as usize)
        );
        let r = Rect::new(body.x, y, body.width, 1);
        frame.render_widget(Paragraph::new(line).style(style), r);
        hits.push(r, HitAction::Watch(WatchAction::SeekTo(ch.start)));
    }
    vis.max(1)
}

fn render_up_next_panel(
    frame: &mut Frame<'_>,
    body: Rect,
    state: &WatchState,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let related: Vec<&VideoItem> = sess
        .watch_info
        .as_ref()
        .map(|w| w.related.iter().filter_map(|i| i.as_video()).collect())
        .unwrap_or_default();
    if related.is_empty() {
        frame.render_widget(Paragraph::new(t("No related videos")).style(theme.muted()), body);
        return 1;
    }
    let row_h = 2u16;
    let vis = (body.height / row_h).max(1) as usize;

    for (slot, v) in related.iter().enumerate().skip(state.side_scroll).take(vis) {
        let y = body.y + ((slot - state.side_scroll) as u16) * row_h;
        let is_sel = state.side_selected == slot;
        let q_w = 5u16;
        let main_w = body.width.saturating_sub(q_w + 1);
        let style = if is_sel {
            Style::default().fg(theme.text).bg(theme.hover)
        } else {
            theme.surface_style()
        };
        let mr = Rect::new(body.x, y, main_w, 2);
        let lines = vec![
            Line::from(Span::styled(
                fit_text(&v.title, main_w as usize),
                style.add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
            )),
            Line::from(Span::styled(
                fit_text(
                    &format!(
                        "{} • {}",
                        v.channel_name,
                        v.duration_text.as_deref().unwrap_or("")
                    ),
                    main_w as usize,
                ),
                theme.subtle(),
            )),
        ];
        frame.render_widget(Paragraph::new(lines), mr);
        hits.push(mr, HitAction::Watch(WatchAction::PlayRelated(slot)));

        let qr = Rect::new(body.x + main_w + 1, y, q_w, 1);
        frame.render_widget(Paragraph::new(" +Q ").style(theme.chip_style(false)), qr);
        hits.push(qr, HitAction::Watch(WatchAction::EnqueueRelated(slot)));
    }

    vis
}

/// Renders a sleek 1-line persistent "Now Playing" bar above the status bar
/// with play/pause status, SponsorBlock-colored progress bar, volume, `[v]` mode,
/// and quick `[S]` Shazam / `[K]` LAN Cast buttons — never occluding list content.
pub fn render_now_playing_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    sess: &PlayerSession,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.height == 0 || area.width < 20 || !sess.has_video() {
        return;
    }
    let bar_bg = theme.surface2;
    let base_style = Style::default().fg(theme.text).bg(bar_bg);
    frame.render_widget(Block::default().style(base_style), area);

    let y = area.y;
    let play_lbl = if sess.paused { " ♪ ▶ " } else { " ♪ ⏸ " };
    let play_w = UnicodeWidthStr::width(play_lbl) as u16;
    let play_rect = Rect::new(area.x, y, play_w, 1);
    frame.render_widget(
        Paragraph::new(play_lbl).style(
            Style::default()
                .fg(theme.accent)
                .bg(bar_bg)
                .add_modifier(Modifier::BOLD),
        ),
        play_rect,
    );
    hits.push(play_rect, HitAction::Watch(WatchAction::TogglePause));

    let vol_s = if sess.muted {
        " 🔇0%".to_string()
    } else {
        format!(" 🔊{:.0}%", sess.volume)
    };
    let mode_s = format!(" [v:{}]", sess.active_mode.label());
    let time_s = format!(
        " {}/{}",
        format_time(sess.time),
        format_time(sess.duration)
    );
    let show_extras = area.width >= 96;
    let shazam_s = if show_extras { " [S]" } else { "" };
    let cast_s = if show_extras { " [K]" } else { "" };
    let close_s = " [×]";

    let bar_cols: u16 = if area.width >= 84 { 14 } else { 0 };
    let right_w = UnicodeWidthStr::width(time_s.as_str()) as u16
        + (if bar_cols > 0 { bar_cols + 1 } else { 0 })
        + UnicodeWidthStr::width(vol_s.as_str()) as u16
        + UnicodeWidthStr::width(mode_s.as_str()) as u16
        + UnicodeWidthStr::width(shazam_s) as u16
        + UnicodeWidthStr::width(cast_s) as u16
        + UnicodeWidthStr::width(close_s) as u16;

    let title = sess
        .video
        .as_ref()
        .map(|v| {
            if v.channel_name.is_empty() {
                v.title.clone()
            } else {
                format!("{} — {}", v.title, v.channel_name)
            }
        })
        .unwrap_or_else(|| "Now Playing".into());

    let title_x = area.x + play_w;
    let title_w = area.width.saturating_sub(play_w + right_w);
    if title_w > 4 {
        let tr = Rect::new(title_x, y, title_w, 1);
        frame.render_widget(
            Paragraph::new(fit_text(&title, title_w as usize))
                .style(Style::default().fg(theme.text).bg(bar_bg).add_modifier(Modifier::BOLD)),
            tr,
        );
        hits.push(tr, HitAction::Watch(WatchAction::ExpandMiniPlayer));
    }

    let mut rx = area.x + area.width.saturating_sub(right_w);

    // Compact SponsorBlock-colored progress bar
    if bar_cols > 0 && rx + bar_cols < area.x + area.width {
        let dur = sess.duration.max(1.0);
        let play_col = ((sess.time / dur).clamp(0.0, 1.0) * bar_cols as f64).round() as u16;
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(bar_cols as usize);
        for c in 0..bar_cols {
            let t_sec = (c as f64 + 0.5) / bar_cols as f64 * dur;
            let sb_col = sess
                .segments
                .iter()
                .find(|seg| t_sec >= seg.start && t_sec <= seg.end)
                .map(|seg| rgb_color(services::sponsor_category_color(&seg.category)));
            if let Some(col) = sb_col {
                spans.push(Span::styled("━", Style::default().fg(col).bg(bar_bg)));
            } else if c < play_col {
                spans.push(Span::styled("━", Style::default().fg(theme.accent).bg(bar_bg)));
            } else {
                spans.push(Span::styled("─", Style::default().fg(theme.border).bg(bar_bg)));
            }
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), Rect::new(rx + 1, y, bar_cols, 1));
        rx += bar_cols + 1;
    }

    let time_w = UnicodeWidthStr::width(time_s.as_str()) as u16;
    frame.render_widget(
        Paragraph::new(time_s).style(Style::default().fg(theme.text2).bg(bar_bg)),
        Rect::new(rx, y, time_w, 1),
    );
    rx += time_w;

    let vol_w = UnicodeWidthStr::width(vol_s.as_str()) as u16;
    frame.render_widget(
        Paragraph::new(vol_s).style(Style::default().fg(theme.text2).bg(bar_bg)),
        Rect::new(rx, y, vol_w, 1),
    );
    rx += vol_w;

    let mode_w = UnicodeWidthStr::width(mode_s.as_str()) as u16;
    let mode_r = Rect::new(rx, y, mode_w, 1);
    frame.render_widget(
        Paragraph::new(mode_s).style(Style::default().fg(theme.link).bg(bar_bg)),
        mode_r,
    );
    hits.push(mode_r, HitAction::Watch(WatchAction::CycleRenderMode));
    rx += mode_w;

    if show_extras {
        let sw = UnicodeWidthStr::width(shazam_s) as u16;
        let sr = Rect::new(rx, y, sw, 1);
        frame.render_widget(
            Paragraph::new(shazam_s).style(Style::default().fg(theme.ai_badge).bg(bar_bg)),
            sr,
        );
        hits.push(sr, HitAction::Watch(WatchAction::IdentifyMusicShazam));
        rx += sw;

        let cw = UnicodeWidthStr::width(cast_s) as u16;
        let cr = Rect::new(rx, y, cw, 1);
        frame.render_widget(
            Paragraph::new(cast_s).style(Style::default().fg(theme.offline_badge).bg(bar_bg)),
            cr,
        );
        hits.push(cr, HitAction::Watch(WatchAction::OpenLanCast));
        rx += cw;
    }

    let close_w = UnicodeWidthStr::width(close_s) as u16;
    let close_rect = Rect::new(rx, y, close_w, 1);
    frame.render_widget(
        Paragraph::new(close_s).style(Style::default().fg(theme.error).bg(bar_bg)),
        close_rect,
    );
    hits.push(close_rect, HitAction::Watch(WatchAction::DismissMiniPlayer));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_heatmap_sparkline_and_formats_timestamps() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(125.0), "2:05");
        assert_eq!(format_time(3723.0), "1:02:03");

        let heatmap = vec![(0.0, 10.0, 0.1), (10.0, 10.0, 0.5), (20.0, 10.0, 1.0)];
        let bars = render_heatmap_bars(&heatmap, 30.0, 3);
        let chars: Vec<char> = bars.chars().collect();
        assert_eq!(chars.len(), 3);
        assert_eq!(chars[2], '█');
    }
}

