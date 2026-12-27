//! Main TUI shell chrome: responsive top bar, search suggestions dropdown,
//! multi-tab bar, adaptive sidebar (expanded / collapsed rail / drawer overlay),
//! and bottom status/shortcut bar.
use super::{HitAction, HitMap, render_scrim};
use crate::core::feed::ChannelStatus;
use crate::core::i18n::t;
use crate::core::route::Route;
use crate::core::store::{FavoriteChannel, Subscription};
use crate::tui::image_pool::ImageProtocol;
use crate::tui::theme::{Theme, fit_text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use std::collections::HashMap;
use unicode_width::UnicodeWidthStr;

/// Adaptive sidebar presentation modes matching Desktop's responsive breakpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarMode {
    /// Wide terminal (`>= 110` cols): full sidebar with labels, pinned channels, subscriptions.
    Expanded,
    /// Medium terminal (`80..110` cols): compact icon rail with hover/focus tooltip.
    CollapsedRail,
    /// Narrow terminal (`< 80` cols) or user-hidden: sidebar hidden unless drawer is open.
    Hidden,
}

impl SidebarMode {
    /// Sidebar is hidden by default on terminals so content gets 100% width;
    /// press `Ctrl+B` to toggle it on demand.
    pub fn for_width(cols: u16, user_expanded: bool) -> Self {
        if !user_expanded || cols < 80 {
            Self::Hidden
        } else if cols < 105 {
            Self::CollapsedRail
        } else {
            Self::Expanded
        }
    }

    pub fn width(self) -> u16 {
        match self {
            Self::Expanded => 24,
            Self::CollapsedRail => 7,
            Self::Hidden => 0,
        }
    }
}

/// View model for rendering the 1-row minimal terminal header bar per `stube_antigravity_spec.md`.
pub struct TopBarView<'a> {
    pub active_page_num: u8,
    pub route_title: &'a str,
    pub search_query: &'a str,
    pub search_focused: bool,
    pub incognito_global: bool,
    pub incognito_tab: bool,
    pub loading: bool,
    pub active_downloads: usize,
    pub offline: bool,
    pub video_mode_label: &'a str,
    pub profile_name: &'a str,
}

