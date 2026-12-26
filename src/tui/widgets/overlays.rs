//! Interactive TUI overlays:
//! - Right-click / keyboard Context Menu (`ContextMenu`)
//! - Actionable Toast stack (`ToastEntry`)
//! - Language & Quick Translate Popup (`🌐`)
//! - Theme, 7-Accent, Image Protocol & Vim Picker (`🎨`)
//! - 51-Shortcut Help Modal (`?`)
use super::{HitAction, HitMap, centered_rect, clamped_popup_rect, render_scrim};
use crate::core::api::translate;
use crate::core::i18n::{AppLanguage, t};
use crate::core::shortcuts::{self, Category};
use crate::core::store;
use crate::events::ToastAction;
use crate::tui::image_pool::ImageProtocol;
use crate::tui::theme::{ACCENT_PALETTE, Theme, ThemeMode, fit_text, rgb_color};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use std::collections::HashMap;
use std::time::Instant;
use unicode_width::UnicodeWidthStr;

/// Returns `true` for shortcuts that apply to the terminal TUI (filtering out
/// Desktop/browser-only shortcuts like multi-tab, window zoom, screenshot, rotate).
pub fn is_terminal_shortcut(action: shortcuts::Action) -> bool {
    use shortcuts::Action;
    !matches!(
        action,
        Action::NewWindow
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ResetZoom
            | Action::FillWindow
            | Action::RotateVideo
            | Action::Screenshot
            | Action::NewTab
            | Action::NewIncognitoTab
            | Action::CloseTab
            | Action::NextTab
            | Action::PrevTab
    )
}

/// Interactive command available in the `:` / `Ctrl+P` Command Palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteCommand {
    Home,
    Subscriptions,
    Channels,
    Library,
    History,
    Downloads,
    Offline,
    Settings,
    PlayPause,
    AudioOnly,
    KittyMode,
    CycleRenderMode,
    CycleQuality,
    ToggleCaptions,
    ToggleSubTranslate,
    ToggleLoop,
    Shazam,
    LanCast,
    Theme,
    Language,
    ToggleIncognito,
    ToggleVim,
    ToggleSidebar,
    Help,
    Quit,
}

impl PaletteCommand {
    pub const ALL: &'static [Self] = &[
        Self::Home,
        Self::Subscriptions,
        Self::Channels,
        Self::Library,
        Self::History,
        Self::Downloads,
        Self::Offline,
        Self::Settings,
        Self::PlayPause,
        Self::AudioOnly,
        Self::KittyMode,
        Self::CycleRenderMode,
        Self::CycleQuality,
        Self::ToggleCaptions,
        Self::ToggleSubTranslate,
        Self::ToggleLoop,
        Self::Shazam,
        Self::LanCast,
        Self::Theme,
        Self::Language,
        Self::ToggleIncognito,
        Self::ToggleVim,
        Self::ToggleSidebar,
        Self::Help,
        Self::Quit,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Subscriptions => "subs",
            Self::Channels => "channels",
            Self::Library => "library",
            Self::History => "history",
            Self::Downloads => "downloads",
            Self::Offline => "offline",
            Self::Settings => "settings",
            Self::PlayPause => "play",
            Self::AudioOnly => "audio",
            Self::KittyMode => "kitty",
            Self::CycleRenderMode => "mode",
            Self::CycleQuality => "quality",
            Self::ToggleCaptions => "cc",
            Self::ToggleSubTranslate => "sub-translate",
            Self::ToggleLoop => "loop",
            Self::Shazam => "shazam",
            Self::LanCast => "cast",
            Self::Theme => "theme",
            Self::Language => "lang",
            Self::ToggleIncognito => "incognito",
            Self::ToggleVim => "vim",
            Self::ToggleSidebar => "sidebar",
            Self::Help => "help",
            Self::Quit => "quit",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Home => "Go to Home feed (1)",
            Self::Subscriptions => "Go to Subscriptions feed (2)",
            Self::Channels => "Manage subscribed channels",
            Self::Library => "Go to Library / Playlists (3)",
            Self::History => "Go to Watch & Search History",
            Self::Downloads => "Go to Downloads queue (4)",
            Self::Offline => "Go to Offline library",
            Self::Settings => "Open Settings (5)",
            Self::PlayPause => "Toggle Play / Pause (Space)",
            Self::AudioOnly => "Toggle Audio-Only / Music mode",
            Self::KittyMode => "Switch to Inline (Kitty HD) video inside terminal",
            Self::CycleRenderMode => "Cycle video mode (Embedded / PiP / Inline / Audio)",
            Self::CycleQuality => "Cycle playback quality (360p..2160p)",
            Self::ToggleCaptions => "Toggle subtitles / captions (c)",
            Self::ToggleSubTranslate => "Toggle bilingual subtitle translation",
            Self::ToggleLoop => "Toggle video loop",
            Self::Shazam => "Identify song via Shazam v2",
            Self::LanCast => "Open LAN Cast QR receiver",
            Self::Theme => "Open Theme & Accent picker (F2)",
            Self::Language => "Open Language picker (F4)",
            Self::ToggleIncognito => "Toggle Incognito mode",
            Self::ToggleVim => "Toggle Vim navigation (j/k/h/l)",
            Self::ToggleSidebar => "Toggle left sidebar (Ctrl+B)",
            Self::Help => "Show keyboard shortcuts (?)",
            Self::Quit => "Quit StreamTube-CLI (q)",
        }
    }
}

