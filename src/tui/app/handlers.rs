use super::*;

impl TuiApp {
    pub(super) fn handle_search_filter_action(&mut self, act: SearchFilterAction) {
        let needs_reload = match &mut self.active_tab_mut().page {
            PageState::Search(st) => st.apply_filter(act),
            _ => false,
        };
        if needs_reload {
            self.load_current_tab(false);
        }
    }

    pub(super) fn handle_subs_action(&mut self, act: SubsAction) {
        match act {
            SubsAction::SetProfile(pid) => {
                if let PageState::Subscriptions(st) = &mut self.active_tab_mut().page {
                    st.profile = pid;
                    st.load_cached();
                    st.selected = 0;
                    st.scroll_row = 0;
                }
            }
            SubsAction::SetKindFilter(kind) => {
                store::update_settings(|s| s.subscription_filter = kind);
                if let PageState::Subscriptions(st) = &mut self.active_tab_mut().page {
                    st.selected = 0;
                    st.scroll_row = 0;
                }
            }
            SubsAction::ToggleGroupByDay => {
                store::update_settings(|s| s.feed_group_by_day = !s.feed_group_by_day);
            }
            SubsAction::RefreshFeed => {
                self.load_current_tab(true);
            }
            SubsAction::OpenManageChannels => {
                self.navigate(Route::Channels);
            }
            SubsAction::OpenFeed => {
                self.navigate(Route::Subscriptions);
            }
            SubsAction::SetChannelTab(tab_kind) => {
                if !matches!(self.active_tab().page, PageState::Channels(_)) {
                    self.navigate(Route::Channels);
                }
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.filter_tab = tab_kind;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SubsAction::SetInactiveDays(days) => {
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.inactive_days = days;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SubsAction::ScanActivity => {
                if !self.spawn_network || offline::is_network_offline() {
                    return;
                }
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    if st.scanning {
                        return;
                    }
                    let total = store::subscriptions().len();
                    if total == 0 {
                        return;
                    }
                    st.scanning = true;
                    st.scan_progress.0.store(0, Ordering::SeqCst);
                    st.scan_progress.1.store(total, Ordering::SeqCst);
                    let prog = Arc::clone(&st.scan_progress);
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let (ok, failed) = feed::scan_channel_activity(move |d, tot| {
                            prog.0.store(d, Ordering::SeqCst);
                            prog.1.store(tot, Ordering::SeqCst);
                        });
                        let statuses = feed::channel_statuses();
                        let _ = tx.send(WorkResult::ChannelActivityScanned {
                            ok,
                            failed,
                            statuses,
                        });
                        events::request_redraw();
                    });
                }
            }
            SubsAction::BulkUnsubscribeDead => {
                let removed = subscriptions::bulk_unsubscribe_dead(&self.channel_statuses);
                self.channel_statuses = feed::channel_statuses();
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.selected = 0;
                    st.scroll = 0;
                }
                self.push_toast(
                    tf!("Unsubscribed from {0} deleted channels", removed),
                    Vec::new(),
                    Duration::from_secs(4),
                );
            }
            SubsAction::TogglePinFavorite(cid) => {
                if let Some(sub) = store::subscriptions()
                    .into_iter()
                    .find(|s| s.channel_id == cid)
                {
                    let pinned = subscriptions::toggle_favorite_channel(
                        &sub.channel_id,
                        &sub.name,
                        sub.avatar,
                    );
                    self.push_toast(
                        t(if pinned {
                            "Pinned to sidebar"
                        } else {
                            "Unpinned from sidebar"
                        })
                        .to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            SubsAction::UnsubscribeChannel(cid) => {
                subscriptions::unsubscribe_channel(&cid);
                self.channel_statuses = feed::channel_statuses();
                self.push_toast(
                    t("Unsubscribed").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            SubsAction::OpenLiveOrChannel(cid) => {
                let filter_tab = match &self.active_tab().page {
                    PageState::Channels(s) => s.filter_tab,
                    _ => ChannelFilterTab::All,
                };
                let route =
                    subscriptions::route_for_channel_row(filter_tab, &cid, &self.channel_statuses);
                self.navigate(route);
            }
            SubsAction::FocusChannelFilter => {
                if let PageState::Channels(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
        }
    }

    pub(super) fn handle_channel_action(&mut self, act: ChannelAction) {
        let tx = self.work_tx.clone();
        let spawn_net = self.spawn_network;
        let tab = self.active_tab_mut();
        let tab_id = tab.id;
        let tab_incog = tab.incognito || incognito::global_active();

        match act {
            ChannelAction::SelectTab(idx) => {
                if let PageState::Channel(st) = &mut tab.page
                    && let Some(ctab) = st.tabs.get(idx).cloned()
                {
                    st.active_tab = idx;
                    st.special_tab = ChannelSpecialTab::None;
                    st.active_search = None;
                    st.selected = 0;
                    st.scroll_row = 0;
                    if !spawn_net {
                        return;
                    }
                    st.loading = true;
                    st.serial += 1;
                    let serial = st.serial;
                    let cid = st.channel_id.clone();
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(tab_incog, || {
                            channel::fetch_channel_tab(&cid, ctab.params.as_deref())
                        })
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::ChannelLoaded {
                            tab_id,
                            serial,
                            append: false,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            ChannelAction::SelectSpecial(sp) => {
                if let PageState::Channel(st) = &mut tab.page {
                    st.special_tab = sp;
                    st.active_search = None;
                    st.selected = 0;
                    st.scroll_row = 0;
                }
            }
            ChannelAction::SelectSort(idx) => {
                if let PageState::Channel(st) = &mut tab.page
                    && let Some(token) = st.sort_chips.get(idx).map(|c| c.token.clone())
                {
                    for (i, chip) in st.sort_chips.iter_mut().enumerate() {
                        chip.selected = i == idx;
                    }
                    st.selected = 0;
                    st.scroll_row = 0;
                    if !spawn_net {
                        return;
                    }
                    st.loading = true;
                    st.serial += 1;
                    let serial = st.serial;
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(tab_incog, || {
                            let page = channel::fetch_channel_sort(&token)?;
                            Ok::<ChannelLoaded, anyhow::Error>(ChannelLoaded {
                                info: None,
                                tabs: None,
                                sort_chips: None,
                                items: page.items,
                                continuation: page.continuation,
                                live_videos: None,
                                upcoming_videos: None,
                            })
                        })
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::ChannelLoaded {
                            tab_id,
                            serial,
                            append: false,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            ChannelAction::ToggleSubscribe => {
                let subscribed = match &tab.page {
                    PageState::Channel(st) => Some(st.toggle_subscribe()),
                    _ => None,
                };
                if let Some(sub) = subscribed {
                    self.push_toast(
                        t(if sub { "Subscribed" } else { "Unsubscribed" }).to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ChannelAction::TogglePinFavorite => {
                let pinned = match &tab.page {
                    PageState::Channel(st) => Some(st.toggle_pin_favorite()),
                    _ => None,
                };
                if let Some(p) = pinned {
                    self.push_toast(
                        t(if p {
                            "Pinned to sidebar"
                        } else {
                            "Unpinned from sidebar"
                        })
                        .to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ChannelAction::ToggleAbout => {
                if let PageState::Channel(st) = &mut tab.page {
                    st.about_open = !st.about_open;
                }
            }
            ChannelAction::FocusSearch => {
                if let PageState::Channel(st) = &mut tab.page {
                    st.search_focused = true;
                }
            }
            ChannelAction::ClearSearch => {
                let had_search = if let PageState::Channel(st) = &mut tab.page {
                    let had = st.active_search.is_some();
                    st.search_query.clear();
                    st.active_search = None;
                    st.search_focused = false;
                    had
                } else {
                    false
                };
                if had_search {
                    self.load_current_tab(false);
                }
            }
        }
    }

    pub(super) fn submit_channel_search(&mut self) {
        let tx = self.work_tx.clone();
        let spawn_net = self.spawn_network;
        let tab = self.active_tab_mut();
        let tab_id = tab.id;
        let tab_incog = tab.incognito || incognito::global_active();
        if let PageState::Channel(st) = &mut tab.page {
            st.search_focused = false;
            let q = st.search_query.trim().to_string();
            if q.is_empty() {
                st.active_search = None;
                return;
            }
            st.active_search = Some(q.clone());
            st.special_tab = ChannelSpecialTab::None;
            st.selected = 0;
            st.scroll_row = 0;
            if !spawn_net {
                return;
            }
            st.loading = true;
            st.serial += 1;
            let serial = st.serial;
            let cid = st.channel_id.clone();
            std::thread::spawn(move || {
                let res = incognito::with_scope(tab_incog, || {
                    let page = channel::fetch_channel_search(&cid, &q)?;
                    Ok::<ChannelLoaded, anyhow::Error>(ChannelLoaded {
                        info: None,
                        tabs: None,
                        sort_chips: None,
                        items: page.items,
                        continuation: page.continuation,
                        live_videos: None,
                        upcoming_videos: None,
                    })
                })
                .map_err(|e| e.to_string());
                let _ = tx.send(WorkResult::ChannelLoaded {
                    tab_id,
                    serial,
                    append: false,
                    result: res,
                });
                events::request_redraw();
            });
        }
    }

    pub(super) fn handle_playlist_action(&mut self, act: PlaylistAction) {
        match act {
            PlaylistAction::PlayAll => {
                let vids: Vec<VideoItem> = match &self.active_tab().page {
                    PageState::Playlist(st) => {
                        st.visible_videos().into_iter().map(|(_, v)| v).collect()
                    }
                    _ => Vec::new(),
                };
                if let Some(first) = vids.first().cloned() {
                    self.start_watch_queue(vids, 0, first);
                }
            }
            PlaylistAction::ShuffleAll => {
                let mut vids: Vec<VideoItem> = match &self.active_tab().page {
                    PageState::Playlist(st) => {
                        st.visible_videos().into_iter().map(|(_, v)| v).collect()
                    }
                    _ => Vec::new(),
                };
                use rand::seq::SliceRandom;
                vids.shuffle(&mut rand::rng());
                if let Some(first) = vids.first().cloned() {
                    self.start_watch_queue(vids, 0, first);
                }
            }
            PlaylistAction::DownloadAll => {
                if let PageState::Playlist(st) = &self.active_tab().page {
                    let n = st.download_all_visible();
                    self.push_toast(
                        tf!("Queued {0} videos for download", n),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            PlaylistAction::SaveAllOffline => {
                if let PageState::Playlist(st) = &self.active_tab().page {
                    let n = st.save_all_offline();
                    self.push_toast(
                        tf!("Queued {0} videos for offline library", n),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            PlaylistAction::ToggleSaveRemote => {
                if let PageState::Playlist(st) = &self.active_tab().page
                    && let Some(saved) = st.toggle_save_remote()
                {
                    self.push_toast(
                        t(if saved {
                            "Playlist saved"
                        } else {
                            "Playlist removed from library"
                        })
                        .to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            PlaylistAction::SetSort(code) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.sort = code;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            PlaylistAction::FocusFilter => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
            PlaylistAction::ClearFilter => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.filter_query.clear();
                    st.filter_focused = false;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            PlaylistAction::MoveItemUp(vid) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.move_local_item(&vid, -1);
                }
            }
            PlaylistAction::MoveItemDown(vid) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.move_local_item(&vid, 1);
                }
            }
            PlaylistAction::RemoveItem(vid) => {
                if let PageState::Playlist(st) = &mut self.active_tab_mut().page {
                    st.remove_local_item(&vid);
                }
            }
        }
    }

    pub(super) fn handle_library_action(&mut self, act: LibraryAction) {
        match act {
            LibraryAction::OpenLocalPlaylist(id) => self.navigate(Route::LocalPlaylist(id)),
            LibraryAction::OpenRemotePlaylist(id) => self.navigate(Route::Playlist(id)),
            LibraryAction::DeleteLocalPlaylist(id) => {
                store::playlist_delete(id);
                if let PageState::Library(st) = &mut self.active_tab_mut().page {
                    let max = st.rows().len().saturating_sub(1);
                    st.selected = st.selected.min(max);
                }
                self.push_toast(
                    t("Playlist deleted").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            LibraryAction::StartNewPlaylist => {
                if let PageState::Library(st) = &mut self.active_tab_mut().page {
                    st.creating_playlist = true;
                    st.new_playlist_name.clear();
                }
            }
            LibraryAction::OpenHistory => self.navigate(Route::History),
            LibraryAction::OpenOffline => self.navigate(Route::Offline),
            LibraryAction::RefreshAccountPlaylists => self.load_current_tab(true),
        }
    }

    pub(super) fn handle_history_action(&mut self, act: HistoryAction) {
        match act {
            HistoryAction::SetTab(htab) => {
                if let PageState::History(st) = &mut self.active_tab_mut().page {
                    st.tab = htab;
                    st.selected = 0;
                    st.scroll = 0;
                }
                if htab == HistoryTab::Account {
                    self.load_current_tab(false);
                }
            }
            HistoryAction::FocusFilter => {
                if let PageState::History(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
            HistoryAction::ClearFilter => {
                if let PageState::History(st) = &mut self.active_tab_mut().page {
                    st.filter_query.clear();
                    st.filter_focused = false;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            HistoryAction::DeleteSelected => {
                if let PageState::History(st) = &mut self.active_tab_mut().page
                    && st.delete_selected()
                {
                    self.push_toast(t("Removed").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            HistoryAction::DeleteVideo(vid) => {
                store::history_remove(&vid);
                self.push_toast(t("Removed").to_string(), Vec::new(), Duration::from_secs(2));
            }
            HistoryAction::DeleteSearch(q) => {
                store::search_history_remove(&q);
                self.push_toast(t("Removed").to_string(), Vec::new(), Duration::from_secs(2));
            }
            HistoryAction::ClearAll => {
                if let PageState::History(st) = &mut self.active_tab_mut().page
                    && st.clear_current_tab()
                {
                    self.push_toast(
                        t("History cleared").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            HistoryAction::RefreshAccount => self.load_current_tab(true),
        }
    }

    // ───────────────────────── Toasts & Context Menu ─────────────────────────

    pub fn push_toast(&mut self, message: String, actions: Vec<ToastAction>, duration: Duration) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastEntry {
            id,
            message,
            actions,
            expires_at: Instant::now() + duration,
        });
        while self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn trigger_toast_action(&mut self, toast_id: u64, action_idx: usize) {
        let Some(pos) = self.toasts.iter().position(|t| t.id == toast_id) else {
            return;
        };
        let Some(act) = self.toasts[pos].actions.get(action_idx).cloned() else {
            return;
        };
        self.toasts.remove(pos);
        match act.kind {
            ToastActionKind::FetchYtDlp => downloads::fetch_ytdlp(),
            ToastActionKind::FetchFfmpeg => downloads::fetch_ffmpeg(),
            ToastActionKind::Download360p(video) => downloads::start(*video, Some("360".into())),
            ToastActionKind::Custom(tag) => {
                if self.players.handle_sponsorblock_toast(&tag) {
                    return;
                }
                if let Some(vid) = tag.strip_prefix("undo_hide:") {
                    store::update_settings(|s| s.hidden_videos.retain(|(id, _)| id != vid));
                    self.undo_hidden.remove(vid);
                    self.push_toast(t("Restored").to_string(), Vec::new(), Duration::from_secs(2));
                    self.load_current_tab(false);
                }
            }
        }
    }

    pub fn open_video_context_menu(&mut self, idx: usize, anchor_x: u16, anchor_y: u16) {
        let Some(video) = self.active_tab().video_at(idx) else {
            return;
        };
        self.set_selected_index(idx);
        let url = format!("https://www.youtube.com/watch?v={}", video.id);
        let mut items = vec![
            ContextMenuItem {
                icon: "▶",
                label: t("Play").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInCurrentTab,
            },
            ContextMenuItem {
                icon: "↗",
                label: t("Open in new tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInNewTab,
            },
            ContextMenuItem {
                icon: "⧉",
                label: t("Open in background tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInBackgroundTab,
            },
            ContextMenuItem {
                icon: "🕵",
                label: t("Open in incognito tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::OpenInIncognitoTab,
            },
            ContextMenuItem {
                icon: "📋",
                label: t("Copy link").to_string(),
                checked: None,
                divider_above: true,
                command: MenuCommand::CopyLink(url),
            },
            ContextMenuItem {
                icon: "💾",
                label: t("Save offline").to_string(),
                checked: Some(offline::info_for(&video.id).is_some()),
                divider_above: false,
                command: MenuCommand::SaveOffline(video.id.clone()),
            },
            ContextMenuItem {
                icon: "⬇",
                label: t("Download").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::QueueDownload(video.id.clone()),
            },
            ContextMenuItem {
                icon: "🕒",
                label: t("Watch later").to_string(),
                checked: None,
                divider_above: true,
                command: MenuCommand::AddWatchLater(video.id.clone()),
            },
            ContextMenuItem {
                icon: "★",
                label: t("Favorites").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::ToggleFavoriteVideo(video.id.clone()),
            },
        ];
        if let Some(ch_id) = video.channel_id.clone().filter(|s| !s.is_empty()) {
            items.push(ContextMenuItem {
                icon: "👤",
                label: format!("{}: {}", t("Channel"), fit_text(&video.channel_name, 20)),
                checked: None,
                divider_above: true,
                command: MenuCommand::OpenChannel(ch_id),
            });
        }
        items.push(ContextMenuItem {
            icon: "✕",
            label: t("Hide video").to_string(),
            checked: None,
            divider_above: true,
            command: MenuCommand::HideVideo(video.id.clone(), video.title.clone()),
        });

        self.context_menu = Some(ContextMenuState {
            anchor_x,
            anchor_y,
            title: fit_text(&video.title, 28),
            items,
            selected: 0,
        });
    }

    pub fn open_tab_context_menu(&mut self, tab_idx: usize, anchor_x: u16, anchor_y: u16) {
        let Some(tab) = self.tabs.get(tab_idx) else {
            return;
        };
        let pin_label = if tab.pinned {
            t("Unpin tab")
        } else {
            t("Pin tab")
        };
        let items = vec![
            ContextMenuItem {
                icon: "📌",
                label: pin_label.to_string(),
                checked: Some(tab.pinned),
                divider_above: false,
                command: MenuCommand::PinToggleTab(tab_idx),
            },
            ContextMenuItem {
                icon: "⧉",
                label: t("Duplicate tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::DuplicateTab(tab_idx),
            },
            ContextMenuItem {
                icon: "🕵",
                label: t("New incognito tab").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::NewIncognitoTab,
            },
            ContextMenuItem {
                icon: "×",
                label: t("Close tab").to_string(),
                checked: None,
                divider_above: true,
                command: MenuCommand::CloseTab(tab_idx),
            },
            ContextMenuItem {
                icon: "⊘",
                label: t("Close other tabs").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::CloseOtherTabs(tab_idx),
            },
            ContextMenuItem {
                icon: "⇥",
                label: t("Close tabs to the right").to_string(),
                checked: None,
                divider_above: false,
                command: MenuCommand::CloseTabsRight(tab_idx),
            },
        ];
        self.context_menu = Some(ContextMenuState {
            anchor_x,
            anchor_y,
            title: fit_text(&tab.title, 24),
            items,
            selected: 0,
        });
    }

    pub(super) fn execute_menu_command(&mut self, cmd: MenuCommand) {
        self.context_menu = None;
        let sel = self.active_tab().current_selected_index();
        let selected_video = self.active_tab().video_at(sel);
        match cmd {
            MenuCommand::OpenInCurrentTab => {
                if let Some(v) = selected_video {
                    self.open_video(v, false, false);
                }
            }
            MenuCommand::OpenInNewTab => {
                if let Some(v) = selected_video {
                    self.open_tab(
                        Route::Watch {
                            id: v.id,
                            playlist: None,
                            start: None,
                        },
                        true,
                        false,
                    );
                }
            }
            MenuCommand::OpenInBackgroundTab => {
                if let Some(v) = selected_video {
                    self.open_tab(
                        Route::Watch {
                            id: v.id,
                            playlist: None,
                            start: None,
                        },
                        false,
                        false,
                    );
                }
            }
            MenuCommand::OpenInIncognitoTab => {
                if let Some(v) = selected_video {
                    self.open_tab(
                        Route::Watch {
                            id: v.id,
                            playlist: None,
                            start: None,
                        },
                        true,
                        true,
                    );
                }
            }
            MenuCommand::CopyLink(url) => {
                let ok = clipboard::copy_text(&url);
                let msg = if ok {
                    t("Copied to clipboard")
                } else {
                    t("Could not copy to clipboard")
                };
                self.push_toast(msg.to_string(), Vec::new(), Duration::from_secs(3));
            }
            MenuCommand::SaveOffline(_) => {
                if let Some(v) = selected_video {
                    offline::save_video(v);
                }
            }
            MenuCommand::QueueDownload(_) => {
                if let Some(v) = selected_video {
                    let fmt = store::settings_snapshot().download_format.clone();
                    downloads::start(v, Some(fmt));
                }
            }
            MenuCommand::AddWatchLater(_) => {
                if let Some(v) = selected_video
                    && let Some(wl) = store::playlists()
                        .into_iter()
                        .find(|p| p.protected && p.name.eq_ignore_ascii_case("Watch later"))
                {
                    store::playlist_add(wl.id, &v);
                    self.push_toast(
                        t("Saved to Watch later").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            MenuCommand::ToggleFavoriteVideo(_) => {
                if let Some(v) = selected_video
                    && let Some(fav) = store::playlists()
                        .into_iter()
                        .find(|p| p.protected && p.name.eq_ignore_ascii_case("Favorites"))
                {
                    store::playlist_add(fav.id, &v);
                    self.push_toast(
                        t("Saved to Favorites").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            MenuCommand::HideVideo(id, title) => {
                store::update_settings(|s| {
                    if !s.hidden_videos.iter().any(|(vid, _)| vid == &id) {
                        s.hidden_videos.push((id.clone(), title.clone()));
                    }
                });
                self.undo_hidden.insert(id.clone(), title);
                self.push_toast(
                    t("Video hidden").to_string(),
                    vec![ToastAction {
                        label: t("Undo").to_string(),
                        kind: ToastActionKind::Custom(format!("undo_hide:{id}")),
                    }],
                    Duration::from_secs(6),
                );
            }
            MenuCommand::OpenChannel(ch_id) => self.navigate(Route::Channel(ch_id)),
            MenuCommand::PinToggleTab(i) => self.toggle_pin_tab(i),
            MenuCommand::DuplicateTab(i) => self.duplicate_tab(i),
            MenuCommand::CloseTab(i) => self.close_tab(i),
            MenuCommand::CloseOtherTabs(i) => self.close_other_tabs(i),
            MenuCommand::CloseTabsRight(i) => self.close_tabs_to_right(i),
            MenuCommand::NewIncognitoTab => self.open_tab(Route::Home, true, true),
        }
    }

    pub(super) fn start_watch_queue(&mut self, videos: Vec<VideoItem>, start_idx: usize, first: VideoItem) {
        self.mini_dismissed = false;
        let id = first.id.clone();
        let title = first.title.clone();
        let playlist = first.playlist_id.clone();
        let tab_id = self.active_tab().id;
        let tab_incog = self.active_tab().incognito;
        let spawn_net = self.spawn_network;
        let sess = self.players.ensure_session_for_tab(tab_id, tab_incog);
        sess.play_queue(videos, start_idx, spawn_net);
        self.navigate(Route::Watch {
            id,
            playlist,
            start: None,
        });
        self.active_tab_mut().title = title;
    }

    pub(super) fn open_video(&mut self, video: VideoItem, new_tab: bool, background: bool) {
        // Show/playlist cards open their playlist directly.
        if video.id.is_empty()
            && let Some(pl) = video.playlist_id
        {
            if new_tab {
                self.open_tab(Route::Playlist(pl), !background, false);
            } else {
                self.navigate(Route::Playlist(pl));
            }
            return;
        }
        // Route Short cards into the vertical Shorts player unless the user opted into WatchPage.
        if video.is_short && !store::settings_snapshot().shorts_in_player {
            let route = Route::Shorts(Some(video.id));
            if new_tab {
                self.open_tab(route, !background, false);
            } else {
                self.navigate(route);
            }
            return;
        }
        if new_tab {
            self.open_tab(
                Route::Watch {
                    id: video.id,
                    playlist: video.playlist_id,
                    start: None,
                },
                !background,
                false,
            );
            return;
        }
        self.mini_dismissed = false;
        let id = video.id.clone();
        let title = video.title.clone();
        let playlist = video.playlist_id.clone();
        let tab_id = self.active_tab().id;
        let tab_incog = self.active_tab().incognito;
        let spawn_net = self.spawn_network;
        let sess = self.players.ensure_session_for_tab(tab_id, tab_incog);
        sess.play_video(video, playlist.clone(), None, spawn_net);
        self.navigate(Route::Watch {
            id,
            playlist,
            start: None,
        });
        self.active_tab_mut().title = title;
    }

    // ───────────────────────── Theme / Language / Protocol Controls ─────────────────────────

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        store::update_settings(|s| s.theme = mode.setting_value().to_string());
        self.refresh_theme();
        self.push_toast(
            format!("{}: {}", t("Theme"), t(mode.label())),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn cycle_theme(&mut self) {
        self.set_theme_mode(self.theme.mode.next());
    }

    pub fn set_accent(&mut self, hex: u32) {
        store::update_settings(|s| s.accent = hex);
        self.refresh_theme();
        self.push_toast(
            format!("{}: {}", t("Accent color"), self.theme.accent_name()),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn cycle_accent(&mut self) {
        self.set_accent(next_accent(self.theme.accent_hex));
    }

    pub fn set_language(&mut self, lang: AppLanguage) {
        store::update_settings(|s| s.app_language = lang);
        for tab in &mut self.tabs {
            if !matches!(
                tab.route,
                Route::Watch { .. } | Route::Search(_) | Route::Channel(_) | Route::Playlist(_)
            ) {
                tab.title = tab.route.title();
            }
        }
        let name = AppLanguage::OPTIONS
            .iter()
            .find(|(l, _)| *l == lang)
            .map(|(_, n)| *n)
            .unwrap_or(lang.code());
        self.push_toast(
            format!("{}: {name}", t("Language")),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn cycle_language(&mut self) {
        let cur = crate::core::i18n::language();
        let idx = AppLanguage::OPTIONS
            .iter()
            .position(|(l, _)| *l == cur)
            .unwrap_or(0);
        let next = AppLanguage::OPTIONS[(idx + 1) % AppLanguage::OPTIONS.len()].0;
        self.set_language(next);
    }

    pub fn set_image_protocol(&mut self, proto: ImageProtocol) {
        self.images.set_protocol(proto);
        self.push_toast(
            format!("{}: {}", t("Image renderer"), proto.label()),
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn toggle_vim_mode(&mut self) {
        self.vim_mode = !self.vim_mode;
        store::kv_set("tui_vim_mode", if self.vim_mode { "1" } else { "0" });
        self.push_toast(
            if self.vim_mode {
                "Vim navigation: ON".to_string()
            } else {
                "Vim navigation: OFF".to_string()
            },
            Vec::new(),
            Duration::from_secs(2),
        );
    }

    pub fn toggle_sidebar(&mut self) {
        let mode = SidebarMode::for_width(self.last_viewport.width, self.sidebar_expanded);
        if mode == SidebarMode::Hidden || self.drawer_open {
            self.drawer_open = !self.drawer_open;
        } else {
            self.sidebar_expanded = !self.sidebar_expanded;
        }
    }

    // ───────────────────────── Background Work & EventBus Handlers ─────────────────────────

    pub fn handle_work_result(&mut self, msg: WorkResult) {
        match msg {
            WorkResult::HomeLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let mut loaded_items = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Home(st) = &mut tab.page
                    && st.serial == serial
                {
                    match result {
                        Ok(page) => {
                            if append {
                                st.append_items(page.items, page.continuation);
                            } else {
                                st.set_items(page.items, page.continuation);
                            }
                            loaded_items = Some(st.items.clone());
                        }
                        Err(e) => {
                            st.loading = false;
                            st.loading_more = false;
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some(items) = loaded_items {
                    self.prequeue_thumbs(&items);
                }
            }
            WorkResult::SearchLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let mut loaded_items = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Search(st) = &mut tab.page
                    && st.serial == serial
                {
                    match result {
                        Ok(page) => {
                            if append {
                                st.append_results(page.items, page.continuation);
                            } else {
                                st.set_results(page.items, page.continuation);
                            }
                            loaded_items = Some(st.items.clone());
                        }
                        Err(e) => {
                            st.loading = false;
                            st.loading_more = false;
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some(items) = loaded_items {
                    self.prequeue_thumbs(&items);
                }
            }
            WorkResult::SubsFeedLoaded {
                tab_id,
                serial,
                videos,
                failed,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Subscriptions(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.refreshing = false;
                    st.videos = videos;
                    st.updated_at = Some(crate::core::api::json::now());
                    preq = Some(st.videos.clone());
                }
                self.channel_statuses = feed::channel_statuses();
                if let Some(v) = preq {
                    self.prequeue_video_thumbs(&v);
                }
                if failed > 0 {
                    self.push_toast(
                        tf!("{0} channels could not be refreshed", failed),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                }
            }
            WorkResult::ChannelActivityScanned {
                ok,
                failed,
                statuses,
            } => {
                self.channel_statuses = statuses;
                for tab in &mut self.tabs {
                    if let PageState::Channels(st) = &mut tab.page {
                        st.scanning = false;
                    }
                }
                let msg = if failed > 0 {
                    tf!("Checked {0} channels ({1} failed)", ok, failed)
                } else {
                    tf!("Checked activity for {0} channels", ok)
                };
                self.push_toast(msg, Vec::new(), Duration::from_secs(4));
            }
            WorkResult::ChannelLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Channel(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading = false;
                    st.loading_more = false;
                    match result {
                        Ok(data) => {
                            if let Some(info) = data.info {
                                tab.title = info.name.clone();
                                st.info = Some(info);
                            }
                            if let Some(tabs) = data.tabs {
                                st.active_tab =
                                    tabs.iter().position(|t| t.kind == "videos").unwrap_or(0);
                                st.tabs = tabs;
                            }
                            if let Some(chips) = data.sort_chips {
                                st.sort_chips = chips;
                            }
                            if let Some(live) = data.live_videos {
                                st.live_videos = live;
                            }
                            if let Some(up) = data.upcoming_videos {
                                st.upcoming_videos = up;
                            }
                            if append {
                                home::append_unique_items(&mut st.items, data.items);
                            } else {
                                st.items = home::dedup_items(data.items);
                            }
                            st.continuation = data
                                .continuation
                                .filter(|next| st.continuation.as_ref() != Some(next));
                            st.error = None;
                            preq = Some(st.items.clone());
                        }
                        Err(e) => {
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some(items) = preq {
                    self.prequeue_thumbs(&items);
                }
            }
            WorkResult::PlaylistLoaded {
                tab_id,
                serial,
                result,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Playlist(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading = false;
                    match result {
                        Ok(data) => {
                            tab.title = data.info.title.clone();
                            st.title = data.info.title.clone();
                            st.owner = data.info.channel_name.clone();
                            st.count_text = data.info.video_count_text.clone();
                            st.description = data.description;
                            st.info = Some(data.info);
                            st.authed = data.authed;
                            st.videos = data.videos;
                            st.continuation = data.continuation;
                            st.error = None;
                            preq = Some(st.videos.clone());
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
                if let Some(v) = preq {
                    self.prequeue_video_thumbs(&v);
                }
            }
            WorkResult::PlaylistMoreLoaded {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Playlist(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading_more = false;
                    if let Ok((more, next)) = result {
                        innertube::append_unique_videos(&mut st.videos, more);
                        st.continuation = next.filter(|n| st.continuation.as_ref() != Some(n));
                    }
                }
            }
            WorkResult::AccountPlaylistsLoaded {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Library(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading_account = false;
                    match result {
                        Ok(list) => {
                            st.account_playlists = list;
                            st.account_error = None;
                        }
                        Err(e) => st.account_error = Some(e),
                    }
                }
            }
            WorkResult::AccountHistoryLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::History(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading_account = false;
                    st.loading_more = false;
                    match result {
                        Ok(page) => {
                            if append {
                                let seen: HashSet<String> = st
                                    .account_entries
                                    .iter()
                                    .map(|e| e.video.id.clone())
                                    .collect();
                                st.account_entries.extend(
                                    page.entries
                                        .into_iter()
                                        .filter(|e| !seen.contains(&e.video.id)),
                                );
                            } else {
                                st.account_entries = page.entries;
                            }
                            st.account_continuation = page
                                .continuation
                                .filter(|n| st.account_continuation.as_ref() != Some(n));
                            st.account_error = None;
                        }
                        Err(e) => {
                            if !append {
                                st.account_error = Some(e);
                            }
                        }
                    }
                }
            }
            WorkResult::GenericFeedLoaded {
                tab_id,
                serial,
                title,
                videos,
            } => {
                let mut preq = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && tab.request_serial == serial
                {
                    tab.loading = false;
                    if let Some(t) = title {
                        tab.title = t;
                    }
                    match videos {
                        Ok(list) => {
                            tab.videos = list;
                            tab.error = None;
                            preq = Some(tab.videos.clone());
                        }
                        Err(e) => tab.error = Some(e),
                    }
                }
                if let Some(v) = preq {
                    self.prequeue_video_thumbs(&v);
                }
            }
            WorkResult::SuggestionsLoaded {
                serial,
                query,
                remote,
            } => self.merge_remote_suggestions(serial, &query, remote),
            WorkResult::QuickTranslateDone { serial, result } => {
                if serial == self.translate_serial
                    && let Some(ModalState::Language {
                        quick_result,
                        translating,
                        ..
                    }) = &mut self.modal
                {
                    *translating = false;
                    *quick_result = Some(match result {
                        Ok(s) => s,
                        Err(e) => format!("Error: {e}"),
                    });
                }
            }
            WorkResult::ChannelStatusesUpdated(statuses) => {
                self.channel_statuses = statuses;
            }
            WorkResult::CommentsLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.loading = false;
                        cs.loading_more = false;
                        match result {
                            Ok(page) => {
                                if append {
                                    let seen: HashSet<String> =
                                        cs.items.iter().map(|c| c.id.clone()).collect();
                                    cs.items.extend(
                                        page.comments
                                            .into_iter()
                                            .filter(|c| !seen.contains(&c.id)),
                                    );
                                } else {
                                    cs.items = page.comments;
                                    cs.selected = 0;
                                    cs.scroll = 0;
                                }
                                cs.continuation = page
                                    .continuation
                                    .filter(|n| cs.continuation.as_ref() != Some(n));
                                if page.count_text.is_some() {
                                    cs.count_text = page.count_text;
                                }
                                if page.sort_top_token.is_some() {
                                    cs.sort_top_token = page.sort_top_token;
                                }
                                if page.sort_new_token.is_some() {
                                    cs.sort_new_token = page.sort_new_token;
                                }
                                if page.create_params.is_some() {
                                    cs.create_params = page.create_params;
                                }
                                if page.account.is_some() {
                                    cs.account = page.account;
                                }
                                cs.error = None;
                            }
                            Err(e) => {
                                if !append {
                                    cs.error = Some(e);
                                }
                            }
                        }
                    }
                }
            }
            WorkResult::CommentRepliesLoaded {
                tab_id,
                serial,
                comment_id,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.loading_replies.remove(&comment_id);
                        if let Ok(reps) = result {
                            cs.replies.insert(comment_id, reps);
                        }
                    }
                }
            }
            WorkResult::CommentTranslated {
                tab_id,
                serial,
                comment_id,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.translating.remove(&comment_id);
                        match result {
                            Ok(tr) => {
                                cs.translations.insert(comment_id.clone(), tr);
                                cs.show_original.remove(&comment_id);
                            }
                            Err(e) => {
                                self.push_toast(
                                    format!("Translate failed: {e}"),
                                    Vec::new(),
                                    Duration::from_secs(3),
                                );
                            }
                        }
                    }
                }
            }
            WorkResult::DescriptionTranslated {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.comments.serial == serial
                {
                    st.comments.desc_translating = false;
                    match result {
                        Ok(tr) => {
                            st.comments.desc_translated = Some(tr);
                            st.comments.desc_show_translated = true;
                        }
                        Err(e) => {
                            self.push_toast(
                                format!("Translate failed: {e}"),
                                Vec::new(),
                                Duration::from_secs(3),
                            );
                        }
                    }
                }
            }
            WorkResult::CommentPosted {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    let cs = match &mut tab.page {
                        PageState::Watch(st) => Some(&mut st.comments),
                        PageState::Shorts(st) => Some(&mut st.comments),
                        _ => None,
                    };
                    if let Some(cs) = cs
                        && cs.serial == serial
                    {
                        cs.submitting = false;
                        match result {
                            Ok(msg) => {
                                cs.composer = None;
                                self.push_toast(msg, Vec::new(), Duration::from_secs(3));
                            }
                            Err(e) => {
                                self.push_toast(e, Vec::new(), Duration::from_secs(4));
                            }
                        }
                    }
                }
            }
            WorkResult::LiveChatBatchLoaded {
                tab_id,
                serial,
                result,
            } => {
                let mut to_translate: Vec<(String, String)> = Vec::new();
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.live_chat.serial == serial
                {
                    match result {
                        Ok(batch) => {
                            if batch.send_params.is_some() {
                                st.live_chat.send_params = batch.send_params;
                            }
                            if batch.account.is_some() {
                                st.live_chat.account = batch.account;
                            }
                            let added = st.live_chat.push_batch(
                                batch.messages,
                                batch.next,
                                batch.timeout_ms,
                            );
                            if st.live_chat.auto_translate {
                                for m in added {
                                    if translate::is_translatable(&m.text)
                                        && !st.live_chat.translations.contains_key(&m.id)
                                        && st.live_chat.translating.insert(m.id.clone())
                                    {
                                        to_translate.push((m.id, m.text));
                                    }
                                }
                            }
                        }
                        Err(_) => {
                            st.live_chat.polling = false;
                            st.live_chat.ended = true;
                        }
                    }
                }
                if !to_translate.is_empty() && self.spawn_network {
                    self.spawn_live_chat_batch_translate(tab_id, serial, to_translate);
                }
            }
            WorkResult::LiveChatTranslated {
                tab_id,
                serial,
                entries,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.live_chat.serial == serial
                {
                    for (id, tr) in entries {
                        st.live_chat.translating.remove(&id);
                        st.live_chat.translations.insert(id, tr);
                    }
                }
            }
            WorkResult::LiveChatSent {
                tab_id,
                serial,
                result,
            } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Watch(st) = &mut tab.page
                    && st.live_chat.serial == serial
                {
                    st.live_chat.sending = false;
                    match result {
                        Ok(()) => {
                            st.live_chat.input.clear();
                            self.push_toast(
                                t("Message sent").to_string(),
                                Vec::new(),
                                Duration::from_secs(2),
                            );
                        }
                        Err(e) => {
                            self.push_toast(e, Vec::new(), Duration::from_secs(4));
                        }
                    }
                }
            }
            WorkResult::ShortsFeedLoaded {
                tab_id,
                serial,
                append,
                result,
            } => {
                let spawn_net = self.spawn_network;
                let mut start_play: Option<(VideoItem, bool)> = None;
                let mut fetch_more: Option<(u64, String, bool)> = None;
                let cur_eof_count = self
                    .players
                    .session_for_tab(tab_id)
                    .map(|s| s.eof_count)
                    .unwrap_or(0);
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id)
                    && let PageState::Shorts(st) = &mut tab.page
                    && st.serial == serial
                {
                    st.loading = false;
                    st.loading_more = false;
                    let incog = tab.incognito;
                    match result {
                        Ok((mut items, next)) => {
                            if !append
                                && let Some(seed_id) = st.seed_id.clone()
                                && !items.iter().any(|v| v.id == seed_id)
                            {
                                items.insert(
                                    0,
                                    VideoItem {
                                        id: seed_id.clone(),
                                        thumbnail: innertube::default_thumb(&seed_id),
                                        is_short: true,
                                        ..Default::default()
                                    },
                                );
                            }
                            if append {
                                let was_empty = st.feed.is_empty();
                                st.append_unique(items);
                                if was_empty {
                                    st.index = 0;
                                    st.last_eof_count = cur_eof_count;
                                    start_play = st.current().cloned().map(|v| (v, incog));
                                }
                            } else {
                                st.feed = items;
                                st.index = 0;
                                st.last_eof_count = cur_eof_count;
                                start_play = st.current().cloned().map(|v| (v, incog));
                            }
                            st.continuation = next;
                            if st.feed.is_empty() && st.continuation.is_none() {
                                st.error = Some("No Shorts returned — press Ctrl+R to retry".into());
                            } else {
                                st.error = None;
                            }
                            // `shorts_feed(None, None)` returns the seed Short first plus a
                            // continuation token; immediately fetch the full sequence so `↓`/`j`
                            // and 5-item RAM preload work right away.
                            if spawn_net
                                && st.should_fetch_more()
                                && let Some(tok) = st.continuation.clone()
                            {
                                st.loading_more = true;
                                fetch_more = Some((st.serial, tok, incog));
                            }
                            let s = store::settings_snapshot();
                            if spawn_net {
                                st.sync_preload(s.default_quality, s.audio_only, true);
                            }
                        }
                        Err(e) => {
                            if !append {
                                st.error = Some(e);
                            }
                        }
                    }
                }
                if let Some((vid, incog)) = start_play {
                    let sess = self.players.ensure_session_for_tab(tab_id, incog);
                    sess.is_short_mode = true;
                    sess.play_video(vid, None, None, spawn_net);
                }
                if let Some((sh_serial, tok, incog)) = fetch_more {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(incog, || {
                            innertube::shorts_feed(Some(&tok), None)
                        })
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::ShortsFeedLoaded {
                            tab_id,
                            serial: sh_serial,
                            append: true,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            WorkResult::OAuthCodeReady {
                user_code,
                activate_url,
                cancel,
            } => {
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.oauth_login = Some(OAuthLoginUi {
                            user_code: user_code.clone(),
                            activate_url: activate_url.clone(),
                            status: t("Waiting for approval in browser…").to_string(),
                            cancel: Arc::clone(&cancel),
                        });
                    }
                }
                let _ = clipboard::copy_text(&user_code);
                let _ = open::that_detached(&activate_url);
                self.push_toast(
                    format!("🔑 OAuth code copied: {user_code}"),
                    Vec::new(),
                    Duration::from_secs(6),
                );
            }
            WorkResult::OAuthFinished(res) => {
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.oauth_login = None;
                        st.status_banner = Some(match &res {
                            Ok(msg) => msg.clone(),
                            Err(e) => format!("OAuth: {e}"),
                        });
                    }
                }
                match res {
                    Ok(msg) => self.push_toast(msg, Vec::new(), Duration::from_secs(4)),
                    Err(e) => self.push_toast(format!("OAuth: {e}"), Vec::new(), Duration::from_secs(4)),
                }
            }
            WorkResult::BrowserSignInFinished(res) => {
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.browser_login = None;
                        st.status_banner = Some(match &res {
                            Ok(msg) => msg.clone(),
                            Err(e) => format!("Browser sign-in: {e}"),
                        });
                    }
                }
                match res {
                    Ok(msg) => self.push_toast(msg, Vec::new(), Duration::from_secs(4)),
                    Err(e) => self.push_toast(
                        format!("Browser sign-in: {e}"),
                        Vec::new(),
                        Duration::from_secs(4),
                    ),
                }
            }
            WorkResult::SubsSynced(res) => match res {
                Ok((added, total)) => {
                    self.push_toast(
                        tf!("Synced subscriptions ({0} new, {1} total)", added, total),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                }
                Err(e) => {
                    self.push_toast(
                        format!("Sync failed: {e}"),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                }
            },
        }
    }

    pub fn handle_app_event(&mut self, ev: AppEvent) -> bool {
        match ev {
            AppEvent::Redraw | AppEvent::DownloadsChanged | AppEvent::OfflineChanged => {
                self.images.drain_ready();
                true
            }
            AppEvent::Toast {
                message,
                actions,
                duration,
            } => {
                self.push_toast(message, actions, duration);
                true
            }
            AppEvent::Navigate(route) => {
                self.navigate(route);
                true
            }
            AppEvent::NeedDownloadDir { pending_count } => {
                self.push_toast(
                    format!(
                        "{} ({pending_count})",
                        t("Choose a download folder")
                    ),
                    Vec::new(),
                    Duration::from_secs(4),
                );
                self.open_file_browser(FileBrowserPurpose::DownloadDir);
                true
            }
            AppEvent::NetworkStatusChanged { offline } => {
                if offline {
                    self.push_toast(
                        t("Offline mode active — switched to Offline library").to_string(),
                        Vec::new(),
                        Duration::from_secs(4),
                    );
                    if store::settings_snapshot().offline_enabled
                        && !matches!(
                            self.active_tab().page,
                            PageState::Watch(_) | PageState::Offline(_) | PageState::Settings(_)
                        )
                    {
                        self.navigate(Route::Offline);
                    }
                } else {
                    self.push_toast(
                        t("Back online").to_string(),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
                true
            }
            AppEvent::MediaCommand(cmd) => {
                self.players.handle_media_command(cmd, self.spawn_network)
            }
            AppEvent::Mpv { player_id, event } => {
                self.players
                    .route_mpv_event(player_id, event, self.spawn_network)
            }
        }
    }

    // ───────────────────────── Keyboard & Mouse Dispatch ─────────────────────────

}