/// Renders the minimal 1-row terminal header bar:
/// `[s]` sidebar toggle | `[1]Explore [2]Playing [3]Shorts [4]Offline [5]Settings` | inline `/` search | `[v:<Mode>] [Online/Offline] [Profile]`.
pub fn render_top_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &TopBarView<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) -> Rect {
    if area.height == 0 || area.width == 0 {
        return Rect::default();
    }
    let incog = view.incognito_global || view.incognito_tab;
    let bar_bg = if incog { theme.surface2 } else { theme.surface };
    let bar_style = Style::default().fg(theme.text).bg(bar_bg);
    frame.render_widget(Block::default().style(bar_style), area);

    let y = area.y;
    let compact = area.width < 110;

    // ── Right badges: [🕵] [⬇ N] [v:<Mode>] [Online/Offline] [👤 Profile] ──
    let mut right_items: Vec<(String, Style, Option<HitAction>)> = Vec::new();
    if incog {
        right_items.push((
            " [🕵]".into(),
            Style::default()
                .fg(theme.incognito)
                .bg(bar_bg)
                .add_modifier(Modifier::BOLD),
            Some(HitAction::ToggleIncognito),
        ));
    }
    if view.active_downloads > 0 {
        right_items.push((
            format!(" [⬇{}]", view.active_downloads),
            Style::default().fg(theme.link).bg(bar_bg),
            None,
        ));
    }
    right_items.push((
        format!(" [v:{}]", view.video_mode_label),
        Style::default().fg(theme.link).bg(bar_bg),
        None,
    ));
    if view.offline {
        right_items.push((
            " Offline".into(),
            Style::default()
                .fg(theme.error)
                .bg(bar_bg)
                .add_modifier(Modifier::BOLD),
            None,
        ));
    } else if !compact {
        right_items.push((
            " Online".into(),
            Style::default().fg(theme.offline_badge).bg(bar_bg),
            None,
        ));
    }
    if !compact && !view.profile_name.is_empty() {
        right_items.push((
            format!(" 👤{} ", fit_text(view.profile_name, 10)),
            Style::default().fg(theme.text2).bg(bar_bg),
            None,
        ));
    } else {
        right_items.push((
            " ".into(),
            Style::default().fg(theme.text2).bg(bar_bg),
            None,
        ));
    }

    let mut rx = area.x + area.width;
    for (label, style, action) in right_items.into_iter().rev() {
        let w = UnicodeWidthStr::width(label.as_str()) as u16;
        if rx < area.x + w {
            break;
        }
        rx -= w;
        let rect = Rect::new(rx, y, w, 1);
        frame.render_widget(Paragraph::new(label).style(style), rect);
        if let Some(act) = action {
            hits.push(rect, act);
        }
    }
    let right_edge = rx;

    // ── Left: [s] sidebar toggle + [1]..[5] quick tabs ──
    let mut x = area.x;
    let s_lbl = " [s] ";
    let sw = UnicodeWidthStr::width(s_lbl) as u16;
    if x + sw <= right_edge {
        let s_rect = Rect::new(x, y, sw, 1);
        frame.render_widget(
            Paragraph::new(s_lbl).style(
                Style::default()
                    .fg(if incog { theme.incognito } else { theme.accent })
                    .bg(bar_bg)
                    .add_modifier(Modifier::BOLD),
            ),
            s_rect,
        );
        hits.push(s_rect, HitAction::ToggleSidebar);
        x += sw;
    }

    let tabs: [(u8, &str, &str, Route); 5] = [
        (1, "1:Explore", "1", Route::Home),
        (2, "2:Playing", "2", Route::Home),
        (3, "3:Shorts", "3", Route::Shorts(None)),
        (4, "4:Offline", "4", Route::Offline),
        (5, "5:Settings", "5", Route::Settings),
    ];
    for (num, long_lbl, short_lbl, route) in tabs {
        let is_act = view.active_page_num == num;
        let text = if compact {
            format!("[{short_lbl}]")
        } else {
            format!(" {long_lbl} ")
        };
        let w = UnicodeWidthStr::width(text.as_str()) as u16;
        if x + w > right_edge {
            break;
        }
        let style = if is_act {
            Style::default()
                .fg(theme.accent_fg)
                .bg(if incog { theme.incognito } else { theme.accent })
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text2).bg(bar_bg)
        };
        let rect = Rect::new(x, y, w, 1);
        frame.render_widget(Paragraph::new(text).style(style), rect);
        if num != 2 {
            hits.push(rect, HitAction::SidebarRoute(route));
        }
        x += w;
    }

    if view.loading && x + 2 <= right_edge {
        frame.render_widget(
            Paragraph::new(" ◌").style(Style::default().fg(theme.link).bg(bar_bg)),
            Rect::new(x, y, 2, 1),
        );
        x += 2;
    }

    // ── Center/Remaining: Compact inline search prompt ──
    let avail_search = right_edge.saturating_sub(x + 1);
    if avail_search < 8 {
        return Rect::new(area.x, y, area.width, 1);
    }
    let search_rect = Rect::new(x + 1, y, avail_search, 1);
    let search_bg = if view.search_focused {
        theme.surface2
    } else {
        bar_bg
    };
    let inner_cols = search_rect.width.saturating_sub(3) as usize;
    let (prefix, text, style) = if view.search_focused {
        (
            "/ ",
            fit_text(&format!("{}▏", view.search_query), inner_cols),
            Style::default()
                .fg(theme.text)
                .bg(search_bg)
                .add_modifier(Modifier::BOLD),
        )
    } else if !view.search_query.is_empty() {
        (
            "/ ",
            fit_text(view.search_query, inner_cols),
            Style::default().fg(theme.text2).bg(search_bg),
        )
    } else {
        (
            "/ ",
            fit_text(view.route_title, inner_cols),
            Style::default().fg(theme.text3).bg(search_bg),
        )
    };
    let line = Line::from(vec![
        Span::styled(
            prefix,
            Style::default()
                .fg(if view.search_focused { theme.accent } else { theme.text3 })
                .bg(search_bg),
        ),
        Span::styled(text, style),
    ]);
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(search_bg)),
        search_rect,
    );
    hits.push(search_rect, HitAction::FocusSearch);

    search_rect
}