/// Filters [`PaletteCommand::ALL`] by case-insensitive substring against slug & description.
pub fn command_palette_matches(query: &str) -> Vec<PaletteCommand> {
    let q = query.trim().trim_start_matches(':').to_ascii_lowercase();
    if q.is_empty() {
        return PaletteCommand::ALL.to_vec();
    }
    PaletteCommand::ALL
        .iter()
        .copied()
        .filter(|cmd| {
            cmd.slug().contains(&q) || cmd.description().to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Renders the keyboard-first Command Palette (`:` / `Ctrl+P`) modal.
pub fn render_command_palette(
    frame: &mut Frame<'_>,
    bounds: Rect,
    query: &str,
    selected: usize,
    theme: &Theme,
    hits: &mut HitMap,
) {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::CloseModal);

    let modal = centered_rect(64, 18, bounds);
    frame.render_widget(Clear, modal);
    let block = Block::default()
        .title(" : Command Palette [Enter run • Esc close] ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.height < 3 || inner.width < 12 {
        return;
    }

    // Prompt row
    let prompt_rect = Rect::new(inner.x, inner.y, inner.width, 1);
    let prompt_line = Line::from(vec![
        Span::styled(
            " : ",
            Style::default()
                .fg(theme.accent)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            fit_text(&format!("{query}▏"), inner.width.saturating_sub(4) as usize),
            Style::default()
                .fg(theme.text)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(prompt_line).style(Style::default().bg(theme.surface2)),
        prompt_rect,
    );

    let matches = command_palette_matches(query);
    let list_h = inner.height.saturating_sub(2) as usize;
    let sel = selected.min(matches.len().saturating_sub(1));
    let scroll = if sel >= list_h { sel + 1 - list_h } else { 0 };

    if matches.is_empty() {
        frame.render_widget(
            Paragraph::new(" No matching command").style(theme.muted()),
            Rect::new(inner.x, inner.y + 2, inner.width, 1),
        );
        return;
    }

    for (slot, cmd) in matches.iter().skip(scroll).take(list_h).enumerate() {
        let abs = scroll + slot;
        let y = inner.y + 2 + slot as u16;
        let is_sel = abs == sel;
        let bg = if is_sel { theme.hover } else { theme.surface };
        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        let slug = format!(" :{:<14}", cmd.slug());
        let desc_w = (inner.width as usize).saturating_sub(17);
        let line = Line::from(vec![
            Span::styled(
                slug,
                Style::default()
                    .fg(theme.link)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                fit_text(cmd.description(), desc_w),
                Style::default().fg(theme.text).bg(bg),
            ),
        ]);
        frame.render_widget(Paragraph::new(line).style(Style::default().bg(bg)), row_rect);
    }
}

// ───────────────────────── Context Menu ─────────────────────────

/// Payload executed when a context menu item is chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuCommand {
    OpenInCurrentTab,
    OpenInNewTab,
    OpenInBackgroundTab,
    OpenInIncognitoTab,
    CopyLink(String),
    SaveOffline(String),
    QueueDownload(String),
    AddWatchLater(String),
    ToggleFavoriteVideo(String),
    HideVideo(String, String),
    OpenChannel(String),
    PinToggleTab(usize),
    DuplicateTab(usize),
    CloseTab(usize),
    CloseOtherTabs(usize),
    CloseTabsRight(usize),
    NewIncognitoTab,
}

#[derive(Clone, Debug)]
pub struct ContextMenuItem {
    pub icon: &'static str,
    pub label: String,
    pub checked: Option<bool>,
    pub divider_above: bool,
    pub command: MenuCommand,
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub anchor_x: u16,
    pub anchor_y: u16,
    pub title: String,
    pub items: Vec<ContextMenuItem>,
    pub selected: usize,
}

impl ContextMenuState {
    pub fn move_up(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.selected = if self.selected == 0 {
            self.items.len() - 1
        } else {
            self.selected - 1
        };
    }

    pub fn move_down(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.selected = (self.selected + 1) % self.items.len();
    }
}

pub fn render_context_menu(
    frame: &mut Frame<'_>,
    bounds: Rect,
    menu: &ContextMenuState,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if menu.items.is_empty() {
        return;
    }
    let max_label_w = menu
        .items
        .iter()
        .map(|it| UnicodeWidthStr::width(it.label.as_str()) + 7)
        .max()
        .unwrap_or(20)
        .max(UnicodeWidthStr::width(menu.title.as_str()) + 4);
    let divider_count = menu.items.iter().filter(|it| it.divider_above).count();
    let popup_w = (max_label_w as u16 + 2).clamp(24, 44);
    let popup_h = (menu.items.len() + divider_count + 2) as u16;
    let rect = clamped_popup_rect(menu.anchor_x, menu.anchor_y, popup_w, popup_h, bounds);

    frame.render_widget(Clear, rect);
    let block = Block::default()
        .title(format!(" {} ", fit_text(&menu.title, popup_w.saturating_sub(4) as usize)))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut y = inner.y;
    for (idx, item) in menu.items.iter().enumerate() {
        if item.divider_above && y < inner.y + inner.height {
            let div_line = "─".repeat(inner.width as usize);
            frame.render_widget(
                Paragraph::new(div_line).style(Style::default().fg(theme.border).bg(theme.surface)),
                Rect::new(inner.x, y, inner.width, 1),
            );
            y += 1;
        }
        if y >= inner.y + inner.height {
            break;
        }
        let is_sel = idx == menu.selected;
        let style = if is_sel {
            theme.accent_pill()
        } else {
            theme.surface_style()
        };
        let check = match item.checked {
            Some(true) => " ✓",
            Some(false) => "  ",
            None => "",
        };
        let label = fit_text(&item.label, inner.width.saturating_sub(6) as usize);
        let row_text = format!(" {} {label}{check}", item.icon);
        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        frame.render_widget(Paragraph::new(row_text).style(style), row_rect);
        hits.push(row_rect, HitAction::ContextMenuItem(idx));
        y += 1;
    }
}

// ───────────────────────── Actionable Toasts ─────────────────────────

#[derive(Clone, Debug)]
pub struct ToastEntry {
    pub id: u64,
    pub message: String,
    pub actions: Vec<ToastAction>,
    pub expires_at: Instant,
}

/// Renders up to 4 stacked toasts in the bottom-right corner above the status bar.
pub fn render_toasts(
    frame: &mut Frame<'_>,
    bounds: Rect,
    toasts: &[ToastEntry],
    theme: &Theme,
    hits: &mut HitMap,
) {
    if toasts.is_empty() || bounds.width < 26 || bounds.height < 6 {
        return;
    }
    let toast_w = 46u16.min(bounds.width.saturating_sub(4));
    let mut bottom_y = bounds.y + bounds.height.saturating_sub(2);

    for toast in toasts.iter().rev().take(4) {
        let has_actions = !toast.actions.is_empty();
        let h = if has_actions { 4u16 } else { 3u16 };
        if bottom_y < bounds.y + h + 2 {
            break;
        }
        let rect = Rect::new(
            bounds.x + bounds.width.saturating_sub(toast_w + 1),
            bottom_y - h,
            toast_w,
            h,
        );
        bottom_y -= h + 1;

        frame.render_widget(Clear, rect);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.accent))
            .style(Style::default().fg(theme.text).bg(theme.surface2));
        let inner = block.inner(rect);
        frame.render_widget(block, rect);

        let msg_w = inner.width.saturating_sub(3) as usize;
        let msg = fit_text(&toast.message, msg_w);
        let msg_cols = UnicodeWidthStr::width(msg.as_str()) as u16;
        let top_row = Rect::new(inner.x, inner.y, inner.width, 1);
        let line = Line::from(vec![
            Span::styled(msg, Style::default().fg(theme.text).bg(theme.surface2)),
            Span::styled(
                " ".repeat(inner.width.saturating_sub(msg_cols + 2) as usize),
                Style::default().bg(theme.surface2),
            ),
            Span::styled("×", Style::default().fg(theme.text3).bg(theme.surface2)),
        ]);
        frame.render_widget(Paragraph::new(line), top_row);
        if inner.width >= 2 {
            hits.push(
                Rect::new(inner.x + inner.width - 2, inner.y, 2, 1),
                HitAction::DismissToast(toast.id),
            );
        }

        if has_actions && inner.height >= 2 {
            let mut ax = inner.x;
            let ay = inner.y + 1;
            for (action_idx, act) in toast.actions.iter().enumerate() {
                let pill = format!(" [{}] {} ", action_idx + 1, act.label);
                let pw = UnicodeWidthStr::width(pill.as_str()) as u16;
                if ax + pw > inner.x + inner.width {
                    break;
                }
                let btn_rect = Rect::new(ax, ay, pw, 1);
                frame.render_widget(
                    Paragraph::new(pill).style(theme.accent_pill()),
                    btn_rect,
                );
                hits.push(
                    btn_rect,
                    HitAction::ToastAction {
                        toast_id: toast.id,
                        action_idx,
                    },
                );
                ax += pw + 1;
            }
        }
    }
}

// ───────────────────────── Language & Quick Translate Modal ─────────────────────────

#[allow(clippy::too_many_arguments)]
pub fn render_language_modal(
    frame: &mut Frame<'_>,
    bounds: Rect,
    current_lang: AppLanguage,
    selected: usize,
    quick_input: &str,
    quick_result: Option<&str>,
    translating: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::CloseModal);

    let modal = centered_rect(72, 24, bounds);
    frame.render_widget(Clear, modal);
    let block = Block::default()
        .title(format!(" 🌐 {} / {} ", t("Language"), t("Translate")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(32), Constraint::Min(24)])
        .split(inner);

    // Left: 16 languages list.
    let lang_block = Block::default()
        .title(format!(" {} (16) ", t("Interface language")))
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let lang_inner = lang_block.inner(cols[0]);
    frame.render_widget(lang_block, cols[0]);

    for (idx, &(lang, name)) in AppLanguage::OPTIONS.iter().enumerate() {
        if idx as u16 >= lang_inner.height {
            break;
        }
        let is_cur = lang == current_lang;
        let is_sel = idx == selected;
        let style = if is_sel {
            theme.accent_pill()
        } else if is_cur {
            Style::default()
                .fg(theme.link)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD)
        } else {
            theme.surface_style()
        };
        let mark = if is_cur { "●" } else { " " };
        let label = format!(" {mark} {} ({})", fit_text(name, 19), lang.code());
        let row = Rect::new(lang_inner.x, lang_inner.y + idx as u16, lang_inner.width, 1);
        frame.render_widget(Paragraph::new(label).style(style), row);
        hits.push(row, HitAction::SelectLanguage(idx));
    }

    // Right: Live Translation Controls (Subtitles / Live Chat / Comments) + Quick Translate box.
    let tr_area = Rect::new(
        cols[1].x + 1,
        cols[1].y,
        cols[1].width.saturating_sub(2),
        cols[1].height,
    );
    let s = store::settings_snapshot();
    let (_, sub_lang_name) = translate::configured_sub_target();
    let (_, chat_lang_name) = translate::configured_chat_target();
    let (_, gen_lang_name) = translate::configured_target();

    let mut ry = tr_area.y;
    let max_y = tr_area.y + tr_area.height;

    let rows: Vec<Vec<(String, bool, HitAction)>> = vec![
        vec![
            (
                format!(" Sub Tr:{} ", if s.sub_translate { "ON" } else { "OFF" }),
                s.sub_translate,
                HitAction::ToggleSubTranslate,
            ),
            (
                format!(" Bilingual:{} ", if s.sub_bilingual { "ON" } else { "OFF" }),
                s.sub_bilingual,
                HitAction::ToggleSubBilingual,
            ),
        ],
        vec![
            (
                format!(" Sub→{} ", fit_text(sub_lang_name, 10)),
                false,
                HitAction::CycleSubTranslateLang,
            ),
            (
                format!(" Eng:{} ", s.sub_translate_engine),
                false,
                HitAction::CycleSubTranslateEngine,
            ),
        ],
        vec![
            (
                format!(" Chat Bi:{} ", if s.chat_bilingual { "ON" } else { "OFF" }),
                s.chat_bilingual,
                HitAction::ToggleChatBilingual,
            ),
            (
                format!(" Chat→{} ", fit_text(chat_lang_name, 10)),
                false,
                HitAction::CycleChatTranslateLang,
            ),
        ],
        vec![
            (
                format!(" Text→{} ", fit_text(gen_lang_name, 10)),
                false,
                HitAction::CycleGeneralTranslateLang,
            ),
            (
                format!(" Eng:{} ", s.translate_engine),
                false,
                HitAction::CycleGeneralTranslateEngine,
            ),
        ],
    ];
    for row_chips in rows {
        if ry >= max_y {
            break;
        }
        let mut cx = tr_area.x;
        for (lbl, active, act) in row_chips {
            let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
            if cx + w > tr_area.x + tr_area.width {
                break;
            }
            let r = Rect::new(cx, ry, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(active)), r);
            hits.push(r, act);
            cx += w + 1;
        }
        ry += 1;
    }
    ry = (ry + 1).min(max_y);

    let mut lines = vec![
        Line::from(Span::styled(
            t("Quick translate"),
            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!(" > {quick_input}▏"),
            Style::default().fg(theme.text).bg(theme.bg),
        )),
    ];
    if translating {
        lines.push(Line::from(Span::styled(
            t("Translating…"),
            Style::default().fg(theme.link),
        )));
    } else if let Some(res) = quick_result {
        lines.push(Line::from(Span::styled(
            t("Translation:"),
            Style::default().fg(theme.members).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(res.to_string(), Style::default().fg(theme.text))));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("[↑/↓] {}  [Tab] {}  [Esc] {}", t("Language"), t("Apply"), t("Close")),
        theme.subtle(),
    )));
    if ry < max_y {
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .style(theme.surface_style()),
            Rect::new(tr_area.x, ry, tr_area.width, max_y - ry),
        );
    }
}

