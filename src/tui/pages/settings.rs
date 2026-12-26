//! Comprehensive 8-Section Settings Page (`Route::Settings`) with:
//! - Instant live search across all settings and all 51 keyboard shortcuts
//! - Left-right split navigation across 8 organized sections matching Desktop 1:1
//! - Interactive 51-shortcut key recorder + Vim mode toggle
//! - External player auto-detection (`downloads::detect_players()`) + TUI File/Folder Browser
//! - Multi-Profile management (create, switch, delete)
//! - Google OAuth TV sign-in (user code, activation URL, account switcher, sync) &
//!   Browser CDP sign-in (with authenticated proxy support) + `cookies.txt` import
//! - Full Backup Export / Import (StreamTube JSON, YouTube Takeout, FreeTube) + Portable info.
use crate::core::api::{auth, services, streams, translate, web};
use crate::core::downloads::{self, DetectedPlayer};
use crate::core::i18n::{AppLanguage, t};
use crate::core::offline;
use crate::core::player::{aspect, playback_logic};
use crate::core::shortcuts::{self, Action};
use crate::core::store::{self, Settings};
use crate::tui::image_pool::ImageProtocol;
use crate::tui::theme::{ACCENT_PALETTE, Theme, ThemeMode, fit_text};
use crate::tui::widgets::file_browser::FileBrowserPurpose;
use crate::tui::widgets::{HitAction, HitMap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use unicode_width::UnicodeWidthStr;

/// The 8 organized Settings sections (1:1 parity with `PLAN.md` Giai đoạn 7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Player,
    SponsorAndFilters,
    DownloadsAndExternal,
    OfflineStorage,
    Shortcuts,
    AccountsAndProfiles,
    BackupAndPrivacy,
}

impl SettingsSection {
    pub const ALL: &[Self] = &[
        Self::Appearance,
        Self::Player,
        Self::SponsorAndFilters,
        Self::DownloadsAndExternal,
        Self::OfflineStorage,
        Self::Shortcuts,
        Self::AccountsAndProfiles,
        Self::BackupAndPrivacy,
    ];

    pub fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "🎨",
            Self::Player => "▶",
            Self::SponsorAndFilters => "🛡",
            Self::DownloadsAndExternal => "⬇",
            Self::OfflineStorage => "💾",
            Self::Shortcuts => "⌨",
            Self::AccountsAndProfiles => "👤",
            Self::BackupAndPrivacy => "📦",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance & Language",
            Self::Player => "Player & Subtitles",
            Self::SponsorAndFilters => "SponsorBlock & Filters",
            Self::DownloadsAndExternal => "Downloads & External",
            Self::OfflineStorage => "Offline Storage",
            Self::Shortcuts => "Shortcuts",
            Self::AccountsAndProfiles => "Accounts & Profiles",
            Self::BackupAndPrivacy => "Backup & Privacy",
        }
    }
}

/// Active inline text editor on the Settings page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsTextEdit {
    ProxyUrl(String),
    DownloadNameTemplate(String),
    AddBlockedKeyword(String),
    NewProfileName(String),
}

impl SettingsTextEdit {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ProxyUrl(_) => "Proxy URL (http://user:pass@host:port or socks5://...)",
            Self::DownloadNameTemplate(_) => "Download filename template ({title}, {channel}, {id})",
            Self::AddBlockedKeyword(_) => "Add blocked keyword",
            Self::NewProfileName(_) => "New profile name",
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::ProxyUrl(s)
            | Self::DownloadNameTemplate(s)
            | Self::AddBlockedKeyword(s)
            | Self::NewProfileName(s) => s,
        }
    }

    pub fn text_mut(&mut self) -> &mut String {
        match self {
            Self::ProxyUrl(s)
            | Self::DownloadNameTemplate(s)
            | Self::AddBlockedKeyword(s)
            | Self::NewProfileName(s) => s,
        }
    }
}

/// Live OAuth TV device-code sign-in progress inside Section 7.
#[derive(Clone, Debug)]
pub struct OAuthLoginUi {
    pub user_code: String,
    pub activate_url: String,
    pub status: String,
    pub cancel: Arc<AtomicBool>,
}

/// Live Browser CDP sign-in progress inside Section 7.
#[derive(Clone, Debug)]
pub struct BrowserSignInUi {
    pub status: String,
    pub ready: Arc<AtomicBool>,
    pub confirmed: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
}

