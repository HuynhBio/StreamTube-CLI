//! Offline Video Library page (`Route::Offline`) with Disk Storage Dashboard.
//!
//! Features:
//! - Automatic network offline banner (`offline::is_network_offline()`) + manual Recheck
//! - Disk storage management dashboard with BOTH:
//!   - **Stacked Horizontal Bar Chart** (Offline / Other Used / Free + Warn/Lock markers)
//!   - **Unicode Donut / Ring Chart** (`render_storage_donut`) with center usage `%`
//! - Live warning (`offline_warn_percent`) & save-lock (`offline_lock_percent`) indicators
//!   and direct `[-/+]` threshold controls, quality preset switcher, and TUI folder picker
//! - Searchable offline library list (Ready, Downloading, Queued, Failed) with Play,
//!   Cancel, Delete, and Clear All actions.
use crate::core::i18n::t;
use crate::core::offline::{self, OfflineItem, OfflineStatus, StorageStats};
use crate::core::store;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

/// Interactive actions emitted by [`render_offline_page`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfflineAction {
    ToggleEnabled,
    CycleQuality,
    StepWarnPercent(i8),
    StepLockPercent(i8),
    PickOfflineDir,
    RecheckNetwork,
    FocusFilter,
    ClearFilter,
    ClearAll,
    SelectItem(usize),
    PlayItem(u64),
    CancelItem(u64),
    DeleteItem(u64),
}

/// Per-tab UI state for `Route::Offline`.
#[derive(Clone, Debug, Default)]
pub struct OfflineState {
    pub filter_query: String,
    pub filter_focused: bool,
    pub selected: usize,
    pub scroll: usize,
}

impl OfflineState {
    pub fn visible_items(&self, all: &[OfflineItem]) -> Vec<OfflineItem> {
        let q = self.filter_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return all.to_vec();
        }
        all.iter()
            .filter(|it| {
                it.video.title.to_ascii_lowercase().contains(&q)
                    || it.video.channel_name.to_ascii_lowercase().contains(&q)
                    || it.video.id.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }
}

/// Renders a 7-row Unicode Donut/Ring chart showing Offline vs Other Used vs Free disk share.
pub fn render_storage_donut(stats: StorageStats, theme: &Theme) -> Vec<Line<'static>> {
    // 7 rows x 15 cols aspect-corrected circle (terminal cells are ~2x taller than wide).
    const ROWS: i32 = 7;
    const COLS: i32 = 15;
    let cx = 7.0f64;
    let cy = 3.0f64;

    let total = stats.disk_total_bytes.max(1) as f64;
    let offline_frac = (stats.offline_bytes as f64 / total).clamp(0.0, 1.0);
    let other_frac = (stats.disk_other_used_bytes as f64 / total).clamp(0.0, 1.0 - offline_frac);
    let used_pct = stats.used_percent().round() as u32;
    let center_txt = format!("{used_pct:>3}%");

    let mut lines = Vec::with_capacity(ROWS as usize);
    for r in 0..ROWS {
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(COLS as usize);
        for c in 0..COLS {
            // Center label at row 3, cols 5..9
            if r == 3 && (5..=8).contains(&c) {
                let ch = center_txt.chars().nth((c - 5) as usize).unwrap_or(' ');
                spans.push(Span::styled(
                    ch.to_string(),
                    Style::default()
                        .fg(theme.text)
                        .add_modifier(Modifier::BOLD),
                ));
                continue;
            }
            let dx = (c as f64 - cx) / 2.0; // aspect correction
            let dy = r as f64 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if (1.9..=3.35).contains(&dist) {
                // Angle clockwise from 12 o'clock in [0, 1)
                let angle = (dx.atan2(-dy).rem_euclid(std::f64::consts::TAU)) / std::f64::consts::TAU;
                let (ch, col) = if angle < offline_frac {
                    ("●", theme.accent)
                } else if angle < offline_frac + other_frac {
                    ("◉", theme.warning)
                } else {
                    ("○", theme.members)
                };
                spans.push(Span::styled(ch, Style::default().fg(col)));
            } else {
                spans.push(Span::raw(" "));
            }
        }
        lines.push(Line::from(spans));
    }
    lines
}

