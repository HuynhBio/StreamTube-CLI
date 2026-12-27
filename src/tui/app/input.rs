use super::*;

impl TuiApp {
    pub fn handle_key(&mut self, ev: KeyEvent) {
        if ev.kind != KeyEventKind::Press {
            return;
        }

        if let Some(modal) = self.modal.clone() {
            self.handle_modal_key(ev, modal);
            return;
        }

        if self.context_menu.is_some() {
            match ev.code {
                KeyCode::Esc => self.context_menu = None,
                KeyCode::Up | KeyCode::Char('k') => {
                    if let Some(m) = &mut self.context_menu {
                        m.move_up();
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if let Some(m) = &mut self.context_menu {
                        m.move_down();
                    }
                }
                KeyCode::Enter => {
                    if let Some(cmd) = self
                        .context_menu
                        .as_ref()
                        .and_then(|m| m.items.get(m.selected))
                        .map(|i| i.command.clone())
                    {
                        self.execute_menu_command(cmd);
                    }
                }
                _ => self.context_menu = None,
            }
            return;
        }

        if self.focus == FocusArea::Search {
            self.handle_search_key(ev);
            return;
        }

        if self.active_tab().has_inline_input_focused() {
            self.handle_inline_input_key(ev);
            return;
        }

        // Command Palette (`:` or `Ctrl+P`) — keyboard-first terminal command launcher.
        if (ev.code == KeyCode::Char(':') && !ev.modifiers.contains(KeyModifiers::CONTROL))
            || (ev.code == KeyCode::Char('p') && ev.modifiers.contains(KeyModifiers::CONTROL))
        {
            self.modal = Some(ModalState::CommandPalette {
                query: String::new(),
                selected: 0,
            });
            return;
        }

        // Page-specific quick keys when browsing page content.
        if self.focus == FocusArea::Content && !ev.modifiers.contains(KeyModifiers::CONTROL)
            && self.try_page_hotkey(ev) {
                return;
            }

        // Number keys `1`..`4` trigger actions on the newest actionable toast first;
        // otherwise `1`..`5` jump directly to the 5 spec pages:
        // [1] Explore (Home), [2] Now Playing, [3] Shorts, [4] Offline/Downloads, [5] Settings.
        if ev.modifiers.is_empty()
            && let KeyCode::Char(c @ '1'..='5') = ev.code
        {
            if let Some((tid, idx)) = self.toasts.last().and_then(|t| {
                let i = (c as usize) - ('1' as usize);
                (i < t.actions.len()).then_some((t.id, i))
            }) {
                self.trigger_toast_action(tid, idx);
                return;
            }
            if !matches!(self.active_tab().page, PageState::Watch(_)) {
                match c {
                    '1' => self.navigate(Route::Home),
                    '2' => {
                        if let Some(vid) = self
                            .players
                            .active_session()
                            .and_then(|s| s.video.as_ref().map(|v| v.id.clone()))
                        {
                            self.navigate(Route::Watch {
                                id: vid,
                                start: None,
                                playlist: None,
                            });
                        } else {
                            self.push_toast(
                                "No active video — select any video and press Enter".into(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                    }
                    '3' => self.navigate(Route::Shorts(None)),
                    '4' => {
                        if matches!(self.active_tab().page, PageState::Offline(_)) {
                            self.navigate(Route::Downloads);
                        } else {
                            self.navigate(Route::Offline);
                        }
                    }
                    '5' => self.navigate(Route::Settings),
                    _ => {}
                }
                return;
            }
        }

        // Spec key `s`: toggle Sidebar (hidden by default) when no text input is active.
        if ev.modifiers.is_empty()
            && ev.code == KeyCode::Char('s')
            && !matches!(self.active_tab().page, PageState::Watch(_))
        {
            self.toggle_sidebar();
            return;
        }

        // Global `[v]` hot-switch across Video Modes A/B/C/D whenever a video is loaded.
        if ev.modifiers.is_empty()
            && ev.code == KeyCode::Char('v')
            && self.players.active_session().is_some_and(|s| s.has_video())
        {
            self.handle_watch_action(WatchAction::CycleRenderMode);
            return;
        }

        // Browse quick keys on any selected video: `a` (Audio-only), `d` (Download).
        if self.focus == FocusArea::Content
            && ev.modifiers.is_empty()
            && !matches!(
                self.active_tab().page,
                PageState::Watch(_) | PageState::Downloads(_) | PageState::Offline(_) | PageState::Settings(_)
            )
        {
            match ev.code {
                KeyCode::Char('a') => {
                    let sel = self.active_tab().current_selected_index();
                    if let Some(v) = self.active_tab().video_at(sel) {
                        self.open_video(v, false, false);
                        if let Some(s) = self.players.active_session_mut() {
                            s.set_render_mode(RenderMode::AudioOnly, self.spawn_network);
                        }
                        return;
                    }
                }
                KeyCode::Char('d') => {
                    let sel = self.active_tab().current_selected_index();
                    if let Some(v) = self.active_tab().video_at(sel) {
                        downloads::start(v, None);
                        return;
                    }
                }
                _ => {}
            }
        }

        let settings = store::settings_snapshot();
        let Some(cmd) = resolve_command(ev, &settings.shortcuts, self.vim_mode) else {
            return;
        };

        match cmd {
            TuiCommand::Quit => self.should_quit = true,
            TuiCommand::Cancel => {
                if self.drawer_open {
                    self.drawer_open = false;
                } else if self.focus != FocusArea::Content {
                    self.focus = FocusArea::Content;
                }
            }
            TuiCommand::ToggleHelp => self.modal = Some(ModalState::Help { scroll: 0 }),
            TuiCommand::CycleTheme => self.cycle_theme(),
            TuiCommand::CycleAccent => self.cycle_accent(),
            TuiCommand::CycleLanguage => self.cycle_language(),
            TuiCommand::OpenTranslateMenu => {
                let cur = crate::core::i18n::language();
                let selected = AppLanguage::OPTIONS
                    .iter()
                    .position(|(l, _)| *l == cur)
                    .unwrap_or(0);
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input: String::new(),
                    quick_result: None,
                    translating: false,
                });
            }
            TuiCommand::OpenContextMenu => {
                if self.focus == FocusArea::Content {
                    let sel = self.active_tab().current_selected_index();
                    let ax = self.last_viewport.width / 2;
                    let ay = self.last_viewport.height / 3;
                    self.open_video_context_menu(sel, ax, ay);
                }
            }
            TuiCommand::FocusNextRegion => {
                self.focus = match self.focus {
                    FocusArea::Content => FocusArea::Sidebar,
                    FocusArea::Sidebar => {
                        self.focus_search();
                        return;
                    }
                    FocusArea::Search => FocusArea::Content,
                };
            }
            TuiCommand::FocusPrevRegion => {
                self.focus = match self.focus {
                    FocusArea::Content => FocusArea::Sidebar,
                    FocusArea::Sidebar => FocusArea::Content,
                    FocusArea::Search => FocusArea::Sidebar,
                };
            }
            TuiCommand::MoveUp => self.move_selection(0, -1),
            TuiCommand::MoveDown => self.move_selection(0, 1),
            TuiCommand::MoveLeft => self.move_selection(-1, 0),
            TuiCommand::MoveRight => self.move_selection(1, 0),
            TuiCommand::JumpTop => {
                if self.focus == FocusArea::Sidebar {
                    self.sidebar_selected = 0;
                } else {
                    self.set_selected_index(0);
                }
            }
            TuiCommand::JumpBottom => {
                if self.focus == FocusArea::Sidebar {
                    self.sidebar_selected = primary_sidebar_items().len().saturating_sub(1);
                } else {
                    let len = self.current_page_len();
                    if len > 0 {
                        self.set_selected_index(len - 1);
                    }
                }
            }
            TuiCommand::PageDown => {
                let step = self.current_page_step();
                let len = self.current_page_len();
                if len > 0 {
                    let cur = self.active_tab().current_selected_index();
                    self.set_selected_index((cur + step).min(len - 1));
                }
            }
            TuiCommand::PageUp => {
                let step = self.current_page_step();
                let cur = self.active_tab().current_selected_index();
                self.set_selected_index(cur.saturating_sub(step));
            }
            TuiCommand::Activate => self.activate_focused(false),
            TuiCommand::OpenInBackgroundTab => self.activate_focused(true),
            TuiCommand::Shortcut(action) => self.handle_shortcut(action),
        }
    }

    pub(super) fn handle_inline_input_key(&mut self, ev: KeyEvent) {
        match &mut self.active_tab_mut().page {
            PageState::Channels(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::Channel(st) if st.search_focused => match ev.code {
                KeyCode::Esc => st.search_focused = false,
                KeyCode::Enter => self.submit_channel_search(),
                KeyCode::Backspace => {
                    st.search_query.pop();
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.search_query.push(c);
                }
                _ => {}
            },
            PageState::Playlist(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.filter_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.filter_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::History(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.filter_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.filter_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::Library(st) if st.creating_playlist => match ev.code {
                KeyCode::Esc => {
                    st.creating_playlist = false;
                    st.new_playlist_name.clear();
                }
                KeyCode::Enter => {
                    if st.create_playlist_from_input().is_some() {
                        self.push_toast(
                            t("Playlist created").to_string(),
                            Vec::new(),
                            Duration::from_secs(2),
                        );
                    }
                }
                KeyCode::Backspace => {
                    st.new_playlist_name.pop();
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.new_playlist_name.push(c);
                }
                _ => {}
            },
            PageState::Watch(st) if st.comments.composer.is_some() => match ev.code {
                KeyCode::Esc => st.comments.composer = None,
                KeyCode::Enter => self.handle_comment_action(CommentAction::SubmitComposer),
                KeyCode::Backspace => {
                    if let Some(comp) = &mut st.comments.composer {
                        comp.text_mut().pop();
                    }
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    if let Some(comp) = &mut st.comments.composer {
                        comp.text_mut().push(c);
                    }
                }
                _ => {}
            },
            PageState::Watch(st) if st.live_chat.input_focused => match ev.code {
                KeyCode::Esc => st.live_chat.input_focused = false,
                KeyCode::Enter => self.handle_watch_action(WatchAction::SendChatMessage),
                KeyCode::Backspace => {
                    st.live_chat.input.pop();
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.live_chat.input.push(c);
                }
                _ => {}
            },
            PageState::Shorts(st) if st.comments_open && st.comments.composer.is_some() => {
                match ev.code {
                    KeyCode::Esc => st.comments.composer = None,
                    KeyCode::Enter => self.handle_comment_action(CommentAction::SubmitComposer),
                    KeyCode::Backspace => {
                        if let Some(comp) = &mut st.comments.composer {
                            comp.text_mut().pop();
                        }
                    }
                    KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                        if let Some(comp) = &mut st.comments.composer {
                            comp.text_mut().push(c);
                        }
                    }
                    _ => {}
                }
            }
            PageState::Downloads(st) if st.has_input_focused() => match ev.code {
                KeyCode::Esc => st.focus_field = DownloadsFocusField::None,
                KeyCode::Enter => {
                    let was_url = st.focus_field == DownloadsFocusField::UrlInput;
                    st.focus_field = DownloadsFocusField::None;
                    if was_url {
                        self.handle_downloads_action(DownloadsAction::StartVideoDownload);
                    }
                }
                KeyCode::Backspace => match st.focus_field {
                    DownloadsFocusField::UrlInput => {
                        st.url_input.pop();
                    }
                    DownloadsFocusField::AudioLangs => {
                        st.audio_langs_input.pop();
                    }
                    DownloadsFocusField::None => {}
                },
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    match st.focus_field {
                        DownloadsFocusField::UrlInput => st.url_input.push(c),
                        DownloadsFocusField::AudioLangs => st.audio_langs_input.push(c),
                        DownloadsFocusField::None => {}
                    }
                }
                _ => {}
            },
            PageState::Offline(st) if st.filter_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.filter_focused = false,
                KeyCode::Backspace => {
                    st.filter_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.filter_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            PageState::Settings(st) if st.recording_shortcut.is_some() => {
                let Some(action) = st.recording_shortcut else {
                    return;
                };
                if ev.code == KeyCode::Esc {
                    st.recording_shortcut = None;
                    return;
                }
                if let Some(canon) = record_binding(ev) {
                    st.recording_shortcut = None;
                    let mut conflict = None;
                    store::update_settings(|s| {
                        conflict = shortcuts::set_binding(&mut s.shortcuts, action, &canon);
                    });
                    let msg = if let Some(prev) = conflict {
                        format!(
                            "Bound [{}] → {} (unassigned {})",
                            t(action.label()),
                            canon,
                            t(prev.label())
                        )
                    } else {
                        format!("Bound [{}] → {}", t(action.label()), canon)
                    };
                    self.push_toast(msg, Vec::new(), Duration::from_secs(3));
                }
            }
            PageState::Settings(st) if st.text_edit.is_some() => match ev.code {
                KeyCode::Esc => st.text_edit = None,
                KeyCode::Enter => {
                    let edit = st.text_edit.take();
                    if let Some(edit) = edit {
                        self.commit_settings_text_edit(edit);
                    }
                }
                KeyCode::Backspace => {
                    if let Some(edit) = &mut st.text_edit {
                        edit.text_mut().pop();
                    }
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    if let Some(edit) = &mut st.text_edit {
                        edit.text_mut().push(c);
                    }
                }
                _ => {}
            },
            PageState::Settings(st) if st.search_focused => match ev.code {
                KeyCode::Esc | KeyCode::Enter => st.search_focused = false,
                KeyCode::Backspace => {
                    st.search_query.pop();
                    st.selected = 0;
                    st.scroll = 0;
                }
                KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                    st.search_query.push(c);
                    st.selected = 0;
                    st.scroll = 0;
                }
                _ => {}
            },
            _ => {}
        }
    }

    pub(super) fn try_page_hotkey(&mut self, ev: KeyEvent) -> bool {
        match &self.active_tab().page {
            PageState::Search(_) => match ev.code {
                KeyCode::Char('f') => {
                    self.handle_search_filter_action(SearchFilterAction::TogglePanel);
                    true
                }
                _ => false,
            },
            PageState::Subscriptions(_) => match ev.code {
                KeyCode::Char('c') => {
                    self.handle_subs_action(SubsAction::OpenManageChannels);
                    true
                }
                _ => false,
            },
            PageState::Channels(st) => {
                let filtered = st.filtered_channels(&self.channel_statuses, crate::core::api::json::now());
                let sel_cid = filtered.get(st.selected).map(|s| s.channel_id.clone());
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_subs_action(SubsAction::FocusChannelFilter);
                        true
                    }
                    KeyCode::Char('s') => {
                        self.handle_subs_action(SubsAction::ScanActivity);
                        true
                    }
                    KeyCode::Char('p') => {
                        if let Some(cid) = sel_cid {
                            self.handle_subs_action(SubsAction::TogglePinFavorite(cid));
                        }
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(cid) = sel_cid {
                            self.handle_subs_action(SubsAction::UnsubscribeChannel(cid));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Channel(_) => match ev.code {
                KeyCode::Char('s') => {
                    self.handle_channel_action(ChannelAction::FocusSearch);
                    true
                }
                KeyCode::Char('a') => {
                    self.handle_channel_action(ChannelAction::ToggleAbout);
                    true
                }
                KeyCode::Char('p') => {
                    self.handle_channel_action(ChannelAction::TogglePinFavorite);
                    true
                }
                _ => false,
            },
            PageState::Playlist(st) => {
                let sel_vid = st.visible_videos().get(st.selected).map(|(_, v)| v.id.clone());
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_playlist_action(PlaylistAction::FocusFilter);
                        true
                    }
                    KeyCode::Char('P') => {
                        self.handle_playlist_action(PlaylistAction::PlayAll);
                        true
                    }
                    KeyCode::Char('S') => {
                        self.handle_playlist_action(PlaylistAction::ShuffleAll);
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete if st.is_local() => {
                        if let Some(vid) = sel_vid {
                            self.handle_playlist_action(PlaylistAction::RemoveItem(vid));
                        }
                        true
                    }
                    KeyCode::Char('K') if st.is_local() => {
                        if let Some(vid) = sel_vid {
                            self.handle_playlist_action(PlaylistAction::MoveItemUp(vid));
                        }
                        true
                    }
                    KeyCode::Char('J') if st.is_local() => {
                        if let Some(vid) = sel_vid {
                            self.handle_playlist_action(PlaylistAction::MoveItemDown(vid));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Library(st) => {
                let sel_row = st.rows().get(st.selected).cloned();
                match ev.code {
                    KeyCode::Char('n') => {
                        self.handle_library_action(LibraryAction::StartNewPlaylist);
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(LibraryRow::Local(p)) = sel_row
                            && !p.protected
                        {
                            self.handle_library_action(LibraryAction::DeleteLocalPlaylist(p.id));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::History(_) => match ev.code {
                KeyCode::Char('f') => {
                    self.handle_history_action(HistoryAction::FocusFilter);
                    true
                }
                KeyCode::Char('x') | KeyCode::Delete => {
                    self.handle_history_action(HistoryAction::DeleteSelected);
                    true
                }
                KeyCode::Char('C') => {
                    self.handle_history_action(HistoryAction::ClearAll);
                    true
                }
                _ => false,
            },
            PageState::Watch(st) => {
                let on_comments = st.side_tab == WatchSideTab::Comments;
                let on_chat = st.side_tab == WatchSideTab::LiveChat;
                let sel_comment_id = st.comments.selected_comment().map(|c| c.id.clone());
                match ev.code {
                    KeyCode::Char(' ') => {
                        self.handle_watch_action(WatchAction::TogglePause);
                        true
                    }
                    KeyCode::Char('v') => {
                        self.handle_watch_action(WatchAction::CycleRenderMode);
                        true
                    }
                    KeyCode::Char('T') => {
                        self.handle_watch_action(WatchAction::ToggleSubTranslate);
                        true
                    }
                    KeyCode::Char('S') => {
                        self.handle_watch_action(WatchAction::IdentifyMusicShazam);
                        true
                    }
                    KeyCode::Char('K') => {
                        self.handle_watch_action(WatchAction::OpenLanCast);
                        true
                    }
                    KeyCode::Char('i') if on_chat => {
                        self.handle_watch_action(WatchAction::FocusChatInput);
                        true
                    }
                    KeyCode::Char('t') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::TranslateComment(cid));
                        }
                        true
                    }
                    KeyCode::Char('l') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::ToggleLike(cid));
                        }
                        true
                    }
                    KeyCode::Char('r') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::ToggleReplies(cid));
                        }
                        true
                    }
                    KeyCode::Char('R') if on_comments => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::StartReply(cid));
                        }
                        true
                    }
                    KeyCode::Char('u') => {
                        if let Some(sess) = self.players.active_session_mut()
                            && sess.unskip_last()
                        {
                            self.push_toast(
                                t("Returned to skipped segment").to_string(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                        true
                    }
                    KeyCode::Char('+') => {
                        if let Some(sess) = self.players.active_session()
                            && sess.vote_last_sponsor(true)
                        {
                            self.push_toast(
                                "👍 Upvoted SponsorBlock segment".into(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                        true
                    }
                    KeyCode::Char('-') => {
                        if let Some(sess) = self.players.active_session()
                            && sess.vote_last_sponsor(false)
                        {
                            self.push_toast(
                                "👎 Downvoted SponsorBlock segment".into(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                        true
                    }
                    KeyCode::Char('e') => {
                        self.handle_watch_action(WatchAction::CycleEq);
                        true
                    }
                    KeyCode::Char('N') => {
                        self.handle_watch_action(WatchAction::ToggleNormalize);
                        true
                    }
                    _ => false,
                }
            }
            PageState::Shorts(st) => {
                let comments_open = st.comments_open;
                let sel_comment_id = st.comments.selected_comment().map(|c| c.id.clone());
                match ev.code {
                    KeyCode::Up | KeyCode::Char('k') if !comments_open => {
                        self.handle_shorts_action(ShortsAction::PrevShort);
                        true
                    }
                    KeyCode::Down | KeyCode::Char('j') if !comments_open => {
                        self.handle_shorts_action(ShortsAction::NextShort);
                        true
                    }
                    KeyCode::Char(' ') => {
                        self.handle_shorts_action(ShortsAction::TogglePause);
                        true
                    }
                    KeyCode::Char('c') => {
                        self.handle_shorts_action(ShortsAction::ToggleComments);
                        true
                    }
                    KeyCode::Char('a') => {
                        self.handle_shorts_action(ShortsAction::ToggleAutoAdvance);
                        true
                    }
                    KeyCode::Char('v') => {
                        self.handle_shorts_action(ShortsAction::CycleRenderMode);
                        true
                    }
                    KeyCode::Char('T') => {
                        self.handle_shorts_action(ShortsAction::ToggleSubTranslate);
                        true
                    }
                    KeyCode::Char('S') => {
                        self.handle_shorts_action(ShortsAction::IdentifyMusic);
                        true
                    }
                    KeyCode::Char('K') => {
                        self.open_lan_cast_modal();
                        true
                    }
                    KeyCode::Char('t') if comments_open => {
                        if let Some(cid) = sel_comment_id {
                            self.handle_comment_action(CommentAction::TranslateComment(cid));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Downloads(st) => {
                let sel_job_id = downloads::jobs().lock().get(st.selected).map(|j| j.id);
                match ev.code {
                    KeyCode::Char('a') => {
                        self.handle_downloads_action(DownloadsAction::FocusUrl);
                        true
                    }
                    KeyCode::Char('l') => {
                        self.handle_downloads_action(DownloadsAction::FocusAudioLangs);
                        true
                    }
                    KeyCode::Char('f') => {
                        self.handle_downloads_action(DownloadsAction::CycleFormat);
                        true
                    }
                    KeyCode::Char('c') => {
                        if let Some(id) = sel_job_id {
                            self.handle_downloads_action(DownloadsAction::CancelJob(id));
                        }
                        true
                    }
                    KeyCode::Char('r') => {
                        if let Some(id) = sel_job_id {
                            self.handle_downloads_action(DownloadsAction::RetryJob(id));
                        }
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(id) = sel_job_id {
                            self.handle_downloads_action(DownloadsAction::RemoveJob(id));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Offline(st) => {
                let all = offline::items().lock().clone();
                let sel_id = st.visible_items(&all).get(st.selected).map(|it| it.id);
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_offline_action(OfflineAction::FocusFilter);
                        true
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(id) = sel_id {
                            self.handle_offline_action(OfflineAction::DeleteItem(id));
                        }
                        true
                    }
                    KeyCode::Char('c') => {
                        if let Some(id) = sel_id {
                            self.handle_offline_action(OfflineAction::CancelItem(id));
                        }
                        true
                    }
                    _ => false,
                }
            }
            PageState::Settings(st) => {
                let settings = store::settings_snapshot();
                let rows = st.visible_rows(&settings, self.images.protocol(), self.vim_mode);
                let sel_row_id = rows.get(st.selected).map(|r| r.id.clone());
                match ev.code {
                    KeyCode::Char('f') => {
                        self.handle_settings_action(SettingsAction::FocusSearch);
                        true
                    }
                    KeyCode::Char(c @ '1'..='8') if st.search_query.is_empty() => {
                        let idx = (c as usize) - ('1' as usize);
                        if let Some(&sec) = SettingsSection::ALL.get(idx) {
                            self.handle_settings_action(SettingsAction::SelectSection(sec));
                        }
                        true
                    }
                    KeyCode::Left => {
                        if let Some(id) = sel_row_id {
                            self.handle_settings_action(SettingsAction::StepRow(id, -1));
                        }
                        true
                    }
                    KeyCode::Right => {
                        if let Some(id) = sel_row_id {
                            self.handle_settings_action(SettingsAction::StepRow(id, 1));
                        }
                        true
                    }
                    KeyCode::Delete | KeyCode::Backspace => {
                        if let Some(SettingRowId::ShortcutAction(act)) = sel_row_id {
                            self.handle_settings_action(SettingsAction::ClearShortcut(act));
                            return true;
                        }
                        false
                    }
                    KeyCode::Char('r') => {
                        if let Some(SettingRowId::ShortcutAction(act)) = sel_row_id {
                            self.handle_settings_action(SettingsAction::ResetShortcut(act));
                            return true;
                        }
                        false
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(super) fn handle_shortcut(&mut self, action: Action) {
        let spawn_net = self.spawn_network;
        let seek_step = store::settings_snapshot().seek_step.max(1.0);
        match action {
            Action::ToggleSidebar => self.toggle_sidebar(),
            Action::FocusSearch | Action::OpenLink => self.focus_search(),
            Action::Refresh => self.load_current_tab(true),
            Action::NavBack => self.nav_back(),
            Action::NavForward => self.nav_forward(),
            Action::OpenSettings => self.navigate(Route::Settings),
            Action::PlayPause => self.handle_watch_action(WatchAction::TogglePause),
            Action::SeekBackShort => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(-seek_step);
                }
            }
            Action::SeekForwardShort => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(seek_step);
                }
            }
            Action::SeekBackLong => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(-10.0);
                }
            }
            Action::SeekForwardLong => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_by(10.0);
                }
            }
            Action::VolumeUp => {
                if let Some(s) = self.players.active_session_mut() {
                    s.adjust_volume(5.0);
                }
            }
            Action::VolumeDown => {
                if let Some(s) = self.players.active_session_mut() {
                    s.adjust_volume(-5.0);
                }
            }
            Action::Mute => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_mute();
                }
            }
            Action::Captions => self.handle_watch_action(WatchAction::ToggleCaptions),
            Action::SubTranslate => self.handle_watch_action(WatchAction::ToggleSubTranslate),
            Action::SpeedDown => {
                if let Some(s) = self.players.active_session_mut() {
                    s.step_speed(false);
                }
            }
            Action::SpeedUp => {
                if let Some(s) = self.players.active_session_mut() {
                    s.step_speed(true);
                }
            }
            Action::ResetSpeed => {
                if let Some(s) = self.players.active_session_mut() {
                    s.reset_speed();
                }
            }
            Action::QualityUp => {
                if let Some(s) = self.players.active_session_mut()
                    && let Some(q) = s.step_quality(true, spawn_net)
                {
                    self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                }
            }
            Action::QualityDown => {
                if let Some(s) = self.players.active_session_mut()
                    && let Some(q) = s.step_quality(false, spawn_net)
                {
                    self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                }
            }
            Action::ToggleLoop => self.handle_watch_action(WatchAction::ToggleLoop),
            Action::JumpToLive => self.handle_watch_action(WatchAction::JumpToLive),
            Action::FramePrev => {
                if let Some(s) = self.players.active_session_mut() {
                    s.frame_step(false);
                }
            }
            Action::FrameNext => {
                if let Some(s) = self.players.active_session_mut() {
                    s.frame_step(true);
                }
            }
            Action::ChapterPrev => {
                if let Some(s) = self.players.active_session_mut() {
                    s.prev_chapter();
                }
            }
            Action::ChapterNext => {
                if let Some(s) = self.players.active_session_mut() {
                    s.next_chapter();
                }
            }
            Action::NextVideo => self.handle_watch_action(WatchAction::NextVideo),
            Action::PrevVideo => self.handle_watch_action(WatchAction::PrevVideo),
            Action::AudioOnly => {
                if let Some(s) = self.players.active_session_mut() {
                    let target = if s.active_mode == RenderMode::AudioOnly {
                        RenderMode::Auto
                    } else {
                        RenderMode::AudioOnly
                    };
                    s.set_render_mode(target, spawn_net);
                    let lbl = s.active_mode.label();
                    self.push_toast(format!("Mode: {lbl}"), Vec::new(), Duration::from_secs(2));
                }
            }
            Action::AbMarkA => self.handle_watch_action(WatchAction::MarkA),
            Action::AbMarkB => self.handle_watch_action(WatchAction::MarkB),
            Action::AbClear => self.handle_watch_action(WatchAction::ClearAb),
            Action::Miniplayer => {
                if matches!(self.active_tab().page, PageState::Watch(_)) {
                    self.nav_back();
                } else {
                    self.handle_watch_action(WatchAction::ExpandMiniPlayer);
                }
            }
            Action::AspectRatio => self.handle_watch_action(WatchAction::CycleAspect),
            Action::Stats => self.handle_watch_action(WatchAction::ToggleStats),
            Action::Fullscreen | Action::Theater => self.toggle_sidebar(),
            Action::NewTab
            | Action::NewIncognitoTab
            | Action::CloseTab
            | Action::NextTab
            | Action::PrevTab
            | Action::RotateVideo
            | Action::Screenshot
            | Action::FillWindow
            | Action::NewWindow
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ResetZoom => {}
        }
    }

    pub(super) fn execute_palette_command(&mut self, cmd: PaletteCommand) {
        let spawn_net = self.spawn_network;
        match cmd {
            PaletteCommand::Home => self.navigate(Route::Home),
            PaletteCommand::Subscriptions => self.navigate(Route::Subscriptions),
            PaletteCommand::Channels => self.navigate(Route::Channels),
            PaletteCommand::Library => self.navigate(Route::Library),
            PaletteCommand::History => self.navigate(Route::History),
            PaletteCommand::Downloads => self.navigate(Route::Downloads),
            PaletteCommand::Offline => self.navigate(Route::Offline),
            PaletteCommand::Settings => self.navigate(Route::Settings),
            PaletteCommand::PlayPause => self.handle_watch_action(WatchAction::TogglePause),
            PaletteCommand::AudioOnly => self.handle_shortcut(Action::AudioOnly),
            PaletteCommand::KittyMode => {
                if !self.images.protocol().supports_inline_hd_video() {
                    let target = if crate::tui::kitty_video::is_wezterm() {
                        ImageProtocol::ITerm2
                    } else {
                        ImageProtocol::Kitty
                    };
                    self.set_image_protocol(target);
                }
                if let Some(s) = self.players.active_session_mut() {
                    s.set_render_mode(RenderMode::InlineTerminal, spawn_net);
                }
                let lbl = if self.images.protocol() == ImageProtocol::ITerm2 {
                    "Mode: Inline (HD / iTerm2)"
                } else {
                    "Mode: Inline (Kitty HD)"
                };
                self.push_toast(
                    lbl.to_string(),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            PaletteCommand::CycleRenderMode => {
                self.handle_watch_action(WatchAction::CycleRenderMode)
            }
            PaletteCommand::CycleQuality => {
                if let Some(s) = self.players.active_session_mut()
                    && let Some(q) = s.step_quality(true, spawn_net)
                {
                    self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                }
            }
            PaletteCommand::ToggleCaptions => self.handle_watch_action(WatchAction::ToggleCaptions),
            PaletteCommand::ToggleSubTranslate => {
                self.handle_watch_action(WatchAction::ToggleSubTranslate)
            }
            PaletteCommand::ToggleLoop => self.handle_watch_action(WatchAction::ToggleLoop),
            PaletteCommand::Shazam => self.handle_watch_action(WatchAction::IdentifyMusicShazam),
            PaletteCommand::LanCast => self.open_lan_cast_modal(),
            PaletteCommand::Theme => self.modal = Some(ModalState::Theme),
            PaletteCommand::Language => {
                let cur = crate::core::i18n::language();
                let selected = AppLanguage::OPTIONS
                    .iter()
                    .position(|(l, _)| *l == cur)
                    .unwrap_or(0);
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input: String::new(),
                    quick_result: None,
                    translating: false,
                });
            }
            PaletteCommand::ToggleIncognito => {
                let next = !incognito::global_active();
                incognito::set(next);
                self.push_toast(
                    if next {
                        "🕵 Incognito ON".into()
                    } else {
                        "Incognito OFF".into()
                    },
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            PaletteCommand::ToggleVim => self.toggle_vim_mode(),
            PaletteCommand::ToggleSidebar => self.toggle_sidebar(),
            PaletteCommand::Help => self.modal = Some(ModalState::Help { scroll: 0 }),
            PaletteCommand::Quit => self.should_quit = true,
        }
    }

    pub(super) fn handle_search_key(&mut self, ev: KeyEvent) {
        match ev.code {
            KeyCode::Esc => {
                self.show_suggestions = false;
                self.selected_suggestion = None;
                self.focus = FocusArea::Content;
            }
            KeyCode::Enter => self.submit_search(),
            KeyCode::Down => {
                if !self.suggestions.is_empty() {
                    self.show_suggestions = true;
                    self.selected_suggestion = Some(match self.selected_suggestion {
                        None => 0,
                        Some(i) => (i + 1) % self.suggestions.len(),
                    });
                }
            }
            KeyCode::Up => {
                if !self.suggestions.is_empty() {
                    self.show_suggestions = true;
                    self.selected_suggestion = Some(match self.selected_suggestion {
                        None | Some(0) => self.suggestions.len() - 1,
                        Some(i) => i - 1,
                    });
                }
            }
            KeyCode::Backspace => {
                let mut q = self.search_query.clone();
                q.pop();
                self.update_search_input(q);
            }
            KeyCode::Char('u') if ev.modifiers.contains(KeyModifiers::CONTROL) => {
                self.update_search_input(String::new());
            }
            KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                let mut q = self.search_query.clone();
                q.push(c);
                self.update_search_input(q);
            }
            _ => {}
        }
    }

    pub(super) fn handle_modal_key(&mut self, ev: KeyEvent, modal: ModalState) {
        match ev.code {
            KeyCode::Esc => {
                self.modal = None;
                return;
            }
            KeyCode::F(2) => {
                self.cycle_theme();
                return;
            }
            KeyCode::F(3) => {
                self.cycle_accent();
                return;
            }
            KeyCode::F(4) => {
                self.cycle_language();
                return;
            }
            _ => {}
        }

        match modal {
            ModalState::Help { mut scroll } => match ev.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::PageUp => {
                    scroll = scroll.saturating_sub(10);
                    self.modal = Some(ModalState::Help { scroll });
                }
                KeyCode::Char('q') | KeyCode::Char('?') => self.modal = None,
                _ => {}
            },
            ModalState::Theme => match ev.code {
                KeyCode::Char('v') | KeyCode::Char('V') => self.toggle_vim_mode(),
                KeyCode::Char('p') | KeyCode::Char('P') => {
                    let next = self.images.protocol().next();
                    self.set_image_protocol(next);
                }
                KeyCode::Char('q') => self.modal = None,
                _ => {}
            },
            ModalState::Language {
                mut selected,
                mut quick_input,
                quick_result,
                mut translating,
            } => {
                match ev.code {
                    KeyCode::Down => selected = (selected + 1) % AppLanguage::OPTIONS.len(),
                    KeyCode::Up => {
                        selected = if selected == 0 {
                            AppLanguage::OPTIONS.len() - 1
                        } else {
                            selected - 1
                        };
                    }
                    KeyCode::Tab => self.set_language(AppLanguage::OPTIONS[selected].0),
                    KeyCode::Backspace => {
                        quick_input.pop();
                    }
                    KeyCode::Enter => {
                        if quick_input.trim().is_empty() {
                            self.set_language(AppLanguage::OPTIONS[selected].0);
                            self.modal = None;
                            return;
                        } else if self.spawn_network {
                            translating = true;
                            self.translate_serial += 1;
                            let serial = self.translate_serial;
                            let text = quick_input.clone();
                            let settings = store::settings_snapshot();
                            let src = settings.translate_source_lang.clone();
                            let dst = if settings.translate_lang == "auto" {
                                crate::core::i18n::language().code().to_string()
                            } else {
                                settings.translate_lang.clone()
                            };
                            let engine = settings.translate_engine.clone();
                            let tx = self.work_tx.clone();
                            std::thread::spawn(move || {
                                let res = translate::translate_with_source_and_engine(
                                    &text, &src, &dst, &engine,
                                )
                                .map_err(|e| e.to_string());
                                let _ = tx.send(WorkResult::QuickTranslateDone {
                                    serial,
                                    result: res,
                                });
                                events::request_redraw();
                            });
                        }
                    }
                    KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                        quick_input.push(c);
                    }
                    _ => {}
                }
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input,
                    quick_result,
                    translating,
                });
            }
            ModalState::LanCast {
                addresses,
                mut selected_ip,
                url,
                qr_text,
                error,
            } => match ev.code {
                KeyCode::Down | KeyCode::Char('j') if !addresses.is_empty() => {
                    selected_ip = (selected_ip + 1) % addresses.len();
                    self.modal = Some(ModalState::LanCast {
                        addresses,
                        selected_ip,
                        url,
                        qr_text,
                        error,
                    });
                }
                KeyCode::Up | KeyCode::Char('k') if !addresses.is_empty() => {
                    selected_ip = if selected_ip == 0 {
                        addresses.len() - 1
                    } else {
                        selected_ip - 1
                    };
                    self.modal = Some(ModalState::LanCast {
                        addresses,
                        selected_ip,
                        url,
                        qr_text,
                        error,
                    });
                }
                KeyCode::Enter => self.toggle_lan_cast(),
                KeyCode::Char('c') => {
                    if let Some(u) = url {
                        let _ = clipboard::copy_text(&u);
                        self.push_toast(format!("📋 {u}"), Vec::new(), Duration::from_secs(2));
                    }
                }
                KeyCode::Char('q') => self.modal = None,
                _ => {}
            },
            ModalState::FileBrowser(mut fb) => {
                if fb.editing_name {
                    match ev.code {
                        KeyCode::Esc => fb.editing_name = false,
                        KeyCode::Enter => {
                            if fb.mode == FilePickerMode::SaveFile {
                                if let Some(path) = fb.confirm_path() {
                                    let purpose = fb.purpose.clone();
                                    self.modal = None;
                                    self.apply_file_browser_path(purpose, path);
                                    return;
                                }
                            } else {
                                fb.create_subdir();
                            }
                        }
                        KeyCode::Backspace => {
                            fb.name_input.pop();
                        }
                        KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                            fb.name_input.push(c);
                        }
                        _ => {}
                    }
                    self.modal = Some(ModalState::FileBrowser(fb));
                    return;
                }
                match ev.code {
                    KeyCode::Down | KeyCode::Char('j') => fb.move_selection(1, 14),
                    KeyCode::Up | KeyCode::Char('k') => fb.move_selection(-1, 14),
                    KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => fb.go_parent(),
                    KeyCode::Right | KeyCode::Char('l') => {
                        if let Some(path) = fb.activate_selected() {
                            let purpose = fb.purpose.clone();
                            self.modal = None;
                            self.apply_file_browser_path(purpose, path);
                            return;
                        }
                    }
                    KeyCode::Enter => {
                        let res = if fb.mode == FilePickerMode::PickDirectory {
                            fb.confirm_path()
                        } else {
                            fb.activate_selected().or_else(|| fb.confirm_path())
                        };
                        if let Some(path) = res {
                            let purpose = fb.purpose.clone();
                            self.modal = None;
                            self.apply_file_browser_path(purpose, path);
                            return;
                        }
                    }
                    KeyCode::Char('n') => fb.editing_name = true,
                    KeyCode::Char('q') => {
                        self.modal = None;
                        return;
                    }
                    _ => {}
                }
                self.modal = Some(ModalState::FileBrowser(fb));
            }
            ModalState::CommandPalette {
                mut query,
                mut selected,
            } => {
                let matches = command_palette_matches(&query);
                match ev.code {
                    KeyCode::Down | KeyCode::Tab
                    | KeyCode::Char('n')
                        if ev.code != KeyCode::Char('n')
                            || ev.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        if !matches.is_empty() {
                            selected = (selected + 1) % matches.len();
                        }
                    }
                    KeyCode::Up | KeyCode::BackTab
                    | KeyCode::Char('p')
                        if ev.code != KeyCode::Char('p')
                            || ev.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        if !matches.is_empty() {
                            selected = if selected == 0 {
                                matches.len() - 1
                            } else {
                                selected - 1
                            };
                        }
                    }
                    KeyCode::Enter => {
                        let chosen = matches.get(selected.min(matches.len().saturating_sub(1))).copied();
                        self.modal = None;
                        if let Some(cmd) = chosen {
                            self.execute_palette_command(cmd);
                        }
                        return;
                    }
                    KeyCode::Backspace => {
                        query.pop();
                        selected = 0;
                    }
                    KeyCode::Char(c) if !ev.modifiers.contains(KeyModifiers::CONTROL) => {
                        query.push(c);
                        selected = 0;
                    }
                    _ => {}
                }
                self.modal = Some(ModalState::CommandPalette { query, selected });
            }
        }
    }

    pub fn handle_paste(&mut self, text: String) {
        let cleaned = text.trim().to_string();
        if cleaned.is_empty() {
            return;
        }
        if let Some(ModalState::Language {
            selected,
            mut quick_input,
            quick_result,
            translating,
        }) = self.modal.take()
        {
            quick_input.push_str(&cleaned);
            self.modal = Some(ModalState::Language {
                selected,
                quick_input,
                quick_result,
                translating,
            });
            return;
        }
        self.focus = FocusArea::Search;
        let mut combined = self.search_query.clone();
        combined.push_str(&cleaned);
        self.update_search_input(combined);
    }

    pub fn handle_mouse(&mut self, ev: MouseEvent) {
        match ev.kind {
            MouseEventKind::ScrollDown => {
                if let Some(ModalState::Help { scroll }) = &mut self.modal {
                    *scroll = scroll.saturating_add(3);
                } else if self.modal.is_none() {
                    let shorts_step = matches!(
                        &self.active_tab().page,
                        PageState::Shorts(st) if !st.comments_open
                    );
                    if shorts_step {
                        self.handle_shorts_action(ShortsAction::NextShort);
                    } else {
                        self.move_selection(0, 1);
                    }
                }
            }
            MouseEventKind::ScrollUp => {
                if let Some(ModalState::Help { scroll }) = &mut self.modal {
                    *scroll = scroll.saturating_sub(3);
                } else if self.modal.is_none() {
                    let shorts_step = matches!(
                        &self.active_tab().page,
                        PageState::Shorts(st) if !st.comments_open
                    );
                    if shorts_step {
                        self.handle_shorts_action(ShortsAction::PrevShort);
                    } else {
                        self.move_selection(0, -1);
                    }
                }
            }
            MouseEventKind::Down(button) => {
                let hit = self.hits.hit_test(ev.column, ev.row).cloned();
                self.handle_mouse_click(button, ev.modifiers, ev.column, ev.row, hit);
            }
            _ => {}
        }
    }

    pub(super) fn handle_mouse_click(
        &mut self,
        button: MouseButton,
        modifiers: KeyModifiers,
        col: u16,
        row: u16,
        hit: Option<HitAction>,
    ) {
        if button == MouseButton::Right {
            if let Some(HitAction::OpenCard(idx)) = hit {
                self.open_video_context_menu(idx, col, row);
            } else {
                self.context_menu = None;
            }
            return;
        }

        if button == MouseButton::Middle {
            match hit {
                Some(HitAction::OpenCard(idx)) => {
                    if let Some(v) = self.active_tab().video_at(idx) {
                        self.open_video(v, true, true);
                    }
                }
                Some(HitAction::SelectTab(idx)) => self.close_tab(idx),
                _ => {}
            }
            return;
        }

        if button != MouseButton::Left {
            return;
        }

        let Some(action) = hit else {
            self.context_menu = None;
            self.show_suggestions = false;
            return;
        };

        if !matches!(action, HitAction::ContextMenuItem(_)) {
            self.context_menu = None;
        }

        match action {
            HitAction::ToggleSidebar => self.toggle_sidebar(),
            HitAction::NavBack => self.nav_back(),
            HitAction::NavForward => self.nav_forward(),
            HitAction::Refresh => self.load_current_tab(true),
            HitAction::BrandHome => self.navigate(Route::Home),
            HitAction::FocusSearch => self.focus_search(),
            HitAction::ClearSearch => {
                self.update_search_input(String::new());
                self.focus_search();
            }
            HitAction::PickSuggestion(idx) => {
                self.selected_suggestion = Some(idx);
                self.submit_search();
            }
            HitAction::OpenTranslateMenu => {
                let cur = crate::core::i18n::language();
                let selected = AppLanguage::OPTIONS
                    .iter()
                    .position(|(l, _)| *l == cur)
                    .unwrap_or(0);
                self.modal = Some(ModalState::Language {
                    selected,
                    quick_input: String::new(),
                    quick_result: None,
                    translating: false,
                });
            }
            HitAction::OpenThemeMenu => self.modal = Some(ModalState::Theme),
            HitAction::NewTab => self.open_tab(Route::Home, true, false),
            HitAction::ToggleIncognito => {
                let next = !incognito::global_active();
                incognito::set(next);
                self.push_toast(
                    t(if next {
                        "Incognito mode is on"
                    } else {
                        "Incognito mode is off"
                    })
                    .to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            HitAction::OpenSettings => self.navigate(Route::Settings),
            HitAction::ToggleHelp => self.modal = Some(ModalState::Help { scroll: 0 }),
            HitAction::CycleImageProtocol => {
                let next = self.images.protocol().next();
                self.set_image_protocol(next);
            }
            HitAction::SelectTab(idx) => self.switch_tab(idx),
            HitAction::CloseTab(idx) => self.close_tab(idx),
            HitAction::SidebarRoute(route) => self.navigate(route),
            HitAction::ExploreChip(idx) => {
                let chip = HomeChip::from_index(idx);
                if let PageState::Home(st) = &mut self.active_tab_mut().page {
                    st.chip = chip;
                    st.selected = 0;
                    st.scroll_row = 0;
                    st.continuation = None;
                    st.items.clear();
                    self.active_tab_mut().title = chip.title();
                } else {
                    self.navigate(match chip {
                        HomeChip::Explore(i) => Route::Explore(i),
                        _ => Route::Home,
                    });
                    if let PageState::Home(st) = &mut self.active_tab_mut().page {
                        st.chip = chip;
                    }
                }
                self.load_current_tab(false);
            }
            HitAction::OpenCard(idx) => {
                self.set_selected_index(idx);
                self.focus = FocusArea::Content;
                let bg = modifiers.contains(KeyModifiers::CONTROL);
                self.activate_content_index(idx, bg);
            }
            HitAction::LoadMore => self.trigger_load_more(),
            HitAction::SearchFilter(act) => self.handle_search_filter_action(act),
            HitAction::Subs(act) => self.handle_subs_action(act),
            HitAction::Channel(act) => self.handle_channel_action(act),
            HitAction::Playlist(act) => self.handle_playlist_action(act),
            HitAction::Library(act) => self.handle_library_action(act),
            HitAction::History(act) => self.handle_history_action(act),
            HitAction::Watch(act) => self.handle_watch_action(act),
            HitAction::Comment(act) => self.handle_comment_action(act),
            HitAction::Shorts(act) => self.handle_shorts_action(act),
            HitAction::Downloads(act) => self.handle_downloads_action(act),
            HitAction::Offline(act) => self.handle_offline_action(act),
            HitAction::Settings(act) => self.handle_settings_action(act),
            HitAction::FileBrowser(act) => self.handle_file_browser_action(act),
            HitAction::ContextMenuItem(idx) => {
                if let Some(cmd) = self
                    .context_menu
                    .as_ref()
                    .and_then(|m| m.items.get(idx))
                    .map(|i| i.command.clone())
                {
                    self.execute_menu_command(cmd);
                }
            }
            HitAction::ToastAction {
                toast_id,
                action_idx,
            } => self.trigger_toast_action(toast_id, action_idx),
            HitAction::DismissToast(id) => self.toasts.retain(|t| t.id != id),
            HitAction::CloseModal => self.modal = None,
            HitAction::SelectLanguage(idx) => {
                if let Some(&(lang, _)) = AppLanguage::OPTIONS.get(idx) {
                    self.set_language(lang);
                    if let Some(ModalState::Language { selected, .. }) = &mut self.modal {
                        *selected = idx;
                    }
                }
            }
            HitAction::ToggleSubTranslate => {
                store::update_settings(|s| s.sub_translate = !s.sub_translate);
                self.players.notify_translation_settings_changed();
            }
            HitAction::ToggleSubBilingual => {
                store::update_settings(|s| s.sub_bilingual = !s.sub_bilingual);
                self.players.notify_translation_settings_changed();
            }
            HitAction::CycleSubTranslateLang => {
                store::update_settings(|s| {
                    s.sub_translate_lang = Self::cycle_translate_lang_code(&s.sub_translate_lang);
                });
                self.players.notify_translation_settings_changed();
            }
            HitAction::CycleSubTranslateEngine => {
                store::update_settings(|s| {
                    s.sub_translate_engine = if s.sub_translate_engine == "google" {
                        "bing".into()
                    } else {
                        "google".into()
                    };
                });
                self.players.notify_translation_settings_changed();
            }
            HitAction::ToggleChatBilingual => {
                store::update_settings(|s| s.chat_bilingual = !s.chat_bilingual);
            }
            HitAction::CycleChatTranslateLang => {
                store::update_settings(|s| {
                    s.chat_translate_lang = Self::cycle_translate_lang_code(&s.chat_translate_lang);
                });
            }
            HitAction::CycleGeneralTranslateLang => {
                store::update_settings(|s| {
                    s.translate_lang = Self::cycle_translate_lang_code(&s.translate_lang);
                });
            }
            HitAction::CycleGeneralTranslateEngine => {
                store::update_settings(|s| {
                    s.translate_engine = if s.translate_engine == "google" {
                        "bing".into()
                    } else {
                        "google".into()
                    };
                });
            }
            HitAction::OpenLanCastModal => self.open_lan_cast_modal(),
            HitAction::LanCastSelectIp(idx) => {
                if let Some(ModalState::LanCast { selected_ip, addresses, .. }) = &mut self.modal
                    && idx < addresses.len()
                {
                    *selected_ip = idx;
                }
            }
            HitAction::LanCastToggle => self.toggle_lan_cast(),
            HitAction::LanCastCopyUrl => {
                if let Some(ModalState::LanCast { url: Some(u), .. }) = &self.modal {
                    let u = u.clone();
                    let _ = clipboard::copy_text(&u);
                    self.push_toast(format!("📋 {u}"), Vec::new(), Duration::from_secs(2));
                }
            }
            HitAction::SelectThemeMode(idx) => {
                if let Some(&mode) = ThemeMode::ALL.get(idx) {
                    self.set_theme_mode(mode);
                }
            }
            HitAction::SelectAccent(idx) => {
                if let Some(&(hex, _)) = ACCENT_PALETTE.get(idx) {
                    self.set_accent(hex);
                }
            }
            HitAction::SelectImageProtocol(idx) => {
                if let Some(&proto) = ImageProtocol::ALL.get(idx) {
                    self.set_image_protocol(proto);
                }
            }
            HitAction::ToggleVimMode => self.toggle_vim_mode(),
        }
    }

    // ───────────────────────── Unified Page Selection & Scrolling ─────────────────────────

    pub(super) fn current_page_len(&self) -> usize {
        let now = crate::core::api::json::now();
        match &self.active_tab().page {
            PageState::Home(s) => s.visible_videos().len(),
            PageState::Search(s) => s.visible_items().len(),
            PageState::Subscriptions(s) => s.visible_videos().len(),
            PageState::Channels(s) => s.filtered_channels(&self.channel_statuses, now).len(),
            PageState::Channel(s) => s.visible_videos().len(),
            PageState::Playlist(s) => s.visible_videos().len(),
            PageState::Library(s) => s.rows().len(),
            PageState::History(s) => s.visible_count(),
            PageState::Watch(s) => match s.side_tab {
                WatchSideTab::Queue => self
                    .players
                    .active_session()
                    .map(|p| p.queue.len())
                    .unwrap_or(0),
                WatchSideTab::Chapters => self
                    .players
                    .active_session()
                    .and_then(|p| p.watch_info.as_ref())
                    .map(|w| w.chapters.len())
                    .unwrap_or(0),
                WatchSideTab::UpNext => self
                    .players
                    .active_session()
                    .and_then(|p| p.watch_info.as_ref())
                    .map(|w| w.related.iter().filter(|i| i.as_video().is_some()).count())
                    .unwrap_or(0),
                WatchSideTab::Comments => s.comments.visible_indices().len(),
                WatchSideTab::LiveChat | WatchSideTab::Music | WatchSideTab::Details => 0,
            },
            PageState::Shorts(s) => {
                if s.comments_open {
                    s.comments.visible_indices().len()
                } else {
                    s.feed.len()
                }
            }
            PageState::Downloads(_) => downloads::jobs().lock().len(),
            PageState::Offline(s) => {
                let all = offline::items().lock().clone();
                s.visible_items(&all).len()
            }
            PageState::Settings(s) => {
                let settings = store::settings_snapshot();
                s.visible_rows(&settings, self.images.protocol(), self.vim_mode)
                    .len()
            }
            PageState::Generic => self.active_tab().videos.len(),
        }
    }

    pub(super) fn current_page_is_grid(&self) -> bool {
        matches!(
            &self.active_tab().page,
            PageState::Home(_)
                | PageState::Subscriptions(_)
                | PageState::Channel(_)
                | PageState::Generic
        )
    }

    pub(super) fn current_page_step(&self) -> usize {
        if self.current_page_is_grid() {
            self.last_grid_cols
                .max(1)
                .saturating_mul(self.last_visible_rows.max(1))
        } else {
            self.last_visible_rows.max(1)
        }
    }

    pub(super) fn set_selected_index(&mut self, idx: usize) {
        let cols = self.last_grid_cols.max(1);
        let vis = self.last_visible_rows.max(1);
        let mut auto_more = false;
        let len = self.current_page_len();
        let clamped = if len == 0 { 0 } else { idx.min(len - 1) };

        match &mut self.active_tab_mut().page {
            PageState::Home(s) => {
                s.selected = clamped;
                let row = clamped / cols;
                if row < s.scroll_row {
                    s.scroll_row = row;
                } else if row >= s.scroll_row + vis {
                    s.scroll_row = row + 1 - vis;
                }
                auto_more = s.should_load_more(len, cols);
            }
            PageState::Search(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
                auto_more = s.should_load_more(len);
            }
            PageState::Subscriptions(s) => {
                s.selected = clamped;
                let row = clamped / cols;
                if row < s.scroll_row {
                    s.scroll_row = row;
                } else if row >= s.scroll_row + vis {
                    s.scroll_row = row + 1 - vis;
                }
            }
            PageState::Channels(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Channel(s) => {
                s.selected = clamped;
                let row = clamped / cols;
                if row < s.scroll_row {
                    s.scroll_row = row;
                } else if row >= s.scroll_row + vis {
                    s.scroll_row = row + 1 - vis;
                }
                auto_more = s.should_load_more(len, cols);
            }
            PageState::Playlist(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
                if !s.is_local() && s.continuation.is_some() && clamped + 3 >= len {
                    auto_more = true;
                }
            }
            PageState::Library(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::History(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
                if s.tab == HistoryTab::Account
                    && s.account_continuation.is_some()
                    && clamped + 3 >= len
                {
                    auto_more = true;
                }
            }
            PageState::Watch(s) => {
                if s.side_tab == WatchSideTab::Comments {
                    let cur = s.comments.selected as isize;
                    s.comments.move_selection(clamped as isize - cur, vis);
                    auto_more = s.comments.should_load_more();
                } else {
                    s.side_selected = clamped;
                    if clamped < s.side_scroll {
                        s.side_scroll = clamped;
                    } else if clamped >= s.side_scroll + vis {
                        s.side_scroll = clamped + 1 - vis;
                    }
                }
            }
            PageState::Shorts(s) => {
                if s.comments_open {
                    let cur = s.comments.selected as isize;
                    s.comments.move_selection(clamped as isize - cur, vis);
                    auto_more = s.comments.should_load_more();
                }
            }
            PageState::Downloads(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Offline(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Settings(s) => {
                s.selected = clamped;
                if clamped < s.scroll {
                    s.scroll = clamped;
                } else if clamped >= s.scroll + vis {
                    s.scroll = clamped + 1 - vis;
                }
            }
            PageState::Generic => {
                let tab = self.active_tab_mut();
                tab.selected = clamped;
                let row = clamped / cols;
                if row < tab.scroll_row {
                    tab.scroll_row = row;
                } else if row >= tab.scroll_row + vis {
                    tab.scroll_row = row + 1 - vis;
                }
            }
        }
        if auto_more {
            self.trigger_load_more();
        }
        // Debounced stream prefetch (400ms, single worker thread) for the currently highlighted
        // video so pressing Enter switches streams near-instantly from cache.
        if self.spawn_network
            && !self.active_tab().incognito
            && !incognito::global_active()
            && !offline::is_network_offline()
        {
            let hover_id = match &self.active_tab().page {
                PageState::Watch(st) => match st.side_tab {
                    WatchSideTab::UpNext => self
                        .players
                        .active_session()
                        .and_then(|s| s.watch_info.as_ref())
                        .and_then(|w| {
                            w.related
                                .iter()
                                .filter_map(|i| i.as_video())
                                .nth(st.side_selected)
                                .map(|v| v.id.clone())
                        }),
                    WatchSideTab::Queue => self
                        .players
                        .active_session()
                        .and_then(|s| s.queue.get(st.side_selected))
                        .map(|v| v.id.clone()),
                    _ => None,
                },
                _ => self.active_tab().video_at(clamped).map(|v| v.id),
            };
            if let Some(vid_id) = hover_id
                && !vid_id.is_empty()
            {
                crate::core::api::streams::prefetch_on_hover(&vid_id);
            }
        }
    }

    pub(super) fn move_selection(&mut self, dx: isize, dy: isize) {
        if self.focus == FocusArea::Sidebar {
            let max = primary_sidebar_items().len().saturating_sub(1) as isize;
            let cur = self.sidebar_selected as isize;
            self.sidebar_selected = (cur + dy).clamp(0, max) as usize;
            if let Some((_, label, _)) = primary_sidebar_items().get(self.sidebar_selected) {
                self.tooltip = Some(t(label).to_string());
            }
            return;
        }
        self.tooltip = None;
        let len = self.current_page_len();
        if len == 0 {
            return;
        }
        let cols = if self.current_page_is_grid() {
            self.last_grid_cols.max(1) as isize
        } else {
            1
        };
        let delta = dx + dy * cols;
        let cur = self.active_tab().current_selected_index() as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        self.set_selected_index(next);
    }

    pub(super) fn activate_focused(&mut self, background_tab: bool) {
        if self.focus == FocusArea::Sidebar {
            if let Some((_, _, route)) =
                primary_sidebar_items().into_iter().nth(self.sidebar_selected)
            {
                if background_tab {
                    self.open_tab(route, false, false);
                } else {
                    self.navigate(route);
                }
            }
            return;
        }
        let idx = self.active_tab().current_selected_index();
        self.activate_content_index(idx, background_tab);
    }

    pub(super) fn activate_content_index(&mut self, idx: usize, background_tab: bool) {
        match &self.active_tab().page {
            PageState::Search(st) => {
                if let Some(item) = st.visible_items().get(idx).cloned() {
                    match item {
                        Item::Video(v) => self.open_video(v, background_tab, background_tab),
                        Item::Channel(c) => {
                            if background_tab {
                                self.open_tab(Route::Channel(c.id), false, false);
                            } else {
                                self.navigate(Route::Channel(c.id));
                            }
                        }
                        Item::Playlist(p) => {
                            if background_tab {
                                self.open_tab(Route::Playlist(p.id), false, false);
                            } else {
                                self.navigate(Route::Playlist(p.id));
                            }
                        }
                    }
                }
            }
            PageState::Channels(st) => {
                let list =
                    st.filtered_channels(&self.channel_statuses, crate::core::api::json::now());
                if let Some(sub) = list.get(idx) {
                    let route = subscriptions::route_for_channel_row(
                        st.filter_tab,
                        &sub.channel_id,
                        &self.channel_statuses,
                    );
                    if background_tab {
                        self.open_tab(route, false, false);
                    } else {
                        self.navigate(route);
                    }
                }
            }
            PageState::Library(st) => {
                if let Some(row) = st.rows().get(idx) {
                    let route = row.route();
                    if background_tab {
                        self.open_tab(route, false, false);
                    } else {
                        self.navigate(route);
                    }
                }
            }
            PageState::History(st) if st.tab == HistoryTab::Searches => {
                if let Some(q) = st.visible_searches().get(idx).cloned() {
                    if background_tab {
                        self.open_tab(Route::Search(q), false, false);
                    } else {
                        self.navigate(Route::Search(q));
                    }
                }
            }
            PageState::Channel(st)
                if st.special_tab == ChannelSpecialTab::None
                    && st
                        .tabs
                        .get(st.active_tab)
                        .is_some_and(|t| t.kind == "shorts") =>
            {
                let channel_shorts = st.visible_videos();
                let ch_name = st
                    .info
                    .as_ref()
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| st.channel_id.clone());
                if let Some(v) = channel_shorts.get(idx).cloned() {
                    if store::settings_snapshot().shorts_in_player {
                        self.open_video(v, background_tab, background_tab);
                    } else {
                        let route = Route::Shorts(Some(v.id.clone()));
                        if background_tab {
                            self.open_tab(route, false, false);
                        } else {
                            self.navigate(route);
                            if let PageState::Shorts(sh) = &mut self.active_tab_mut().page {
                                **sh = ShortsState::with_channel_context(ch_name, channel_shorts, idx);
                            }
                            self.load_current_tab(false);
                        }
                    }
                }
            }
            PageState::Downloads(_) => {
                let job_id = downloads::jobs().lock().get(idx).map(|j| j.id);
                if let Some(id) = job_id {
                    self.handle_downloads_action(DownloadsAction::OpenJobFile(id));
                }
            }
            PageState::Offline(st) => {
                let all = offline::items().lock().clone();
                let item_id = st.visible_items(&all).get(idx).map(|it| it.id);
                if let Some(id) = item_id {
                    self.handle_offline_action(OfflineAction::PlayItem(id));
                }
            }
            PageState::Settings(st) => {
                let settings = store::settings_snapshot();
                let row_id = st
                    .visible_rows(&settings, self.images.protocol(), self.vim_mode)
                    .get(idx)
                    .map(|r| r.id.clone());
                if let Some(id) = row_id {
                    self.handle_settings_action(SettingsAction::ActivateRow(id));
                }
            }
            PageState::Watch(st) => match st.side_tab {
                WatchSideTab::UpNext => {
                    if background_tab {
                        let vid = self
                            .players
                            .active_session()
                            .and_then(|s| s.watch_info.as_ref())
                            .and_then(|w| {
                                w.related
                                    .iter()
                                    .filter_map(|i| i.as_video())
                                    .nth(idx)
                                    .cloned()
                            });
                        if let Some(v) = vid {
                            self.open_video(v, true, true);
                        }
                    } else {
                        self.handle_watch_action(WatchAction::PlayRelated(idx));
                    }
                }
                WatchSideTab::Queue => {
                    self.handle_watch_action(WatchAction::PlayQueueIndex(idx));
                }
                WatchSideTab::Chapters => {
                    let start = self
                        .players
                        .active_session()
                        .and_then(|s| s.watch_info.as_ref())
                        .and_then(|w| w.chapters.get(idx))
                        .map(|c| c.start);
                    if let Some(secs) = start {
                        self.handle_watch_action(WatchAction::SeekTo(secs));
                    }
                }
                _ => {}
            },
            _ => {
                if let Some(v) = self.active_tab().video_at(idx) {
                    self.open_video(v, background_tab, background_tab);
                }
            }
        }
    }

    // ───────────────────────── Frame Renderer ─────────────────────────

}
