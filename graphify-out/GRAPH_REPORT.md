# Graph Report - StreamTube-CLI  (2026-12-27)

## Corpus Check
- 113 files · ~351,231 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 8 file(s) not represented in the graph (top: (none) 5, .spec 1, .wxs 1)

## Summary
- 4367 nodes · 11844 edges · 154 communities (143 shown, 11 thin omitted)
- Extraction: 94% EXTRACTED · 6% INFERRED · 0% AMBIGUOUS · INFERRED: 743 edges (avg confidence: 0.78)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `e01f00ce`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- streams.rs
- proxy.rs
- yt.solver.lib.min.js
- SettingRowId
- core/downloads.rs
- auth.rs
- innertube.rs
- playback_logic.rs
- video_embed.rs
- jsc.rs
- Command
- core/offline.rs
- services.rs
- .handle_mouse_click
- transcript.rs
- fit_text
- HitAction
- Action
- s
- web.rs
- store.rs
- WatchAction
- comments.rs
- reporting.rs
- http.rs
- aspect.rs
- commands.rs
- Item
- TuiApp
- overlays.rs
- app/mod.rs
- feed.rs
- subscriptions.rs
- PlayerSession
- captions.rs
- pages/downloads.rs
- kitty_video.rs
- cli/player.rs
- with
- Value
- shorts_preload.rs
- Theme
- FileBrowserPurpose
- library.rs
- VideoItem
- t
- sextant.rs
- mpv.rs
- import.rs
- collect_items
- AppEvent
- channel.rs
- idle_inhibit.rs
- ai_detect.rs
- image_pool.rs
- settings.rs
- PaletteCommand
- fetch_chip
- WorkResult
- mpris.rs
- history.rs
- pages/offline.rs
- 8. Lộ Trình Triển Khai Chi Tiết (8 Giai Đoạn)
- cmd_search
- settings_snapshot
- OutputConfig
- db
- active
- StreamTube-CLI (`stube`)
- tui/player.rs
- Player
- m
- PageState
- shortcuts.rs
- steps
- translate.rs
- ImageProtocol
- StreamFormat
- AppLanguage
- D
- json.rs
- .new
- Settings
- RenderMode
- HuynhBioPatch.StreamTubeCLI.yaml
- links.rs
- TuiCommand
- media_controls.rs
- WinSurface
- Mpv
- read_signed_in_profile
- yt.solver.core.min.js
- types.rs
- shorts.rs
- HistoryState
- progress
- PlayerManager
- X11Surface
- MenuCommand
- Route
- toast
- lan_cast.rs
- i18n.rs
- keymap.rs
- .handle_key
- perf.rs
- phase8_integration.rs
- web_call_with_session
- PlaylistState
- build.rs
- tests.rs
- locale.rs
- core/mod.rs
- SearchFilterAction
- ShortsAction
- LiveChatState
- profiles
- .rows_for_section
- AuthAction
- SettingsSection
- Pn
- Fns
- reply
- Root
- MediaCommand
- PixelRect
- hide_window
- data_dir
- StreamTable
- HomeChip
- PlayerAsyncResult
- cmd_subs
- RenderShared
- pager_drains_pages_and_deduplicates_videos
- WatchSideTab
- is_safe_remote_url
- JobStatus
- linux_candidates
- Node
- Category
- ImportFormat
- ToolFetch
- .trigger_load_more
- update
- ChatRole
- SubscriptionFilter
- capture_wayland_focused_window
- account_live_chat
- EndScreenTarget
- .from_event
- kv_set
- streamtube-cli

## God Nodes (most connected - your core abstractions)
1. `settings_snapshot()` - 160 edges
2. `VideoItem` - 141 edges
3. `PlayerSession` - 118 edges
4. `SettingRowId` - 106 edges
5. `t()` - 97 edges
6. `Theme` - 97 edges
7. `HitAction` - 91 edges
8. `HitMap` - 77 edges
9. `fit_text()` - 75 edges
10. `Action` - 66 edges

## Surprising Connections (you probably didn't know these)
- `find_browser()` --calls--> `find_in_path()`  [INFERRED]
  src/core/api/web.rs → build.rs
- `tui_snapshots_render_cleanly_across_resolutions_with_zero_idle_cpu_timer()` --calls--> `t()`  [INFERRED]
  tests/phase8_integration.rs → src/core/i18n.rs
- `libmpv_filters_aspect_modes_render_modes_and_wid_pixel_math_are_sound()` --calls--> `cell_rect_to_pixels()`  [INFERRED]
  tests/phase8_integration.rs → src/tui/video_embed.rs
- `dispatch()` --calls--> `run()`  [EXTRACTED]
  src/cli/commands.rs → src/tui/mod.rs
- `cmd_search()` --calls--> `run_queue()`  [INFERRED]
  src/cli/commands.rs → src/cli/player.rs