// ───────────────────────── Theme, Accent & Graphics Picker Modal ─────────────────────────

pub fn render_theme_modal(
    frame: &mut Frame<'_>,
    bounds: Rect,
    theme: &Theme,
    protocol: ImageProtocol,
    vim_mode: bool,
    hits: &mut HitMap,
) {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::CloseModal);

    let modal = centered_rect(64, 19, bounds);
    frame.render_widget(Clear, modal);
    let block = Block::default()
        .title(format!(" 🎨 {} & {} ", t("Theme"), t("Appearance")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let mut y = inner.y + 1;
    // 1. Theme modes: Dark / Light / OLED
    frame.render_widget(
        Paragraph::new(format!(" {}", t("Theme"))).style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(inner.x, y, inner.width, 1),
    );
    y += 1;
    let mut x = inner.x + 1;
    for (idx, &mode) in ThemeMode::ALL.iter().enumerate() {
        let active = mode == theme.mode;
        let label = format!(" {} ", t(mode.label()));
        let w = UnicodeWidthStr::width(label.as_str()) as u16;
        let rect = Rect::new(x, y, w, 1);
        frame.render_widget(
            Paragraph::new(label).style(if active { theme.accent_pill() } else { theme.chip_style(false) }),
            rect,
        );
        hits.push(rect, HitAction::SelectThemeMode(idx));
        x += w + 1;
    }

    // 2. 7 Desktop Accents
    y += 2;
    frame.render_widget(
        Paragraph::new(format!(" {} (7)", t("Accent color"))).style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(inner.x, y, inner.width, 1),
    );
    y += 1;
    x = inner.x + 1;
    for (idx, &(hex, name)) in ACCENT_PALETTE.iter().enumerate() {
        let active = hex == theme.accent_hex;
        let label = if active {
            format!("●{name} ")
        } else {
            format!(" {name} ")
        };
        let w = UnicodeWidthStr::width(label.as_str()) as u16;
        if x + w > inner.x + inner.width {
            y += 1;
            x = inner.x + 1;
        }
        let rect = Rect::new(x, y, w, 1);
        frame.render_widget(
            Paragraph::new(label).style(
                Style::default()
                    .fg(if active { theme.accent_fg } else { rgb_color(hex) })
                    .bg(if active { rgb_color(hex) } else { theme.chip })
                    .add_modifier(if active { Modifier::BOLD } else { Modifier::empty() }),
            ),
            rect,
        );
        hits.push(rect, HitAction::SelectAccent(idx));
        x += w + 1;
    }

    // 3. Terminal Image Protocol
    y += 2;
    frame.render_widget(
        Paragraph::new(format!(" {}", t("Terminal image renderer")))
            .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(inner.x, y, inner.width, 1),
    );
    y += 1;
    x = inner.x + 1;
    for (idx, &proto) in ImageProtocol::ALL.iter().enumerate() {
        let active = proto == protocol;
        let label = format!(" {} ", proto.label());
        let w = UnicodeWidthStr::width(label.as_str()) as u16;
        if x + w > inner.x + inner.width {
            y += 1;
            x = inner.x + 1;
        }
        let rect = Rect::new(x, y, w, 1);
        frame.render_widget(
            Paragraph::new(label).style(theme.chip_style(active)),
            rect,
        );
        hits.push(rect, HitAction::SelectImageProtocol(idx));
        x += w + 1;
    }

    // 4. Vim navigation toggle
    y += 2;
    if y < inner.y + inner.height {
        let vim_label = format!(
            " [{}] Vim navigation (j/k/h/l/g/G) ",
            if vim_mode { "✓" } else { " " }
        );
        let vw = UnicodeWidthStr::width(vim_label.as_str()) as u16;
        let rect = Rect::new(inner.x + 1, y, vw.min(inner.width - 2), 1);
        frame.render_widget(
            Paragraph::new(vim_label).style(theme.chip_style(vim_mode)),
            rect,
        );
        hits.push(rect, HitAction::ToggleVimMode);
    }

    if inner.height >= 2 {
        let foot = Rect::new(inner.x + 1, inner.y + inner.height - 1, inner.width - 2, 1);
        frame.render_widget(
            Paragraph::new(format!("[F2] {}  [F3] {}  [Esc] {}", t("Theme"), t("Accent color"), t("Close")))
                .style(theme.subtle()),
            foot,
        );
    }
}

// ───────────────────────── 51-Shortcut Help Modal ─────────────────────────

pub fn render_help_modal(
    frame: &mut Frame<'_>,
    bounds: Rect,
    overrides: &HashMap<String, String>,
    scroll: usize,
    theme: &Theme,
    hits: &mut HitMap,
) {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::CloseModal);

    let modal = centered_rect(76, 28, bounds);
    frame.render_widget(Clear, modal);
    let block = Block::default()
        .title(format!(" ⌨ {} ({}) ", t("Keyboard shortcuts"), shortcuts::ALL.len()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let mut lines: Vec<Line<'static>> = Vec::new();
    for &cat in Category::ALL {
        lines.push(Line::from(Span::styled(
            format!("── {} ──", t(cat.title())),
            Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
        )));
        for &action in shortcuts::ALL {
            if action.category() != cat || !is_terminal_shortcut(action) {
                continue;
            }
            let bind = shortcuts::display_for(overrides, action);
            let bind_text = if bind.is_empty() {
                t("Unassigned").to_string()
            } else {
                bind
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {:18}", bind_text),
                    Style::default().fg(theme.link).add_modifier(Modifier::BOLD),
                ),
                Span::styled(t(action.label()).to_string(), Style::default().fg(theme.text)),
            ]));
        }
        lines.push(Line::from(""));
    }

    let content_h = inner.height.saturating_sub(1);
    let content_rect = Rect::new(inner.x, inner.y, inner.width, content_h);
    let visible: Vec<Line<'static>> = lines
        .into_iter()
        .skip(scroll)
        .take(content_h as usize)
        .collect();
    frame.render_widget(Paragraph::new(visible).style(theme.surface_style()), content_rect);

    let foot = Rect::new(inner.x, inner.y + content_h, inner.width, 1);
    frame.render_widget(
        Paragraph::new(format!(
            " [↑/↓] {}  [F2] {}  [F3] {}  [F4] {}  [Esc] {}",
            t("Scroll"),
            t("Theme"),
            t("Accent color"),
            t("Language"),
            t("Close")
        ))
        .style(theme.subtle()),
        foot,
    );
}

