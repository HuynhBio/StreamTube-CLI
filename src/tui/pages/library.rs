//! Library ("You") page (`LibraryState`) and Watch/Search History page (`HistoryState`):
//! - Local playlists (`Watch later`, `Favorites`, custom playlists with create/delete)
//! - Saved remote playlists + synced YouTube Account playlists (`auth::my_playlists`)
//! - 3-tab History (`Account` via `history::Account::current()` + pagination, `Device` SQLite
//!   history, `Searches` history) with instant search filtering, single-item delete, and clear all.
use crate::core::api::history::{self, Account, Entry};
use crate::core::api::types::{PlaylistItem, VideoItem};
use crate::core::api::{auth, json};
use crate::core::i18n::{t, tf};
use crate::core::incognito;
use crate::core::route::Route;
use crate::core::store::{self, HistoryEntry, LocalPlaylist};
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use anyhow::Result;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryAction {
    OpenLocalPlaylist(i64),
    OpenRemotePlaylist(String),
    DeleteLocalPlaylist(i64),
    StartNewPlaylist,
    OpenHistory,
    OpenOffline,
    RefreshAccountPlaylists,
}

/// Entry displayed in the unified Library list so keyboard navigation works smoothly across sections.
#[derive(Clone, Debug)]
pub enum LibraryRow {
    Local(LocalPlaylist),
    SavedRemote(PlaylistItem),
    AccountRemote(PlaylistItem),
}