## Import Cycles
- 1-file cycle: `src/core/api/auth.rs -> src/core/api/auth.rs`
- 1-file cycle: `src/core/api/innertube.rs -> src/core/api/innertube.rs`
- 1-file cycle: `src/core/api/json.rs -> src/core/api/json.rs`
- 1-file cycle: `src/core/api/streams.rs -> src/core/api/streams.rs`
- 1-file cycle: `src/core/downloads.rs -> src/core/downloads.rs`
- 1-file cycle: `src/core/route.rs -> src/core/route.rs`
- 1-file cycle: `src/core/store.rs -> src/core/store.rs`
- 1-file cycle: `src/core/api/services.rs -> src/core/api/services.rs`
- 1-file cycle: `src/core/player/mpv.rs -> src/core/player/mpv.rs`
- 1-file cycle: `src/core/player/proxy.rs -> src/core/player/proxy.rs`
- 1-file cycle: `src/core/api/http.rs -> src/core/api/http.rs`
- 1-file cycle: `src/core/api/web/reporting.rs -> src/core/api/web/reporting.rs`
- 1-file cycle: `src/core/i18n.rs -> src/core/i18n.rs`
- 1-file cycle: `src/core/links.rs -> src/core/links.rs`
- 1-file cycle: `src/core/player/captions.rs -> src/core/player/captions.rs`
- 1-file cycle: `src/tui/video_embed.rs -> src/tui/video_embed.rs`
- 2-file cycle: `src/core/api/web.rs -> src/core/api/web/reporting.rs -> src/core/api/web.rs`
- 2-file cycle: `src/tui/pages/search.rs -> src/tui/widgets/mod.rs -> src/tui/pages/search.rs`
- 2-file cycle: `src/tui/pages/watch.rs -> src/tui/widgets/mod.rs -> src/tui/pages/watch.rs`
- 2-file cycle: `src/tui/app/mod.rs -> src/tui/app/runtime.rs -> src/tui/app/mod.rs`

## Communities (154 total, 11 thin omitted)

### Community 0 - "streams.rs"
Cohesion: 0.05
Nodes (97): post_json(), android(), ANDROID_UA, ANDROID_VERSION, android_vr(), apply_solved_challenges(), bot_check(), Cache (+89 more)

### Community 1 - "proxy.rs"
Cohesion: 0.04
Nodes (92): built_chat_params(), urlencode(), candidate_audio_urls(), mpv_source(), url_clen_and_ytdlp_inventory_handle_clen_and_hls_only_vods(), launch_external(), open_with_default(), set() (+84 more)

### Community 2 - "yt.solver.lib.min.js"
Cohesion: 0.03
Nodes (49): addBlockName(), addPrivateIdentifier(), addVarName(), addVarOrBlock(), ArrowFunctionExpression(), AwaitExpression(), CallExpression(), ClassDeclaration() (+41 more)

### Community 3 - "SettingRowId"
Cohesion: 0.02
Nodes (96): SettingRowId, AccentColor, AddBlockedKeyword, AlwaysShowTabBar, AmbientMode, AppLanguage, AspectMode, AudioOnly (+88 more)

### Community 4 - "core/downloads.rs"
Cohesion: 0.05
Nodes (72): reset_ytdlp_cache(), ytdlp_path(), audio_lang_selector(), AUDIO_QUALITIES, build_external_args(), builds_player_specific_cli_arguments(), cancel(), clean_lang_tag() (+64 more)

### Community 5 - "auth.rs"
Cohesion: 0.05
Nodes (71): access_token(), access_token_for(), Account, account(), account_key(), account_playlist_contains(), ACCOUNT_SUBSCRIPTIONS, AccountSubscriptions (+63 more)

### Community 6 - "innertube.rs"
Cohesion: 0.06
Nodes (59): get_json(), account_comments(), ads_are_skipped(), BASE, call_with_context(), channel_tabs_have_kinds_in_other_languages(), comments(), description_link_url() (+51 more)

### Community 7 - "playback_logic.rs"
Cohesion: 0.05
Nodes (62): append_unique_videos(), AB_MIN_LEN, ab_range(), adaptive_formats_fill_the_menu_and_win_over_muxed(), an_empty_response_offers_nothing(), audio_filter(), average_color(), average_color_samples_bgra_frame_to_rgb() (+54 more)

### Community 8 - "video_embed.rs"
Cohesion: 0.03
Nodes (7): CLASS_ATOM, CLASS_NAME_UTF16, HTTRANSPARENT, MA_NOACTIVATE, TRACK_TIMER_ID, WM_STUBE_DESTROY, WM_STUBE_SYNC

### Community 9 - "jsc.rs"
Cohesion: 0.06
Nodes (56): AUTO_UPDATED, build_solver_program(), BUNDLED_CORE, BUNDLED_LIB, CORE_SCRIPT, CORE_SHA256, ejs_0_9_bootstrap_provides_require_and_default_export(), EJS_API_LATEST (+48 more)

### Community 10 - "Command"
Cohesion: 0.04
Nodes (52): CastArgs, ChannelArgs, ChannelTabArg, Featured, Live, Playlists, Shorts, Videos (+44 more)

### Community 11 - "core/offline.rs"
Cohesion: 0.08
Nodes (52): cmd_offline(), cache_thumbnail(), cached_disk_space(), cancel(), clear_all(), delete(), delete_all_and_set_dir(), ensure_ticking() (+44 more)

### Community 12 - "services.rs"
Cohesion: 0.06
Nodes (49): Action, action_for(), Seek, Web, YouTube, Annotation, ARCHIVE, archive_paths() (+41 more)

### Community 13 - ".handle_mouse_click"
Cohesion: 0.12
Nodes (9): language(), global_active(), update_settings(), request_redraw(), TuiApp, TuiApp, copy_text(), route_for_channel_row() (+1 more)

### Community 14 - "transcript.rs"
Cohesion: 0.07
Nodes (45): capture_pcm_16k(), CAPTURE_SECS, crc32_ieee(), crc32_matches_standard_vector(), encode_signature_uri(), fft_2048(), FFT_SIZE, FrequencyPeak (+37 more)

### Community 15 - "fit_text"
Cohesion: 0.07
Nodes (39): PlaylistItem, tf!, ImagePool, ACCOUNT_PREFIX, CACHE_VERSION, LAST_TOP, MUSIC_PREFIX, RECENT_DAYS (+31 more)

### Community 16 - "HitAction"
Cohesion: 0.04
Nodes (56): HitAction, BrandHome, Channel, ClearSearch, CloseModal, CloseTab, Comment, ContextMenuItem (+48 more)