/// Entry inside the live search suggestions dropdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSuggestion {
    pub text: String,
    pub from_history: bool,
}

/// Renders the live search suggestions popup directly beneath `search_rect`.
pub fn render_search_suggestions(
    frame: &mut Frame<'_>,
    search_rect: Rect,
    bounds: Rect,
    suggestions: &[SearchSuggestion],
    selected: Option<usize>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if suggestions.is_empty() || search_rect.width < 12 {
        return;
    }
    let max_rows = suggestions.len().min(10) as u16;
    let popup_h = (max_rows + 2).min(bounds.height.saturating_sub(search_rect.y + 1));
    if popup_h < 3 {
        return;
    }
    let popup_rect = Rect::new(
        search_rect.x,
        search_rect.y + 1,
        search_rect.width.min(bounds.width.saturating_sub(search_rect.x)),
        popup_h,
    );

    frame.render_widget(Clear, popup_rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(popup_rect);
    frame.render_widget(block, popup_rect);

    for (idx, item) in suggestions.iter().take(inner.height as usize).enumerate() {
        let is_sel = selected == Some(idx);
        let row_rect = Rect::new(inner.x, inner.y + idx as u16, inner.width, 1);
        let style = if is_sel {
            Style::default()
                .fg(theme.text)
                .bg(theme.hover)
                .add_modifier(Modifier::BOLD)
        } else {
            theme.surface_style()
        };
        let icon = if item.from_history { "🕒 " } else { "🔍 " };
        let text = fit_text(&item.text, inner.width.saturating_sub(4) as usize);
        let line = Line::from(vec![
            Span::styled(
                icon,
                Style::default()
                    .fg(if item.from_history { theme.link } else { theme.text2 })
                    .bg(style.bg.unwrap_or(theme.surface)),
            ),
            Span::styled(text, style),
        ]);
        frame.render_widget(Paragraph::new(line).style(style), row_rect);
        hits.push(row_rect, HitAction::PickSuggestion(idx));
    }
}

/// Summary info for rendering one tab pill in the multi-tab bar.
pub struct TabDisplay<'a> {
    pub title: &'a str,
    pub icon: &'a str,
    pub active: bool,
    pub pinned: bool,
    pub incognito: bool,
    pub playing: bool,
}

