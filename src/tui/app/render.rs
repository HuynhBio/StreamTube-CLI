use super::*;

impl TuiApp {
    pub fn draw(&mut self, frame: &mut Frame<'_>) {
        self.images.drain_ready();
        self.players.drain_all(self.spawn_network);
        for tab in &mut self.tabs {
            tab.playing = self.players.is_tab_playing(tab.id);
        }
        self.hits.clear();
        let area = frame.area();
        self.last_viewport = area;
        frame.render_widget(Block::default().style(self.theme.base()), area);

        let settings = store::settings_snapshot();
        let on_watch_or_shorts = matches!(
            self.active_tab().page,
            PageState::Watch(_) | PageState::Shorts(_)
        );
        let show_now_playing = !on_watch_or_shorts
            && !self.mini_dismissed
            && self
                .players
                .active_session()
                .is_some_and(|s| s.has_video());

        let vert = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(5),
                Constraint::Length(if show_now_playing { 1 } else { 0 }),
                Constraint::Length(1),
            ])
            .split(area);

        let top_area = vert[0];
        let body_area = vert[1];
        let now_playing_area = vert[2];
        let status_area = vert[3];

        let active_downloads = downloads::jobs()
            .lock()
            .iter()
            .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
            .count();
        let net_offline = offline::is_network_offline();

        let tab_ref = &self.tabs[self.active_tab];
        let active_page_num: u8 = match &tab_ref.page {
            PageState::Watch(_) => 2,
            PageState::Shorts(_) => 3,
            PageState::Offline(_) | PageState::Downloads(_) => 4,
            PageState::Settings(_) => 5,
            _ => 1,
        };
        let video_mode_label = match self.players.active_session() {
            Some(s)
                if s.active_mode == RenderMode::InlineTerminal
                    && self.images.protocol() == ImageProtocol::Kitty =>
            {
                "Kitty HD"
            }
            Some(s)
                if s.active_mode == RenderMode::InlineTerminal
                    && self.images.protocol() == ImageProtocol::ITerm2 =>
            {
                "Inline HD"
            }
            Some(s) => s.active_mode.label(),
            None => "Auto",
        };
        if self.cached_profile_name.is_empty()
            || self.cached_profile_at.elapsed() >= Duration::from_secs(2)
        {
            self.cached_profile_name = store::kv_get("active_profile")
                .and_then(|raw| raw.parse::<i64>().ok())
                .and_then(|pid| {
                    store::profiles()
                        .into_iter()
                        .find(|p| p.id == pid)
                        .map(|p| p.name)
                })
                .or_else(|| store::profiles().into_iter().next().map(|p| p.name))
                .unwrap_or_else(|| "Default".to_string());
            self.cached_profile_at = Instant::now();
        }
        let tab_ref = &self.tabs[self.active_tab];
        let top_view = TopBarView {
            active_page_num,
            route_title: &tab_ref.title,
            search_query: &self.search_query,
            search_focused: self.focus == FocusArea::Search,
            incognito_global: incognito::global_active(),
            incognito_tab: tab_ref.incognito,
            loading: tab_ref.is_loading(),
            active_downloads,
            offline: net_offline,
            video_mode_label,
            profile_name: &self.cached_profile_name,
        };
        let search_rect = render_top_bar(frame, top_area, &top_view, &self.theme, &mut self.hits);

        let sidebar_mode = SidebarMode::for_width(area.width, self.sidebar_expanded);
        let sidebar_w = sidebar_mode.width();
        let body_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(sidebar_w), Constraint::Min(20)])
            .split(body_area);

        let subs = if (sidebar_w > 0 || self.drawer_open) && !incognito::active() {
            store::subscriptions()
        } else {
            Vec::new()
        };
        let active_route = self.active_tab().route.clone();
        let active_incog = self.active_tab().incognito || incognito::global_active();
        if sidebar_w > 0 {
            let sidebar_view = SidebarView {
                mode: sidebar_mode,
                active_route: &active_route,
                focused: self.focus == FocusArea::Sidebar,
                selected_index: self.sidebar_selected,
                favorite_channels: &settings.favorite_channels,
                subscriptions: &subs,
                channel_statuses: &self.channel_statuses,
                active_downloads,
                incognito: active_incog,
            };
            render_sidebar(frame, body_cols[0], &sidebar_view, &self.theme, &mut self.hits);
        }

        let embed_rect = self.render_page_body(frame, body_cols[1]);

        if show_now_playing
            && let Some(sess) = self.players.active_session()
        {
            render_now_playing_bar(frame, now_playing_area, sess, &self.theme, &mut self.hits);
        }

        render_status_bar(
            frame,
            status_area,
            self.images.protocol(),
            self.vim_mode,
            net_offline,
            None,
            &self.theme,
            &mut self.hits,
        );

        let overlay_occludes = self.drawer_open
            || (self.show_suggestions && self.focus == FocusArea::Search)
            || self.context_menu.is_some()
            || self.modal.is_some();
        let is_hd_inline = self.images.protocol().supports_inline_hd_video();
        self.pending_kitty_rect = None;
        if let Some(sess) = self.players.active_session_mut() {
            let sync_target = if overlay_occludes { None } else { embed_rect };
            if sess.active_mode == RenderMode::InlineTerminal && is_hd_inline {
                self.pending_kitty_rect = sync_target;
                sess.sync_embed_bounds(None, area.width, area.height);
            } else {
                sess.sync_embed_bounds(sync_target, area.width, area.height);
            }
        }

        if self.drawer_open {
            let drawer_view = SidebarView {
                mode: SidebarMode::Expanded,
                active_route: &active_route,
                focused: true,
                selected_index: self.sidebar_selected,
                favorite_channels: &settings.favorite_channels,
                subscriptions: &subs,
                channel_statuses: &self.channel_statuses,
                active_downloads,
                incognito: active_incog,
            };
            render_drawer_overlay(frame, body_area, &drawer_view, &self.theme, &mut self.hits);
        }
        if self.show_suggestions && self.focus == FocusArea::Search {
            render_search_suggestions(
                frame,
                search_rect,
                area,
                &self.suggestions,
                self.selected_suggestion,
                &self.theme,
                &mut self.hits,
            );
        }
        if let Some(menu) = &self.context_menu {
            render_context_menu(frame, area, menu, &self.theme, &mut self.hits);
        }
        render_toasts(frame, area, &self.toasts, &self.theme, &mut self.hits);

        if let Some(modal) = &self.modal {
            match modal {
                ModalState::Help { scroll } => render_help_modal(
                    frame,
                    area,
                    &settings.shortcuts,
                    *scroll,
                    &self.theme,
                    &mut self.hits,
                ),
                ModalState::Theme => render_theme_modal(
                    frame,
                    area,
                    &self.theme,
                    self.images.protocol(),
                    self.vim_mode,
                    &mut self.hits,
                ),
                ModalState::Language {
                    selected,
                    quick_input,
                    quick_result,
                    translating,
                } => render_language_modal(
                    frame,
                    area,
                    settings.app_language,
                    *selected,
                    quick_input,
                    quick_result.as_deref(),
                    *translating,
                    &self.theme,
                    &mut self.hits,
                ),
                ModalState::LanCast {
                    addresses,
                    selected_ip,
                    url,
                    qr_text,
                    error,
                } => render_lan_cast_modal(
                    frame,
                    area,
                    addresses,
                    *selected_ip,
                    url.as_deref(),
                    qr_text.as_deref(),
                    error.as_deref(),
                    &self.theme,
                    &mut self.hits,
                ),
                ModalState::FileBrowser(fb) => {
                    render_file_browser(frame, area, fb, &self.theme, &mut self.hits);
                }
                ModalState::CommandPalette { query, selected } => {
                    render_command_palette(frame, area, query, *selected, &self.theme, &mut self.hits);
                }
            }
        }
    }

    pub(super) fn render_page_body(&mut self, frame: &mut Frame<'_>, area: Rect) -> Option<Rect> {
        let padded = Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        );
        if padded.width < 12 || padded.height < 4 {
            return None;
        }

        let focused = self.focus == FocusArea::Content && self.modal.is_none();
        let tab = &self.tabs[self.active_tab];
        let incog = tab.incognito || incognito::global_active();
        let tab_id = tab.id;

        match &tab.page {
            PageState::Home(st) => {
                let (cols, vis) = render_home(
                    frame,
                    padded,
                    st,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = cols;
                self.last_visible_rows = vis;
                None
            }
            PageState::Search(st) => {
                let vis = render_search(
                    frame,
                    padded,
                    st,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Subscriptions(st) => {
                let (cols, vis) = render_subscriptions_feed(
                    frame,
                    padded,
                    st,
                    &self.channel_statuses,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = cols;
                self.last_visible_rows = vis;
                None
            }
            PageState::Channels(st) => {
                let vis = render_manage_channels(
                    frame,
                    padded,
                    st,
                    &self.channel_statuses,
                    focused,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Channel(st) => {
                let (cols, vis) = render_channel(
                    frame,
                    padded,
                    st,
                    focused,
                    incog,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = cols;
                self.last_visible_rows = vis;
                None
            }
            PageState::Playlist(st) => {
                let vis = render_playlist(
                    frame,
                    padded,
                    st,
                    focused,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Library(st) => {
                let vis = render_library(
                    frame,
                    padded,
                    st,
                    focused,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::History(st) => {
                let vis = render_history(
                    frame,
                    padded,
                    st,
                    focused,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis;
                None
            }
            PageState::Watch(st) => {
                let sess = self.players.ensure_session_for_tab(tab_id, incog);
                let out = render_watch_page(
                    frame,
                    padded,
                    st,
                    sess,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = out.side_visible_rows.max(1);
                out.embed_rect
            }
            PageState::Shorts(st) => {
                let sess = self.players.ensure_session_for_tab(tab_id, incog);
                let out = render_shorts_page(
                    frame,
                    padded,
                    st,
                    sess,
                    &mut self.images,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = out.comments_visible_rows.max(1);
                out.embed_rect
            }
            PageState::Downloads(st) => {
                let vis = render_downloads_page(frame, padded, st, &self.theme, &mut self.hits);
                self.last_grid_cols = 1;
                self.last_visible_rows = vis.max(1);
                None
            }
            PageState::Offline(st) => {
                let vis = render_offline_page(frame, padded, st, &self.theme, &mut self.hits);
                self.last_grid_cols = 1;
                self.last_visible_rows = vis.max(1);
                None
            }
            PageState::Settings(st) => {
                let vis = render_settings_page(
                    frame,
                    padded,
                    st,
                    self.images.protocol(),
                    self.vim_mode,
                    &self.theme,
                    &mut self.hits,
                );
                self.last_grid_cols = 1;
                self.last_visible_rows = vis.max(1);
                None
            }
            PageState::Generic => {
                let header = format!("{} {}", tab.icon(), tab.title);
                frame.render_widget(
                    Paragraph::new(fit_text(&header, padded.width as usize))
                        .style(Style::default().fg(self.theme.text).add_modifier(Modifier::BOLD)),
                    Rect::new(padded.x, padded.y, padded.width, 1),
                );
                let grid_area = Rect::new(
                    padded.x,
                    padded.y + 2,
                    padded.width,
                    padded.height.saturating_sub(2),
                );
                if tab.loading && tab.videos.is_empty() {
                    frame.render_widget(
                        Paragraph::new(format!("◌ {}…", t("Loading")))
                            .style(Style::default().fg(self.theme.link)),
                        grid_area,
                    );
                } else if tab.videos.is_empty() {
                    frame.render_widget(
                        Paragraph::new(t("No videos to display")).style(self.theme.muted()),
                        grid_area,
                    );
                } else {
                    let (cols, vis) = render_video_grid(
                        frame,
                        grid_area,
                        &tab.videos,
                        tab.selected,
                        tab.scroll_row,
                        focused,
                        incog,
                        &mut self.images,
                        &self.theme,
                        &mut self.hits,
                    );
                    self.last_grid_cols = cols;
                    self.last_visible_rows = vis;
                }
                None
            }
        }
    }

    /// Flushes the latest HD BGRA frame via Kitty Graphics Protocol (`t=s` SHM / `t=d`)
    /// directly after Ratatui finishes painting the frame, or clears it when occluded/hidden.
    pub(super) fn flush_kitty_video(
        &self,
        presenter: &mut crate::tui::kitty_video::KittyVideoPresenter,
    ) {
        if let Some(rect) = self.pending_kitty_rect
            && let Some(sess) = self.players.active_session()
            && sess.active_mode == RenderMode::InlineTerminal
            && let Some(frame) = &sess.latest_kitty_frame
        {
            presenter.present(
                &frame.data,
                frame.width,
                frame.height,
                frame.picture_serial,
                rect,
                self.images.protocol(),
            );
        } else {
            presenter.clear();
        }
    }
}