### Community 17 - "Action"
Cohesion: 0.04
Nodes (52): Action, AbClear, AbMarkA, AbMarkB, AspectRatio, AudioOnly, Captions, ChapterNext (+44 more)

### Community 18 - "s"
Cohesion: 0.15
Nodes (54): t(), u(), o(), be(), ce(), ci(), de(), dn() (+46 more)

### Community 19 - "web.rs"
Cohesion: 0.08
Nodes (40): account_name(), add_page_id(), browser_name(), browser_sign_in(), close_gracefully(), connect(), cookie_names_signed_in(), CookieFile (+32 more)

### Community 20 - "store.rs"
Cohesion: 0.06
Nodes (39): a_check_that_could_not_run_is_not_damage(), an_unknown_length_never_counts_as_watched(), CHANNEL_SEEN_KEY, channel_speed(), check_says_damaged(), CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData(), CryptUnprotectData() (+31 more)

### Community 21 - "WatchAction"
Cohesion: 0.04
Nodes (49): WatchAction, CheckUpcomingLive, ClearAb, CopyMusicText, CycleAspect, CycleCaptionTrack, CycleEq, CycleQuality (+41 more)

### Community 22 - "comments.rs"
Cohesion: 0.07
Nodes (33): Comment, CommentActions, CommentAction, CancelComposer, JumpTimestamp, LoadMore, OpenLink, Select (+25 more)

### Community 23 - "reporting.rs"
Cohesion: 0.09
Nodes (29): ORIGIN, ActivePlayback, begin(), client_version_in(), enabled(), Event, Abandon, Flush (+21 more)

### Community 24 - "http.rs"
Cohesion: 0.09
Nodes (29): agent(), BROWSER_UA, CachedAgent, changes_address_family_after_the_first_request(), download_to(), family(), family_of_url(), get_bytes() (+21 more)

### Community 25 - "aspect.rs"
Cohesion: 0.08
Nodes (38): a_cinemascope_ratio_fills_an_ultrawide_screen(), a_dark_frame_is_not_a_letterbox(), a_logo_in_the_bar_does_not_hide_it(), AutoCrop, close(), CONFIRM, DARK, detect_bars() (+30 more)

### Community 26 - "commands.rs"
Cohesion: 0.10
Nodes (35): cmd_auth(), cmd_cast(), cmd_channel(), cmd_direct_target(), cmd_dl(), cmd_export(), cmd_import(), cmd_info() (+27 more)

### Community 27 - "Item"
Cohesion: 0.08
Nodes (30): Item, Channel, Playlist, Video, a_busy_channel_is_spread_out_without_losing_videos(), CACHE, channel_key(), channels() (+22 more)

### Community 28 - "TuiApp"
Cohesion: 0.09
Nodes (9): default_thumb(), set_tab(), FocusArea, Content, Search, Sidebar, TabState, TuiApp (+1 more)

### Community 29 - "overlays.rs"
Cohesion: 0.11
Nodes (24): FileBrowserAction, Cancel, Confirm, CreateDir, SelectEntry, SwitchRoot, ToggleNameInput, UpDir (+16 more)

### Community 30 - "app/mod.rs"
Cohesion: 0.08
Nodes (16): FavoriteChannel, MAX_TABS, render_drawer_overlay(), render_search_suggestions(), render_sidebar(), render_status_bar(), render_tab_bar(), render_top_bar() (+8 more)

### Community 31 - "feed.rs"
Cohesion: 0.08
Nodes (34): is_confirmed_not_upcoming(), AUTO_STATUS_REFRESH_INTERVAL_SECS, channel_statuses(), compute_channel_status(), dead_channels(), detects_live_and_new_videos_and_clears_when_seen_or_watched(), hides_overdue_upcoming_and_unmarks_confirmed_aired_videos(), is_active_upcoming() (+26 more)

### Community 32 - "subscriptions.rs"
Cohesion: 0.08
Nodes (33): ChannelStatus, sort_subscriptions_by_status(), Subscription, ChannelFilterTab, All, Dead, Inactive, Live (+25 more)

### Community 34 - "captions.rs"
Cohesion: 0.09
Nodes (34): Cue, cue_events(), decode_active(), escape_payload(), Event, format_timestamp(), html_entity(), html_plain() (+26 more)

### Community 35 - "pages/downloads.rs"
Cohesion: 0.09
Nodes (31): DownloadsAction, CancelJob, ClearFinished, CycleAudioKbps, CycleCodec, CycleFormat, DeleteJobFile, FetchFfmpeg (+23 more)

### Community 36 - "kitty_video.rs"
Cohesion: 0.09
Nodes (21): handle_term_event(), install_panic_hook(), restore_terminal_now(), run_tui(), spawn_term_reader(), TerminalGuard, bgra_to_rgb24(), converts_bgra_to_rgb24_accurately() (+13 more)

### Community 37 - "cli/player.rs"
Cohesion: 0.07
Nodes (24): format_time(), build_mpv_options(), builds_correct_mpv_options_for_each_play_mode(), install_panic_restore_hook(), PlayMode, AudioOnly, Inline, Pip (+16 more)

### Community 38 - "with"
Cohesion: 0.06
Nodes (37): name, runs-on, steps, name, runs-on, steps, env, CARGO_TERM_COLOR (+29 more)

### Community 39 - "Value"
Cohesion: 0.12
Nodes (37): my_playlists(), subscribed_channels(), ai_probe_next(), badge_is_live(), browse(), channel_live_now(), chat_message(), chat_text() (+29 more)

### Community 40 - "shorts_preload.rs"
Cohesion: 0.10
Nodes (23): hls_attr(), playlist_url(), select_master(), Assets, cached(), clear(), Download, Entry (+15 more)