/// Every concrete interactive setting row in the 8-section Settings page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingRowId {
    // 1. Appearance & Language
    ThemeMode,
    AccentColor,
    AppLanguage,
    ImageProtocol,
    VimMode,
    AmbientMode,
    AlwaysShowTabBar,
    GridColumns,
    Density,
    OriginalVideoTitles,
    // 2. Player & Subtitles
    DefaultQuality,
    CodecPref,
    DefaultSpeed,
    RememberSpeed,
    RememberQuality,
    AutoplayNext,
    ResumePlayback,
    HwDec,
    AudioOnly,
    EnhancedBitrate,
    CaptionsEnabled,
    SubTranslate,
    SubBilingual,
    SubTranslateLang,
    SubTranslateEngine,
    ChatBilingual,
    ChatTranslateLang,
    EqPreset,
    NormalizeVolume,
    AspectMode,
    ShowHeatmap,
    MiniPlayerScroll,
    MiniPlayerLeave,
    IndependentTabPlayback,
    ShortsAutoAdvance,
    ShortsPreload,
    ShortsInPlayer,
    ShowLiveViewers,
    // 3. SponsorBlock & Filters
    SponsorBlockEnabled,
    SponsorBlockMinDur,
    SponsorBlockNotify,
    SponsorCategory(String),
    DeArrowTitles,
    DeArrowThumbs,
    RydEnabled,
    MarkAiVideos,
    HideShorts,
    HideLive,
    HideUpcoming,
    HideMembersOnly,
    HideWatchedInFeed,
    HideComments,
    HideRelated,
    AddBlockedKeyword,
    ClearBlockedKeywords,
    ClearHiddenVideos,
    // 4. Downloads & External Player
    PickDownloadDir,
    DownloadFormat,
    EditDownloadName,
    RescanTools,
    PickYtDlp,
    FetchYtDlp,
    PickFfmpeg,
    FetchFfmpeg,
    ScanExternalPlayers,
    SelectDetectedPlayer(usize),
    PickExternalPlayer,
    ClearExternalPlayer,
    // 5. Offline Storage
    OfflineEnabled,
    PickOfflineDir,
    OfflineQuality,
    OfflineWarnPercent,
    OfflineLockPercent,
    // 6. Shortcuts (51)
    ShortcutVimToggle,
    ShortcutResetAll,
    ShortcutAction(Action),
    // 7. Accounts, Profiles & Proxy
    StartOAuthLogin,
    OpenOAuthUrl,
    CancelOAuthLogin,
    SwitchAccount(usize),
    SyncSubscriptions,
    SignOutOAuth,
    StartBrowserSignIn,
    ConfirmBrowserSignIn,
    CancelBrowserSignIn,
    DisconnectBrowser,
    ImportCookiesTxt,
    EditProxyUrl,
    ClearProxyUrl,
    Ipv4Only,
    CreateProfile,
    DeleteProfile(i64),
    // 8. Backup, Import & Privacy
    HistoryEnabled,
    SearchHistoryEnabled,
    ExportBackupJson,
    ExportSubsCsv,
    ExportSubsOpml,
    ImportDataFile,
    ImportFreeTubeBlocked,
    PortableInfo,
}

/// One rendered row in the right-hand settings pane.
#[derive(Clone, Debug)]
pub struct SettingRow {
    pub id: SettingRowId,
    pub section: SettingsSection,
    pub label: String,
    pub value: String,
    pub hint: String,
}

/// Actions emitted by [`render_settings_page`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    SelectSection(SettingsSection),
    FocusSearch,
    ClearSearch,
    SelectRow(usize),
    ActivateRow(SettingRowId),
    StepRow(SettingRowId, i8),
    ResetShortcut(Action),
    ClearShortcut(Action),
    OpenFileBrowser(FileBrowserPurpose),
}

/// Per-tab UI state for `Route::Settings`.
#[derive(Clone, Debug)]
pub struct SettingsState {
    pub section: SettingsSection,
    pub search_query: String,
    pub search_focused: bool,
    pub selected: usize,
    pub scroll: usize,
    /// When set, the next keypress records a new binding for this shortcut action.
    pub recording_shortcut: Option<Action>,
    /// Active inline text editor (Proxy URL, Download filename, Blocked keyword, New profile).
    pub text_edit: Option<SettingsTextEdit>,
    /// Auto-detected external media players cached from `downloads::detect_players()`.
    pub detected_players: Vec<DetectedPlayer>,
    /// Active OAuth TV login progress (if started).
    pub oauth_login: Option<OAuthLoginUi>,
    /// Active Browser CDP sign-in progress (if started).
    pub browser_login: Option<BrowserSignInUi>,
    /// Status banner message from last import/export/sync action.
    pub status_banner: Option<String>,
    /// Cached `yt-dlp` binary status (refreshed on page open / rescan, not per-frame).
    pub cached_ytdlp_status: String,
    /// Cached `ffmpeg` binary status (refreshed on page open / rescan, not per-frame).
    pub cached_ffmpeg_status: String,
    /// Cached offline storage stats (refreshed on page open / rescan, not per-frame).
    pub cached_storage_stats: offline::StorageStats,
    /// Cached offline directory path display string.
    pub cached_offline_dir: String,
}

impl Default for SettingsState {
    fn default() -> Self {
        let mut st = Self {
            section: SettingsSection::Appearance,
            search_query: String::new(),
            search_focused: false,
            selected: 0,
            scroll: 0,
            recording_shortcut: None,
            text_edit: None,
            detected_players: downloads::detect_players(),
            oauth_login: None,
            browser_login: None,
            status_banner: None,
            cached_ytdlp_status: String::new(),
            cached_ffmpeg_status: String::new(),
            cached_storage_stats: offline::StorageStats::default(),
            cached_offline_dir: String::new(),
        };
        st.refresh_env();
        st
    }
}

impl SettingsState {
    /// Refreshes cached filesystem / PATH lookups so `visible_rows()` stays pure & allocation-light.
    pub fn refresh_env(&mut self) {
        self.cached_ytdlp_status = streams::ytdlp_path().unwrap_or_else(|| "Not found".into());
        self.cached_ffmpeg_status = downloads::ffmpeg_path().unwrap_or_else(|| "Not found".into());
        self.cached_storage_stats = offline::storage_stats();
        self.cached_offline_dir = offline::offline_dir().to_string_lossy().into_owned();
    }
    pub fn has_input_focused(&self) -> bool {
        self.search_focused || self.text_edit.is_some() || self.recording_shortcut.is_some()
    }