/// Renders the multi-tab bar with pinned tabs, incognito purple styling, close `[×]`,
/// and `[+]` new tab button.
pub fn render_tab_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    tabs: &[TabDisplay<'_>],
    theme: &Theme,
    hits: &mut HitMap,
) {
    frame.render_widget(Block::default().style(theme.surface_style()), area);
    if area.width < 6 || area.height == 0 {
        return;
    }

    let can_close = tabs.len() > 1;
    let avail = area.width.saturating_sub(4);
    let max_tab_w = (avail / (tabs.len().max(1) as u16)).clamp(12, 26);

    let mut x = area.x;
    for (idx, tab) in tabs.iter().enumerate() {
        let prefix = if tab.pinned {
            "📌"
        } else if tab.incognito {
            "🕵"
        } else if tab.playing {
            "▶"
        } else {
            tab.icon
        };
        let show_close = can_close && !tab.pinned;
        let tab_w = if tab.pinned {
            8u16.min(max_tab_w)
        } else {
            max_tab_w
        };
        if x + tab_w > area.x + avail {
            break;
        }
        let style = theme.tab_style(tab.active, tab.incognito);
        let indicator = if tab.active { "▎" } else { " " };
        let label_budget = tab_w.saturating_sub(if show_close { 6 } else { 4 }) as usize;
        let title = if tab.pinned {
            String::new()
        } else {
            fit_text(tab.title, label_budget)
        };
        let rect = Rect::new(x, area.y, tab_w, 1);

        let mut spans = vec![
            Span::styled(
                indicator,
                Style::default()
                    .fg(if tab.incognito {
                        theme.incognito
                    } else {
                        theme.accent
                    })
                    .bg(style.bg.unwrap_or(theme.surface)),
            ),
            Span::styled(format!("{prefix} "), style),
            Span::styled(title, style),
        ];
        if show_close {
            let used: usize = spans
                .iter()
                .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
                .sum();
            let pad = (tab_w as usize).saturating_sub(used + 2);
            if pad > 0 {
                spans.push(Span::styled(" ".repeat(pad), style));
            }
            spans.push(Span::styled("× ", style));
        }

        frame.render_widget(Paragraph::new(Line::from(spans)).style(style), rect);
        hits.push(rect, HitAction::SelectTab(idx));
        if show_close && tab_w >= 3 {
            let close_rect = Rect::new(rect.x + rect.width - 2, rect.y, 2, 1);
            hits.push(close_rect, HitAction::CloseTab(idx));
        }
        x += tab_w + 1;
    }

    if x + 3 <= area.x + area.width {
        let plus_rect = Rect::new(x, area.y, 3, 1);
        frame.render_widget(
            Paragraph::new(" + ").style(Style::default().fg(theme.text).bg(theme.chip)),
            plus_rect,
        );
        hits.push(plus_rect, HitAction::NewTab);
    }
}

/// Primary sidebar navigation entries.
pub fn primary_sidebar_items() -> Vec<(&'static str, &'static str, Route)> {
    vec![
        ("🏠", "Home", Route::Home),
        ("⚡", "Shorts", Route::Shorts(None)),
        ("📺", "Subscriptions", Route::Subscriptions),
        ("👤", "You", Route::Library),
        ("🕒", "History", Route::History),
        ("💾", "Offline videos", Route::Offline),
        ("⬇", "Downloads", Route::Downloads),
        ("⚙", "Settings", Route::Settings),
    ]
}

/// View model for rendering the left sidebar (expanded, rail, or slide-over drawer).
pub struct SidebarView<'a> {
    pub mode: SidebarMode,
    pub active_route: &'a Route,
    pub focused: bool,
    pub selected_index: usize,
    pub favorite_channels: &'a [FavoriteChannel],
    pub subscriptions: &'a [Subscription],
    pub channel_statuses: &'a HashMap<String, ChannelStatus>,
    pub active_downloads: usize,
    pub incognito: bool,
}

