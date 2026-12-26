//! Playlist page for both remote YouTube playlists (including private/account `WL`/`LL`
//! playlists with full multi-page continuation loading) and local SQLite playlists
//! (`Watch later`, `Favorites`, and custom playlists).
//!
//! Features instant in-playlist search filtering, 5 sort modes, Play All, Shuffle,
//! Download All, Save All Offline, Save/Unsave remote playlist, and local reordering/removal.
use crate::core::api::types::{PlaylistItem, VideoItem};
use crate::core::api::{auth, innertube};
use crate::core::i18n::{t, tf};
use crate::core::{downloads, offline, store};
use crate::tui::image_pool::ImagePool;
use crate::tui::theme::{Theme, fit_text};
use crate::tui::widgets::{HitAction, HitMap};
use anyhow::Result;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

pub const PLAYLIST_SORTS: &[(u8, &str)] = &[
    (0, "Order"),
    (1, "Title"),
    (2, "Longest"),
    (3, "Shortest"),
    (4, "Channel"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistSource {
    Remote(String),
    Local(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistAction {
    PlayAll,
    ShuffleAll,
    DownloadAll,
    SaveAllOffline,
    ToggleSaveRemote,
    SetSort(u8),
    FocusFilter,
    ClearFilter,
    MoveItemUp(String),
    MoveItemDown(String),
    RemoveItem(String),
}

/// Payload returned when loading a remote playlist (first page or continuation batch).
#[derive(Clone, Debug)]
pub struct RemotePlaylistLoaded {
    pub info: PlaylistItem,
    pub description: Option<String>,
    pub videos: Vec<VideoItem>,
    pub continuation: Option<String>,
    pub authed: bool,
}

#[derive(Clone, Debug)]
pub struct PlaylistState {
    pub source: PlaylistSource,
    pub title: String,
    pub owner: Option<String>,
    pub count_text: Option<String>,
    pub description: Option<String>,
    pub info: Option<PlaylistItem>,
    pub protected: bool,
    pub authed: bool,
    pub videos: Vec<VideoItem>,
    pub continuation: Option<String>,
    pub filter_query: String,
    pub filter_focused: bool,
    pub sort: u8,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    pub selected: usize,
    pub scroll: usize,
    pub serial: u64,
}

impl PlaylistState {
    pub fn remote(id: String) -> Self {
        Self {
            source: PlaylistSource::Remote(id),
            title: t("Playlist").to_string(),
            owner: None,
            count_text: None,
            description: None,
            info: None,
            protected: false,
            authed: false,
            videos: Vec::new(),
            continuation: None,
            filter_query: String::new(),
            filter_focused: false,
            sort: 0,
            loading: false,
            loading_more: false,
            error: None,
            selected: 0,
            scroll: 0,
            serial: 0,
        }
    }

    pub fn local(id: i64) -> Self {
        let mut st = Self {
            source: PlaylistSource::Local(id),
            title: t("Playlist").to_string(),
            owner: Some(t("You").to_string()),
            count_text: None,
            description: None,
            info: None,
            protected: false,
            authed: false,
            videos: Vec::new(),
            continuation: None,
            filter_query: String::new(),
            filter_focused: false,
            sort: 0,
            loading: false,
            loading_more: false,
            error: None,
            selected: 0,
            scroll: 0,
            serial: 0,
        };
        st.reload_local();
        st
    }

    pub fn reload_local(&mut self) {
        if let PlaylistSource::Local(id) = self.source {
            let pl = store::playlists().into_iter().find(|p| p.id == id);
            self.title = pl
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t("Playlist").to_string());
            self.protected = pl.as_ref().is_some_and(|p| p.protected);
            let items = store::playlist_items(id);
            self.count_text = Some(tf!("{0} videos", items.len()));
            self.videos = items;
            self.loading = false;
            self.error = None;
            if self.selected >= self.videos.len() {
                self.selected = self.videos.len().saturating_sub(1);
            }
        }
    }

    /// Returns filtered and sorted videos with their original 1-based playlist position.
    pub fn visible_videos(&self) -> Vec<(usize, VideoItem)> {
        let q = self.filter_query.trim().to_lowercase();
        let mut out: Vec<(usize, VideoItem)> = self
            .videos
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                q.is_empty()
                    || v.title.to_lowercase().contains(&q)
                    || v.channel_name.to_lowercase().contains(&q)
            })
            .map(|(i, v)| (i, v.clone()))
            .collect();
        match self.sort {
            1 => out.sort_by_key(|(_, v)| v.title.to_lowercase()),
            2 => out.sort_by_key(|(_, v)| std::cmp::Reverse(v.duration_secs.unwrap_or(0))),
            3 => out.sort_by_key(|(_, v)| v.duration_secs.unwrap_or(u64::MAX)),
            4 => out.sort_by_key(|(_, v)| v.channel_name.to_lowercase()),
            _ => {}
        }
        out
    }

    pub fn is_local(&self) -> bool {
        matches!(self.source, PlaylistSource::Local(_))
    }

    pub fn is_saved_remote(&self) -> bool {
        match &self.source {
            PlaylistSource::Remote(id) => store::is_playlist_saved(id),
            PlaylistSource::Local(_) => false,
        }
    }

    /// Triggers batch download of all currently visible videos.
    pub fn download_all_visible(&self) -> usize {
        let vids: Vec<VideoItem> = self.visible_videos().into_iter().map(|(_, v)| v).collect();
        let count = vids.len();
        if count > 0 {
            downloads::start_many(vids);
        }
        count
    }

    /// Queues offline saving for all visible videos that aren't already saved offline.
    pub fn save_all_offline(&self) -> usize {
        let mut queued = 0usize;
        for (_, v) in self.visible_videos() {
            if offline::info_for(&v.id).is_none() {
                offline::save_video(v);
                queued += 1;
            }
        }
        queued
    }

    pub fn toggle_save_remote(&self) -> Option<bool> {
        let PlaylistSource::Remote(id) = &self.source else {
            return None;
        };
        let saved = !store::is_playlist_saved(id);
        let item = self.info.clone().unwrap_or_else(|| PlaylistItem {
            id: id.clone(),
            title: self.title.clone(),
            channel_name: self.owner.clone(),
            video_count_text: self.count_text.clone(),
            ..Default::default()
        });
        store::save_playlist(&item, saved);
        Some(saved)
    }

    pub fn move_local_item(&mut self, video_id: &str, delta: i64) {
        if let PlaylistSource::Local(id) = self.source {
            store::playlist_move(id, video_id, delta);
            self.reload_local();
        }
    }

    pub fn remove_local_item(&mut self, video_id: &str) {
        if let PlaylistSource::Local(id) = self.source {
            store::playlist_remove(id, video_id);
            self.reload_local();
        }
    }
}

/// Fetches a remote playlist (automatically using TV auth for `WL`/`LL` or private playlists).
pub fn fetch_remote_playlist(id: &str) -> Result<RemotePlaylistLoaded> {
    let own = matches!(id, "WL" | "LL") || id.starts_with("LL");
    let signed = auth::signed_in();
    let (page, authed) = if own && signed {
        (auth::playlist(id)?, true)
    } else {
        match innertube::playlist(id) {
            Ok(p) if !p.videos.is_empty() || !signed => (p, false),
            other => match auth::playlist(id) {
                Ok(p) => (p, true),
                Err(e) => (other.map_err(|_| e)?, false),
            },
        }
    };
    Ok(RemotePlaylistLoaded {
        info: page.info,
        description: page.description,
        videos: page.videos,
        continuation: page.continuation,
        authed,
    })
}

/// Fetches the next continuation page of a remote playlist.
pub fn fetch_remote_playlist_more(token: &str, authed: bool) -> Result<(Vec<VideoItem>, Option<String>)> {
    innertube::playlist_continue(token, authed)
}

#[allow(clippy::too_many_arguments)]
pub fn render_playlist(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &PlaylistState,
    focused: bool,
    images: &mut ImagePool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 20 || area.height < 8 {
        return 1;
    }

    let visible = state.visible_videos();

    // Row 0: Playlist title + count + Action buttons (Play All, Shuffle, Download All, Save Offline, Save)
    let mut rx = area.x + area.width;
    let mut actions: Vec<(String, Style, PlaylistAction)> = vec![
        (
            format!(" ▶ {} ", t("Play all")),
            theme.accent_pill(),
            PlaylistAction::PlayAll,
        ),
        (
            format!(" 🔀 {} ", t("Shuffle")),
            theme.chip_style(false),
            PlaylistAction::ShuffleAll,
        ),
        (
            format!(" ⬇ {} ", t("Download all")),
            theme.chip_style(false),
            PlaylistAction::DownloadAll,
        ),
        (
            format!(" 💾 {} ", t("Save offline")),
            theme.chip_style(false),
            PlaylistAction::SaveAllOffline,
        ),
    ];
    if !state.is_local() {
        let saved = state.is_saved_remote();
        actions.push((
            if saved {
                format!(" ★ {} ", t("Saved"))
            } else {
                format!(" ☆ {} ", t("Save"))
            },
            theme.chip_style(saved),
            PlaylistAction::ToggleSaveRemote,
        ));
    }

    for (lbl, style, act) in actions.into_iter().rev() {
        let w = UnicodeWidthStr::width(lbl.as_str()) as u16;
        if rx < area.x + w + 14 {
            break;
        }
        rx -= w;
        let r = Rect::new(rx, area.y, w, 1);
        frame.render_widget(Paragraph::new(lbl).style(style), r);
        hits.push(r, HitAction::Playlist(act));
        rx = rx.saturating_sub(1);
    }

    let title_w = rx.saturating_sub(area.x);
    let heading = format!(
        "📚 {} ({})",
        state.title,
        state
            .count_text
            .clone()
            .unwrap_or_else(|| format!("{}", state.videos.len()))
    );
    frame.render_widget(
        Paragraph::new(fit_text(&heading, title_w as usize))
            .style(Style::default().fg(theme.text).add_modifier(Modifier::BOLD)),
        Rect::new(area.x, area.y, title_w, 1),
    );

    // Row 1: Sort chips + inline search filter box
    let bar_y = area.y + 1;
    let filter_w = 24u16.min(area.width / 3);
    let filter_x = (area.x + area.width).saturating_sub(filter_w);
    let filter_rect = Rect::new(filter_x, bar_y, filter_w, 1);
    let filter_txt = if state.filter_query.is_empty() && !state.filter_focused {
        format!(" [f] {} ", t("Search in playlist"))
    } else if state.filter_focused {
        format!(" 🔍 {}▏", state.filter_query)
    } else {
        format!(" 🔍 {} ×", state.filter_query)
    };
    frame.render_widget(
        Paragraph::new(fit_text(&filter_txt, filter_w as usize)).style(if state.filter_focused {
            Style::default().fg(theme.text).bg(theme.surface2)
        } else {
            Style::default().fg(theme.text2).bg(theme.chip)
        }),
        filter_rect,
    );
    hits.push(filter_rect, HitAction::Playlist(PlaylistAction::FocusFilter));
    if !state.filter_query.is_empty() && filter_w >= 4 {
        hits.push(
            Rect::new(filter_rect.x + filter_rect.width - 2, bar_y, 2, 1),
            HitAction::Playlist(PlaylistAction::ClearFilter),
        );
    }

    let mut sx = area.x;
    for &(code, lbl) in PLAYLIST_SORTS {
        let txt = format!(" {} ", t(lbl));
        let w = UnicodeWidthStr::width(txt.as_str()) as u16;
        if sx + w > filter_x.saturating_sub(1) {
            break;
        }
        let r = Rect::new(sx, bar_y, w, 1);
        frame.render_widget(
            Paragraph::new(txt).style(theme.chip_style(state.sort == code)),
            r,
        );
        hits.push(r, HitAction::Playlist(PlaylistAction::SetSort(code)));
        sx += w + 1;
    }

    let list_area = Rect::new(area.x, area.y + 3, area.width, area.height.saturating_sub(3));
    if state.loading && visible.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("◌ {}…", t("Loading")))
                .style(Style::default().fg(theme.link)),
            list_area,
        );
        return 1;
    }
    if let Some(err) = &state.error
        && visible.is_empty()
    {
        frame.render_widget(
            Paragraph::new(err.as_str())
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(theme.error)),
            list_area,
        );
        return 1;
    }
    if visible.is_empty() {
        frame.render_widget(
            Paragraph::new(t("This playlist has no videos.")).style(theme.muted()),
            list_area,
        );
        return 1;
    }

    let row_h = 4u16;
    let footer_h = if state.loading_more || state.continuation.is_some() {
        1u16
    } else {
        0u16
    };
    let rows_h = list_area.height.saturating_sub(footer_h);
    let vis_rows = (rows_h / row_h).max(1) as usize;
    let is_local = state.is_local() && state.sort == 0 && state.filter_query.trim().is_empty();

    for (slot, (orig_idx, video)) in visible
        .iter()
        .skip(state.scroll)
        .take(vis_rows)
        .enumerate()
    {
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

        // Index + small thumbnail + title/channel + local reorder/remove buttons
        let idx_str = format!("{:>3}. ", orig_idx + 1);
        let idx_w = idx_str.len() as u16;
        frame.render_widget(
            Paragraph::new(idx_str).style(theme.subtle()),
            Rect::new(inner.x, inner.y, idx_w, 1),
        );

        let thumb_w = 8u16.min(inner.width / 5);
        let thumb_rect = Rect::new(inner.x + idx_w, inner.y, thumb_w, inner.height);
        let thumb_url = if video.thumbnail.is_empty() && !video.id.is_empty() {
            format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", video.id)
        } else {
            video.thumbnail.clone()
        };
        images.render_url(&thumb_url, frame, thumb_rect, Style::default().bg(theme.chip));

        let mut right_edge = inner.x + inner.width;
        if is_local && inner.width > 36 {
            for (lbl, act) in [
                (" ✕ ", PlaylistAction::RemoveItem(video.id.clone())),
                (" ↓ ", PlaylistAction::MoveItemDown(video.id.clone())),
                (" ↑ ", PlaylistAction::MoveItemUp(video.id.clone())),
            ] {
                let w = UnicodeWidthStr::width(lbl) as u16;
                right_edge -= w;
                let br = Rect::new(right_edge, inner.y, w, 1);
                frame.render_widget(Paragraph::new(lbl).style(theme.chip_style(false)), br);
                hits.push(br, HitAction::Playlist(act));
                right_edge = right_edge.saturating_sub(1);
            }
        }

        let meta_x = inner.x + idx_w + thumb_w + 1;
        let meta_w = right_edge.saturating_sub(meta_x);
        if meta_w >= 6 {
            let dur = video.duration_text.as_deref().unwrap_or("");
            let sub = if dur.is_empty() {
                video.channel_name.clone()
            } else {
                format!("{} • {dur}", video.channel_name)
            };
            let lines = vec![
                Line::from(Span::styled(
                    fit_text(&video.title, meta_w as usize),
                    Style::default()
                        .fg(theme.text)
                        .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
                )),
                Line::from(Span::styled(
                    fit_text(&sub, meta_w as usize),
                    theme.muted(),
                )),
            ];
            let meta_rect = Rect::new(meta_x, inner.y, meta_w, inner.height);
            frame.render_widget(Paragraph::new(lines), meta_rect);
            hits.push(meta_rect, HitAction::OpenCard(abs_idx));
        }
    }

    if footer_h > 0 {
        let foot = Rect::new(list_area.x, list_area.y + rows_h, list_area.width, 1);
        if state.loading_more {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_filtering_and_sorting_preserve_original_indices() {
        let mut st = PlaylistState::remote("PLtest".into());
        st.videos = vec![
            VideoItem {
                id: "1".into(),
                title: "Zebra Rust".into(),
                channel_name: "Beta".into(),
                duration_secs: Some(600),
                ..Default::default()
            },
            VideoItem {
                id: "2".into(),
                title: "Alpha TUI".into(),
                channel_name: "Alpha".into(),
                duration_secs: Some(120),
                ..Default::default()
            },
            VideoItem {
                id: "3".into(),
                title: "Middle Linux".into(),
                channel_name: "Gamma".into(),
                duration_secs: Some(1800),
                ..Default::default()
            },
        ];

        // Sort by Title A-Z
        st.sort = 1;
        let by_title = st.visible_videos();
        assert_eq!(by_title[0].1.id, "2");
        assert_eq!(by_title[0].0, 1);

        // Sort by Longest
        st.sort = 2;
        let by_longest = st.visible_videos();
        assert_eq!(by_longest[0].1.id, "3");

        // Filter by keyword
        st.filter_query = "rust".into();
        let filtered = st.visible_videos();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].1.id, "1");
    }
}