### Community 41 - "Theme"
Cohesion: 0.09
Nodes (14): ACCENT_PALETTE, ambient_border_blends_video_color_with_theme_border(), contrasting_fg(), detect_light_terminal(), next_accent(), rgb_color(), supports_all_themes_and_seven_accents(), Theme (+6 more)

### Community 42 - "FileBrowserPurpose"
Cohesion: 0.07
Nodes (27): ModalState, CommandPalette, FileBrowser, Help, LanCast, Language, Theme, browses_filters_extensions_and_creates_subdirectories() (+19 more)

### Community 43 - "library.rs"
Cohesion: 0.09
Nodes (27): Frame, TuiApp, HistoryAction, ClearAll, ClearFilter, DeleteSearch, DeleteSelected, DeleteVideo (+19 more)

### Community 44 - "VideoItem"
Cohesion: 0.17
Nodes (33): subscriptions_videos(), channel_live_and_upcoming(), now(), channel_rss(), VideoItem, authoritative_live_state_supports_multiple_streams_and_clears_ended_streams(), bump_status_generation(), cached_feed() (+25 more)

### Community 45 - "t"
Cohesion: 0.21
Nodes (29): relative_from_ts(), sponsor_category_color(), format(), t(), format_local_countdown(), format_time(), MAX_CHAT_MESSAGES, render_bilingual_subtitle_overlay() (+21 more)

### Community 46 - "sextant.rs"
Cohesion: 0.13
Nodes (18): GridCacheKey, bgra_fast_path_renders_into_ratatui_buffer(), BlockMode, HalfBlock, Quadrant, Sextant, CellGrid, color_dist_sq() (+10 more)

### Community 47 - "mpv.rs"
Cohesion: 0.10
Nodes (28): EV_END_FILE, EV_FILE_LOADED, EV_PLAYBACK_RESTART, EV_PROPERTY_CHANGE, EV_SHUTDOWN, FRAME_PRESENT, FRAME_REDRAW, FRAME_REPEAT (+20 more)

### Community 48 - "import.rs"
Cohesion: 0.12
Nodes (23): channel_id_from_url(), csv_split(), existing_or_new_playlist(), existing_or_new_profile(), export_subscriptions(), fill_legacy_names(), freetube_blocked_channels(), freetube_video() (+15 more)

### Community 49 - "collect_items"
Cohesion: 0.10
Nodes (27): browse_continue(), call(), channel_search(), channel_show_cards_keep_the_playlist_id_and_episode_count(), ChannelProbe, Active, Dead, Error (+19 more)

### Community 50 - "AppEvent"
Cohesion: 0.11
Nodes (23): AppEvent, DownloadsChanged, MediaCommand, Mpv, Navigate, NeedDownloadDir, NetworkStatusChanged, OfflineChanged (+15 more)

### Community 51 - "channel.rs"
Cohesion: 0.10
Nodes (21): ChannelAction, ClearSearch, FocusSearch, SelectSort, SelectSpecial, SelectTab, ToggleAbout, TogglePinFavorite (+13 more)

### Community 52 - "idle_inhibit.rs"
Cohesion: 0.10
Nodes (8): apply(), AssertionGuard, IdleState, inhibit_x11(), release(), set_playing(), set_visible(), state()

### Community 53 - "ai_detect.rs"
Cohesion: 0.17
Nodes (25): AiDetection, AiStatus, Ai, Suspected, UsesAi, avoids_false_positives_on_normal_and_tech_videos(), cached_probe(), contains_phrase() (+17 more)

### Community 54 - "image_pool.rs"
Cohesion: 0.08
Nodes (10): get_image_bytes(), fetch_and_decode(), LoadedImage, MAX_CACHED_GRIDS, MAX_CACHED_IMAGES, MAX_CACHED_PROTOCOLS, MAX_THUMB_H, MAX_THUMB_W (+2 more)

### Community 55 - "settings.rs"
Cohesion: 0.10
Nodes (19): BrowserSignInUi, OAuthLoginUi, render_settings_page(), SettingsAction, ActivateRow, ClearSearch, ClearShortcut, FocusSearch (+11 more)

### Community 56 - "PaletteCommand"
Cohesion: 0.07
Nodes (28): command_palette_matches(), PaletteCommand, .ALL, AudioOnly, Channels, CycleQuality, CycleRenderMode, Downloads (+20 more)

### Community 57 - "fetch_chip"
Cohesion: 0.14
Nodes (26): as_mixes(), browse_continue(), fill_avatars(), home(), like(), music(), music_continue(), name_key() (+18 more)

### Community 58 - "WorkResult"
Cohesion: 0.07
Nodes (27): WorkResult, AccountHistoryLoaded, AccountPlaylistsLoaded, BrowserSignInFinished, ChannelActivityScanned, ChannelLoaded, ChannelStatusesUpdated, CommentPosted (+19 more)

### Community 59 - "mpris.rs"
Cohesion: 0.12
Nodes (14): Emit, Changed, emit_signal(), init(), MprisRuntime, NAME, owned(), PATH (+6 more)

### Community 60 - "history.rs"
Cohesion: 0.15
Nodes (14): Account, Entry, Page, parse_page(), parses_web_and_tv_history_with_exact_or_approximate_positions(), parses_web_continuation_commands_and_new_progress_bar(), Position, position() (+6 more)

### Community 61 - "pages/offline.rs"
Cohesion: 0.14
Nodes (23): StorageStats, OfflineAction, CancelItem, ClearAll, ClearFilter, CycleQuality, DeleteItem, FocusFilter (+15 more)