// ───────────────────────── LAN Cast Modal with Unicode QR Code ─────────────────────────

#[allow(clippy::too_many_arguments)]
pub fn render_lan_cast_modal(
    frame: &mut Frame<'_>,
    bounds: Rect,
    addresses: &[std::net::Ipv4Addr],
    selected_ip: usize,
    active_url: Option<&str>,
    qr_text: Option<&str>,
    error: Option<&str>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::CloseModal);

    let modal_w = 78u16.min(bounds.width.saturating_sub(2));
    let modal_h = 28u16.min(bounds.height.saturating_sub(2));
    let modal = centered_rect(modal_w, modal_h, bounds);
    frame.render_widget(Clear, modal);
    let block = Block::default()
        .title(format!(" 📡 {} — QR ", t("LAN Cast")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.width < 20 || inner.height < 8 {
        return;
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(34), Constraint::Min(24)])
        .split(inner);

    // Left panel: Interface picker, Start/Stop, Copy URL, status
    let left = Rect::new(cols[0].x + 1, cols[0].y, cols[0].width.saturating_sub(2), cols[0].height);
    let mut y = left.y;
    frame.render_widget(
        Paragraph::new(t("Private LAN interface:")).style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(left.x, y, left.width, 1),
    );
    y += 1;

    if addresses.is_empty() {
        frame.render_widget(
            Paragraph::new(t("No private LAN IPv4 address found")).style(Style::default().fg(theme.error)),
            Rect::new(left.x, y, left.width, 1),
        );
        y += 2;
    } else {
        for (idx, ip) in addresses.iter().enumerate().take(5) {
            if y >= left.y + left.height.saturating_sub(6) {
                break;
            }
            let lbl = format!(" {} {} ", if idx == selected_ip { "●" } else { "○" }, ip);
            let r = Rect::new(left.x, y, left.width, 1);
            frame.render_widget(
                Paragraph::new(lbl).style(theme.chip_style(idx == selected_ip)),
                r,
            );
            hits.push(r, HitAction::LanCastSelectIp(idx));
            y += 1;
        }
        y += 1;
    }

    if y < left.y + left.height {
        let toggle_lbl = if active_url.is_some() {
            format!(" ⏹ {} ", t("Stop Cast"))
        } else {
            format!(" ▶ {} ", t("Start LAN Cast"))
        };
        let tw = (UnicodeWidthStr::width(toggle_lbl.as_str()) as u16).min(left.width);
        let tr = Rect::new(left.x, y, tw, 1);
        frame.render_widget(Paragraph::new(toggle_lbl).style(theme.accent_pill()), tr);
        hits.push(tr, HitAction::LanCastToggle);
        y += 2;
    }

    if let Some(url) = active_url
        && y + 3 <= left.y + left.height
    {
        frame.render_widget(
            Paragraph::new(url.to_string())
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(theme.link)),
            Rect::new(left.x, y, left.width, 2),
        );
        y += 2;
        let copy_lbl = format!(" 📋 {} ", t("Copy URL"));
        let cw = (UnicodeWidthStr::width(copy_lbl.as_str()) as u16).min(left.width);
        let cr = Rect::new(left.x, y, cw, 1);
        frame.render_widget(Paragraph::new(copy_lbl).style(theme.chip_style(false)), cr);
        hits.push(cr, HitAction::LanCastCopyUrl);
        y += 2;
    }

    if let Some(err) = error
        && y < left.y + left.height
    {
        frame.render_widget(
            Paragraph::new(fit_text(err, left.width as usize)).style(Style::default().fg(theme.error)),
            Rect::new(left.x, y, left.width, 1),
        );
    } else if y < left.y + left.height {
        frame.render_widget(
            Paragraph::new(t("Scan QR on phone to send YouTube links directly to StreamTube."))
                .wrap(Wrap { trim: true })
                .style(theme.muted()),
            Rect::new(left.x, y, left.width, (left.y + left.height).saturating_sub(y)),
        );
    }

    // Right panel: Scannable Unicode Half-Block QR Code
    let qr_block = Block::default()
        .title(" QR ")
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let qr_inner = qr_block.inner(cols[1]);
    frame.render_widget(qr_block, cols[1]);

    if let Some(qr) = qr_text {
        let lines: Vec<Line<'_>> = qr
            .lines()
            .take(qr_inner.height as usize)
            .map(|l| Line::from(Span::styled(l.to_string(), Style::default().fg(theme.text))))
            .collect();
        frame.render_widget(Paragraph::new(lines), qr_inner);
    } else {
        frame.render_widget(
            Paragraph::new(t("Press [Enter] or click Start to generate a private LAN QR code."))
                .wrap(Wrap { trim: true })
                .style(theme.muted()),
            qr_inner,
        );
    }
}