/// Renders a stacked horizontal bar chart with Warn & Lock threshold markers.
pub fn render_storage_bar(
    stats: StorageStats,
    warn_pct: u8,
    lock_pct: u8,
    width: usize,
    theme: &Theme,
) -> Line<'static> {
    if width < 6 {
        return Line::from("");
    }
    let total = stats.disk_total_bytes.max(1) as f64;
    let off_cols = ((stats.offline_bytes as f64 / total) * width as f64).round() as usize;
    let other_cols = ((stats.disk_other_used_bytes as f64 / total) * width as f64).round() as usize;
    let warn_col = (warn_pct > 0).then(|| ((warn_pct as f64 / 100.0) * (width - 1) as f64).round() as usize);
    let lock_col = (lock_pct > 0).then(|| ((lock_pct as f64 / 100.0) * (width - 1) as f64).round() as usize);

    let mut spans = Vec::with_capacity(width);
    for col in 0..width {
        if lock_col == Some(col) {
            spans.push(Span::styled(
                "┃",
                Style::default()
                    .fg(theme.error)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if warn_col == Some(col) {
            spans.push(Span::styled(
                "│",
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if col < off_cols {
            spans.push(Span::styled("█", Style::default().fg(theme.accent)));
        } else if col < off_cols + other_cols {
            spans.push(Span::styled("▓", Style::default().fg(theme.warning)));
        } else {
            spans.push(Span::styled("░", Style::default().fg(theme.members)));
        }
    }
    Line::from(spans)
}

/// Renders the complete Offline Video Library page and returns visible item rows.
#[allow(clippy::too_many_arguments)]
pub fn render_offline_page(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &OfflineState,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 30 || area.height < 12 {
        return 1;
    }

    let stats = offline::storage_stats();
    let settings = store::settings_snapshot();
    let net_offline = offline::is_network_offline();
    let is_locked = stats.is_disk_locked(settings.offline_lock_percent);
    let is_warn = !is_locked && stats.is_disk_nearly_full(settings.offline_warn_percent);

    let banner_h = if net_offline || is_locked || is_warn {
        1u16
    } else {
        0u16
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(banner_h),
            Constraint::Length(10), // Disk Storage Bar + Donut Dashboard
            Constraint::Length(2),  // Search / filter & actions bar
            Constraint::Min(4),     // Offline videos list
        ])
        .split(area);

    // 1. Optional Offline / Warning / Save-Lock Alert Banner
    if banner_h > 0 {
        let (msg, bg, fg) = if is_locked {
            (
                format!(
                    " 🔒 {} ({:.1}% ≥ {}%) — {}",
                    t("Offline saving locked: drive threshold reached"),
                    stats.used_percent(),
                    settings.offline_lock_percent,
                    t("Delete videos or raise lock %")
                ),
                theme.error,
                theme.accent_fg,
            )
        } else if is_warn {
            (
                format!(
                    " ⚠ {} ({:.1}% ≥ {}%)",
                    t("Storage drive nearly full"),
                    stats.used_percent(),
                    settings.offline_warn_percent
                ),
                theme.warning,
                theme.bg,
            )
        } else {
            (
                format!(
                    " ✈ {} — {}",
                    t("Offline mode active (no internet connection)"),
                    t("Playing saved offline videos")
                ),
                theme.link,
                theme.accent_fg,
            )
        };
        frame.render_widget(
            Paragraph::new(fit_text(&msg, chunks[0].width as usize)).style(
                Style::default()
                    .fg(fg)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            chunks[0],
        );
    }

    // 2. Storage Dashboard (Donut Ring on left + Bar chart & thresholds on right)
    render_storage_dashboard(frame, chunks[1], stats, theme, hits);

    // 3. Filter & Controls Row
    render_offline_toolbar(frame, chunks[2], state, net_offline, theme, hits);

    // 4. Offline Items List
    let all_items = offline::items().lock().clone();
    let visible = state.visible_items(&all_items);
    render_offline_list(frame, chunks[3], state, &visible, theme, hits)
}

fn render_storage_dashboard(
    frame: &mut Frame<'_>,
    area: Rect,
    stats: StorageStats,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let settings = store::settings_snapshot();
    let block = Block::default()
        .title(format!(
            " 💾 {} — {} ",
            t("Offline Storage"),
            fit_text(&offline::offline_dir().to_string_lossy(), 36)
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 24 || inner.height < 6 {
        return;
    }

    let show_donut = inner.width >= 56;
    let (donut_area, info_area) = if show_donut {
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(17), Constraint::Min(24)])
            .split(inner);
        (Some(split[0]), split[1])
    } else {
        (None, inner)
    };

    if let Some(da) = donut_area {
        let donut = render_storage_donut(stats, theme);
        frame.render_widget(Paragraph::new(donut), Rect::new(da.x + 1, da.y, 15, da.height.min(7)));
    }

    // Right side: Bar chart + legend + interactive controls
    let bar_w = info_area.width.saturating_sub(2) as usize;
    let bar = render_storage_bar(
        stats,
        settings.offline_warn_percent,
        settings.offline_lock_percent,
        bar_w,
        theme,
    );
    frame.render_widget(
        Paragraph::new(bar),
        Rect::new(info_area.x, info_area.y, info_area.width, 1),
    );

    let legend = Line::from(vec![
        Span::styled("█ Offline: ", Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(
                "{} ({})  ",
                offline::format_bytes(stats.offline_bytes),
                offline::format_pct(stats.offline_bytes, stats.disk_total_bytes)
            ),
            Style::default().fg(theme.text),
        ),
        Span::styled("▓ Other: ", Style::default().fg(theme.warning)),
        Span::styled(
            format!("{}  ", offline::format_gb(stats.disk_other_used_bytes)),
            theme.muted(),
        ),
        Span::styled("░ Free: ", Style::default().fg(theme.members)),
        Span::styled(
            format!(
                "{} / {}",
                offline::format_gb(stats.disk_free_bytes),
                offline::format_gb(stats.disk_total_bytes)
            ),
            Style::default().fg(theme.text),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(legend),
        Rect::new(info_area.x, info_area.y + 1, info_area.width, 1),
    );

    // Interactive threshold & quality chips on rows +3 and +5
    if info_area.height >= 5 {
        let mut x = info_area.x;
        let y3 = info_area.y + 3;
        for (lbl, active, act) in [
            (
                format!(" Offline: {} ", if settings.offline_enabled { "ON" } else { "OFF" }),
                settings.offline_enabled,
                OfflineAction::ToggleEnabled,
            ),
            (
                format!(" Quality: {} ", offline::quality_label(&settings.offline_quality)),
                false,
                OfflineAction::CycleQuality,
            ),
            (
                format!(" 📁 {} ", t("Change folder")),
                false,
                OfflineAction::PickOfflineDir,
            ),
        ] {
            let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
            if x + w > info_area.x + info_area.width {
                break;
            }
            let r = Rect::new(x, y3, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(active)), r);
            hits.push(r, HitAction::Offline(act));
            x += w + 1;
        }
    }

    if info_area.height >= 6 {
        let mut x = info_area.x;
        let y5 = info_area.y + 5;
        let warn_lbl = if settings.offline_warn_percent == 0 {
            "Warn: OFF".into()
        } else {
            format!("Warn: {}%", settings.offline_warn_percent)
        };
        let lock_lbl = if settings.offline_lock_percent == 0 {
            "Lock: OFF".into()
        } else {
            format!("Lock: {}%", settings.offline_lock_percent)
        };
        for (lbl, act) in [
            (format!(" ⚠ {warn_lbl} "), OfflineAction::StepWarnPercent(5)),
            (" - ".into(), OfflineAction::StepWarnPercent(-5)),
            (" + ".into(), OfflineAction::StepWarnPercent(5)),
            (format!(" 🔒 {lock_lbl} "), OfflineAction::StepLockPercent(5)),
            (" - ".into(), OfflineAction::StepLockPercent(-5)),
            (" + ".into(), OfflineAction::StepLockPercent(5)),
        ] {
            let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
            if x + w > info_area.x + info_area.width {
                break;
            }
            let r = Rect::new(x, y5, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
            hits.push(r, HitAction::Offline(act));
            x += w + 1;
        }
    }
}

fn render_offline_toolbar(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &OfflineState,
    net_offline: bool,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let mut rx = area.x + area.width;
    for (lbl, act) in [
        (format!(" 🧹 {} ", t("Clear all")), OfflineAction::ClearAll),
        (
            format!(
                " {} {} ",
                if net_offline { "✈" } else { "🌐" },
                t("Check network")
            ),
            OfflineAction::RecheckNetwork,
        ),
    ] {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if rx < area.x + w + 16 {
            break;
        }
        rx -= w;
        let r = Rect::new(rx, area.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
        hits.push(r, HitAction::Offline(act));
        rx = rx.saturating_sub(1);
    }

    let fw = rx.saturating_sub(area.x);
    let txt = if state.filter_focused {
        format!(" 🔍 {}▏", state.filter_query)
    } else if state.filter_query.is_empty() {
        format!(" 🔍 {} ([f])", t("Filter offline videos…"))
    } else {
        format!(" 🔍 {} [×]", state.filter_query)
    };
    let fr = Rect::new(area.x, area.y, fw, 1);
    frame.render_widget(
        Paragraph::new(fit_text(&txt, fw as usize)).style(if state.filter_focused {
            Style::default().fg(theme.text).bg(theme.bg)
        } else {
            theme.muted()
        }),
        fr,
    );
    hits.push(
        fr,
        HitAction::Offline(if !state.filter_focused && !state.filter_query.is_empty() {
            OfflineAction::ClearFilter
        } else {
            OfflineAction::FocusFilter
        }),
    );
}

fn render_offline_list(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &OfflineState,
    items: &[OfflineItem],
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let block = Block::default()
        .title(format!(" {} ({}) ", t("Saved offline videos"), items.len()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(format!(
                "  {}",
                t("No offline videos saved yet. Right-click any video card → Save offline.")
            ))
            .style(theme.muted()),
            inner,
        );
        return 1;
    }

    let row_h = 2u16;
    let vis = (inner.height / row_h).max(1) as usize;
    for (idx, it) in items.iter().enumerate().skip(state.scroll).take(vis) {
        let y = inner.y + ((idx - state.scroll) as u16) * row_h;
        let is_sel = idx == state.selected;
        let bg = if is_sel { theme.hover } else { theme.surface };

        let (badge, col) = match &it.status {
            OfflineStatus::Ready(_) => ("READY ", theme.members),
            OfflineStatus::Downloading => ("SAVING", theme.link),
            OfflineStatus::Queued => ("QUEUED", theme.text3),
            OfflineStatus::Failed(_) => ("FAILED", theme.error),
            OfflineStatus::Cancelled => ("CANCEL", theme.warning),
        };

        let mut rx = inner.x + inner.width;
        let btns: Vec<(&str, OfflineAction)> = match &it.status {
            OfflineStatus::Ready(_) => vec![
                (" 🗑 ", OfflineAction::DeleteItem(it.id)),
                (" ▶ Play ", OfflineAction::PlayItem(it.id)),
            ],
            OfflineStatus::Downloading | OfflineStatus::Queued => {
                vec![(" ✕ Cancel ", OfflineAction::CancelItem(it.id))]
            }
            _ => vec![(" × ", OfflineAction::DeleteItem(it.id))],
        };
        for (lbl, act) in btns {
            let w = UnicodeWidthStr::width(lbl) as u16;
            if rx < inner.x + w + 18 {
                break;
            }
            rx -= w;
            let r = Rect::new(rx, y, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
            hits.push(r, HitAction::Offline(act));
            rx = rx.saturating_sub(1);
        }

        let tw = rx.saturating_sub(inner.x);
        let qtag = offline::quality_short_label(&it.quality);
        let size_s = if it.size_bytes > 0 {
            offline::format_bytes(it.size_bytes)
        } else {
            String::new()
        };
        let r0 = Rect::new(inner.x, y, tw, 1);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    format!(" [{badge}] "),
                    Style::default().fg(col).bg(bg).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    fit_text(&it.video.title, tw.saturating_sub(24) as usize),
                    Style::default().fg(theme.text).bg(bg).add_modifier(if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
                ),
                Span::styled(
                    format!("  [{qtag}] {size_s}"),
                    Style::default().fg(theme.text3).bg(bg),
                ),
            ]))
            .style(Style::default().bg(bg)),
            r0,
        );
        hits.push(r0, HitAction::Offline(OfflineAction::SelectItem(idx)));

        let r1 = Rect::new(inner.x, y + 1, inner.width, 1);
        let sub = match &it.status {
            OfflineStatus::Downloading => {
                let bar = crate::cli::output::format_progress_bar(it.progress, 20);
                let pct = (it.progress.clamp(0.0, 1.0) * 100.0).round() as u32;
                format!("  {bar} {pct:>3}%  {}", it.detail)
            }
            OfflineStatus::Failed(e) => format!("  ⚠ {e}"),
            _ => format!(
                "  {} • {}",
                it.video.channel_name,
                it.video.duration_text.as_deref().unwrap_or("")
            ),
        };
        frame.render_widget(
            Paragraph::new(fit_text(&sub, inner.width as usize))
                .style(Style::default().fg(theme.text2).bg(bg)),
            r1,
        );
    }

    vis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_storage_donut_and_stacked_bar_with_thresholds() {
        let theme = Theme::from_settings(&store::settings_snapshot());
        let stats = StorageStats {
            offline_bytes: 20 * 1024 * 1024 * 1024,
            disk_other_used_bytes: 60 * 1024 * 1024 * 1024,
            disk_free_bytes: 20 * 1024 * 1024 * 1024,
            disk_total_bytes: 100 * 1024 * 1024 * 1024,
        };
        let donut = render_storage_donut(stats, &theme);
        assert_eq!(donut.len(), 7);
        let donut_text: String = donut.iter().map(|l| l.to_string()).collect();
        assert!(donut_text.contains("80%"));

        let bar = render_storage_bar(stats, 80, 95, 40, &theme);
        let bar_str = bar.to_string();
        assert!(bar_str.contains('█'));
        assert!(bar_str.contains('▓'));
        assert!(bar_str.contains('│'));
        assert!(bar_str.contains('┃'));
    }
}