impl LibraryRow {
    pub fn route(&self) -> Route {
        match self {
            Self::Local(p) => Route::LocalPlaylist(p.id),
            Self::SavedRemote(p) | Self::AccountRemote(p) => Route::Playlist(p.id.clone()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LibraryState {
    pub account_playlists: Vec<PlaylistItem>,
    pub loading_account: bool,
    pub account_error: Option<String>,
    pub creating_playlist: bool,
    pub new_playlist_name: String,
    pub selected: usize,
    pub scroll: usize,
    pub serial: u64,
}

impl LibraryState {
    pub fn new() -> Self {
        Self {
            account_playlists: Vec::new(),
            loading_account: false,
            account_error: None,
            creating_playlist: false,
            new_playlist_name: String::new(),
            selected: 0,
            scroll: 0,
            serial: 0,
        }
    }

    pub fn rows(&self) -> Vec<LibraryRow> {
        let mut out = Vec::new();
        for p in store::playlists() {
            out.push(LibraryRow::Local(p));
        }
        let mut seen_remote: HashSet<String> = HashSet::new();
        for p in store::saved_playlists() {
            seen_remote.insert(p.id.clone());
            out.push(LibraryRow::SavedRemote(p));
        }
        for p in &self.account_playlists {
            if seen_remote.insert(p.id.clone()) {
                out.push(LibraryRow::AccountRemote(p.clone()));
            }
        }
        out
    }

    pub fn create_playlist_from_input(&mut self) -> Option<i64> {
        let name = self.new_playlist_name.trim().to_string();
        self.creating_playlist = false;
        self.new_playlist_name.clear();
        if name.is_empty() {
            return None;
        }
        Some(store::playlist_create(&name))
    }
}

impl Default for LibraryState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn fetch_account_playlists() -> Result<Vec<PlaylistItem>> {
    if !auth::signed_in() {
        return Ok(Vec::new());
    }
    auth::my_playlists()
}

pub fn render_library(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &LibraryState,
    focused: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 20 || area.height < 8 {
        return 1;
    }
    if incognito::active() {
        frame.render_widget(
            Paragraph::new(t("Playlists and history are hidden while Incognito is on."))
                .style(Style::default().fg(theme.incognito)),
            area,
        );
        return 1;
    }

    // Row 0: Header + [+ New playlist] + [History] + [Offline] + [Sync YouTube]
    let mut rx = area.x + area.width;
    let btns = [
        (format!(" + {} ", t("New playlist")), LibraryAction::StartNewPlaylist),
        (format!(" 🕒 {} ", t("History")), LibraryAction::OpenHistory),
        (format!(" 💾 {} ", t("Offline")), LibraryAction::OpenOffline),
        (format!(" ↻ {} ", t("YouTube")), LibraryAction::RefreshAccountPlaylists),
    ];
    for (lbl, act) in btns.into_iter().rev() {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if rx < area.x + w + 12 {
            break;
        }
        rx -= w;
        let r = Rect::new(rx, area.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), r);
        hits.push(r, HitAction::Library(act));
        rx = rx.saturating_sub(1);
    }

    let heading = format!("👤 {} · {}", t("You"), t("Playlists"));
    frame.render_widget(
        Paragraph::new(fit_text(&heading, rx.saturating_sub(area.x) as usize))
            .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(area.x, area.y, rx.saturating_sub(area.x), 1),
    );

    let mut y = area.y + 2;
    if state.creating_playlist {
        let prompt = format!(
            " + {}: {}▏  [Enter] {}  [Esc] {}",
            t("Playlist name"),
            state.new_playlist_name,
            t("Create"),
            t("Cancel")
        );
        frame.render_widget(
            Paragraph::new(fit_text(&prompt, area.width as usize))
                .style(Style::default().fg(theme.text).bg(theme.surface2)),
            Rect::new(area.x, y, area.width, 1),
        );
        y += 2;
    }

    let list_area = Rect::new(
        area.x,
        y,
        area.width,
        (area.y + area.height).saturating_sub(y),
    );
    let rows = state.rows();
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(t("No playlists yet. Click '+ New playlist' to create one."))
                .style(theme.muted()),
            list_area,
        );
        return 1;
    }

    let row_h = 4u16;
    let vis_rows = (list_area.height / row_h).max(1) as usize;
    for (slot, row) in rows.iter().skip(state.scroll).take(vis_rows).enumerate() {
        let abs_idx = state.scroll + slot;
        let ry = list_area.y + (slot as u16) * row_h;
        let rect = Rect::new(list_area.x, ry, list_area.width, row_h);
        let is_sel = abs_idx == state.selected;

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(if is_sel && focused {
                Style::default().fg(theme.accent)
            } else {
                Style::default().fg(theme.border)
            })
            .style(if is_sel {
                Style::default().bg(theme.surface2)
            } else {
                theme.surface_style()
            });
        let inner = block.inner(rect);
        frame.render_widget(block, rect);
        if inner.width < 12 || inner.height < 2 {
            continue;
        }

        let thumb_w = 8u16.min(inner.width / 5);
        let thumb_rect = Rect::new(inner.x, inner.y, thumb_w, inner.height);
        let (badge, badge_col, title, subtitle, thumb, hit_act, delete_local_id) = match row {
            LibraryRow::Local(p) => {
                let kind_badge = if p.protected { " ★ Local " } else { " 📚 Local " };
                (
                    kind_badge,
                    if p.protected { theme.warning } else { theme.members },
                    p.name.clone(),
                    tf!("{0} videos", p.count),
                    p.thumbnail.clone(),
                    HitAction::Library(LibraryAction::OpenLocalPlaylist(p.id)),
                    (!p.protected).then_some(p.id),
                )
            }
            LibraryRow::SavedRemote(p) => (
                " ☆ Saved ",
                theme.link,
                p.title.clone(),
                format!(
                    "{} {}",
                    p.channel_name.as_deref().unwrap_or(""),
                    p.video_count_text.as_deref().unwrap_or("")
                )
                .trim()
                .to_string(),
                p.thumbnail.clone(),
                HitAction::Library(LibraryAction::OpenRemotePlaylist(p.id.clone())),
                None,
            ),
            LibraryRow::AccountRemote(p) => (
                " ▶ YouTube ",
                theme.accent,
                p.title.clone(),
                format!(
                    "{} {}",
                    p.channel_name.as_deref().unwrap_or("YouTube"),
                    p.video_count_text.as_deref().unwrap_or("")
                )
                .trim()
                .to_string(),
                p.thumbnail.clone(),
                HitAction::Library(LibraryAction::OpenRemotePlaylist(p.id.clone())),
                None,
            ),
        };

        if let Some(th) = thumb.as_deref().filter(|s| !s.is_empty()) {
            images.render_url(th, frame, thumb_rect, Style::default().bg(theme.chip));
        } else {
            frame.render_widget(
                Paragraph::new(" 📚 ").style(Style::default().fg(theme.text2).bg(theme.chip)),
                thumb_rect,
            );
        }

        let mut right_x = inner.x + inner.width;
        if let Some(del_id) = delete_local_id {
            let del_lbl = format!(" 🗑 {} ", t("Delete"));
            let dw = UnicodeWidthStr::width(del_lbl.as_str()) as u16;
            if right_x >= inner.x + thumb_w + dw + 8 {
                right_x -= dw;
                let dr = Rect::new(right_x, inner.y, dw, 1);
                frame.render_widget(
                    Paragraph::new(del_lbl).style(Style::default().fg(theme.error).bg(theme.chip)),
                    dr,
                );
                hits.push(dr, HitAction::Library(LibraryAction::DeleteLocalPlaylist(del_id)));
                right_x = right_x.saturating_sub(1);
            }
        }

        let meta_x = inner.x + thumb_w + 1;
        let meta_w = right_x.saturating_sub(meta_x);
        if meta_w >= 6 {
            let lines = vec![
                Line::from(vec![
                    Span::styled(
                        badge,
                        Style::default()
                            .fg(theme.bg)
                            .bg(badge_col)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(" "),
                    Span::styled(
                        fit_text(&title, meta_w.saturating_sub(13) as usize),
                        Style::default()
                            .fg(theme.text)
                            .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
                    ),
                ]),
                Line::from(Span::styled(fit_text(&subtitle, meta_w as usize), theme.muted())),
            ];
            let mr = Rect::new(meta_x, inner.y, meta_w, inner.height);
            frame.render_widget(Paragraph::new(lines), mr);
            hits.push(mr, hit_act);
        }
    }

    vis_rows
}

// ───────────────────────── Watch & Search History Page ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryTab {
    Account,
    Device,
    Searches,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    SetTab(HistoryTab),
    FocusFilter,
    ClearFilter,
    DeleteSelected,
    DeleteVideo(String),
    DeleteSearch(String),
    ClearAll,
    RefreshAccount,
}

#[derive(Clone, Debug)]
pub struct HistoryState {
    pub tab: HistoryTab,
    pub filter_query: String,
    pub filter_focused: bool,
    pub account_entries: Vec<Entry>,
    pub account_continuation: Option<String>,
    pub loading_account: bool,
    pub loading_more: bool,
    pub account_error: Option<String>,
    pub selected: usize,
    pub scroll: usize,
    pub serial: u64,
}

impl HistoryState {
    pub fn new() -> Self {
        let tab = if Account::current().is_some() {
            HistoryTab::Account
        } else {
            HistoryTab::Device
        };
        Self {
            tab,
            filter_query: String::new(),
            filter_focused: false,
            account_entries: Vec::new(),
            account_continuation: None,
            loading_account: false,
            loading_more: false,
            account_error: None,
            selected: 0,
            scroll: 0,
            serial: 0,
        }
    }