### Community 62 - "8. Lộ Trình Triển Khai Chi Tiết (8 Giai Đoạn)"
Cohesion: 0.07
Nodes (27): 1. Tầm Nhìn & Định Hướng Kiến Trúc, 2. Ngăn Xếp Công Nghệ (Tech Stack) Đề Xuất, 3. Bốn Chế Độ Phát Video, Âm Thanh & Giải Pháp Cho Terminal Không Hỗ Trợ Ảnh (Alacritty, ConHost, TTY), 4.1. Nhóm Giữ Nguyên ~95–100% (Tách làm thư viện lõi `src/core/` hoặc crate `streamtube-core`), 4.2. Nhóm Thiết Kế Mới Cho Terminal (`src/tui/` & `src/cli/`), 4. Phân Loại & Kế Thừa Mã Nguồn Từ `Stream-Tube-Desktop`, 5.1. Bố cục TUI minh họa — Trang Chủ / Duyệt Video, 5.2. Bố cục TUI minh họa — Trang Xem Video (`Watch`) & Live Chat / Bình Luận (+19 more)

### Community 63 - "cmd_search"
Cohesion: 0.07
Nodes (28): build_search_filter(), builds_search_filter_from_cli_flags(), cmd_search(), SearchArgs, SearchDate, Any, Hour, Month (+20 more)

### Community 64 - "settings_snapshot"
Cohesion: 0.09
Nodes (25): cmd_config(), cmd_translate(), ConfigAction, Get, Path, Reset, Set, Show (+17 more)

### Community 65 - "OutputConfig"
Cohesion: 0.14
Nodes (13): cmd_playlist(), render_items_table(), video_badges(), Column, format_progress_bar(), OutputConfig, pad_right(), parses_timestamps_and_progress_bars() (+5 more)

### Community 66 - "db"
Cohesion: 0.09
Nodes (21): checkpoint_for_exit(), clear_channel_speed(), create_profile(), db(), delete_profile(), history_clear(), history_fill_details(), history_video_ids() (+13 more)

### Community 67 - "active"
Cohesion: 0.12
Nodes (18): signed_in(), shorts_feed(), active(), GLOBAL_ACTIVE, incognito_blocks_local_writes_and_reads(), incognito_masks_sessions_and_pauses_recording(), TAB_ACTIVE, TestGuard (+10 more)

### Community 68 - "StreamTube-CLI (`stube`)"
Cohesion: 0.08
Nodes (24): Cài Đặt, Danh Sách Lệnh CLI (`stube`), Build From Source (Rust 1.85+ / Edition 2024), CLI Command Reference, Essential TUI Keybindings, Highlights, Installation, License (+16 more)

### Community 69 - "tui/player.rs"
Cohesion: 0.10
Nodes (11): EQ_PRESETS, BACKGROUND_GRACE_SECS, bilingual_subtitle_lines_respect_toggle_and_bilingual_setting(), mk_vid(), NEXT_PLAYER_ID, PlayerStats, queue_move_shuffle_keeping_current_and_ab_repeat_work(), rotation_speed_and_sponsorblock_unskip_work() (+3 more)

### Community 71 - "m"
Cohesion: 0.17
Nodes (25): ai(), at(), Bn(), Bt(), Di(), Ft(), hn(), Ht() (+17 more)

### Community 72 - "PageState"
Cohesion: 0.14
Nodes (17): PageState, Channel, Channels, Downloads, Generic, History, Home, Library (+9 more)

### Community 73 - "shortcuts.rs"
Cohesion: 0.20
Nodes (18): ALL, all_default_bindings_are_unique_and_valid(), binding_for(), clear_binding(), default_navigation_and_zoom_aliases_work(), default_speed_aliases_keep_minus_and_plus_working(), display_for(), is_custom() (+10 more)

### Community 74 - "steps"
Cohesion: 0.09
Nodes (22): name, runs-on, steps, strategy, env, CARGO_TERM_COLOR, jobs, check-and-test (+14 more)

### Community 75 - "translate.rs"
Cohesion: 0.15
Nodes (20): configured_source(), detects_translatable_text(), edge_auth_token(), ENGINES, is_translatable(), MAX_BING_CHUNK_CHARS, MAX_CHUNK_CHARS, normalize_bing_code() (+12 more)

### Community 76 - "ImageProtocol"
Cohesion: 0.12
Nodes (12): apply_picker_protocol(), detect_protocol_from_env(), headless_image_pool_renders_cached_thumbnail_in_sextant_mode(), ImageProtocol, .ALL, HalfBlock, ITerm2, Kitty (+4 more)

### Community 77 - "StreamFormat"
Cohesion: 0.12
Nodes (23): av1_preference_picks_av1_over_vp9_at_the_same_quality(), enhanced_bitrate_does_not_pick_h264_over_vp9_or_av1_at_1080p60(), enhanced_bitrate_picks_actual_premium_stream_when_available(), fmt_class(), hdr_codecs(), hls_media_name(), hls_variants(), is_hdr_codecs() (+15 more)

### Community 78 - "AppLanguage"
Cohesion: 0.09
Nodes (22): configured_chat_target(), resolve_target(), target_code(), target_name(), AppLanguage, Arabic, Azerbaijani, ChineseSimplified (+14 more)

### Community 79 - "D"
Cohesion: 0.15
Nodes (23): Ae(), an(), Bi(), cn(), D(), _e(), ee(), gn() (+15 more)

### Community 80 - "json.rs"
Cohesion: 0.13
Nodes (17): AD_MARKERS, AD_RENDERERS, best_thumb(), compact_number(), compact_thumb(), counts(), fix_url(), format_duration() (+9 more)

### Community 81 - ".new"
Cohesion: 0.13
Nodes (19): available(), Block, err_str(), Handle, MpvEvent, EndFile, FileLoaded, Frame (+11 more)