/// Renders the sidebar into `area` (either docked or inside a drawer overlay).
pub fn render_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &SidebarView<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(theme.border_style(view.focused, view.incognito))
        .style(theme.surface_style());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let items = primary_sidebar_items();
    let rail = matches!(view.mode, SidebarMode::CollapsedRail);
    let mut y = inner.y;

    for (idx, (icon, label_key, route)) in items.iter().enumerate() {
        if y >= inner.y + inner.height {
            break;
        }
        let is_active = std::mem::discriminant(view.active_route) == std::mem::discriminant(route);
        let is_focused_item = view.focused && view.selected_index == idx;
        let style = if is_focused_item {
            Style::default()
                .fg(theme.accent_fg)
                .bg(if view.incognito { theme.incognito } else { theme.accent })
                .add_modifier(Modifier::BOLD)
        } else if is_active {
            Style::default()
                .fg(theme.text)
                .bg(theme.hover)
                .add_modifier(Modifier::BOLD)
        } else {
            theme.surface_style()
        };

        let row_rect = Rect::new(inner.x, y, inner.width, 1);
        let text = if rail {
            format!(" {icon} ")
        } else {
            let mut title = t(label_key).to_string();
            if matches!(route, Route::Downloads) && view.active_downloads > 0 {
                title.push_str(&format!(" ({})", view.active_downloads));
            }
            format!(" {icon} {}", fit_text(&title, inner.width.saturating_sub(4) as usize))
        };
        frame.render_widget(Paragraph::new(text).style(style), row_rect);
        hits.push(row_rect, HitAction::SidebarRoute(route.clone()));
        y += 1;
    }

    // Rail mode tooltip at bottom of sidebar when focused.
    if rail {
        if let Some((_, label_key, _)) = items.get(view.selected_index)
            && inner.height > items.len() as u16 + 1
        {
            let tip_rect = Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1);
            let short = fit_text(t(label_key), inner.width as usize);
            frame.render_widget(
                Paragraph::new(short).style(Style::default().fg(theme.accent).bg(theme.surface)),
                tip_rect,
            );
        }
        return;
    }

    // Pinned Favorite Channels section (expanded & drawer modes).
    if !view.favorite_channels.is_empty() && y + 2 < inner.y + inner.height {
        y += 1;
        let header = format!(
            " ── {} ──",
            fit_text(t("Pinned channels"), inner.width.saturating_sub(7) as usize)
        );
        frame.render_widget(
            Paragraph::new(header).style(Style::default().fg(theme.text3).bg(theme.surface)),
            Rect::new(inner.x, y, inner.width, 1),
        );
        y += 1;

        for fav in view.favorite_channels.iter().take(6) {
            if y >= inner.y + inner.height {
                break;
            }
            let st = view.channel_statuses.get(&fav.channel_id);
            let badge = if st.is_some_and(|s| s.live_video_id.is_some()) {
                ("🔴", theme.live)
            } else if st.is_some_and(|s| s.has_new()) {
                ("• ", theme.link)
            } else {
                ("★ ", theme.warning)
            };
            let row_rect = Rect::new(inner.x, y, inner.width, 1);
            let line = Line::from(vec![
                Span::styled(" ", theme.surface_style()),
                Span::styled(badge.0, Style::default().fg(badge.1).bg(theme.surface)),
                Span::styled(
                    fit_text(&fav.name, inner.width.saturating_sub(4) as usize),
                    theme.surface_style(),
                ),
            ]);
            frame.render_widget(Paragraph::new(line).style(theme.surface_style()), row_rect);
            hits.push(row_rect, HitAction::SidebarRoute(Route::Channel(fav.channel_id.clone())));
            y += 1;
        }
    }

    // Subscriptions preview list (expanded & drawer modes).
    if !view.subscriptions.is_empty() && y + 2 < inner.y + inner.height {
        y += 1;
        let header = format!(
            " ── {} ──",
            fit_text(t("Subscriptions"), inner.width.saturating_sub(7) as usize)
        );
        frame.render_widget(
            Paragraph::new(header).style(Style::default().fg(theme.text3).bg(theme.surface)),
            Rect::new(inner.x, y, inner.width, 1),
        );
        y += 1;

        for sub in view.subscriptions.iter() {
            if y >= inner.y + inner.height {
                break;
            }
            let st = view.channel_statuses.get(&sub.channel_id);
            let badge = if st.is_some_and(|s| s.live_video_id.is_some()) {
                ("🔴", theme.live)
            } else if st.is_some_and(|s| s.has_new()) {
                ("• ", theme.link)
            } else {
                ("  ", theme.text3)
            };
            let row_rect = Rect::new(inner.x, y, inner.width, 1);
            let line = Line::from(vec![
                Span::styled(" ", theme.surface_style()),
                Span::styled(badge.0, Style::default().fg(badge.1).bg(theme.surface)),
                Span::styled(
                    fit_text(&sub.name, inner.width.saturating_sub(4) as usize),
                    theme.surface_style(),
                ),
            ]);
            frame.render_widget(Paragraph::new(line).style(theme.surface_style()), row_rect);
            hits.push(row_rect, HitAction::SidebarRoute(Route::Channel(sub.channel_id.clone())));
            y += 1;
        }
    }
}