    pub fn visible_device(&self) -> Vec<HistoryEntry> {
        store::history_list(self.filter_query.trim(), 200)
    }

    pub fn visible_searches(&self) -> Vec<String> {
        store::search_history(self.filter_query.trim(), 200)
    }

    pub fn visible_account(&self) -> Vec<VideoItem> {
        let q = self.filter_query.trim().to_lowercase();
        self.account_entries
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.video.title.to_lowercase().contains(&q)
                    || e.video.channel_name.to_lowercase().contains(&q)
            })
            .map(|e| e.video.clone())
            .collect()
    }

    pub fn visible_count(&self) -> usize {
        match self.tab {
            HistoryTab::Account => self.visible_account().len(),
            HistoryTab::Device => self.visible_device().len(),
            HistoryTab::Searches => self.visible_searches().len(),
        }
    }

    pub fn delete_selected(&mut self) -> bool {
        match self.tab {
            HistoryTab::Device => {
                let items = self.visible_device();
                if let Some(entry) = items.get(self.selected) {
                    store::history_remove(&entry.video.id);
                    if self.selected >= items.len().saturating_sub(1) {
                        self.selected = self.selected.saturating_sub(1);
                    }
                    return true;
                }
                false
            }
            HistoryTab::Searches => {
                let items = self.visible_searches();
                if let Some(q) = items.get(self.selected) {
                    store::search_history_remove(q);
                    if self.selected >= items.len().saturating_sub(1) {
                        self.selected = self.selected.saturating_sub(1);
                    }
                    return true;
                }
                false
            }
            HistoryTab::Account => false,
        }
    }

    pub fn clear_current_tab(&mut self) -> bool {
        match self.tab {
            HistoryTab::Device => {
                store::history_clear();
                self.selected = 0;
                self.scroll = 0;
                true
            }
            HistoryTab::Searches => {
                store::search_history_clear();
                self.selected = 0;
                self.scroll = 0;
                true
            }
            HistoryTab::Account => false,
        }
    }
}

