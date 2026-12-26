use super::*;
    use crate::core::api::types::{ChannelItem, ChannelTab, SortChip};
    use image::{DynamicImage, Rgb, RgbImage};
    use ratatui::backend::TestBackend;

    fn sample_video(id: &str, title: &str) -> VideoItem {
        VideoItem {
            id: id.into(),
            title: title.into(),
            channel_name: "Rustacean Channel".into(),
            channel_id: Some("UC1234567890123456789012".into()),
            views_text: Some("120K views".into()),
            published_text: Some("2 days ago".into()),
            duration_text: Some("14:20".into()),
            thumbnail: format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
            ..Default::default()
        }
    }

    #[test]
    fn background_tabs_preserve_opening_order_and_pin_incognito_behavior() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        app.tabs = vec![TabState::new(1, Route::Home, false, false)];
        app.active_tab = 0;
        app.next_tab_id = 2;

        app.open_tab(
            Route::Watch { id: "v1".into(), playlist: None, start: None },
            false,
            false,
        );
        app.open_tab(
            Route::Watch { id: "v2".into(), playlist: None, start: None },
            false,
            false,
        );
        app.open_tab(
            Route::Watch { id: "v3".into(), playlist: None, start: None },
            false,
            false,
        );
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs.len(), 4);
        assert!(matches!(&app.tabs[1].route, Route::Watch { id, .. } if id == "v1"));
        assert!(matches!(&app.tabs[2].route, Route::Watch { id, .. } if id == "v2"));
        assert!(matches!(&app.tabs[3].route, Route::Watch { id, .. } if id == "v3"));

        app.toggle_pin_tab(2);
        assert!(app.tabs[0].pinned);
        assert!(matches!(&app.tabs[0].route, Route::Watch { id, .. } if id == "v2"));

        let before = app.tabs.len();
        app.close_tab(0);
        assert_eq!(app.tabs.len(), before);

        app.open_tab(Route::Home, true, true);
        assert!(app.active_tab().incognito);
    }

    #[test]
    fn search_suggestions_merge_deduplicate_and_route_pasted_urls() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        app.focus_search();
        app.update_search_input("rust tui".into());
        let serial = app.suggestion_serial;
        app.merge_remote_suggestions(
            serial,
            "rust tui",
            vec![
                "rust tui ratatui".into(),
                "rust tui tutorial".into(),
                "RUST TUI RATATUI".into(),
            ],
        );
        assert!(app.show_suggestions);
        assert_eq!(
            app.suggestions
                .iter()
                .filter(|s| s.text.eq_ignore_ascii_case("rust tui ratatui"))
                .count(),
            1
        );

        app.search_query.clear();
        app.handle_paste("https://youtu.be/dQw4w9WgXcQ?t=42".into());
        app.submit_search();
        assert!(matches!(
            &app.active_tab().route,
            Route::Watch { id, start: Some(42.0), .. } if id == "dQw4w9WgXcQ"
        ));
    }

    #[test]
    fn renders_full_tui_shell_across_responsive_widths_with_sextant_thumbnails() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let v1 = sample_video("abc12345678", "Làm chủ Rust TUI trong 15 phút");
        let v2 = sample_video("def12345678", "Alacritty Sextant 2x3 TrueColor Demo");
        app.images.insert_decoded(
            v1.thumbnail.clone(),
            DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([20, 180, 120]))),
        );
        app.images.insert_decoded(
            v2.thumbnail.clone(),
            DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 18, Rgb([40, 120, 240]))),
        );
        if let PageState::Home(st) = &mut app.active_tab_mut().page {
            st.set_items(vec![Item::Video(v1), Item::Video(v2)], Some("next-tok".into()));
        }
        app.open_tab(Route::Search("ratatui".into()), false, true);

        for (w, h, drawer) in [(130, 36, false), (95, 28, false), (70, 24, true)] {
            app.drawer_open = drawer;
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|f| app.draw(f)).unwrap();
            let buf = terminal.backend().buffer();
            assert_eq!(buf.area.width, w);
            assert_eq!(buf.area.height, h);
        }

        app.drawer_open = false;
        app.open_video_context_menu(0, 40, 12);
        app.push_toast(
            "Test actionable toast".into(),
            vec![ToastAction {
                label: "Undo".into(),
                kind: ToastActionKind::Custom("undo_hide:abc12345678".into()),
            }],
            Duration::from_secs(5),
        );
        let mut terminal = Terminal::new(TestBackend::new(120, 34)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();

        app.context_menu = None;
        for modal in [
            ModalState::Help { scroll: 0 },
            ModalState::Theme,
            ModalState::Language {
                selected: 6,
                quick_input: "Hello".into(),
                quick_result: Some("Xin chào".into()),
                translating: false,
            },
        ] {
            app.modal = Some(modal);
            terminal.draw(|f| app.draw(f)).unwrap();
        }
    }

    #[test]
    fn command_palette_direct_page_keys_and_theme_language_switching_work() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(95, 28)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();

        // Sidebar is hidden by default for 100% terminal content width.
        assert!(!app.sidebar_expanded);

        // Press `:` to open Command Palette, type "subs", press Enter to navigate.
        app.handle_key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
        assert!(matches!(app.modal, Some(ModalState::CommandPalette { .. })));
        for ch in "subs".chars() {
            app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        terminal.draw(|f| app.draw(f)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.modal.is_none());
        assert_eq!(app.active_tab().route, Route::Subscriptions);

        // Direct number key `5` jumps straight to Settings.
        app.handle_key(KeyEvent::new(KeyCode::Char('5'), KeyModifiers::NONE));
        assert_eq!(app.active_tab().route, Route::Settings);

        let orig = store::settings_snapshot();
        let start_mode = app.theme.mode;
        app.cycle_theme();
        assert_ne!(app.theme.mode, start_mode);
        let start_accent = app.theme.accent_hex;
        app.cycle_accent();
        assert_ne!(app.theme.accent_hex, start_accent);

        for &(lang, _) in AppLanguage::OPTIONS {
            app.set_language(lang);
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        store::update_settings(|s| {
            s.theme = orig.theme.clone();
            s.accent = orig.accent;
            s.app_language = orig.app_language;
        });
    }

    #[test]
    fn renders_all_phase4_pages_cleanly_in_test_backend() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(130, 36)).unwrap();

        // 1. SearchPage with full filter bar open + mixed video/channel/playlist results
        app.navigate(Route::Search("rust".into()));
        if let PageState::Search(st) = &mut app.active_tab_mut().page {
            st.show_filters = true;
            st.apply_filter(SearchFilterAction::ToggleFourK);
            st.apply_filter(SearchFilterAction::ToggleHdr);
            st.set_results(
                vec![
                    Item::Video(sample_video("vid00000001", "Rust 4K HDR Showcase")),
                    Item::Channel(ChannelItem {
                        id: "UC1234567890123456789012".into(),
                        name: "Rustacean".into(),
                        handle: Some("@rustacean".into()),
                        subscribers_text: Some("450K subscribers".into()),
                        ..Default::default()
                    }),
                    Item::Playlist(PlaylistItem {
                        id: "PL0001".into(),
                        title: "Systems Rust Series".into(),
                        video_count_text: Some("18 videos".into()),
                        ..Default::default()
                    }),
                ],
                Some("cont-token".into()),
            );
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 2. Subscriptions Feed + Manage Channels (Live, Upcoming, Inactive, Dead tabs)
        app.navigate(Route::Subscriptions);
        if let PageState::Subscriptions(st) = &mut app.active_tab_mut().page {
            st.videos = vec![sample_video("sub00000001", "New Sub Upload")];
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        app.navigate(Route::Channels);
        for &tab in ChannelFilterTab::ALL {
            app.handle_subs_action(SubsAction::SetChannelTab(tab));
            terminal.draw(|f| app.draw(f)).unwrap();
        }

        // 3. ChannelPage with header, tabs, Live/Upcoming special tabs, sort chips & search
        app.navigate(Route::Channel("UC1234567890123456789012".into()));
        if let PageState::Channel(st) = &mut app.active_tab_mut().page {
            st.info = Some(ChannelItem {
                id: "UC1234567890123456789012".into(),
                name: "Rustacean".into(),
                handle: Some("@rustacean".into()),
                subscribers_text: Some("450K".into()),
                description: Some("Systems programming in Rust.".into()),
                ..Default::default()
            });
            st.tabs = vec![
                ChannelTab { title: "Videos".into(), kind: "videos".into(), params: None, selected: true },
                ChannelTab { title: "Shorts".into(), kind: "shorts".into(), params: None, selected: false },
            ];
            st.sort_chips = vec![
                SortChip { title: "Latest".into(), token: "t1".into(), selected: true },
                SortChip { title: "Popular".into(), token: "t2".into(), selected: false },
            ];
            st.items = vec![Item::Video(sample_video("ch000000001", "Channel Video"))];
            st.live_videos = vec![sample_video("live0000001", "Live Coding Rust")];
            st.upcoming_videos = vec![sample_video("up000000001", "Upcoming Rust 2026")];
            st.about_open = true;
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 4. PlaylistPage (filter + sort + Play All / Shuffle)
        app.navigate(Route::Playlist("PLtest123".into()));
        if let PageState::Playlist(st) = &mut app.active_tab_mut().page {
            st.title = "Rust Favorites".into();
            st.videos = vec![
                sample_video("pl000000001", "First Episode"),
                sample_video("pl000000002", "Second Episode"),
            ];
            st.sort = 1;
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 5. Library ("You") & 3-tab History (Account / Device / Searches)
        app.navigate(Route::Library);
        terminal.draw(|f| app.draw(f)).unwrap();

        app.navigate(Route::History);
        for htab in [HistoryTab::Account, HistoryTab::Device, HistoryTab::Searches] {
            app.handle_history_action(HistoryAction::SetTab(htab));
            terminal.draw(|f| app.draw(f)).unwrap();
        }
    }

    #[test]
    fn renders_watch_page_across_all_4_modes_stats_and_miniplayer() {
        use crate::core::api::types::{Chapter, WatchInfo};
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(130, 36)).unwrap();

        let v1 = sample_video("watch000001", "4K60 Rust Video Player Demo");
        let v2 = sample_video("watch000002", "Next Queued Track");
        app.open_video(v1.clone(), false, false);

        if let Some(sess) = app.players.active_session_mut() {
            sess.duration = 600.0;
            sess.time = 125.0;
            sess.enqueue(v2);
            sess.watch_info = Some(WatchInfo {
                id: v1.id.clone(),
                title: v1.title.clone(),
                views_text: "120K views".into(),
                date_text: "Today".into(),
                description: "Line 1\nLine 2\nLine 3\nLine 4".into(),
                chapters: vec![
                    Chapter { title: "Intro".into(), start: 0.0, thumbnail: None },
                    Chapter { title: "Deep Dive".into(), start: 120.0, thumbnail: None },
                ],
                heatmap: vec![(0.0, 200.0, 0.2), (200.0, 200.0, 0.9), (400.0, 200.0, 0.5)],
                ..Default::default()
            });
            sess.show_stats = true;
            sess.refresh_stats();
        }

        // Render across all 4 display modes
        for mode in RenderMode::MANUAL_MODES {
            if let Some(sess) = app.players.active_session_mut() {
                sess.active_mode = *mode;
            }
            terminal.draw(|f| app.draw(f)).unwrap();
        }

        // Render side panel tabs (Queue, Chapters, UpNext, Details)
        for tab in [
            WatchSideTab::Queue,
            WatchSideTab::Chapters,
            WatchSideTab::UpNext,
            WatchSideTab::Details,
        ] {
            app.handle_watch_action(WatchAction::SetSideTab(tab));
            terminal.draw(|f| app.draw(f)).unwrap();
        }

        // Auto-scroll Mini-Player on WatchPage
        app.handle_watch_action(WatchAction::ScrollDown);
        terminal.draw(|f| app.draw(f)).unwrap();

        // Leave-to-Mini-Player on HomePage
        app.navigate(Route::Home);
        terminal.draw(|f| app.draw(f)).unwrap();
    }

    #[test]
    fn renders_phase6_bilingual_subs_comments_live_chat_premiere_shorts_shazam_and_cast() {
        use crate::core::api::types::{
            ChatMessage, ChatRole, Comment, MusicTrack, UpcomingSlate, WatchInfo,
        };
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(136, 38)).unwrap();

        let v = sample_video("p6demo00001", "Rust Systems Live & Music");
        app.open_video(v.clone(), false, false);

        store::update_settings(|s| {
            s.sub_translate = true;
            s.sub_bilingual = true;
            s.chat_bilingual = true;
        });

        if let Some(sess) = app.players.active_session_mut() {
            sess.active_mode = RenderMode::InlineTerminal;
            sess.captions_enabled = true;
            sess.sub_text = "Memory safety without garbage collection".into();
            sess.sub_translated = "An toàn bộ nhớ không cần bộ thu gom rác".into();
            sess.is_live = true;
            sess.live_viewers = Some("18.4K watching".into());
            sess.dislike_count = Some(42);
            sess.shazam_result = Some(MusicTrack {
                title: "Ferris Groove".into(),
                artist: "Rustaceans".into(),
                album: Some("Edition 2024".into()),
                thumbnail: None,
                video_id: Some("song0000001".into()),
            });
            sess.watch_info = Some(WatchInfo {
                id: v.id.clone(),
                title: v.title.clone(),
                views_text: "18K watching".into(),
                date_text: "Live".into(),
                likes_text: Some("2.1K".into()),
                description: "Intro 0:00\nRust 4:10\nDocs https://rust-lang.org".into(),
                live_chat: Some(("top_tok".into(), "all_tok".into())),
                music_tracks: vec![MusicTrack {
                    title: "Crab Rave".into(),
                    artist: "Noisestorm".into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }

        if let PageState::Watch(st) = &mut app.active_tab_mut().page {
            st.hydrated_watch_id = Some(v.id.clone());
            for i in 0..1200 {
                st.comments.items.push(Comment {
                    id: format!("cm_{i}"),
                    author: format!("@dev_{i}"),
                    text: format!("04:10 awesome explanation #{i}!"),
                    published: "2h ago".into(),
                    likes: "94".into(),
                    ..Default::default()
                });
            }
            st.comments
                .translations
                .insert("cm_0".into(), "04:10 giải thích cực dễ hiểu #0!".into());
            st.live_chat
                .reset_for_video(v.id.clone(), Some(("top_tok".into(), "all_tok".into())));
            st.live_chat.push_batch(
                vec![
                    ChatMessage {
                        id: "m1".into(),
                        author: "alex".into(),
                        text: "Great stream!".into(),
                        role: ChatRole::Moderator,
                        ..Default::default()
                    },
                    ChatMessage {
                        id: "m2".into(),
                        author: "yuki".into(),
                        text: "すごい！".into(),
                        paid: Some("$5.00".into()),
                        role: ChatRole::Member,
                        ..Default::default()
                    },
                ],
                Some("next_tok".into()),
                5000,
            );
            st.live_chat
                .translations
                .insert("m1".into(), "Tuyệt vời quá!".into());
        }

        // Render WatchPage across LiveChat, Comments (Top & Timed), Music (Content ID + Shazam), and Details
        for side in [
            WatchSideTab::LiveChat,
            WatchSideTab::Comments,
            WatchSideTab::Music,
            WatchSideTab::Details,
        ] {
            app.handle_watch_action(WatchAction::SetSideTab(side));
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        app.handle_comment_action(CommentAction::SetSort(CommentSort::Timed));
        terminal.draw(|f| app.draw(f)).unwrap();

        // Render Premiere Waiting Room slate
        if let Some(sess) = app.players.active_session_mut() {
            sess.upcoming_slate = Some(UpcomingSlate {
                start_time: Some(crate::core::api::json::now() + 7200),
                main_text: Some("Premieres in 2 hours".into()),
                subtitle_text: Some("Today at 8:00 PM".into()),
                thumbnail: String::new(),
                is_premiere: true,
            });
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // Render LAN Cast QR modal
        app.modal = Some(ModalState::LanCast {
            addresses: vec![std::net::Ipv4Addr::new(192, 168, 1, 50)],
            selected_ip: 0,
            url: Some("http://192.168.1.50:54321/deadbeef".into()),
            qr_text: crate::cli::output::render_qr_unicode("http://192.168.1.50:54321/deadbeef").ok(),
            error: None,
        });
        terminal.draw(|f| app.draw(f)).unwrap();
        app.modal = None;

        // Render Quick Translate 🌐 modal
        app.handle_mouse_click(
            MouseButton::Left,
            KeyModifiers::NONE,
            0,
            0,
            Some(HitAction::OpenTranslateMenu),
        );
        terminal.draw(|f| app.draw(f)).unwrap();
        app.modal = None;

        // Render vertical ShortsPage with channel context + side comments
        app.navigate(Route::Shorts(Some("sh000000001".into())));
        if let PageState::Shorts(sh) = &mut app.active_tab_mut().page {
            **sh = ShortsState::with_channel_context(
                "RustChannel".into(),
                vec![
                    sample_video("sh000000001", "Vertical Rust Short #1"),
                    sample_video("sh000000002", "Vertical Rust Short #2"),
                ],
                0,
            );
            sh.comments_open = true;
            sh.comments.items.push(Comment {
                id: "sc1".into(),
                author: "@ferris".into(),
                text: "Nice Short!".into(),
                ..Default::default()
            });
        }
        terminal.draw(|f| app.draw(f)).unwrap();
    }

    #[test]
    fn renders_phase7_downloads_offline_bar_donut_8section_settings_and_file_browser() {
        let (mut app, _rx) = TuiApp::new_headless(ImageProtocol::Sextant);
        let mut terminal = Terminal::new(TestBackend::new(136, 38)).unwrap();

        // 1. Downloads page (tools, multi-audio langs, transcripts, queue)
        app.navigate(Route::Downloads);
        app.handle_downloads_action(DownloadsAction::CycleFormat);
        app.handle_downloads_action(DownloadsAction::CycleCodec);
        app.handle_downloads_action(DownloadsAction::CycleAudioKbps);
        terminal.draw(|f| app.draw(f)).unwrap();

        // 2. Offline Library page (Bar + Donut disk charts + Warn/Lock thresholds)
        app.navigate(Route::Offline);
        app.handle_offline_action(OfflineAction::CycleQuality);
        terminal.draw(|f| app.draw(f)).unwrap();

        // 3. Settings page across all 8 sections + live search + 51-shortcut recorder
        app.navigate(Route::Settings);
        for &sec in SettingsSection::ALL {
            app.handle_settings_action(SettingsAction::SelectSection(sec));
            terminal.draw(|f| app.draw(f)).unwrap();
        }
        if let PageState::Settings(st) = &mut app.active_tab_mut().page {
            st.search_query = "proxy".into();
        }
        terminal.draw(|f| app.draw(f)).unwrap();
        if let PageState::Settings(st) = &mut app.active_tab_mut().page {
            st.search_query.clear();
            st.section = SettingsSection::Shortcuts;
            st.recording_shortcut = Some(Action::PlayPause);
        }
        terminal.draw(|f| app.draw(f)).unwrap();

        // 4. TUI File & Directory Browser modal
        app.open_file_browser(FileBrowserPurpose::ImportBackupOrData);
        terminal.draw(|f| app.draw(f)).unwrap();
        app.modal = None;
    }