### Community 82 - "Settings"
Cohesion: 0.14
Nodes (19): a_bad_field_keeps_the_others(), a_blocked_channel_is_found_by_its_id(), animations_defaults_to_standard_and_round_trips(), default_user_preferences_match_expected_values(), hide_home_feed_is_opt_in(), import_settings_safely(), import_settings_safely_preserves_host_sensitive_fields(), load_settings() (+11 more)

### Community 83 - "RenderMode"
Cohesion: 0.12
Nodes (13): RenderMode, AudioOnly, Auto, EmbeddedWid, InlineTerminal, .MANUAL_MODES, PipWindow, detect_embed_support() (+5 more)

### Community 84 - "HuynhBioPatch.StreamTubeCLI.yaml"
Cohesion: 0.10
Nodes (20): Description, Installers, Architecture, InstallerSha256, InstallerType, InstallerUrl, NestedInstallerFiles, NestedInstallerType (+12 more)

### Community 85 - "links.rs"
Cohesion: 0.14
Nodes (13): urldecode(), sweep_cookie_files(), check_token(), cleanup_instance_file(), forward_to_running(), listen(), new_token(), normalize() (+5 more)

### Community 86 - "TuiCommand"
Cohesion: 0.10
Nodes (21): TuiCommand, Activate, Cancel, CycleAccent, CycleLanguage, CycleTheme, FocusNextRegion, FocusPrevRegion (+13 more)

### Community 87 - "media_controls.rs"
Cohesion: 0.16
Nodes (7): apply_update(), init(), shutdown(), SmtcState, state(), update(), Snapshot

### Community 88 - "WinSurface"
Cohesion: 0.17
Nodes (6): apply_bounds_on_ui_thread(), DesiredState, find_terminal_hwnd(), overlay_wnd_proc(), SendHwnd, WinSurface

### Community 89 - "Mpv"
Cohesion: 0.16
Nodes (6): existing_dll_keeps_the_windows_loader_error(), lib(), missing_dll_explains_how_to_open_the_portable_app(), Mpv, open_library(), preload_vulkan_loader()

### Community 90 - "read_signed_in_profile"
Cohesion: 0.23
Nodes (6): Cdp, ChildEnds, read_signed_in_profile(), reads_signed_in_cookie_names_from_temp_profile(), talks_to_the_browser_over_pipes(), youtube_cookies()

### Community 91 - "yt.solver.core.min.js"
Cohesion: 0.20
Nodes (19): a(), B(), c(), d(), f(), h(), J(), m() (+11 more)

### Community 92 - "types.rs"
Cohesion: 0.18
Nodes (15): channel(), upcoming_slate(), ChannelItem, ChannelPage, ChannelTab, Chapter, DescriptionLink, Page (+7 more)

### Community 93 - "shorts.rs"
Cohesion: 0.24
Nodes (7): preserves_channel_shorts_context_and_steps_cleanly(), render_shorts_footer(), render_shorts_page(), render_shorts_rail(), ShortsRenderOutput, ShortsState, vertical_shorts_rect()

### Community 94 - "HistoryState"
Cohesion: 0.16
Nodes (10): history_mark(), history_list(), history_remove(), HistoryEntry, queued_progress_writes_land_in_order(), search_history(), search_history_escapes_sql_like_wildcards(), search_history_remove() (+2 more)

### Community 95 - "progress"
Cohesion: 0.29
Nodes (16): an_unchanged_remote_entry_does_not_reappear_after_local_removal(), does_not_treat_a_different_account_as_a_new_view_or_overwrite_a_local_replay(), entry(), first_observation_and_in_flight_refresh_keep_local_progress(), history_merge_remote(), lagging_remote_pings_after_pause_do_not_rewind_local_progress(), local_rewind_does_not_jump_forward_to_earlier_ping_but_accepts_remote_advance(), long_pause_without_sync_keeps_local_progress_and_later_remote_restart_is_accepted() (+8 more)

### Community 96 - "PlayerManager"
Cohesion: 0.16
Nodes (3): independent_tab_pool_tracks_foreground_and_60s_grace(), mode_switch_rotates_player_id_so_stale_shutdown_is_ignored(), PlayerManager

### Community 97 - "X11Surface"
Cohesion: 0.19
Nodes (5): cell_rect_to_pixels(), converts_full_and_miniplayer_cell_rects_to_exact_pixels(), EmbeddedSurface, X11Surface, libmpv_filters_aspect_modes_render_modes_and_wid_pixel_math_are_sound()

### Community 98 - "MenuCommand"
Cohesion: 0.11
Nodes (18): MenuCommand, AddWatchLater, CloseOtherTabs, CloseTab, CloseTabsRight, CopyLink, DuplicateTab, HideVideo (+10 more)

### Community 99 - "Route"
Cohesion: 0.12
Nodes (16): Route, Channel, Channels, Downloads, Explore, History, Home, Library (+8 more)

### Community 101 - "lan_cast.rs"
Cohesion: 0.20
Nodes (8): addresses(), casting_state(), FORM, MAX_REQUEST_BYTES, Receiver, start(), stop(), url()

### Community 102 - "i18n.rs"
Cohesion: 0.17
Nodes (4): Catalog, every_language_has_the_same_messages_and_arguments(), format_template(), formatting_can_reorder_arguments_without_interpreting_inserted_text()

### Community 103 - "keymap.rs"
Cohesion: 0.26
Nodes (9): ignores_windows_key_release_events(), key_event_to_input(), maps_desktop_shortcuts_and_custom_overrides(), press(), record_binding(), resolve_command(), SHELL_SHORTCUTS, supports_vim_navigation_mode_and_binding_recording() (+1 more)