impl Default for HistoryState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn fetch_account_history(continuation: Option<&str>) -> Result<history::Page> {
    let Some(acct) = Account::current() else {
        return Ok(history::Page {
            entries: Vec::new(),
            continuation: None,
        });
    };
    acct.page(continuation)
}

pub fn render_history(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &HistoryState,
    focused: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 20 || area.height < 8 {
        return 1;
    }
    if incognito::active() {
        frame.render_widget(
            Paragraph::new(t("History is paused while Incognito is on."))
                .style(Style::default().fg(theme.incognito)),
            area,
        );
        return 1;
    }

    // Row 0: Tabs (Account / Device / Searches) + Filter input + [Clear all]
    let mut tx = area.x;
    let tabs = [
        (HistoryTab::Account, t("YouTube account")),
        (HistoryTab::Device, t("This device")),
        (HistoryTab::Searches, t("Search history")),
    ];
    for (tab, label) in tabs {
        let txt = format!(" {label} ");
        let w = UnicodeWidthStr::width(txt.as_str()) as u16;
        if tx + w > area.x + area.width {
            break;
        }
        let r = Rect::new(tx, area.y, w, 1);
        frame.render_widget(
            Paragraph::new(txt).style(theme.chip_style(state.tab == tab)),
            r,
        );
        hits.push(r, HitAction::History(HistoryAction::SetTab(tab)));
        tx += w + 1;
    }

    let mut rx = area.x + area.width;
    if state.tab != HistoryTab::Account {
        let clear_lbl = format!(" 🗑 {} ", t("Clear"));
        let cw = UnicodeWidthStr::width(clear_lbl.as_str()) as u16;
        if rx >= tx + cw + 4 {
            rx -= cw;
            let cr = Rect::new(rx, area.y, cw, 1);
            frame.render_widget(
                Paragraph::new(clear_lbl).style(Style::default().fg(theme.error).bg(theme.chip)),
                cr,
            );
            hits.push(cr, HitAction::History(HistoryAction::ClearAll));
            rx = rx.saturating_sub(1);
        }
    }

    let filter_w = 24u16.min(rx.saturating_sub(tx + 1));
    if filter_w >= 10 {
        let fx = rx.saturating_sub(filter_w);
        let fr = Rect::new(fx, area.y, filter_w, 1);
        let f_txt = if state.filter_query.is_empty() && !state.filter_focused {
            format!(" [f] {} ", t("Search history"))
        } else if state.filter_focused {
            format!(" 🔍 {}▏", state.filter_query)
        } else {
            format!(" 🔍 {} ×", state.filter_query)
        };
        frame.render_widget(
            Paragraph::new(fit_text(&f_txt, filter_w as usize)).style(if state.filter_focused {
                Style::default().fg(theme.text).bg(theme.surface2)
            } else {
                Style::default().fg(theme.text2).bg(theme.chip)
            }),
            fr,
        );
        hits.push(fr, HitAction::History(HistoryAction::FocusFilter));
        if !state.filter_query.is_empty() && filter_w >= 4 {
            hits.push(
                Rect::new(fr.x + fr.width - 2, area.y, 2, 1),
                HitAction::History(HistoryAction::ClearFilter),
            );
        }
    }

    let list_area = Rect::new(area.x, area.y + 2, area.width, area.height.saturating_sub(2));
    match state.tab {
        HistoryTab::Searches => {
            let searches = state.visible_searches();
            if searches.is_empty() {
                frame.render_widget(
                    Paragraph::new(t("No saved search history.")).style(theme.muted()),
                    list_area,
                );
                return 1;
            }
            let vis_rows = list_area.height as usize;
            for (slot, query) in searches
                .iter()
                .skip(state.scroll)
                .take(vis_rows)
                .enumerate()
            {
                let abs_idx = state.scroll + slot;
                let ry = list_area.y + slot as u16;
                let is_sel = abs_idx == state.selected;
                let del_lbl = " ✕ ";
                let dw = 3u16;
                let row_w = list_area.width.saturating_sub(dw);
                let style = if is_sel && focused {
                    theme.accent_pill()
                } else if is_sel {
                    Style::default().fg(theme.text).bg(theme.surface2)
                } else {
                    theme.surface_style()
                };
                let r = Rect::new(list_area.x, ry, row_w, 1);
                frame.render_widget(
                    Paragraph::new(format!(" 🕒 {}", fit_text(query, row_w.saturating_sub(4) as usize)))
                        .style(style),
                    r,
                );
                hits.push(r, HitAction::OpenCard(abs_idx));

                let dr = Rect::new(list_area.x + row_w, ry, dw, 1);
                frame.render_widget(
                    Paragraph::new(del_lbl).style(Style::default().fg(theme.error).bg(theme.chip)),
                    dr,
                );
                hits.push(dr, HitAction::History(HistoryAction::DeleteSearch(query.clone())));
            }
            vis_rows
        }
        HistoryTab::Device => {
            let entries = state.visible_device();
            if entries.is_empty() {
                frame.render_widget(
                    Paragraph::new(t("Your watch history is empty.")).style(theme.muted()),
                    list_area,
                );
                return 1;
            }
            render_history_video_rows(
                frame,
                list_area,
                &entries
                    .iter()
                    .map(|e| {
                        let when = json::relative_from_ts(e.watched_at);
                        (e.video.clone(), Some(when), true)
                    })
                    .collect::<Vec<_>>(),
                state.selected,
                state.scroll,
                focused,
                false,
                false,
                images,
                theme,
                hits,
            )
        }
        HistoryTab::Account => {
            if Account::current().is_none() {
                frame.render_widget(
                    Paragraph::new(t("Sign in to see your YouTube watch history"))
                        .style(theme.muted()),
                    list_area,
                );
                return 1;
            }
            if state.loading_account && state.account_entries.is_empty() {
                frame.render_widget(
                    Paragraph::new(format!("◌ {}…", t("Loading")))
                        .style(Style::default().fg(theme.link)),
                    list_area,
                );
                return 1;
            }
            if let Some(err) = &state.account_error
                && state.account_entries.is_empty()
            {
                frame.render_widget(
                    Paragraph::new(err.as_str())
                        .wrap(Wrap { trim: false })
                        .style(Style::default().fg(theme.error)),
                    list_area,
                );
                return 1;
            }
            let vids = state.visible_account();
            if vids.is_empty() {
                frame.render_widget(
                    Paragraph::new(t("No matching watch history entries.")).style(theme.muted()),
                    list_area,
                );
                return 1;
            }
            render_history_video_rows(
                frame,
                list_area,
                &vids.into_iter().map(|v| (v, None, false)).collect::<Vec<_>>(),
                state.selected,
                state.scroll,
                focused,
                state.loading_more,
                state.account_continuation.is_some(),
                images,
                theme,
                hits,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_history_video_rows(
    frame: &mut Frame<'_>,
    area: Rect,
    items: &[(VideoItem, Option<String>, bool)],
    selected: usize,
    scroll: usize,
    focused: bool,
    loading_more: bool,
    has_more: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    let row_h = 4u16;
    let footer_h = if loading_more || has_more { 1u16 } else { 0u16 };
    let rows_h = area.height.saturating_sub(footer_h);
    let vis_rows = (rows_h / row_h).max(1) as usize;

    for (slot, (video, watched_when, allow_delete)) in
        items.iter().skip(scroll).take(vis_rows).enumerate()
    {
        let abs_idx = scroll + slot;
        let ry = area.y + (slot as u16) * row_h;
        let rect = Rect::new(area.x, ry, area.width, row_h);
        let is_sel = abs_idx == selected;

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(if is_sel && focused {
                Style::default().fg(theme.accent)
            } else {
                Style::default().fg(theme.border)
            })
            .style(if is_sel {
                Style::default().bg(theme.surface2)
            } else {
                theme.surface_style()
            });
        let inner = block.inner(rect);
        frame.render_widget(block, rect);
        if inner.width < 12 || inner.height < 2 {
            continue;
        }

        let thumb_w = 8u16.min(inner.width / 5);
        let thumb_rect = Rect::new(inner.x, inner.y, thumb_w, inner.height);
        let thumb_url = if video.thumbnail.is_empty() && !video.id.is_empty() {
            format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", video.id)
        } else {
            video.thumbnail.clone()
        };
        images.render_url(&thumb_url, frame, thumb_rect, Style::default().bg(theme.chip));

        let mut right_x = inner.x + inner.width;
        if *allow_delete && inner.width > 24 {
            let del_lbl = " ✕ ";
            right_x -= 3;
            let dr = Rect::new(right_x, inner.y, 3, 1);
            frame.render_widget(
                Paragraph::new(del_lbl).style(Style::default().fg(theme.error).bg(theme.chip)),
                dr,
            );
            hits.push(
                dr,
                HitAction::History(HistoryAction::DeleteVideo(video.id.clone())),
            );
            right_x = right_x.saturating_sub(1);
        }

        let meta_x = inner.x + thumb_w + 1;
        let meta_w = right_x.saturating_sub(meta_x);
        if meta_w >= 6 {
            let mut sub_parts = vec![video.channel_name.clone()];
            if let Some(d) = video.duration_text.as_deref().filter(|s| !s.is_empty()) {
                sub_parts.push(d.to_string());
            }
            if let Some(w) = watched_when {
                sub_parts.push(w.clone());
            }
            let lines = vec![
                Line::from(Span::styled(
                    fit_text(&video.title, meta_w as usize),
                    Style::default()
                        .fg(theme.text)
                        .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
                )),
                Line::from(Span::styled(
                    fit_text(&sub_parts.join(" • "), meta_w as usize),
                    theme.muted(),
                )),
            ];
            let mr = Rect::new(meta_x, inner.y, meta_w, inner.height);
            frame.render_widget(Paragraph::new(lines), mr);
            hits.push(mr, HitAction::OpenCard(abs_idx));
        }
    }

    if footer_h > 0 {
        let foot = Rect::new(area.x, area.y + rows_h, area.width, 1);
        if loading_more {
            frame.render_widget(
                Paragraph::new(format!("◌ {}…", t("Loading more")))
                    .style(Style::default().fg(theme.link)),
                foot,
            );
        } else {
            let lbl = format!(" [↓ {}] ", t("Load more"));
            let w = (UnicodeWidthStr::width(lbl.as_str()) as u16).min(foot.width);
            let btn = Rect::new(foot.x, foot.y, w, 1);
            frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), btn);
            hits.push(btn, HitAction::LoadMore);
        }
    }

    vis_rows
}