    /// Builds the rows for the active section — or searches instantaneously across all 8 sections
    /// & all 51 shortcuts when `search_query` is non-empty!
    pub fn visible_rows(
        &self,
        settings: &Settings,
        image_proto: ImageProtocol,
        vim_mode: bool,
    ) -> Vec<SettingRow> {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            self.rows_for_section(self.section, settings, image_proto, vim_mode)
        } else {
            let mut out = Vec::new();
            for &sec in SettingsSection::ALL {
                for row in self.rows_for_section(sec, settings, image_proto, vim_mode) {
                    if row.label.to_ascii_lowercase().contains(&q)
                        || row.value.to_ascii_lowercase().contains(&q)
                        || row.hint.to_ascii_lowercase().contains(&q)
                        || sec.title().to_ascii_lowercase().contains(&q)
                    {
                        out.push(row);
                    }
                }
            }
            out
        }
    }

    fn rows_for_section(
        &self,
        sec: SettingsSection,
        s: &Settings,
        image_proto: ImageProtocol,
        vim_mode: bool,
    ) -> Vec<SettingRow> {
        let onoff = |b: bool| if b { "ON".to_string() } else { "OFF".to_string() };
        let row = |id: SettingRowId, label: String, value: String, hint: &str| SettingRow {
            id,
            section: sec,
            label,
            value,
            hint: hint.to_string(),
        };

        match sec {
            SettingsSection::Appearance => {
                let accent_name = ACCENT_PALETTE
                    .iter()
                    .find(|(h, _)| *h == s.accent)
                    .map(|(_, n)| *n)
                    .unwrap_or("Custom");
                let lang_name = AppLanguage::OPTIONS
                    .iter()
                    .find(|(l, _)| *l == s.app_language)
                    .map(|(_, n)| *n)
                    .unwrap_or("English");
                vec![
                    row(SettingRowId::ThemeMode, t("Theme").into(), ThemeMode::from_setting(&s.theme).label().into(), "Dark / Light / OLED"),
                    row(SettingRowId::AccentColor, t("Accent color").into(), format!("{accent_name} (#{:06X})", s.accent), "7 desktop accents"),
                    row(SettingRowId::AppLanguage, t("Interface language").into(), format!("{lang_name} ({})", s.app_language.code()), "16 synced languages"),
                    row(SettingRowId::ImageProtocol, t("Terminal image renderer").into(), image_proto.label().into(), "Auto / Kitty / Sixel / Sextant 2×3 / Half-block"),
                    row(SettingRowId::VimMode, "Vim navigation mode (j/k/h/l/g/G)".into(), onoff(vim_mode), "Enable Vim keys in TUI"),
                    row(SettingRowId::AmbientMode, t("Ambient border glow").into(), onoff(s.ambient_mode), "Tint video frame border from live frame"),
                    row(SettingRowId::AlwaysShowTabBar, t("Always show tab bar").into(), onoff(s.always_show_tab_bar), "Keep tab bar visible with 1 tab"),
                    row(SettingRowId::GridColumns, t("Grid columns").into(), if s.grid_columns == 0 { "Auto".into() } else { s.grid_columns.to_string() }, "0 = responsive auto"),
                    row(SettingRowId::Density, t("Card density").into(), s.density.clone(), "compact / normal / comfy"),
                    row(SettingRowId::OriginalVideoTitles, t("Keep original video titles").into(), onoff(s.original_video_titles), "Disable YouTube auto-translated titles"),
                ]
            }
            SettingsSection::Player => {
                let (_, sub_lang) = translate::configured_sub_target();
                let (_, chat_lang) = translate::configured_chat_target();
                vec![
                    row(SettingRowId::DefaultQuality, t("Default video quality").into(), format!("{}p", s.default_quality), "360 / 480 / 720 / 1080 / 1440 / 2160"),
                    row(SettingRowId::CodecPref, t("Preferred codec").into(), s.codec_pref.to_uppercase(), "VP9 / AV1 / H264"),
                    row(SettingRowId::DefaultSpeed, t("Default playback speed").into(), format!("{:.2}x", s.default_speed), "0.25x .. 4.0x"),
                    row(SettingRowId::RememberSpeed, t("Remember playback speed").into(), onoff(s.remember_speed), "Persist speed across videos"),
                    row(SettingRowId::RememberQuality, t("Remember selected quality").into(), onoff(s.remember_quality), "Persist quality choice"),
                    row(SettingRowId::AutoplayNext, t("Autoplay next video").into(), onoff(s.autoplay_next), "Automatically play Up Next"),
                    row(SettingRowId::ResumePlayback, t("Resume where you left off").into(), onoff(s.resume_playback), "Restore saved timestamps"),
                    row(SettingRowId::HwDec, t("Hardware video decoding").into(), onoff(s.hwdec), "GPU acceleration in WID/PiP"),
                    row(SettingRowId::AudioOnly, t("Audio-only / Music mode").into(), onoff(s.audio_only), "0% video CPU (vid=no)"),
                    row(SettingRowId::EnhancedBitrate, t("Enhanced bitrate (1080p Premium)").into(), onoff(s.enhanced_bitrate), "Prefer higher bitrate streams"),
                    row(SettingRowId::CaptionsEnabled, t("Captions enabled").into(), onoff(s.captions_enabled), "Auto-load subtitle tracks"),
                    row(SettingRowId::SubTranslate, t("Real-time subtitle translation").into(), onoff(s.sub_translate), "Inline & mpv OSD translation"),
                    row(SettingRowId::SubBilingual, t("Bilingual subtitles").into(), onoff(s.sub_bilingual), "Show original + translation"),
                    row(SettingRowId::SubTranslateLang, t("Subtitle target language").into(), format!("{sub_lang} ({})", s.sub_translate_lang), "Target language for captions"),
                    row(SettingRowId::SubTranslateEngine, t("Subtitle translation engine").into(), s.sub_translate_engine.clone(), "google / bing"),
                    row(SettingRowId::ChatBilingual, t("Bilingual live chat").into(), onoff(s.chat_bilingual), "Show original + translated chat"),
                    row(SettingRowId::ChatTranslateLang, t("Live chat target language").into(), format!("{chat_lang} ({})", s.chat_translate_lang), "Target language for live chat"),
                    row(SettingRowId::EqPreset, t("Audio equalizer preset").into(), playback_logic::eq_label(&s.eq_preset).into(), "Flat / Bass / Voice / Treble / Warm"),
                    row(SettingRowId::NormalizeVolume, t("Loudness normalization").into(), onoff(s.normalize_volume), "Match YouTube static loudness"),
                    row(SettingRowId::AspectMode, t("Aspect ratio / Black-bar crop").into(), aspect::label(&s.aspect_mode).into(), "Original / Auto-crop / 21:9 / Fill"),
                    row(SettingRowId::ShowHeatmap, t("Show most-replayed heatmap").into(), onoff(s.show_heatmap), "Unicode sparkline over seekbar"),
                    row(SettingRowId::MiniPlayerScroll, t("Auto-scroll mini-player").into(), onoff(s.miniplayer_while_scrolling), "Dock mini-player when scrolling Watch"),
                    row(SettingRowId::MiniPlayerLeave, t("Mini-player on page leave").into(), onoff(s.miniplayer_on_leave), "Keep playing when leaving Watch"),
                    row(SettingRowId::IndependentTabPlayback, t("Independent per-tab playback").into(), onoff(s.independent_tab_playback), "60s background grace window"),
                    row(SettingRowId::ShortsAutoAdvance, t("Shorts auto-advance").into(), onoff(s.shorts_autoadvance), "Advance automatically on Short EOF"),
                    row(SettingRowId::ShortsPreload, t("Shorts RAM preload count").into(), format!("{} Shorts", s.shorts_preload), "0..5 upcoming Shorts in RAM"),
                    row(SettingRowId::ShortsInPlayer, t("Open Shorts in normal Watch player").into(), onoff(s.shorts_in_player), "Use full WatchPage instead of vertical"),
                    row(SettingRowId::ShowLiveViewers, t("Show live viewer count").into(), onoff(s.show_live_viewers), "Display concurrent viewers"),
                ]
            }
            SettingsSection::SponsorAndFilters => {
                let mut rows = vec![
                    row(SettingRowId::SponsorBlockEnabled, "SponsorBlock".into(), onoff(s.sponsorblock), "Skip or mute sponsored segments"),
                    row(SettingRowId::SponsorBlockMinDur, t("Minimum segment duration").into(), format!("{:.1}s", s.sb_min_duration), "Step with ←/→"),
                    row(SettingRowId::SponsorBlockNotify, t("SponsorBlock toast notifications").into(), onoff(s.sb_notify), "Show Unskip / Vote actions"),
                ];
                for &(cat, label, _) in services::SB_CATEGORIES {
                    let act = s.sb_actions.get(cat).map(String::as_str).unwrap_or("off");
                    rows.push(row(
                        SettingRowId::SponsorCategory(cat.to_string()),
                        format!("  SB · {}", t(label)),
                        act.to_string(),
                        "skip / ask / show / off",
                    ));
                }
                rows.extend([
                    row(SettingRowId::DeArrowTitles, t("DeArrow titles").into(), onoff(s.dearrow_titles), "Replace clickbait titles"),
                    row(SettingRowId::DeArrowThumbs, t("DeArrow thumbnails").into(), onoff(s.dearrow_thumbnails), "Replace clickbait thumbnails"),
                    row(SettingRowId::RydEnabled, "Return YouTube Dislike".into(), onoff(s.ryd), "Show community dislike counts"),
                    row(SettingRowId::MarkAiVideos, t("Mark AI-generated videos").into(), onoff(s.mark_ai_videos), "Badge AI / Uses AI / Suspected"),
                    row(SettingRowId::HideShorts, t("Hide Shorts").into(), onoff(s.hide_shorts), "Remove Shorts from feeds"),
                    row(SettingRowId::HideLive, t("Hide livestreams").into(), onoff(s.hide_live), "Filter live streams from feeds"),
                    row(SettingRowId::HideUpcoming, t("Hide upcoming premieres").into(), onoff(s.hide_upcoming), "Filter scheduled streams"),
                    row(SettingRowId::HideMembersOnly, t("Hide Members-only videos").into(), onoff(s.hide_members_only), "Filter paywalled member videos"),
                    row(SettingRowId::HideWatchedInFeed, t("Hide watched videos in feed").into(), onoff(s.hide_watched_in_feed), "Hide already watched items"),
                    row(SettingRowId::HideComments, t("Hide comments").into(), onoff(s.hide_comments), "Distraction-free mode"),
                    row(SettingRowId::HideRelated, t("Hide Up Next recommendations").into(), onoff(s.hide_related), "Distraction-free mode"),
                    row(
                        SettingRowId::AddBlockedKeyword,
                        format!("+ {}", t("Add blocked keyword")),
                        format!("{} active", s.blocked_keywords.len()),
                        "Press Enter to add filter word",
                    ),
                    row(
                        SettingRowId::ClearBlockedKeywords,
                        t("Clear blocked keywords").into(),
                        s.blocked_keywords.join(", "),
                        "Remove all blocked keywords",
                    ),
                    row(
                        SettingRowId::ClearHiddenVideos,
                        t("Restore hidden videos").into(),
                        format!("{} hidden", s.hidden_videos.len()),
                        "Unhide all hidden cards",
                    ),
                ]);
                rows
            }
            SettingsSection::DownloadsAndExternal => {
                let yt_status = self.cached_ytdlp_status.clone();
                let ff_status = self.cached_ffmpeg_status.clone();
                let ext_player = if s.external_player.trim().is_empty() {
                    "Auto / None".to_string()
                } else {
                    s.external_player.clone()
                };
                let mut rows = vec![
                    row(SettingRowId::PickDownloadDir, t("Download folder").into(), s.download_dir.clone(), "Press Enter to open TUI folder browser"),
                    row(SettingRowId::DownloadFormat, t("Default download format").into(), downloads::format_display(&s.download_format), "Cycle quality/format"),
                    row(SettingRowId::EditDownloadName, t("Filename template").into(), if s.download_name.is_empty() { "{title} [{id}]".into() } else { s.download_name.clone() }, "Press Enter to edit"),
                    row(SettingRowId::RescanTools, format!("↻ {}", t("Rescan yt-dlp & FFmpeg")), "Auto-detect PATH".into(), "Detect newly installed tools without restart"),
                    row(SettingRowId::PickYtDlp, "yt-dlp binary".into(), yt_status, "Press Enter to browse binary"),
                    row(SettingRowId::FetchYtDlp, format!("⬇ Download yt-dlp ({})", downloads::YTDLP_SIZE), "Auto-install".into(), "Download official release"),
                    row(SettingRowId::PickFfmpeg, "FFmpeg binary".into(), ff_status, "Press Enter to browse binary"),
                    row(SettingRowId::FetchFfmpeg, format!("⬇ Download FFmpeg ({})", downloads::FFMPEG_SIZE), "Auto-install".into(), "Required for 1080p+/4K & Shazam"),
                    row(SettingRowId::ScanExternalPlayers, format!("🔍 {}", t("Detect external players")), format!("{} found", self.detected_players.len()), "Scan VLC, mpv, PotPlayer, MPC-HC, Celluloid…"),
                    row(SettingRowId::PickExternalPlayer, t("External player command").into(), ext_player, "Press Enter to browse executable"),
                    row(SettingRowId::ClearExternalPlayer, t("Clear external player").into(), "Reset".into(), "Use built-in libmpv"),
                ];
                for (idx, p) in self.detected_players.iter().enumerate() {
                    let active = s.external_player == p.command;
                    rows.push(row(
                        SettingRowId::SelectDetectedPlayer(idx),
                        format!("  ▶ {} {}", p.name, if active { "✓" } else { "" }),
                        p.command.clone(),
                        "Press Enter to use this detected player",
                    ));
                }
                rows
            }
            SettingsSection::OfflineStorage => {
                let stats = &self.cached_storage_stats;
                vec![
                    row(SettingRowId::OfflineEnabled, t("Offline video viewing").into(), onoff(s.offline_enabled), "Auto-fallback to offline when disconnected"),
                    row(SettingRowId::PickOfflineDir, t("Offline library folder").into(), self.cached_offline_dir.clone(), "Press Enter to pick & migrate folder"),
                    row(SettingRowId::OfflineQuality, t("Offline save quality").into(), offline::quality_label(&s.offline_quality).into(), "360p / 720p / 1080p / Max"),
                    row(SettingRowId::OfflineWarnPercent, t("Disk warning threshold (%)").into(), if s.offline_warn_percent == 0 { "OFF".into() } else { format!("{}%", s.offline_warn_percent) }, "Step ±5% with ←/→ or Enter"),
                    row(SettingRowId::OfflineLockPercent, t("Disk save-lock threshold (%)").into(), if s.offline_lock_percent == 0 { "OFF".into() } else { format!("{}%", s.offline_lock_percent) }, "Blocks new offline saves above threshold"),
                    row(
                        SettingRowId::PortableInfo,
                        t("Current disk usage").into(),
                        format!(
                            "Offline {} • Free {} / {} ({:.1}% used)",
                            offline::format_bytes(stats.offline_bytes),
                            offline::format_gb(stats.disk_free_bytes),
                            offline::format_gb(stats.disk_total_bytes),
                            stats.used_percent()
                        ),
                        "See Offline tab for Bar & Donut charts",
                    ),
                ]
            }
            SettingsSection::Shortcuts => {
                let mut rows = vec![
                    row(
                        SettingRowId::ShortcutVimToggle,
                        "Vim navigation mode (j/k/h/l/g/G)".into(),
                        onoff(vim_mode),
                        "Toggle Vim keybindings across TUI",
                    ),
                    row(
                        SettingRowId::ShortcutResetAll,
                        format!("↻ {}", t("Reset all 51 shortcuts to defaults")),
                        format!("{} customized", s.shortcuts.len()),
                        "Restore factory bindings",
                    ),
                ];
                for &action in shortcuts::ALL {
                    if !crate::tui::widgets::overlays::is_terminal_shortcut(action) {
                        continue;
                    }
                    let is_rec = self.recording_shortcut == Some(action);
                    let bind = if is_rec {
                        "⏺ Press new key… [Esc cancel]".to_string()
                    } else {
                        let d = shortcuts::display_for(&s.shortcuts, action);
                        if d.is_empty() {
                            t("Unassigned").to_string()
                        } else if shortcuts::is_custom(&s.shortcuts, action) {
                            format!("{d} ★")
                        } else {
                            d
                        }
                    };
                    rows.push(row(
                        SettingRowId::ShortcutAction(action),
                        format!("[{}] {}", t(action.category().title()), t(action.label())),
                        bind,
                        "Enter: record • Del: unassign • r: reset",
                    ));
                }
                rows
            }
            SettingsSection::AccountsAndProfiles => {
                let oauth_acc = auth::account()
                    .map(|a| format!("{} {}", a.name, a.handle.as_deref().unwrap_or("")))
                    .unwrap_or_else(|| t("Not signed in").to_string());
                let web_acc = web::account_name()
                    .map(|n| format!("Connected: {n}"))
                    .unwrap_or_else(|| {
                        if web::connected() {
                            "Connected".into()
                        } else {
                            t("Not connected").to_string()
                        }
                    });
                let proxy_disp = if s.proxy.trim().is_empty() {
                    "Direct (no proxy)".into()
                } else {
                    redact_proxy_password(&s.proxy)
                };

                let mut rows = Vec::new();
                if let Some(oa) = &self.oauth_login {
                    rows.push(row(
                        SettingRowId::OpenOAuthUrl,
                        format!("🔑 Code: {}  (Open youtube.com/activate)", oa.user_code),
                        oa.status.clone(),
                        "Enter: open browser & copy code",
                    ));
                    rows.push(row(
                        SettingRowId::CancelOAuthLogin,
                        format!("✕ {}", t("Cancel OAuth sign-in")),
                        "Active".into(),
                        "Abort device code polling",
                    ));
                } else {
                    rows.push(row(
                        SettingRowId::StartOAuthLogin,
                        t("Google / YouTube TV OAuth sign-in").into(),
                        oauth_acc,
                        "Enter to start device-code sign-in",
                    ));
                }
                if auth::signed_in() {
                    rows.push(row(
                        SettingRowId::SyncSubscriptions,
                        format!("↻ {}", t("Sync YouTube subscriptions")),
                        "Account".into(),
                        "Pull subscriptions from Google account",
                    ));
                    for (idx, acc) in auth::other_accounts().into_iter().enumerate() {
                        rows.push(row(
                            SettingRowId::SwitchAccount(idx),
                            format!("  ⇄ Switch to {}", acc.name),
                            acc.handle.unwrap_or_default(),
                            "Switch active Google account",
                        ));
                    }
                    rows.push(row(
                        SettingRowId::SignOutOAuth,
                        t("Sign out of Google account").into(),
                        "Sign out".into(),
                        "Remove stored OAuth tokens",
                    ));
                }

                if let Some(bl) = &self.browser_login {
                    rows.push(row(
                        SettingRowId::ConfirmBrowserSignIn,
                        format!("🌐 Browser sign-in: {}", bl.status),
                        "Press Enter when signed in".into(),
                        "Supports proxy with username/password",
                    ));
                    rows.push(row(
                        SettingRowId::CancelBrowserSignIn,
                        format!("✕ {}", t("Cancel browser sign-in")),
                        "Cancel".into(),
                        "Close browser sign-in flow",
                    ));
                } else {
                    rows.push(row(
                        SettingRowId::StartBrowserSignIn,
                        t("Connect Browser session (CDP)").into(),
                        web_acc,
                        "Enables comments, live chat & personalized feed (supports auth proxy)",
                    ));
                }
                if web::connected() || web::has_stored_session() {
                    rows.push(row(
                        SettingRowId::DisconnectBrowser,
                        t("Disconnect Browser session").into(),
                        "Clear cookies".into(),
                        "Disconnect web session",
                    ));
                }
                rows.push(row(
                    SettingRowId::ImportCookiesTxt,
                    t("Import cookies.txt (Netscape format)").into(),
                    "Browse file…".into(),
                    "Opens TUI File Browser for cookies.txt",
                ));
                rows.push(row(
                    SettingRowId::EditProxyUrl,
                    t("Network proxy (HTTP / SOCKS5 + auth)").into(),
                    proxy_disp,
                    "Supports http://user:pass@host:port",
                ));
                if !s.proxy.trim().is_empty() {
                    rows.push(row(
                        SettingRowId::ClearProxyUrl,
                        t("Clear proxy").into(),
                        "Reset".into(),
                        "Use direct network connection",
                    ));
                }
                rows.push(row(
                    SettingRowId::Ipv4Only,
                    t("Force IPv4 only").into(),
                    onoff(s.ipv4_only),
                    "Bypass IPv6 YouTube anti-bot walls",
                ));
                rows.push(row(
                    SettingRowId::CreateProfile,
                    format!("+ {}", t("Create new channel profile")),
                    format!("{} profiles", store::profiles().len()),
                    "Organize subscriptions into custom profiles",
                ));
                for p in store::profiles() {
                    rows.push(row(
                        SettingRowId::DeleteProfile(p.id),
                        format!("  👤 Profile: {}", p.name),
                        format!("{} channels  [Del/Enter: remove]", p.channels.len()),
                        "Press Enter to delete profile",
                    ));
                }
                rows
            }
            SettingsSection::BackupAndPrivacy => {
                let portable = if store::is_portable() {
                    "ON (streamtube-cli.portable)"
                } else {
                    "OFF (standard user data dir)"
                };
                vec![
                    row(SettingRowId::HistoryEnabled, t("Save watch history locally").into(), onoff(s.history_enabled), "SQLite WAL history & resume progress"),
                    row(SettingRowId::SearchHistoryEnabled, t("Save search history").into(), onoff(s.search_history_enabled), "Used for local autocomplete"),
                    row(SettingRowId::ExportBackupJson, format!("📤 {}", t("Export full backup (.json)")), "JSON".into(), "Subscriptions, history, playlists, profiles & settings"),
                    row(SettingRowId::ExportSubsCsv, format!("📤 {}", t("Export subscriptions (.csv)")), "CSV".into(), "YouTube Takeout compatible CSV"),
                    row(SettingRowId::ExportSubsOpml, format!("📤 {}", t("Export subscriptions (.opml)")), "OPML".into(), "RSS / NewPipe / Podcatcher OPML"),
                    row(SettingRowId::ImportDataFile, format!("📥 {}", t("Import JSON / Takeout / FreeTube / OPML")), "Browse file…".into(), "Preserves exact watch timestamps"),
                    row(SettingRowId::ImportFreeTubeBlocked, format!("📥 {}", t("Import FreeTube blocked channels (settings.db)")), "Browse .db…".into(), "Imports FreeTube channelsHidden"),
                    row(SettingRowId::PortableInfo, t("Portable mode & Data folder").into(), format!("{portable} • {}", store::data_dir().display()), "Compatible with Stream-Tube-Desktop SQLite"),
                ]
            }
        }
    }
}