### Community 105 - "perf.rs"
Cohesion: 0.21
Nodes (11): add(), APP_RENDERS, init(), MPV_FRAMES, MPV_RENDER_US, ON, PAGE_RENDERS, START (+3 more)

### Community 107 - "web_call_with_session"
Cohesion: 0.20
Nodes (9): active_session(), cookie_header(), fetch_account_name(), HistorySession, sapisid_auth(), Session, sha1_hex(), web_call() (+1 more)

### Community 108 - "PlaylistState"
Cohesion: 0.21
Nodes (6): start_many(), playlist_filtering_and_sorting_preserve_original_indices(), PlaylistSource, Local, Remote, PlaylistState

### Community 109 - "build.rs"
Cohesion: 0.31
Nodes (11): copy_if_different(), ensure_libmpv(), ensure_license(), ensure_runtime_dlls(), ensure_vulkan(), extract_libmpv(), find_in_path(), main() (+3 more)

### Community 110 - "tests.rs"
Cohesion: 0.29
Nodes (9): background_tabs_preserve_opening_order_and_pin_incognito_behavior(), command_palette_direct_page_keys_and_theme_language_switching_work(), renders_all_phase4_pages_cleanly_in_test_backend(), renders_full_tui_shell_across_responsive_widths_with_sextant_thumbnails(), renders_phase6_bilingual_subs_comments_live_chat_premiere_shorts_shazam_and_cast(), renders_phase7_downloads_offline_bar_donut_8section_settings_and_file_browser(), renders_watch_page_across_all_4_modes_stats_and_miniplayer(), sample_video() (+1 more)

### Community 111 - "locale.rs"
Cohesion: 0.19
Nodes (9): app_source_languages(), app_translation_languages(), AUTO_TRANSLATE_LANG, CAPTION_LANGUAGES, is_app_supported_lang(), LANGUAGES, ORIGINAL_CAPTION_LANG, other_translation_languages() (+1 more)

### Community 112 - "core/mod.rs"
Cohesion: 0.17
Nodes (7): Clock, DRIFT, State, Paused, Playing, Stopped, Shared

### Community 113 - "SearchFilterAction"
Cohesion: 0.15
Nodes (13): SearchFilterAction, Reset, SetDate, SetDuration, SetKind, SetSort, ToggleCreativeCommons, ToggleFourK (+5 more)

### Community 114 - "ShortsAction"
Cohesion: 0.15
Nodes (13): ShortsAction, ClearChannelContext, CopyLink, CycleRenderMode, IdentifyMusic, NextShort, OpenInWatch, PrevShort (+5 more)

### Community 115 - "LiveChatState"
Cohesion: 0.21
Nodes (5): ChatMessage, LiveChatMode, All, Top, LiveChatState

### Community 116 - "profiles"
Cohesion: 0.24
Nodes (10): export_backup(), LocalPlaylist, playlists(), Profile, profiles(), saved_playlists(), LibraryRow, AccountRemote (+2 more)

### Community 117 - ".rows_for_section"
Cohesion: 0.20
Nodes (8): has_all_eight_sections_and_instant_search_across_51_shortcuts(), redact_proxy_password(), SettingRow, DeleteProfile, SelectDetectedPlayer, ShortcutAction, SponsorCategory, SwitchAccount

### Community 118 - "AuthAction"
Cohesion: 0.18
Nodes (11): AuthAction, Browser, Cookies, Login, Logout, Profile, Status, ProfileAction (+3 more)

### Community 119 - "SettingsSection"
Cohesion: 0.18
Nodes (10): SettingsSection, AccountsAndProfiles, .ALL, Appearance, BackupAndPrivacy, DownloadsAndExternal, OfflineStorage, Player (+2 more)

### Community 120 - "Pn"
Cohesion: 0.24
Nodes (11): et(), he(), Hi(), ke(), l1(), lt(), o1(), Pn() (+3 more)

### Community 121 - "Fns"
Cohesion: 0.27
Nodes (7): Fns, mpv_event, mpv_event_property, mpv_handle, mpv_render_context, mpv_render_param, on_render_update()

### Community 122 - "reply"
Cohesion: 0.22
Nodes (7): accepts_links_from_the_private_cast_form(), casting_only_accepts_youtube_video_urls(), exchange(), reply(), RequestReader, send(), video_route()

### Community 124 - "MediaCommand"
Cohesion: 0.20
Nodes (10): MediaCommand, Next, Pause, Play, Previous, Raise, Seek, SeekBy (+2 more)

### Community 125 - "PixelRect"
Cohesion: 0.31
Nodes (9): active_monitor_right_half(), computes_multi_monitor_side_window_geometry_including_negative_offsets(), format_side_window_geometry(), parse_window_id(), parse_xrandr_monitors(), parses_decimal_and_hex_x11_window_ids(), pick_monitor_for_point(), PixelRect (+1 more)

### Community 126 - "hide_window"
Cohesion: 0.25
Nodes (7): output_with_timeout(), find_ytdlp(), hide_window(), resolve_executable_on_path(), ffmpeg_on_system_path(), kill_process_tree(), register_scheme()

### Community 127 - "data_dir"
Cohesion: 0.31
Nodes (9): ffmpeg_dir(), ytdlp_dir(), data_dir(), make_private(), portable_data_dir(), portable_mode_detects_cli_and_desktop_marker_files(), portable_root_dir(), portable_root_in() (+1 more)

### Community 129 - "HomeChip"
Cohesion: 0.31
Nodes (5): home_chip_list_includes_all_recent_and_explore_categories(), HomeChip, All, Explore, RecentlyUploaded

