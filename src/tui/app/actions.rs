use super::*;

impl TuiApp {
    pub(super) fn handle_watch_action(&mut self, act: WatchAction) {
        let spawn_net = self.spawn_network;
        match act {
            WatchAction::TogglePause => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_pause();
                }
            }
            WatchAction::PrevVideo => {
                if let Some(s) = self.players.active_session_mut() {
                    s.play_prev(spawn_net);
                }
            }
            WatchAction::NextVideo => {
                if let Some(s) = self.players.active_session_mut() {
                    s.play_next(spawn_net);
                }
            }
            WatchAction::SeekRatio(r) => {
                if let Some(s) = self.players.active_session_mut()
                    && s.duration > 0.0
                {
                    let target = r.clamp(0.0, 1.0) * s.duration;
                    s.seek_to(target);
                }
            }
            WatchAction::SeekTo(secs) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_to(secs);
                }
            }
            WatchAction::CycleRenderMode => {
                let proto = self.images.protocol();
                let tab_id = self.active_tab().id;
                let incog = self.active_tab().incognito || incognito::global_active();
                let s = self.players.ensure_session_for_tab(tab_id, incog);
                let mode = s.cycle_render_mode(spawn_net);
                let lbl = if mode == RenderMode::InlineTerminal && proto == ImageProtocol::Kitty {
                    "Inline (Kitty HD)"
                } else if mode == RenderMode::InlineTerminal && proto == ImageProtocol::ITerm2 {
                    "Inline (HD)"
                } else {
                    mode.label()
                };
                self.push_toast(
                    format!("{}: {lbl}", t("Display mode")),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            WatchAction::CycleQuality => {
                if let Some(s) = self.players.active_session_mut() {
                    let next = s
                        .step_quality(true, spawn_net)
                        .or_else(|| {
                            s.available_qualities.first().copied().inspect(|&q| {
                                s.set_quality(q, spawn_net);
                            })
                        });
                    if let Some(q) = next {
                        self.push_toast(format!("Quality: {q}p"), Vec::new(), Duration::from_secs(2));
                    }
                }
            }
            WatchAction::StepSpeed => {
                if let Some(s) = self.players.active_session_mut() {
                    if s.speed >= 3.99 {
                        s.set_speed(0.5);
                    } else {
                        s.step_speed(true);
                    }
                    let sp = s.speed;
                    self.push_toast(format!("Speed: {sp:.2}x"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::CycleAspect => {
                if let Some(s) = self.players.active_session_mut() {
                    let lbl = s.cycle_aspect_mode();
                    self.push_toast(format!("Aspect: {lbl}"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::RotateVideo => {
                if let Some(s) = self.players.active_session_mut() {
                    s.rotate_next();
                    let rot = s.rotation;
                    self.push_toast(format!("Rotation: {rot}°"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::MarkA => {
                if let Some(s) = self.players.active_session_mut() {
                    s.mark_a();
                    self.push_toast(t("A-B repeat: point A set").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::MarkB => {
                if let Some(s) = self.players.active_session_mut() {
                    s.mark_b();
                    self.push_toast(t("A-B repeat active").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::ClearAb => {
                if let Some(s) = self.players.active_session_mut() {
                    s.clear_ab();
                    self.push_toast(t("A-B repeat cleared").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::CycleEq => {
                if let Some(s) = self.players.active_session_mut() {
                    let lbl = s.cycle_eq_preset();
                    self.push_toast(format!("EQ: {lbl}"), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::ToggleNormalize => {
                if let Some(s) = self.players.active_session_mut() {
                    let on = s.toggle_normalize_volume();
                    self.push_toast(
                        format!("Normalize volume: {}", if on { "ON" } else { "OFF" }),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::ToggleLoop => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_loop();
                }
            }
            WatchAction::ToggleCaptions => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_captions();
                }
            }
            WatchAction::CycleCaptionTrack => {
                if let Some(s) = self.players.active_session_mut() {
                    let msg = s.cycle_caption_track();
                    self.push_toast(msg, Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::ToggleSubTranslate => {
                if let Some(s) = self.players.active_session_mut() {
                    let on = s.toggle_sub_translate();
                    let (_, lang_name) = translate::configured_sub_target();
                    self.push_toast(
                        format!(
                            "{}: {} ({})",
                            t("Subtitle translation"),
                            if on { "ON" } else { "OFF" },
                            lang_name
                        ),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::ToggleStats => {
                if let Some(s) = self.players.active_session_mut() {
                    s.show_stats = !s.show_stats;
                    if s.show_stats {
                        s.refresh_stats();
                    }
                }
            }
            WatchAction::JumpToLive => {
                if let Some(s) = self.players.active_session_mut() {
                    s.jump_to_live();
                }
            }
            WatchAction::CheckUpcomingLive => {
                if let Some(s) = self.players.active_session_mut() {
                    s.check_upcoming_live(spawn_net);
                }
            }
            WatchAction::IdentifyMusicShazam => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.side_tab = WatchSideTab::Music;
                }
                if let Some(s) = self.players.active_session_mut() {
                    s.identify_music_shazam();
                }
            }
            WatchAction::OpenMusicVideo(vid) => {
                self.navigate(Route::Watch {
                    id: vid,
                    playlist: None,
                    start: None,
                });
            }
            WatchAction::SearchMusicQuery(q) => {
                self.navigate(Route::Search(q));
            }
            WatchAction::CopyMusicText(txt) => {
                let _ = clipboard::copy_text(&txt);
                self.push_toast(format!("📋 {txt}"), Vec::new(), Duration::from_secs(2));
            }
            WatchAction::OpenLanCast => self.open_lan_cast_modal(),
            WatchAction::SetChatMode(mode) => {
                let tab_id = self.active_tab().id;
                let mut poll_args = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.switch_mode(mode);
                    if let Some(tok) = st.live_chat.next_token.clone() {
                        st.live_chat.polling = true;
                        poll_args = Some((st.live_chat.serial, tok));
                    }
                }
                if let Some((serial, tok)) = poll_args && self.spawn_network {
                    self.spawn_live_chat_poll(tab_id, serial, tok);
                }
            }
            WatchAction::ToggleChatAutoTranslate => {
                let tab_id = self.active_tab().id;
                let mut to_tr = Vec::new();
                let mut serial = 0;
                let mut on = false;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.auto_translate = !st.live_chat.auto_translate;
                    on = st.live_chat.auto_translate;
                    serial = st.live_chat.serial;
                    if on {
                        for m in st.live_chat.messages.iter().rev().take(20) {
                            if translate::is_translatable(&m.text)
                                && !st.live_chat.translations.contains_key(&m.id)
                                && st.live_chat.translating.insert(m.id.clone())
                            {
                                to_tr.push((m.id.clone(), m.text.clone()));
                            }
                        }
                    }
                }
                if !to_tr.is_empty() && self.spawn_network {
                    self.spawn_live_chat_batch_translate(tab_id, serial, to_tr);
                }
                self.push_toast(
                    format!(
                        "Live Chat Auto-Translate: {}",
                        if on { "ON" } else { "OFF" }
                    ),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            WatchAction::TranslateChatMessage(msg_id) => {
                let tab_id = self.active_tab().id;
                let mut job = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page
                    && let Some(m) = st.live_chat.messages.iter().find(|m| m.id == msg_id)
                    && translate::is_translatable(&m.text)
                    && st.live_chat.translating.insert(msg_id.clone())
                {
                    job = Some((st.live_chat.serial, vec![(msg_id, m.text.clone())]));
                }
                if let Some((serial, batch)) = job && self.spawn_network {
                    self.spawn_live_chat_batch_translate(tab_id, serial, batch);
                }
            }
            WatchAction::FocusChatInput => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.input_focused = true;
                }
            }
            WatchAction::SendChatMessage => {
                let tab_id = self.active_tab().id;
                let mut payload = None;
                let mut err_msg = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    let txt = st.live_chat.input.trim().to_string();
                    if txt.is_empty() {
                        st.live_chat.input_focused = false;
                        return;
                    }
                    if let (Some(acc), Some(params)) =
                        (st.live_chat.account.clone(), st.live_chat.send_params.clone())
                    {
                        st.live_chat.sending = true;
                        payload = Some((st.live_chat.serial, acc, params, txt));
                    } else {
                        err_msg = Some(t("Sign in via Browser in Settings to send Live Chat messages").to_string());
                    }
                }
                if let Some(msg) = err_msg {
                    self.push_toast(msg, Vec::new(), Duration::from_secs(4));
                } else if let Some((serial, acc, params, txt)) = payload && self.spawn_network {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = innertube::send_live_chat(&acc, &params, &txt)
                            .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::LiveChatSent {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            WatchAction::ScrollChatUp => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.scroll_from_bottom =
                        st.live_chat.scroll_from_bottom.saturating_add(3);
                }
            }
            WatchAction::ScrollChatDown => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.live_chat.scroll_from_bottom =
                        st.live_chat.scroll_from_bottom.saturating_sub(3);
                }
            }
            WatchAction::SetSideTab(tab) => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.side_tab = tab;
                    st.side_selected = 0;
                    st.side_scroll = 0;
                }
            }
            WatchAction::PlayQueueIndex(i) => {
                let next_meta = self
                    .players
                    .active_session_mut()
                    .and_then(|s| {
                        let meta = s.queue.get(i).map(|v| (v.id.clone(), v.title.clone()));
                        if meta.is_some() {
                            s.play_queue_index(i, spawn_net);
                        }
                        meta
                    });
                if let Some((id, title)) = next_meta {
                    let tab = self.active_tab_mut();
                    let new_route = Route::Watch {
                        id,
                        playlist: None,
                        start: None,
                    };
                    tab.page = PageState::for_route(&new_route);
                    tab.route = new_route;
                    tab.title = title;
                }
            }
            WatchAction::MoveQueueUp(i) => {
                if i > 0
                    && let Some(s) = self.players.active_session_mut()
                {
                    s.move_queue_item(i, i - 1);
                }
            }
            WatchAction::MoveQueueDown(i) => {
                if let Some(s) = self.players.active_session_mut()
                    && i + 1 < s.queue.len()
                {
                    s.move_queue_item(i, i + 1);
                }
            }
            WatchAction::RemoveQueueIndex(i) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.remove_queue_item(i);
                }
            }
            WatchAction::ShuffleQueue => {
                if let Some(s) = self.players.active_session_mut() {
                    s.shuffle_queue_keeping_current();
                    self.push_toast(t("Queue shuffled").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::RemoveWatchedQueue => {
                if let Some(s) = self.players.active_session_mut() {
                    let n = s.remove_watched_from_queue();
                    self.push_toast(
                        tf!("Removed {0} watched videos", n),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            WatchAction::ToggleLoopQueue => {
                if let Some(s) = self.players.active_session_mut() {
                    s.loop_queue = !s.loop_queue;
                }
            }
            WatchAction::EnqueueRelated(idx) => {
                let vid = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .and_then(|w| w.related.iter().filter_map(|i| i.as_video()).nth(idx).cloned());
                if let Some(v) = vid
                    && let Some(s) = self.players.active_session_mut()
                {
                    s.enqueue(v);
                    self.push_toast(t("Added to queue").to_string(), Vec::new(), Duration::from_secs(2));
                }
            }
            WatchAction::PlayRelated(idx) => {
                let vid = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .and_then(|w| w.related.iter().filter_map(|i| i.as_video()).nth(idx).cloned());
                if let Some(v) = vid {
                    self.open_video(v, false, false);
                }
            }
            WatchAction::ScrollDown => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.page_scroll = st.page_scroll.saturating_add(3);
                    st.mini_dismissed = false;
                }
            }
            WatchAction::ScrollUp => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.page_scroll = st.page_scroll.saturating_sub(3);
                }
            }
            WatchAction::ExpandMiniPlayer => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.page_scroll = 0;
                    st.mini_dismissed = false;
                } else if let Some(vid) = self
                    .players
                    .active_session()
                    .and_then(|s| s.video.as_ref())
                    .map(|v| v.id.clone())
                {
                    self.navigate(Route::Watch {
                        id: vid,
                        playlist: None,
                        start: None,
                    });
                }
            }
            WatchAction::DismissMiniPlayer => {
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    st.mini_dismissed = true;
                } else {
                    self.mini_dismissed = true;
                    if let Some(s) = self.players.active_session_mut() {
                        s.teardown_engine();
                    }
                }
            }
        }
    }

    // ───────────────────────── Phase 6: Comments, Live Chat, Shorts, LAN Cast ─────────────────────────

    pub(super) fn tick_watch_and_shorts(&mut self) -> bool {
        let mut changed = false;
        let active_id = self.active_tab().id;
        let spawn_net = self.spawn_network;

        let watch_info_snap = self
            .players
            .session_for_tab(active_id)
            .and_then(|s| s.watch_info.clone());

        let mut fetch_comments: Option<(u64, u64, String, bool)> = None;
        let mut poll_chat: Option<(u64, u64, String)> = None;

        if let PageState::Watch(st) = &mut self.active_tab_mut().page {
            if let Some(info) = &watch_info_snap
                && st.hydrated_watch_id.as_deref() != Some(info.id.as_str())
            {
                st.hydrated_watch_id = Some(info.id.clone());
                st.comments.reset_for_video(
                    info.id.clone(),
                    info.comments_sort.0.clone().or_else(|| info.comments_token.clone()),
                    info.comments_sort.1.clone(),
                    info.comment_count_text.clone(),
                );
                if let Some(tok) = info.comments_token.clone() {
                    st.comments.loading = true;
                    fetch_comments = Some((active_id, st.comments.serial, tok, false));
                }
                st.live_chat
                    .reset_for_video(info.id.clone(), info.live_chat.clone());
                if st.live_chat.is_available() && st.side_tab == WatchSideTab::Queue {
                    st.side_tab = WatchSideTab::LiveChat;
                }
                changed = true;
            }
            if st.live_chat.due_for_poll()
                && let Some(tok) = st.live_chat.next_token.clone()
            {
                st.live_chat.polling = true;
                poll_chat = Some((active_id, st.live_chat.serial, tok));
            }
        }

        let sess_short_snap = self
            .players
            .session_for_tab(active_id)
            .map(|s| (s.eof_count, s.loading));
        let mut advance_short = false;
        let mut loop_short = false;
        let mut preload_sync: Option<(Vec<VideoItem>, usize)> = None;
        if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
            if let Some(info) = &watch_info_snap
                && st.hydrated_comment_id.as_deref() != Some(info.id.as_str())
            {
                st.hydrated_comment_id = Some(info.id.clone());
                st.comments.reset_for_video(
                    info.id.clone(),
                    info.comments_sort.0.clone().or_else(|| info.comments_token.clone()),
                    info.comments_sort.1.clone(),
                    info.comment_count_text.clone(),
                );
                if let Some(tok) = info.comments_token.clone() {
                    st.comments.loading = true;
                    fetch_comments = Some((active_id, st.comments.serial, tok, false));
                }
                changed = true;
            }
            if let Some((eof_count, loading)) = sess_short_snap {
                if eof_count != st.last_eof_count {
                    st.last_eof_count = eof_count;
                    if store::settings_snapshot().shorts_autoadvance {
                        advance_short = true;
                    } else {
                        loop_short = true;
                    }
                }
                if !loading && !st.feed.is_empty() {
                    preload_sync = Some((st.feed.clone(), st.index));
                }
            }
        } else {
            shorts_preload::suspend();
        }
        if loop_short && let Some(s_mut) = self.players.active_session_mut() {
            s_mut.seek_to(0.0);
            s_mut.set_paused(false);
        }

        if let Some((tab_id, serial, tok, append)) = fetch_comments && spawn_net {
            self.spawn_comments_fetch(tab_id, serial, tok, append);
        }
        if let Some((tab_id, serial, tok)) = poll_chat && spawn_net {
            self.spawn_live_chat_poll(tab_id, serial, tok);
        }
        if let Some((feed, idx)) = preload_sync && spawn_net && idx < feed.len() {
            let s = store::settings_snapshot();
            shorts_preload::update(&feed[idx..], s.default_quality, s.audio_only, true);
        }
        if advance_short {
            self.handle_shorts_action(ShortsAction::NextShort);
            changed = true;
        }
        changed
    }

    pub(super) fn spawn_comments_fetch(&self, tab_id: u64, serial: u64, token: String, append: bool) {
        let tx = self.work_tx.clone();
        std::thread::spawn(move || {
            let res = innertube::account_comments(&token).map_err(|e| e.to_string());
            let _ = tx.send(WorkResult::CommentsLoaded {
                tab_id,
                serial,
                append,
                result: res,
            });
            events::request_redraw();
        });
    }

    pub(super) fn spawn_live_chat_poll(&self, tab_id: u64, serial: u64, token: String) {
        let tx = self.work_tx.clone();
        std::thread::spawn(move || {
            let res = innertube::account_live_chat(&token).map_err(|e| e.to_string());
            let _ = tx.send(WorkResult::LiveChatBatchLoaded {
                tab_id,
                serial,
                result: res,
            });
            events::request_redraw();
        });
    }

    pub(super) fn spawn_live_chat_batch_translate(
        &self,
        tab_id: u64,
        serial: u64,
        messages: Vec<(String, String)>,
    ) {
        let tx = self.work_tx.clone();
        let (target_code, _) = translate::configured_chat_target();
        let engine = store::settings_snapshot().chat_translate_engine.clone();
        let target = target_code.to_string();
        std::thread::spawn(move || {
            let mut entries = Vec::with_capacity(messages.len());
            for (id, text) in messages {
                if let Ok(tr) = translate::translate_with_engine(&text, &target, &engine) {
                    entries.push((id, tr));
                }
            }
            if !entries.is_empty() {
                let _ = tx.send(WorkResult::LiveChatTranslated {
                    tab_id,
                    serial,
                    entries,
                });
                events::request_redraw();
            }
        });
    }

    pub(super) fn handle_comment_action(&mut self, act: CommentAction) {
        let tab_id = self.active_tab().id;
        let spawn_net = self.spawn_network;

        match act {
            CommentAction::SetSort(sort) => {
                let mut fetch = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    cs.sort = sort;
                    cs.selected = 0;
                    cs.scroll = 0;
                    match sort {
                        CommentSort::Top => {
                            if let Some(tok) = cs.sort_top_token.clone() {
                                cs.serial += 1;
                                cs.loading = true;
                                cs.items.clear();
                                fetch = Some((cs.serial, tok));
                            }
                        }
                        CommentSort::Newest => {
                            if let Some(tok) = cs.sort_new_token.clone() {
                                cs.serial += 1;
                                cs.loading = true;
                                cs.items.clear();
                                fetch = Some((cs.serial, tok));
                            }
                        }
                        CommentSort::Timed => {}
                    }
                }
                if let Some((serial, tok)) = fetch && spawn_net {
                    self.spawn_comments_fetch(tab_id, serial, tok, false);
                }
            }
            CommentAction::Select(idx) => {
                let vis = self.last_visible_rows.max(1);
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    let cur = cs.selected as isize;
                    cs.move_selection(idx as isize - cur, vis);
                }
            }
            CommentAction::LoadMore => {
                let mut fetch = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && !cs.loading_more
                    && let Some(tok) = cs.continuation.clone()
                {
                    cs.loading_more = true;
                    fetch = Some((cs.serial, tok));
                }
                if let Some((serial, tok)) = fetch && spawn_net {
                    self.spawn_comments_fetch(tab_id, serial, tok, true);
                }
            }
            CommentAction::TranslateComment(cid) => {
                let mut job = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    if cs.translations.contains_key(&cid) {
                        if !cs.show_original.remove(&cid) {
                            cs.show_original.insert(cid);
                        }
                    } else if let Some(text) =
                        cs.items.iter().find(|c| c.id == cid).map(|c| c.text.clone())
                        && cs.translating.insert(cid.clone())
                    {
                        job = Some((cs.serial, cid, text));
                    }
                }
                if let Some((serial, cid, text)) = job && spawn_net {
                    let tx = self.work_tx.clone();
                    let (target, _) = translate::configured_target();
                    let target = target.to_string();
                    std::thread::spawn(move || {
                        let res = translate::translate(&text, &target).map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::CommentTranslated {
                            tab_id,
                            serial,
                            comment_id: cid,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            CommentAction::ToggleLike(cid) => {
                let mut react_job = None;
                let mut need_login = false;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    let acc = cs.account.clone();
                    if let Some(c) = cs.items.iter_mut().find(|c| c.id == cid) {
                        let actions = if c.actions.liked {
                            c.actions.unlike.clone()
                        } else {
                            c.actions.like.clone()
                        };
                        if let Some(acc) = acc && !actions.is_empty() {
                            c.actions.liked = !c.actions.liked;
                            if c.actions.liked && !c.actions.liked_count.is_empty() {
                                c.likes = c.actions.liked_count.clone();
                            } else if !c.actions.liked && !c.actions.unliked_count.is_empty() {
                                c.likes = c.actions.unliked_count.clone();
                            }
                            react_job = Some((acc, actions));
                        } else {
                            need_login = true;
                        }
                    }
                }
                if need_login {
                    self.push_toast(
                        t("Sign in via Browser to like comments").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                } else if let Some((acc, actions)) = react_job && spawn_net {
                    std::thread::spawn(move || {
                        if let Err(e) = innertube::react_to_comment(&acc, &actions) {
                            events::toast(format!("Like failed: {e}"));
                        }
                    });
                }
            }
            CommentAction::ToggleReplies(cid) => {
                let mut fetch_job = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && !cs.expanded_replies.remove(&cid) {
                        cs.expanded_replies.insert(cid.clone());
                        if !cs.replies.contains_key(&cid)
                            && let Some(tok) = cs
                                .items
                                .iter()
                                .find(|c| c.id == cid)
                                .and_then(|c| c.replies_token.clone())
                            && cs.loading_replies.insert(cid.clone())
                        {
                            fetch_job = Some((cs.serial, cid, tok));
                        }
                    }
                if let Some((serial, cid, tok)) = fetch_job && spawn_net {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = innertube::account_comments(&tok)
                            .map(|p| p.comments)
                            .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::CommentRepliesLoaded {
                            tab_id,
                            serial,
                            comment_id: cid,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            CommentAction::StartNewComment => {
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    cs.composer = Some(CommentComposer::NewComment {
                        text: String::new(),
                    });
                }
            }
            CommentAction::StartReply(cid) => {
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && let Some(c) = cs.items.iter().find(|c| c.id == cid)
                    && let Some(params) = c.actions.reply.clone()
                {
                    cs.composer = Some(CommentComposer::ReplyTo {
                        comment_id: cid,
                        author: c.author.clone(),
                        params,
                        text: String::new(),
                    });
                }
            }
            CommentAction::CancelComposer => {
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs {
                    cs.composer = None;
                }
            }
            CommentAction::SubmitComposer => {
                let mut post_job = None;
                let mut err_msg = None;
                let cs = match &mut self.active_tab_mut().page {
                    PageState::Watch(st) => Some(&mut st.comments),
                    PageState::Shorts(st) => Some(&mut st.comments),
                    _ => None,
                };
                if let Some(cs) = cs
                    && let Some(comp) = cs.composer.clone()
                {
                    let text = comp.text().trim().to_string();
                    if text.is_empty() {
                        cs.composer = None;
                        return;
                    }
                    if let Some(acc) = cs.account.clone() {
                        match comp {
                            CommentComposer::NewComment { .. } => {
                                if let Some(params) = cs.create_params.clone() {
                                    cs.submitting = true;
                                    post_job = Some((cs.serial, acc, params, text, false));
                                } else {
                                    err_msg = Some(
                                        t("Comments cannot be posted on this video").to_string(),
                                    );
                                }
                            }
                            CommentComposer::ReplyTo { params, .. } => {
                                cs.submitting = true;
                                post_job = Some((cs.serial, acc, params, text, true));
                            }
                        }
                    } else {
                        err_msg = Some(
                            t("Sign in via Browser in Settings to post comments").to_string(),
                        );
                    }
                }
                if let Some(msg) = err_msg {
                    self.push_toast(msg, Vec::new(), Duration::from_secs(4));
                } else if let Some((serial, acc, params, text, is_reply)) = post_job && spawn_net {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = if is_reply {
                            innertube::post_reply(&acc, &params, &text)
                                .map(|_| t("Reply posted").to_string())
                        } else {
                            innertube::post_comment(&acc, &params, &text)
                                .map(|_| t("Comment posted").to_string())
                        }
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::CommentPosted {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            CommentAction::JumpTimestamp(secs) => {
                if let Some(s) = self.players.active_session_mut() {
                    s.seek_to(secs);
                    self.push_toast(
                        format!("⏱ {}", crate::tui::pages::watch::format_time(secs)),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            CommentAction::OpenLink(url) => {
                if !http::is_safe_remote_url(&url, false) {
                    self.push_toast(
                        t("Blocked unsafe link").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                    return;
                }
                if let Some(route) = route_from_link(&url) {
                    self.navigate(route);
                } else if open::that_detached(&url).is_err() {
                    let _ = clipboard::copy_text(&url);
                    self.push_toast(format!("📋 {url}"), Vec::new(), Duration::from_secs(3));
                }
            }
            CommentAction::TranslateDescription => {
                let desc = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .map(|w| w.description.clone())
                    .unwrap_or_default();
                let mut job = None;
                if let PageState::Watch(st) = &mut self.active_tab_mut().page {
                    if st.comments.desc_translated.is_some() {
                        st.comments.desc_show_translated = !st.comments.desc_show_translated;
                    } else if !desc.trim().is_empty() && !st.comments.desc_translating {
                        st.comments.desc_translating = true;
                        job = Some((st.comments.serial, desc));
                    }
                }
                if let Some((serial, text)) = job && spawn_net {
                    let tx = self.work_tx.clone();
                    let (target, _) = translate::configured_target();
                    let target = target.to_string();
                    std::thread::spawn(move || {
                        let res = translate::translate(&text, &target).map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::DescriptionTranslated {
                            tab_id,
                            serial,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
        }
    }

    pub(super) fn handle_shorts_action(&mut self, act: ShortsAction) {
        let tab_id = self.active_tab().id;
        let incog = self.active_tab().incognito;
        let spawn_net = self.spawn_network;

        match act {
            ShortsAction::PrevShort | ShortsAction::NextShort => {
                let delta = if act == ShortsAction::NextShort { 1 } else { -1 };
                let mut next_vid = None;
                let mut fetch_more = None;
                if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
                    next_vid = st.step(delta);
                    let s = store::settings_snapshot();
                    if spawn_net {
                        st.sync_preload(s.default_quality, s.audio_only, true);
                    }
                    if st.should_fetch_more()
                        && let Some(tok) = st.continuation.clone()
                    {
                        st.loading_more = true;
                        fetch_more = Some((st.serial, tok));
                    }
                }
                if let Some(vid) = next_vid {
                    let sess = self.players.ensure_session_for_tab(tab_id, incog);
                    sess.is_short_mode = true;
                    sess.play_video(vid, None, None, spawn_net);
                }
                if let Some((serial, tok)) = fetch_more && spawn_net {
                    let tx = self.work_tx.clone();
                    std::thread::spawn(move || {
                        let res = incognito::with_scope(incog, || {
                            innertube::shorts_feed(Some(&tok), None)
                        })
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkResult::ShortsFeedLoaded {
                            tab_id,
                            serial,
                            append: true,
                            result: res,
                        });
                        events::request_redraw();
                    });
                }
            }
            ShortsAction::TogglePause => {
                if let Some(s) = self.players.active_session_mut() {
                    s.toggle_pause();
                }
            }
            ShortsAction::ToggleAutoAdvance => {
                let next = !store::settings_snapshot().shorts_autoadvance;
                store::update_settings(|s| s.shorts_autoadvance = next);
                self.push_toast(
                    format!(
                        "{}: {}",
                        t("Shorts auto-advance"),
                        if next { "ON" } else { "OFF" }
                    ),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            ShortsAction::ToggleComments => {
                if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
                    st.comments_open = !st.comments_open;
                }
            }
            ShortsAction::CycleRenderMode => {
                if let Some(s) = self.players.active_session_mut() {
                    let mode = s.cycle_render_mode(spawn_net);
                    self.push_toast(
                        format!("{}: {}", t("Display mode"), mode.label()),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ShortsAction::ToggleSubTranslate => {
                self.handle_watch_action(WatchAction::ToggleSubTranslate);
            }
            ShortsAction::ToggleSubscribe => {
                let info = self
                    .players
                    .active_session()
                    .and_then(|s| s.watch_info.as_ref())
                    .map(|w| (w.channel.id.clone(), w.channel.name.clone(), w.channel.avatar.clone()));
                if let Some((cid, name, avatar)) = info && !cid.is_empty() {
                    let subbed = if store::is_subscribed(&cid) {
                        store::unsubscribe(&cid);
                        false
                    } else {
                        store::subscribe(&cid, &name, avatar.as_deref());
                        true
                    };
                    self.push_toast(
                        if subbed {
                            format!("✓ {}: {name}", t("Subscribed"))
                        } else {
                            format!("{}: {name}", t("Unsubscribed"))
                        },
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            ShortsAction::IdentifyMusic => {
                if let Some(s) = self.players.active_session_mut() {
                    s.identify_music_shazam();
                }
            }
            ShortsAction::OpenInWatch => {
                let vid = match &self.active_tab().page {
                    PageState::Shorts(st) => st.current().map(|v| v.id.clone()),
                    _ => None,
                };
                if let Some(id) = vid {
                    self.navigate(Route::Watch {
                        id,
                        playlist: None,
                        start: None,
                    });
                }
            }
            ShortsAction::CopyLink => {
                let vid = match &self.active_tab().page {
                    PageState::Shorts(st) => st.current().map(|v| v.id.clone()),
                    _ => None,
                };
                if let Some(id) = vid {
                    let url = format!("https://www.youtube.com/shorts/{id}");
                    let _ = clipboard::copy_text(&url);
                    self.push_toast(format!("📋 {url}"), Vec::new(), Duration::from_secs(2));
                }
            }
            ShortsAction::ClearChannelContext => {
                if let PageState::Shorts(st) = &mut self.active_tab_mut().page {
                    st.channel_context = None;
                    st.feed.clear();
                    st.index = 0;
                    st.continuation = None;
                }
                self.load_current_tab(true);
            }
        }
    }

    pub fn open_lan_cast_modal(&mut self) {
        let addresses = lan_cast::addresses().unwrap_or_default();
        let active_url = lan_cast::url();
        let qr_text = active_url
            .as_deref()
            .and_then(|u| crate::cli::output::render_qr_unicode(u).ok());
        self.modal = Some(ModalState::LanCast {
            addresses,
            selected_ip: 0,
            url: active_url,
            qr_text,
            error: None,
        });
    }

    pub(super) fn toggle_lan_cast(&mut self) {
        let Some(ModalState::LanCast {
            addresses,
            selected_ip,
            url,
            qr_text,
            error,
        }) = &mut self.modal
        else {
            return;
        };
        if url.is_some() {
            lan_cast::stop();
            *url = None;
            *qr_text = None;
            *error = None;
            return;
        }
        let Some(&ip) = addresses.get(*selected_ip) else {
            *error = Some(t("No private LAN IPv4 address found").to_string());
            return;
        };
        match lan_cast::start(ip) {
            Ok(new_url) => {
                *qr_text = crate::cli::output::render_qr_unicode(&new_url).ok();
                *url = Some(new_url);
                *error = None;
            }
            Err(e) => *error = Some(e.to_string()),
        }
    }

    pub(super) fn cycle_translate_lang_code(current: &str) -> String {
        let mut codes: Vec<&'static str> = vec![locale::AUTO_TRANSLATE_LANG];
        for &(code, _) in locale::LANGUAGES {
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
        let idx = codes.iter().position(|&c| c == current).unwrap_or(0);
        codes[(idx + 1) % codes.len()].to_string()
    }

    // ───────────────────────── Phase 7: Downloads, Offline, Settings & File Browser ─────────────────────────

    pub(super) fn handle_downloads_action(&mut self, act: DownloadsAction) {
        match act {
            DownloadsAction::FocusUrl => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.focus_field = DownloadsFocusField::UrlInput;
                }
            }
            DownloadsAction::FocusAudioLangs => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.focus_field = DownloadsFocusField::AudioLangs;
                }
            }
            DownloadsAction::CycleFormat => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.format_idx = (st.format_idx + 1) % downloads::FORMATS.len();
                    let (id, _) = st.selected_format();
                    store::update_settings(|s| s.download_format = id.to_string());
                }
            }
            DownloadsAction::CycleCodec => {
                let next = match store::settings_snapshot().codec_pref.as_str() {
                    "vp9" => "av1",
                    "av1" => "h264",
                    _ => "vp9",
                };
                store::update_settings(|s| s.codec_pref = next.to_string());
            }
            DownloadsAction::CycleAudioKbps => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.audio_kbps_idx = (st.audio_kbps_idx + 1) % downloads::AUDIO_QUALITIES.len();
                }
            }
            DownloadsAction::StartVideoDownload => {
                let (raw, fmt_spec, langs, fmt_id, kbps) = match &self.active_tab().page {
                    PageState::Downloads(st) => {
                        let (fid, _) = st.selected_format();
                        let (kbps, _) = st.selected_audio_kbps();
                        (
                            st.url_input.clone(),
                            st.build_format_spec(),
                            st.parsed_audio_langs(),
                            fid.to_string(),
                            kbps,
                        )
                    }
                    _ => return,
                };
                let Some(vid_id) = dl_page::resolve_download_video_id(&raw) else {
                    self.push_toast(
                        t("Enter a valid YouTube URL or 11-char video ID").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                    return;
                };
                let video = VideoItem {
                    id: vid_id.clone(),
                    title: format!("YouTube [{vid_id}]"),
                    thumbnail: innertube::default_thumb(&vid_id),
                    ..Default::default()
                };
                if langs.len() > 1 || kbps > 0 {
                    downloads::start_with_options(
                        video,
                        fmt_id.clone(),
                        fmt_id == "audio",
                        kbps,
                        langs,
                        Vec::new(),
                    );
                } else {
                    downloads::start(video, Some(fmt_spec));
                }
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.url_input.clear();
                }
            }
            DownloadsAction::StartTranscript(ext) => {
                let raw = match &self.active_tab().page {
                    PageState::Downloads(st) => st.url_input.clone(),
                    _ => return,
                };
                let Some(vid_id) = dl_page::resolve_download_video_id(&raw) else {
                    self.push_toast(
                        t("Enter a YouTube URL or ID first to download transcript").to_string(),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                    return;
                };
                if ext == "vtt" {
                    dl_page::export_vtt_transcript(vid_id);
                } else {
                    let video = VideoItem {
                        id: vid_id.clone(),
                        title: format!("Transcript [{vid_id}]"),
                        thumbnail: innertube::default_thumb(&vid_id),
                        ..Default::default()
                    };
                    downloads::start(video, Some(ext));
                }
            }
            DownloadsAction::RescanTools => {
                streams::reset_ytdlp_cache();
                let yt = streams::ytdlp_path().is_some();
                let ff = downloads::ffmpeg_path().is_some();
                for tab in &mut self.tabs {
                    if let PageState::Settings(st) = &mut tab.page {
                        st.refresh_env();
                    }
                }
                self.push_toast(
                    format!(
                        "Tools rescanned — yt-dlp: {} • FFmpeg: {}",
                        if yt { "OK" } else { "Missing" },
                        if ff { "OK" } else { "Missing" }
                    ),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            DownloadsAction::FetchYtDlp => downloads::fetch_ytdlp(),
            DownloadsAction::FetchFfmpeg => downloads::fetch_ffmpeg(),
            DownloadsAction::PickDownloadDir => {
                self.open_file_browser(FileBrowserPurpose::DownloadDir);
            }
            DownloadsAction::OpenDownloadDir => {
                let dir = store::settings_snapshot().download_dir.clone();
                let _ = open::that_detached(&dir);
            }
            DownloadsAction::ClearFinished => {
                downloads::clear_history();
                self.push_toast(
                    t("Cleared finished downloads").to_string(),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            DownloadsAction::SelectJob(idx) => {
                if let PageState::Downloads(st) = &mut self.active_tab_mut().page {
                    st.selected = idx;
                }
            }
            DownloadsAction::CancelJob(id) => {
                downloads::cancel(id);
                self.push_toast(t("Download cancelled").to_string(), Vec::new(), Duration::from_secs(2));
            }
            DownloadsAction::RetryJob(id) => {
                let job = downloads::jobs().lock().iter().find(|j| j.id == id).cloned();
                if let Some(j) = job {
                    downloads::remove(id);
                    downloads::start(j.video, Some(j.format));
                }
            }
            DownloadsAction::OpenJobFile(id) => {
                let path = downloads::jobs()
                    .lock()
                    .iter()
                    .find(|j| j.id == id)
                    .and_then(|j| match &j.status {
                        JobStatus::Done(p) => Some(p.clone()),
                        _ => None,
                    });
                if let Some(p) = path {
                    downloads::open_file(&p);
                }
            }
            DownloadsAction::DeleteJobFile(id) => {
                downloads::delete_file(id);
                self.push_toast(t("Deleted downloaded file").to_string(), Vec::new(), Duration::from_secs(2));
            }
            DownloadsAction::RemoveJob(id) => downloads::remove(id),
        }
    }

    pub(super) fn handle_offline_action(&mut self, act: OfflineAction) {
        match act {
            OfflineAction::ToggleEnabled => {
                let next = !store::settings_snapshot().offline_enabled;
                store::update_settings(|s| s.offline_enabled = next);
            }
            OfflineAction::CycleQuality => {
                let cur = store::settings_snapshot().offline_quality.clone();
                let idx = offline::QUALITIES
                    .iter()
                    .position(|(k, _)| *k == cur)
                    .unwrap_or(2);
                let (next_k, next_l) = offline::QUALITIES[(idx + 1) % offline::QUALITIES.len()];
                store::update_settings(|s| s.offline_quality = next_k.to_string());
                self.push_toast(format!("Offline quality: {next_l}"), Vec::new(), Duration::from_secs(2));
            }
            OfflineAction::StepWarnPercent(delta) => {
                store::update_settings(|s| {
                    let cur = s.offline_warn_percent as i16 + delta as i16;
                    s.offline_warn_percent = cur.clamp(0, 99) as u8;
                });
            }
            OfflineAction::StepLockPercent(delta) => {
                store::update_settings(|s| {
                    let cur = s.offline_lock_percent as i16 + delta as i16;
                    s.offline_lock_percent = cur.clamp(0, 99) as u8;
                });
            }
            OfflineAction::PickOfflineDir => {
                self.open_file_browser(FileBrowserPurpose::OfflineDir);
            }
            OfflineAction::RecheckNetwork => {
                offline::recheck_network();
                self.push_toast(
                    t("Checking internet connection…").to_string(),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            OfflineAction::FocusFilter => {
                if let PageState::Offline(st) = &mut self.active_tab_mut().page {
                    st.filter_focused = true;
                }
            }
            OfflineAction::ClearFilter => {
                if let PageState::Offline(st) = &mut self.active_tab_mut().page {
                    st.filter_query.clear();
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            OfflineAction::ClearAll => {
                offline::clear_all();
                self.push_toast(
                    t("Cleared all offline videos").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            OfflineAction::SelectItem(idx) => {
                if let PageState::Offline(st) = &mut self.active_tab_mut().page {
                    st.selected = idx;
                }
            }
            OfflineAction::PlayItem(id) => {
                let vid = offline::items()
                    .lock()
                    .iter()
                    .find(|it| it.id == id)
                    .map(|it| it.video.clone());
                if let Some(v) = vid {
                    self.open_video(v, false, false);
                }
            }
            OfflineAction::CancelItem(id) => offline::cancel(id),
            OfflineAction::DeleteItem(id) => {
                offline::delete(id);
                self.push_toast(t("Removed offline video").to_string(), Vec::new(), Duration::from_secs(2));
            }
        }
    }

    pub(super) fn handle_settings_action(&mut self, act: SettingsAction) {
        match act {
            SettingsAction::SelectSection(sec) => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.section = sec;
                    st.search_query.clear();
                    st.search_focused = false;
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SettingsAction::FocusSearch => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.search_focused = true;
                }
            }
            SettingsAction::ClearSearch => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.search_query.clear();
                    st.selected = 0;
                    st.scroll = 0;
                }
            }
            SettingsAction::SelectRow(idx) => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.selected = idx;
                }
            }
            SettingsAction::ResetShortcut(action) => {
                store::update_settings(|s| {
                    shortcuts::reset_binding(&mut s.shortcuts, action);
                });
                self.push_toast(
                    format!("Reset [{}] to default", t(action.label())),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            SettingsAction::ClearShortcut(action) => {
                store::update_settings(|s| {
                    shortcuts::clear_binding(&mut s.shortcuts, action);
                });
                self.push_toast(
                    format!("Unassigned [{}]", t(action.label())),
                    Vec::new(),
                    Duration::from_secs(2),
                );
            }
            SettingsAction::OpenFileBrowser(purpose) => self.open_file_browser(purpose),
            SettingsAction::StepRow(id, dir) => match id {
                SettingRowId::GridColumns => {
                    store::update_settings(|s| {
                        let next = (s.grid_columns as i32 + dir as i32).clamp(0, 8) as u32;
                        s.grid_columns = next;
                    });
                }
                SettingRowId::OfflineWarnPercent => {
                    store::update_settings(|s| {
                        let next = (s.offline_warn_percent as i16 + (dir as i16) * 5).clamp(0, 99);
                        s.offline_warn_percent = next as u8;
                    });
                }
                SettingRowId::OfflineLockPercent => {
                    store::update_settings(|s| {
                        let next = (s.offline_lock_percent as i16 + (dir as i16) * 5).clamp(0, 99);
                        s.offline_lock_percent = next as u8;
                    });
                }
                SettingRowId::ShortsPreload => {
                    store::update_settings(|s| {
                        let next = (s.shorts_preload as i16 + dir as i16).clamp(0, 5) as u8;
                        s.shorts_preload = next;
                    });
                }
                SettingRowId::SponsorBlockMinDur => {
                    store::update_settings(|s| {
                        s.sb_min_duration = (s.sb_min_duration + (dir as f64) * 0.5).clamp(0.0, 30.0);
                    });
                }
                _ => self.handle_settings_action(SettingsAction::ActivateRow(id)),
            },
            SettingsAction::ActivateRow(id) => self.activate_setting_row(id),
        }
    }

    pub(super) fn activate_setting_row(&mut self, id: SettingRowId) {
        match id {
            SettingRowId::ThemeMode => self.cycle_theme(),
            SettingRowId::AccentColor => self.cycle_accent(),
            SettingRowId::AppLanguage => self.cycle_language(),
            SettingRowId::ImageProtocol => {
                let next = self.images.protocol().next();
                self.set_image_protocol(next);
            }
            SettingRowId::VimMode | SettingRowId::ShortcutVimToggle => self.toggle_vim_mode(),
            SettingRowId::AmbientMode => store::update_settings(|s| s.ambient_mode = !s.ambient_mode),
            SettingRowId::AlwaysShowTabBar => {
                store::update_settings(|s| s.always_show_tab_bar = !s.always_show_tab_bar);
            }
            SettingRowId::GridColumns => {
                store::update_settings(|s| s.grid_columns = (s.grid_columns + 1) % 7);
            }
            SettingRowId::Density => {
                store::update_settings(|s| {
                    s.density = match s.density.as_str() {
                        "compact" => "normal".into(),
                        "normal" => "comfy".into(),
                        _ => "compact".into(),
                    };
                });
            }
            SettingRowId::OriginalVideoTitles => {
                store::update_settings(|s| s.original_video_titles = !s.original_video_titles);
            }
            SettingRowId::DefaultQuality => {
                const Q: &[u32] = &[360, 480, 720, 1080, 1440, 2160];
                store::update_settings(|s| {
                    let i = Q.iter().position(|&q| q == s.default_quality).unwrap_or(3);
                    s.default_quality = Q[(i + 1) % Q.len()];
                });
            }
            SettingRowId::CodecPref => {
                store::update_settings(|s| {
                    s.codec_pref = match s.codec_pref.as_str() {
                        "vp9" => "av1".into(),
                        "av1" => "h264".into(),
                        _ => "vp9".into(),
                    };
                });
            }
            SettingRowId::DefaultSpeed => {
                const SP: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
                store::update_settings(|s| {
                    let i = SP
                        .iter()
                        .position(|&x| (x - s.default_speed).abs() < 0.05)
                        .unwrap_or(2);
                    s.default_speed = SP[(i + 1) % SP.len()];
                });
            }
            SettingRowId::RememberSpeed => store::update_settings(|s| s.remember_speed = !s.remember_speed),
            SettingRowId::RememberQuality => store::update_settings(|s| s.remember_quality = !s.remember_quality),
            SettingRowId::AutoplayNext => store::update_settings(|s| s.autoplay_next = !s.autoplay_next),
            SettingRowId::ResumePlayback => store::update_settings(|s| s.resume_playback = !s.resume_playback),
            SettingRowId::HwDec => store::update_settings(|s| s.hwdec = !s.hwdec),
            SettingRowId::AudioOnly => store::update_settings(|s| s.audio_only = !s.audio_only),
            SettingRowId::EnhancedBitrate => store::update_settings(|s| s.enhanced_bitrate = !s.enhanced_bitrate),
            SettingRowId::CaptionsEnabled => store::update_settings(|s| s.captions_enabled = !s.captions_enabled),
            SettingRowId::SubTranslate => {
                store::update_settings(|s| s.sub_translate = !s.sub_translate);
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::SubBilingual => {
                store::update_settings(|s| s.sub_bilingual = !s.sub_bilingual);
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::SubTranslateLang => {
                store::update_settings(|s| {
                    s.sub_translate_lang = Self::cycle_translate_lang_code(&s.sub_translate_lang);
                });
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::SubTranslateEngine => {
                store::update_settings(|s| {
                    s.sub_translate_engine = if s.sub_translate_engine == "google" {
                        "bing".into()
                    } else {
                        "google".into()
                    };
                });
                self.players.notify_translation_settings_changed();
            }
            SettingRowId::ChatBilingual => store::update_settings(|s| s.chat_bilingual = !s.chat_bilingual),
            SettingRowId::ChatTranslateLang => {
                store::update_settings(|s| {
                    s.chat_translate_lang = Self::cycle_translate_lang_code(&s.chat_translate_lang);
                });
            }
            SettingRowId::EqPreset => {
                store::update_settings(|s| {
                    let i = playback_logic::EQ_PRESETS
                        .iter()
                        .position(|(k, _, _)| *k == s.eq_preset)
                        .unwrap_or(0);
                    s.eq_preset =
                        playback_logic::EQ_PRESETS[(i + 1) % playback_logic::EQ_PRESETS.len()]
                            .0
                            .to_string();
                });
            }
            SettingRowId::NormalizeVolume => {
                store::update_settings(|s| s.normalize_volume = !s.normalize_volume);
            }
            SettingRowId::AspectMode => {
                store::update_settings(|s| {
                    s.aspect_mode = aspect::next_mode(&s.aspect_mode).to_string();
                });
            }
            SettingRowId::ShowHeatmap => store::update_settings(|s| s.show_heatmap = !s.show_heatmap),
            SettingRowId::MiniPlayerScroll => {
                store::update_settings(|s| s.miniplayer_while_scrolling = !s.miniplayer_while_scrolling);
            }
            SettingRowId::MiniPlayerLeave => {
                store::update_settings(|s| s.miniplayer_on_leave = !s.miniplayer_on_leave);
            }
            SettingRowId::IndependentTabPlayback => {
                store::update_settings(|s| s.independent_tab_playback = !s.independent_tab_playback);
            }
            SettingRowId::ShortsAutoAdvance => {
                store::update_settings(|s| s.shorts_autoadvance = !s.shorts_autoadvance);
            }
            SettingRowId::ShortsPreload => {
                store::update_settings(|s| s.shorts_preload = (s.shorts_preload + 1) % 6);
            }
            SettingRowId::ShortsInPlayer => {
                store::update_settings(|s| s.shorts_in_player = !s.shorts_in_player);
            }
            SettingRowId::ShowLiveViewers => {
                store::update_settings(|s| s.show_live_viewers = !s.show_live_viewers);
            }
            SettingRowId::SponsorBlockEnabled => {
                store::update_settings(|s| s.sponsorblock = !s.sponsorblock);
            }
            SettingRowId::SponsorBlockMinDur => {
                store::update_settings(|s| {
                    s.sb_min_duration = if s.sb_min_duration >= 5.0 { 0.0 } else { s.sb_min_duration + 0.5 };
                });
            }
            SettingRowId::SponsorBlockNotify => {
                store::update_settings(|s| s.sb_notify = !s.sb_notify);
            }
            SettingRowId::SponsorCategory(cat) => {
                store::update_settings(|s| {
                    let cur = s.sb_actions.get(&cat).map(String::as_str).unwrap_or("off");
                    let next = match cur {
                        "skip" => "ask",
                        "ask" => "show",
                        "show" => "off",
                        _ => "skip",
                    };
                    s.sb_actions.insert(cat.clone(), next.to_string());
                });
            }
            SettingRowId::DeArrowTitles => store::update_settings(|s| s.dearrow_titles = !s.dearrow_titles),
            SettingRowId::DeArrowThumbs => store::update_settings(|s| s.dearrow_thumbnails = !s.dearrow_thumbnails),
            SettingRowId::RydEnabled => store::update_settings(|s| s.ryd = !s.ryd),
            SettingRowId::MarkAiVideos => store::update_settings(|s| s.mark_ai_videos = !s.mark_ai_videos),
            SettingRowId::HideShorts => store::update_settings(|s| s.hide_shorts = !s.hide_shorts),
            SettingRowId::HideLive => store::update_settings(|s| s.hide_live = !s.hide_live),
            SettingRowId::HideUpcoming => store::update_settings(|s| s.hide_upcoming = !s.hide_upcoming),
            SettingRowId::HideMembersOnly => store::update_settings(|s| s.hide_members_only = !s.hide_members_only),
            SettingRowId::HideWatchedInFeed => store::update_settings(|s| s.hide_watched_in_feed = !s.hide_watched_in_feed),
            SettingRowId::HideComments => store::update_settings(|s| s.hide_comments = !s.hide_comments),
            SettingRowId::HideRelated => store::update_settings(|s| s.hide_related = !s.hide_related),
            SettingRowId::AddBlockedKeyword => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::AddBlockedKeyword(String::new()));
                }
            }
            SettingRowId::ClearBlockedKeywords => {
                store::update_settings(|s| s.blocked_keywords.clear());
                self.push_toast(t("Cleared blocked keywords").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::ClearHiddenVideos => {
                store::update_settings(|s| s.hidden_videos.clear());
                self.push_toast(t("Restored all hidden videos").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::PickDownloadDir => self.open_file_browser(FileBrowserPurpose::DownloadDir),
            SettingRowId::DownloadFormat => {
                store::update_settings(|s| {
                    let i = downloads::FORMATS
                        .iter()
                        .position(|(k, _, _)| *k == s.download_format)
                        .unwrap_or(0);
                    s.download_format = downloads::FORMATS[(i + 1) % downloads::FORMATS.len()].0.into();
                });
            }
            SettingRowId::EditDownloadName => {
                let cur = store::settings_snapshot().download_name.clone();
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::DownloadNameTemplate(cur));
                }
            }
            SettingRowId::RescanTools => self.handle_downloads_action(DownloadsAction::RescanTools),
            SettingRowId::PickYtDlp => self.open_file_browser(FileBrowserPurpose::YtDlpPath),
            SettingRowId::FetchYtDlp => downloads::fetch_ytdlp(),
            SettingRowId::PickFfmpeg => self.open_file_browser(FileBrowserPurpose::FfmpegPath),
            SettingRowId::FetchFfmpeg => downloads::fetch_ffmpeg(),
            SettingRowId::ScanExternalPlayers => {
                let found = downloads::detect_players();
                let count = found.len();
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.detected_players = found;
                }
                self.push_toast(
                    format!("Detected {count} external media players"),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            SettingRowId::SelectDetectedPlayer(idx) => {
                let chosen = match &self.active_tab().page {
                    PageState::Settings(st) => st.detected_players.get(idx).cloned(),
                    _ => None,
                };
                if let Some(p) = chosen {
                    store::update_settings(|s| s.external_player = p.command.clone());
                    self.push_toast(
                        format!("External player: {}", p.name),
                        Vec::new(),
                        Duration::from_secs(2),
                    );
                }
            }
            SettingRowId::PickExternalPlayer => self.open_file_browser(FileBrowserPurpose::ExternalPlayer),
            SettingRowId::ClearExternalPlayer => {
                store::update_settings(|s| s.external_player.clear());
                self.push_toast(t("Using built-in libmpv").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::OfflineEnabled => self.handle_offline_action(OfflineAction::ToggleEnabled),
            SettingRowId::PickOfflineDir => self.open_file_browser(FileBrowserPurpose::OfflineDir),
            SettingRowId::OfflineQuality => self.handle_offline_action(OfflineAction::CycleQuality),
            SettingRowId::OfflineWarnPercent => self.handle_offline_action(OfflineAction::StepWarnPercent(5)),
            SettingRowId::OfflineLockPercent => self.handle_offline_action(OfflineAction::StepLockPercent(5)),
            SettingRowId::ShortcutResetAll => {
                store::update_settings(|s| shortcuts::reset_all(&mut s.shortcuts));
                self.push_toast(
                    t("All 51 shortcuts reset to defaults").to_string(),
                    Vec::new(),
                    Duration::from_secs(3),
                );
            }
            SettingRowId::ShortcutAction(action) => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.recording_shortcut = Some(action);
                }
            }
            SettingRowId::StartOAuthLogin => {
                if !self.spawn_network {
                    return;
                }
                let tx = self.work_tx.clone();
                let cancel = Arc::new(AtomicBool::new(false));
                let cancel_bg = Arc::clone(&cancel);
                std::thread::spawn(move || match auth::start_login() {
                    Ok(dc) => {
                        let code = dc.user_code.clone();
                        let url = dc.sign_in_url().to_string();
                        let _ = tx.send(WorkResult::OAuthCodeReady {
                            user_code: code,
                            activate_url: url,
                            cancel: Arc::clone(&cancel_bg),
                        });
                        events::request_redraw();
                        let mut wait = dc.interval.max(3);
                        let deadline = Instant::now() + Duration::from_secs(dc.expires_in.min(600));
                        while !cancel_bg.load(Ordering::Relaxed) && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_secs(wait));
                            if cancel_bg.load(Ordering::Relaxed) {
                                return;
                            }
                            match auth::poll_login(&dc) {
                                Ok(auth::PollResult::Pending) => {}
                                Ok(auth::PollResult::SlowDown) => wait = (wait + 2).min(15),
                                Ok(auth::PollResult::Approved(grant)) => {
                                    let acc = grant.activate();
                                    let _ = tx.send(WorkResult::OAuthFinished(Ok(format!(
                                        "Signed in as {}",
                                        acc.name
                                    ))));
                                    events::request_redraw();
                                    return;
                                }
                                Err(e) => {
                                    let _ = tx.send(WorkResult::OAuthFinished(Err(e.to_string())));
                                    events::request_redraw();
                                    return;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(WorkResult::OAuthFinished(Err(e.to_string())));
                        events::request_redraw();
                    }
                });
            }
            SettingRowId::OpenOAuthUrl => {
                if let PageState::Settings(st) = &self.active_tab().page
                    && let Some(oa) = &st.oauth_login
                {
                    let _ = clipboard::copy_text(&oa.user_code);
                    let _ = open::that_detached(&oa.activate_url);
                    self.push_toast(
                        format!("Copied code {} & opened browser", oa.user_code),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            SettingRowId::CancelOAuthLogin => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page
                    && let Some(oa) = st.oauth_login.take()
                {
                    oa.cancel.store(true, Ordering::Relaxed);
                }
            }
            SettingRowId::SwitchAccount(idx) => {
                if let Some(acc) = auth::switch_to(idx) {
                    self.push_toast(
                        format!("Switched to {}", acc.name),
                        Vec::new(),
                        Duration::from_secs(3),
                    );
                }
            }
            SettingRowId::SyncSubscriptions => {
                if !self.spawn_network {
                    return;
                }
                let tx = self.work_tx.clone();
                std::thread::spawn(move || {
                    let res = auth::sync_subscriptions().map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::SubsSynced(res));
                    events::request_redraw();
                });
            }
            SettingRowId::SignOutOAuth => {
                auth::sign_out();
                self.push_toast(t("Signed out").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::StartBrowserSignIn => {
                if !self.spawn_network {
                    return;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                let ready = Arc::new(AtomicBool::new(false));
                let confirmed = Arc::new(AtomicBool::new(false));
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.browser_login = Some(BrowserSignInUi {
                        status: t("Browser opened — sign in, then press Enter here").to_string(),
                        ready: Arc::clone(&ready),
                        confirmed: Arc::clone(&confirmed),
                        cancel: Arc::clone(&cancel),
                    });
                }
                let tx = self.work_tx.clone();
                std::thread::spawn(move || {
                    let res = web::browser_sign_in(cancel, ready, confirmed)
                        .map(|name| format!("Browser connected: {name}"))
                        .map_err(|e| e.to_string());
                    let _ = tx.send(WorkResult::BrowserSignInFinished(res));
                    events::request_redraw();
                });
            }
            SettingRowId::ConfirmBrowserSignIn => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page
                    && let Some(bl) = &mut st.browser_login
                {
                    bl.confirmed.store(true, Ordering::Relaxed);
                    bl.status = t("Reading cookies…").to_string();
                }
            }
            SettingRowId::CancelBrowserSignIn => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page
                    && let Some(bl) = st.browser_login.take()
                {
                    bl.cancel.store(true, Ordering::Relaxed);
                }
            }
            SettingRowId::DisconnectBrowser => {
                web::disconnect();
                self.push_toast(t("Browser session disconnected").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::ImportCookiesTxt => self.open_file_browser(FileBrowserPurpose::ImportCookiesTxt),
            SettingRowId::EditProxyUrl => {
                let cur = store::settings_snapshot().proxy.clone();
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::ProxyUrl(cur));
                }
            }
            SettingRowId::ClearProxyUrl => {
                store::update_settings(|s| s.proxy.clear());
                self.push_toast(t("Proxy cleared").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::Ipv4Only => store::update_settings(|s| s.ipv4_only = !s.ipv4_only),
            SettingRowId::CreateProfile => {
                if let PageState::Settings(st) = &mut self.active_tab_mut().page {
                    st.text_edit = Some(SettingsTextEdit::NewProfileName(String::new()));
                }
            }
            SettingRowId::DeleteProfile(pid) => {
                store::delete_profile(pid);
                self.push_toast(t("Profile deleted").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingRowId::HistoryEnabled => store::update_settings(|s| s.history_enabled = !s.history_enabled),
            SettingRowId::SearchHistoryEnabled => {
                store::update_settings(|s| s.search_history_enabled = !s.search_history_enabled);
            }
            SettingRowId::ExportBackupJson => self.open_file_browser(FileBrowserPurpose::ExportBackupJson),
            SettingRowId::ExportSubsCsv => self.open_file_browser(FileBrowserPurpose::ExportSubsCsv),
            SettingRowId::ExportSubsOpml => self.open_file_browser(FileBrowserPurpose::ExportSubsOpml),
            SettingRowId::ImportDataFile => self.open_file_browser(FileBrowserPurpose::ImportBackupOrData),
            SettingRowId::ImportFreeTubeBlocked => {
                self.open_file_browser(FileBrowserPurpose::ImportFreeTubeBlocked);
            }
            SettingRowId::PortableInfo => {
                let p = store::data_dir().to_string_lossy().into_owned();
                let _ = clipboard::copy_text(&p);
                self.push_toast(format!("📋 {p}"), Vec::new(), Duration::from_secs(2));
            }
        }
    }

    pub(super) fn commit_settings_text_edit(&mut self, edit: SettingsTextEdit) {
        match edit {
            SettingsTextEdit::ProxyUrl(url) => {
                store::update_settings(|s| s.proxy = url.trim().to_string());
                self.push_toast(t("Proxy updated").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingsTextEdit::DownloadNameTemplate(tmpl) => {
                store::update_settings(|s| s.download_name = tmpl.trim().to_string());
                self.push_toast(t("Filename template saved").to_string(), Vec::new(), Duration::from_secs(2));
            }
            SettingsTextEdit::AddBlockedKeyword(kw) => {
                let clean = kw.trim().to_string();
                if !clean.is_empty() {
                    store::update_settings(|s| {
                        if !s.blocked_keywords.iter().any(|k| k.eq_ignore_ascii_case(&clean)) {
                            s.blocked_keywords.push(clean.clone());
                        }
                    });
                    self.push_toast(format!("Blocked keyword: {clean}"), Vec::new(), Duration::from_secs(2));
                }
            }
            SettingsTextEdit::NewProfileName(name) => {
                let clean = name.trim();
                if !clean.is_empty() {
                    let count = store::profiles().len();
                    let color = ACCENT_PALETTE[count % ACCENT_PALETTE.len()].0;
                    store::create_profile(clean, color);
                    self.push_toast(format!("Created profile: {clean}"), Vec::new(), Duration::from_secs(2));
                }
            }
        }
    }

    pub fn open_file_browser(&mut self, purpose: FileBrowserPurpose) {
        let s = store::settings_snapshot();
        let (title, mode, start, exts, def_name) = match purpose {
            FileBrowserPurpose::DownloadDir => (
                t("Choose download folder"),
                FilePickerMode::PickDirectory,
                std::path::PathBuf::from(&s.download_dir),
                vec![],
                None,
            ),
            FileBrowserPurpose::OfflineDir => (
                t("Choose offline library folder"),
                FilePickerMode::PickDirectory,
                offline::offline_dir(),
                vec![],
                None,
            ),
            FileBrowserPurpose::ExternalPlayer => (
                t("Select external player executable"),
                FilePickerMode::PickFile,
                dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")),
                if cfg!(windows) { vec!["exe".into()] } else { vec![] },
                None,
            ),
            FileBrowserPurpose::YtDlpPath => (
                t("Select yt-dlp binary"),
                FilePickerMode::PickFile,
                store::data_dir(),
                if cfg!(windows) { vec!["exe".into()] } else { vec![] },
                None,
            ),
            FileBrowserPurpose::FfmpegPath => (
                t("Select FFmpeg binary"),
                FilePickerMode::PickFile,
                store::data_dir(),
                if cfg!(windows) { vec!["exe".into()] } else { vec![] },
                None,
            ),
            FileBrowserPurpose::ImportCookiesTxt => (
                t("Import cookies.txt"),
                FilePickerMode::PickFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["txt".into()],
                None,
            ),
            FileBrowserPurpose::ImportBackupOrData => (
                t("Import JSON / Takeout CSV / FreeTube .db / OPML"),
                FilePickerMode::PickFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["json".into(), "csv".into(), "db".into(), "opml".into(), "xml".into()],
                None,
            ),
            FileBrowserPurpose::ImportFreeTubeBlocked => (
                t("Import FreeTube settings.db"),
                FilePickerMode::PickFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["db".into()],
                None,
            ),
            FileBrowserPurpose::ExportBackupJson => (
                t("Export full backup (.json)"),
                FilePickerMode::SaveFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["json".into()],
                Some("streamtube-backup.json".into()),
            ),
            FileBrowserPurpose::ExportSubsCsv => (
                t("Export subscriptions (.csv)"),
                FilePickerMode::SaveFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["csv".into()],
                Some("subscriptions.csv".into()),
            ),
            FileBrowserPurpose::ExportSubsOpml => (
                t("Export subscriptions (.opml)"),
                FilePickerMode::SaveFile,
                dirs::download_dir().unwrap_or_else(store::data_dir),
                vec!["opml".into()],
                Some("subscriptions.opml".into()),
            ),
        };
        let fb = FileBrowserState::open(title, mode, purpose, start, exts, def_name);
        self.modal = Some(ModalState::FileBrowser(fb));
    }

    pub(super) fn handle_file_browser_action(&mut self, act: FileBrowserAction) {
        let mut confirmed: Option<(FileBrowserPurpose, std::path::PathBuf)> = None;
        if let Some(ModalState::FileBrowser(fb)) = &mut self.modal {
            match act {
                FileBrowserAction::UpDir => fb.go_parent(),
                FileBrowserAction::SelectEntry(idx) => {
                    if fb.selected == idx {
                        if let Some(path) = fb.activate_selected() {
                            confirmed = Some((fb.purpose.clone(), path));
                        }
                    } else {
                        fb.selected = idx;
                    }
                }
                FileBrowserAction::Confirm => {
                    if let Some(path) = fb.confirm_path() {
                        confirmed = Some((fb.purpose.clone(), path));
                    }
                }
                FileBrowserAction::Cancel => {
                    self.modal = None;
                    return;
                }
                FileBrowserAction::ToggleNameInput => {
                    fb.editing_name = !fb.editing_name;
                }
                FileBrowserAction::CreateDir => {
                    if fb.name_input.trim().is_empty() {
                        fb.editing_name = true;
                    } else {
                        fb.create_subdir();
                    }
                }
                FileBrowserAction::SwitchRoot(root) => fb.navigate_to(root),
            }
        }
        if let Some((purpose, path)) = confirmed {
            self.modal = None;
            self.apply_file_browser_path(purpose, path);
        }
    }

    pub(super) fn apply_file_browser_path(&mut self, purpose: FileBrowserPurpose, path: std::path::PathBuf) {
        let path_str = path.to_string_lossy().into_owned();
        let msg = match purpose {
            FileBrowserPurpose::DownloadDir => {
                store::update_settings(|s| {
                    s.download_dir = path_str.clone();
                    s.download_dir_chosen = true;
                });
                format!("Download folder: {path_str}")
            }
            FileBrowserPurpose::OfflineDir => {
                offline::move_all_to_dir(path_str.clone());
                format!("Offline folder: {path_str}")
            }
            FileBrowserPurpose::ExternalPlayer => {
                store::update_settings(|s| s.external_player = path_str.clone());
                format!("External player: {path_str}")
            }
            FileBrowserPurpose::YtDlpPath => {
                store::update_settings(|s| s.ytdlp_path = path_str.clone());
                streams::reset_ytdlp_cache();
                format!("yt-dlp path: {path_str}")
            }
            FileBrowserPurpose::FfmpegPath => {
                store::update_settings(|s| s.ffmpeg_path = path_str.clone());
                format!("FFmpeg path: {path_str}")
            }
            FileBrowserPurpose::ImportCookiesTxt => match web::import_cookies_txt(&path) {
                Ok(name) => format!("Imported cookies: {name}"),
                Err(e) => format!("Cookies import failed: {e}"),
            },
            FileBrowserPurpose::ImportBackupOrData => match import::import_file(&path) {
                Ok(rep) => rep.to_string(),
                Err(e) => format!("Import failed: {e}"),
            },
            FileBrowserPurpose::ImportFreeTubeBlocked => {
                match import::import_freetube_blocked_channels(&path) {
                    Ok(n) => format!("Imported {n} FreeTube blocked channels"),
                    Err(e) => format!("Import failed: {e}"),
                }
            }
            FileBrowserPurpose::ExportBackupJson => match import::export_backup(&path) {
                Ok(()) => format!("Exported backup → {path_str}"),
                Err(e) => format!("Export failed: {e}"),
            },
            FileBrowserPurpose::ExportSubsCsv | FileBrowserPurpose::ExportSubsOpml => {
                match import::export_subscriptions(&path) {
                    Ok(()) => format!("Exported subscriptions → {path_str}"),
                    Err(e) => format!("Export failed: {e}"),
                }
            }
        };
        if let PageState::Settings(st) = &mut self.active_tab_mut().page {
            st.status_banner = Some(msg.clone());
        }
        self.push_toast(msg, Vec::new(), Duration::from_secs(4));
    }

}