/// Renders the sidebar as a floating slide-over drawer with a dimmed backdrop scrim.
pub fn render_drawer_overlay(
    frame: &mut Frame<'_>,
    bounds: Rect,
    view: &SidebarView<'_>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    render_scrim(frame, bounds, Style::default().bg(theme.scrim));
    hits.push(bounds, HitAction::ToggleSidebar);
    let drawer_w = 28u16.min(bounds.width.saturating_sub(4)).max(18);
    let drawer_rect = Rect::new(bounds.x, bounds.y, drawer_w, bounds.height);
    frame.render_widget(Clear, drawer_rect);
    let expanded_view = SidebarView {
        mode: SidebarMode::Expanded,
        active_route: view.active_route,
        focused: true,
        selected_index: view.selected_index,
        favorite_channels: view.favorite_channels,
        subscriptions: view.subscriptions,
        channel_statuses: view.channel_statuses,
        active_downloads: view.active_downloads,
        incognito: view.incognito,
    };
    render_sidebar(frame, drawer_rect, &expanded_view, theme, hits);
}

/// Renders the bottom status bar with context key hints, active image protocol,
/// theme pill, Vim indicator, and network status.
#[allow(clippy::too_many_arguments)]
pub fn render_status_bar(
    frame: &mut Frame<'_>,
    area: Rect,
    protocol: ImageProtocol,
    vim_mode: bool,
    offline: bool,
    tooltip: Option<&str>,
    theme: &Theme,
    hits: &mut HitMap,
) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let bar_style = Style::default().fg(theme.text2).bg(theme.surface);
    frame.render_widget(Block::default().style(bar_style), area);

    let proto_label = format!(" [🖼 {}] ", protocol.label());
    let theme_label = format!(" [{} · {}] ", theme.mode.label(), theme.accent_name());
    let vim_label = if vim_mode { " [VIM] " } else { "" };
    let net_label = if offline { " [OFFLINE] " } else { "" };

    let right_w = (UnicodeWidthStr::width(proto_label.as_str())
        + UnicodeWidthStr::width(theme_label.as_str())
        + UnicodeWidthStr::width(vim_label)
        + UnicodeWidthStr::width(net_label)) as u16;

    let left_w = area.width.saturating_sub(right_w);
    let hints = if let Some(tip) = tooltip {
        format!(" {tip}")
    } else {
        format!(
            " 1-5:{}  /:{}  ::Cmd  m:{}  ?:{}  q:{}",
            t("Home"),
            t("Search"),
            t("Actions"),
            t("Shortcuts"),
            t("Quit"),
        )
    };
    frame.render_widget(
        Paragraph::new(fit_text(&hints, left_w as usize)).style(bar_style),
        Rect::new(area.x, area.y, left_w, 1),
    );

    let mut rx = area.x + area.width;
    let draw_pill = |frame: &mut Frame<'_>, rx: &mut u16, label: &str, style: Style| -> Option<Rect> {
        let w = UnicodeWidthStr::width(label) as u16;
        if w == 0 || *rx < area.x + w {
            return None;
        }
        *rx -= w;
        let rect = Rect::new(*rx, area.y, w, 1);
        frame.render_widget(Paragraph::new(label).style(style), rect);
        Some(rect)
    };

    if let Some(r) = draw_pill(
        frame,
        &mut rx,
        &theme_label,
        Style::default().fg(theme.accent).bg(theme.surface2),
    ) {
        hits.push(r, HitAction::OpenThemeMenu);
    }
    if let Some(r) = draw_pill(
        frame,
        &mut rx,
        &proto_label,
        Style::default().fg(theme.link).bg(theme.surface2),
    ) {
        hits.push(r, HitAction::CycleImageProtocol);
    }
    if !vim_label.is_empty() {
        draw_pill(
            frame,
            &mut rx,
            vim_label,
            Style::default()
                .fg(theme.members)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD),
        );
    }
    if !net_label.is_empty() {
        draw_pill(
            frame,
            &mut rx,
            net_label,
            Style::default()
                .fg(theme.error)
                .bg(theme.surface2)
                .add_modifier(Modifier::BOLD),
        );
    }
}