### Community 130 - "PlayerAsyncResult"
Cohesion: 0.22
Nodes (9): PlayerAsyncResult, DislikesLoaded, LiveViewersLoaded, ShazamCompleted, SponsorSegmentsLoaded, StreamResolved, SubtitleTranslated, UpcomingSlateLoaded (+1 more)

### Community 131 - "cmd_subs"
Cohesion: 0.36
Nodes (7): cmd_subs(), forget_dead_channel(), bump_generation(), subscribe(), unsubscribe(), bulk_unsubscribe_dead(), unsubscribe_channel()

### Community 132 - "RenderShared"
Cohesion: 0.25
Nodes (3): render_inline_preview(), RenderShared, VideoFrame

### Community 133 - "pager_drains_pages_and_deduplicates_videos"
Cohesion: 0.39
Nodes (4): pager_drains_pages_and_deduplicates_videos(), pager_respects_max_pages_cap(), pager_stops_on_duplicate_or_cyclic_tokens_and_empty_tokens(), PlaylistPager

### Community 134 - "WatchSideTab"
Cohesion: 0.25
Nodes (8): WatchSideTab, Chapters, Comments, Details, LiveChat, Music, Queue, UpNext

### Community 135 - "is_safe_remote_url"
Cohesion: 0.33
Nodes (4): is_safe_remote_url(), new_sb_user_id(), sponsor_viewed(), sponsor_vote()

### Community 136 - "JobStatus"
Cohesion: 0.33
Nodes (7): JobStatus, Cancelled, Done, Failed, Queued, Running, load_history()

### Community 137 - "linux_candidates"
Cohesion: 0.48
Nodes (7): a_bundled_libmpv2_still_wins_over_the_system_one(), bundled(), linux_candidates(), pos(), scratch(), system_libmpv2_beats_a_bundled_libmpv1(), without_a_bundled_library_the_plain_names_keep_their_order()

### Community 138 - "Node"
Cohesion: 0.57
Nodes (3): Node, NodeList, NodeValue

### Community 139 - "Category"
Cohesion: 0.29
Nodes (5): Category, .ALL, Navigation, Playback, View

### Community 140 - "ImportFormat"
Cohesion: 0.33
Nodes (6): ImportFormat, Auto, Backup, Freetube, FreetubeBlocked, Takeout

### Community 141 - "ToolFetch"
Cohesion: 0.53
Nodes (6): fetch_state(), ffmpeg_fetch(), ToolFetch, Downloading, Unpacking, ytdlp_fetch()

### Community 142 - ".trigger_load_more"
Cohesion: 0.33
Nodes (4): open_external(), open_external_at(), with_scope(), fetch_account_history()

### Community 143 - "update"
Cohesion: 0.40
Nodes (6): thumbnail_url(), art_dir(), clear_art_cache(), Seeked, fetch_art(), update()

### Community 144 - "ChatRole"
Cohesion: 0.40
Nodes (5): ChatRole, Member, Moderator, Owner, Viewer

### Community 145 - "SubscriptionFilter"
Cohesion: 0.40
Nodes (5): SubscriptionFilter, All, Live, Shorts, Videos

### Community 146 - "capture_wayland_focused_window"
Cohesion: 0.40
Nodes (5): capture_wayland_focused_window(), find_niri_window_id(), finds_niri_side_window_id_from_json(), parse_niri_focused_window_id(), try_place_side_window_right()

### Community 147 - "account_live_chat"
Cohesion: 1.00
Nodes (4): account_live_chat(), live_chat(), parse_live_chat_batch(), ChatBatch

### Community 148 - "EndScreenTarget"
Cohesion: 0.50
Nodes (4): EndScreenTarget, Channel, Playlist, Video

### Community 149 - ".from_event"
Cohesion: 0.83
Nodes (3): KeyInput, match_in(), matches_event()

## Knowledge Gaps
- **714 isolated node(s):** `streamtube-cli`, `Search`, `Info`, `Watch`, `Listen` (+709 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 1415 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **11 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `SettingRowId` connect `SettingRowId` to `.handle_mouse_click`, `app/mod.rs`, `settings.rs`, `.rows_for_section`?**
  _High betweenness centrality (0.057) - this node is a cross-community bridge._
- **Are the 35 inferred relationships involving `VideoItem` (e.g. with `subscriptions_videos()` and `append_unique_videos()`) actually correct?**
  _`VideoItem` has 35 INFERRED edges - model-reasoned connections that need verification._
- **What connects `streamtube-cli`, `Search`, `Info` to the rest of the system?**
  _714 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `streams.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.049021336624933874 - nodes in this community are weakly interconnected._
- **Why does `VideoItem` connect `VideoItem` to `core/downloads.rs`, `innertube.rs`, `playback_logic.rs`, `core/offline.rs`, `.handle_mouse_click`, `transcript.rs`, `fit_text`, `store.rs`, `commands.rs`, `Item`, `TuiApp`, `app/mod.rs`, `feed.rs`, `subscriptions.rs`, `PlayerSession`, `cli/player.rs`, `Value`, `shorts_preload.rs`, `library.rs`, `t`, `import.rs`, `collect_items`, `AppEvent`, `channel.rs`, `ai_detect.rs`, `WorkResult`, `history.rs`, `OutputConfig`, `db`, `active`, `tui/player.rs`, `PageState`, `types.rs`, `shorts.rs`, `HistoryState`, `phase8_integration.rs`, `PlaylistState`, `tests.rs`?**
  _High betweenness centrality (0.053) - this node is a cross-community bridge._
- **Are the 92 inferred relationships involving `t()` (e.g. with `.label()` and `init()`) actually correct?**
  _`t()` has 92 INFERRED edges - model-reasoned connections that need verification._
- **Should `proxy.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.03736263736263736 - nodes in this community are weakly interconnected._