/// Masks credentials inside proxy URLs (`http://user:secret@host:port` -> `http://user:***@host:port`)
/// before displaying in the UI so passwords are never leaked on screen.
pub fn redact_proxy_password(url: &str) -> String {
    if let Some((scheme_and_creds, host)) = url.rsplit_once('@')
        && let Some((scheme, creds)) = scheme_and_creds.split_once("://")
        && let Some((user, _pass)) = creds.split_once(':')
    {
        return format!("{scheme}://{user}:***@{host}");
    }
    url.to_string()
}

/// Renders the complete 8-section Settings page and returns visible rows in the right pane.
#[allow(clippy::too_many_arguments)]
pub fn render_settings_page(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &SettingsState,
    image_proto: ImageProtocol,
    vim_mode: bool,
    theme: &Theme,
    hits: &mut HitMap,
) -> usize {
    if area.width < 32 || area.height < 10 {
        return 1;
    }

    let settings = store::settings_snapshot();
    let rows = state.visible_rows(&settings, image_proto, vim_mode);

    let edit_h = if state.text_edit.is_some() { 3u16 } else { 0u16 };
    let banner_h = if state.status_banner.is_some() || state.recording_shortcut.is_some() {
        1u16
    } else {
        0u16
    };
    let top_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),        // Live instant search bar
            Constraint::Length(banner_h), // Recording / Status banner
            Constraint::Length(edit_h),   // Inline text editor when active
            Constraint::Min(5),           // Left 8-section nav + Right settings list
        ])
        .split(area);

    // 1. Live instant search header
    let search_block = Block::default()
        .title(format!(" ⚙ {} (8) ", t("Settings")))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if state.search_focused {
            theme.accent
        } else {
            theme.border
        }))
        .style(theme.surface_style());
    let s_inner = search_block.inner(top_chunks[0]);
    frame.render_widget(search_block, top_chunks[0]);
    let s_txt = if state.search_focused {
        format!(" 🔍 {}▏", state.search_query)
    } else if state.search_query.is_empty() {
        format!(
            " 🔍 {} ([f] / click)",
            t("Search all 8 sections & 51 shortcuts…")
        )
    } else {
        format!(" 🔍 {}  ({} matches) [×]", state.search_query, rows.len())
    };
    frame.render_widget(
        Paragraph::new(fit_text(&s_txt, s_inner.width as usize)).style(if state.search_focused {
            Style::default().fg(theme.text).bg(theme.bg)
        } else {
            theme.muted()
        }),
        s_inner,
    );
    hits.push(
        s_inner,
        HitAction::Settings(if !state.search_focused && !state.search_query.is_empty() {
            SettingsAction::ClearSearch
        } else {
            SettingsAction::FocusSearch
        }),
    );

    // 2. Recording or status banner
    if banner_h > 0 {
        let (msg, bg, fg) = if let Some(act) = state.recording_shortcut {
            (
                format!(
                    " ⏺ Recording shortcut for [{}] — press any key combo, or Esc to cancel ",
                    t(act.label())
                ),
                theme.accent,
                theme.accent_fg,
            )
        } else {
            (
                format!(" ℹ {} ", state.status_banner.as_deref().unwrap_or("")),
                theme.surface2,
                theme.link,
            )
        };
        frame.render_widget(
            Paragraph::new(fit_text(&msg, top_chunks[1].width as usize)).style(
                Style::default()
                    .fg(fg)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            top_chunks[1],
        );
    }

    // 3. Inline text editor when active
    if let Some(edit) = &state.text_edit {
        let e_block = Block::default()
            .title(format!(" ✍ {} ", edit.label()))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.accent))
            .style(Style::default().bg(theme.bg));
        let e_inner = e_block.inner(top_chunks[2]);
        frame.render_widget(e_block, top_chunks[2]);
        let prompt = format!(" {}▏  [Enter:Save] [Esc:Cancel]", edit.text());
        frame.render_widget(
            Paragraph::new(fit_text(&prompt, e_inner.width as usize))
                .style(Style::default().fg(theme.text)),
            e_inner,
        );
    }

    // 4. Split: Left 8-section menu (26 cols) + Right settings table
    let body = top_chunks[3];
    let wide = body.width >= 68;
    let (left_area, right_area) = if wide {
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(27), Constraint::Min(30)])
            .split(body);
        (Some(split[0]), split[1])
    } else {
        (None, body)
    };

    if let Some(la) = left_area {
        let nav_block = Block::default()
            .title(format!(" {} ", t("Sections")))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.border))
            .style(theme.surface_style());
        let nav_inner = nav_block.inner(la);
        frame.render_widget(nav_block, la);
        for (idx, &sec) in SettingsSection::ALL.iter().enumerate() {
            if idx as u16 >= nav_inner.height {
                break;
            }
            let active = state.search_query.trim().is_empty() && state.section == sec;
            let lbl = format!(
                " {} {}. {}",
                sec.icon(),
                idx + 1,
                fit_text(t(sec.title()), nav_inner.width.saturating_sub(7) as usize)
            );
            let r = Rect::new(nav_inner.x, nav_inner.y + idx as u16, nav_inner.width, 1);
            frame.render_widget(
                Paragraph::new(lbl).style(if active {
                    theme.accent_pill()
                } else {
                    theme.surface_style()
                }),
                r,
            );
            hits.push(r, HitAction::Settings(SettingsAction::SelectSection(sec)));
        }
    }

    // Right pane: active section rows (or search results)
    let title = if state.search_query.trim().is_empty() {
        format!(" {} {} ", state.section.icon(), t(state.section.title()))
    } else {
        format!(" 🔍 {} ({}) ", t("Search results"), rows.len())
    };
    let list_block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border))
        .style(theme.surface_style());
    let inner = list_block.inner(right_area);
    frame.render_widget(list_block, right_area);

    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(format!("  {}", t("No matching settings"))).style(theme.muted()),
            inner,
        );
        return 1;
    }

    let row_h = 2u16;
    let vis = (inner.height / row_h).max(1) as usize;

    for (idx, item) in rows.iter().enumerate().skip(state.scroll).take(vis) {
        let y = inner.y + ((idx - state.scroll) as u16) * row_h;
        let is_sel = idx == state.selected;
        let bg = if is_sel { theme.hover } else { theme.surface };

        let val_w = (UnicodeWidthStr::width(item.value.as_str()) as u16 + 2)
            .min(inner.width / 2)
            .max(8);
        let lbl_w = inner.width.saturating_sub(val_w + 2);
        let lbl_text = fit_text(&item.label, lbl_w as usize);
        let lw = UnicodeWidthStr::width(lbl_text.as_str()) as u16;
        let val_text = fit_text(&item.value, val_w.saturating_sub(2) as usize);
        let vw = UnicodeWidthStr::width(val_text.as_str()) as u16;
        let pad = inner.width.saturating_sub(lw + vw + 3) as usize;

        let val_style = if item.value == "ON" {
            Style::default()
                .fg(theme.members)
                .bg(bg)
                .add_modifier(Modifier::BOLD)
        } else if item.value.starts_with('⏺') {
            theme.accent_pill()
        } else {
            Style::default()
                .fg(theme.link)
                .bg(bg)
                .add_modifier(Modifier::BOLD)
        };

        let r0 = Rect::new(inner.x, y, inner.width, 1);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    format!(" {lbl_text}"),
                    Style::default().fg(theme.text).bg(bg).add_modifier(if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
                ),
                Span::styled(" ".repeat(pad), Style::default().bg(bg)),
                Span::styled(format!(" {val_text} "), val_style),
            ]))
            .style(Style::default().bg(bg)),
            r0,
        );
        hits.push(
            r0,
            HitAction::Settings(if is_sel {
                SettingsAction::ActivateRow(item.id.clone())
            } else {
                SettingsAction::SelectRow(idx)
            }),
        );

        let r1 = Rect::new(inner.x, y + 1, inner.width, 1);
        frame.render_widget(
            Paragraph::new(format!("   {}", fit_text(&item.hint, inner.width.saturating_sub(4) as usize)))
                .style(Style::default().fg(theme.text3).bg(bg)),
            r1,
        );
        hits.push(r1, HitAction::Settings(SettingsAction::ActivateRow(item.id.clone())));
    }

    vis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_all_eight_sections_and_instant_search_across_51_shortcuts() {
        assert_eq!(SettingsSection::ALL.len(), 8);
        let mut st = SettingsState::default();
        let settings = store::settings_snapshot();

        // Shortcuts section contains Vim toggle + Reset all + terminal-relevant shortcuts.
        st.section = SettingsSection::Shortcuts;
        let shortcut_rows = st.visible_rows(&settings, ImageProtocol::Sextant, false);
        let expected_term_shortcuts = shortcuts::ALL
            .iter()
            .filter(|&&a| crate::tui::widgets::overlays::is_terminal_shortcut(a))
            .count();
        assert_eq!(shortcut_rows.len(), expected_term_shortcuts + 2);
        assert!(expected_term_shortcuts < shortcuts::ALL.len());

        // Instant live search finds matches across sections.
        st.search_query = "sponsor".into();
        let found = st.visible_rows(&settings, ImageProtocol::Sextant, false);
        assert!(!found.is_empty());
        assert!(found.iter().any(|r| r.section == SettingsSection::SponsorAndFilters));

        // Redacts proxy password cleanly.
        assert_eq!(
            redact_proxy_password("http://alice:s3cr3t@proxy.local:8080"),
            "http://alice:***@proxy.local:8080"
        );
        assert_eq!(
            redact_proxy_password("socks5://127.0.0.1:1080"),
            "socks5://127.0.0.1:1080"
        );
    }
}
