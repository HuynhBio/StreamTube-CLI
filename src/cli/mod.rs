//! Command-line interface (`clap` v4) for `streamtube-cli` / `stube`.
pub mod commands;
pub mod output;
pub mod player;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;
use std::path::PathBuf;

/// StreamTube-CLI (`stube`) — Fast, full-featured YouTube TUI & CLI client in Rust.
#[derive(Parser, Debug)]
#[command(
    name = "stube",
    bin_name = "stube",
    version = crate::APP_VERSION,
    about = "StreamTube-CLI (stube) — Full-featured YouTube TUI & CLI client",
    long_about = "StreamTube-CLI (stube) brings Stream-Tube-Desktop's full YouTube engine into your terminal:\n\
                  search, watch, listen (audio-only), shorts, subscriptions, downloads, offline library,\n\
                  SponsorBlock, DeArrow, RYD, live bilingual subtitle translation, Shazam v2 music ID, and LAN Cast.",
    subcommand_negates_reqs = true
)]
pub struct Cli {
    /// Emit machine-readable JSON output (ideal for jq / fzf / shell scripts)
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable ANSI colors in terminal output
    #[arg(long, global = true, env = "NO_COLOR")]
    pub no_color: bool,

    /// Run in temporary in-memory Incognito mode (no history writes, masks account)
    #[arg(long, global = true)]
    pub incognito: bool,

    /// Stream audio over a loopback HTTP bridge (default port 9876) for remote SSH sessions.
    /// Forward with `ssh -L 9876:127.0.0.1:9876 user@host`, then run `stube audio-recv` locally.
    #[arg(
        long,
        global = true,
        value_name = "PORT",
        num_args = 0..=1,
        default_missing_value = "9876",
        env = "STREAMTUBE_SSH_AUDIO"
    )]
    pub ssh_audio: Option<u16>,

    /// Direct YouTube URL, video ID, channel URL, or playlist URL to open immediately
    #[arg(value_name = "URL_OR_ID")]
    pub target: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    /// Rejects ambiguous invocations that supply both a positional `URL_OR_ID` and a subcommand.
    pub fn validate(&self) -> Result<(), String> {
        if let (Some(target), Some(_)) = (&self.target, &self.command) {
            return Err(format!(
                "cannot combine positional target '{target}' with a subcommand; pass the target to the subcommand instead (e.g. `stube watch {target}`)"
            ));
        }
        Ok(())
    }
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Search YouTube videos, channels, and playlists
    #[command(visible_alias = "s")]
    Search(SearchArgs),

    /// Inspect video metadata, formats, captions, SponsorBlock, RYD, and DeArrow
    Info(InfoArgs),

    /// Play a video, livestream, or playlist directly
    #[command(visible_alias = "w", visible_alias = "play")]
    Watch(WatchArgs),

    /// Play audio-only (Music / Podcast mode, vid=no) from a URL, ID, or search query
    #[command(visible_alias = "l", visible_alias = "music")]
    Listen(ListenArgs),

    /// Browse or play YouTube Shorts feed
    Shorts(ShortsArgs),

    /// View subscription feed, live channels, upcoming premieres, inactive or dead channels
    #[command(visible_alias = "sub", visible_alias = "subscriptions")]
    Subs(SubsArgs),

    /// Inspect a YouTube channel (videos, shorts, live, playlists, or in-channel search)
    #[command(visible_alias = "ch")]
    Channel(ChannelArgs),

    /// Inspect or play an online YouTube playlist or local saved playlist
    #[command(visible_alias = "pl")]
    Playlist(PlaylistArgs),

    /// Download video, audio, or transcript/subtitles (.txt / .srt / .vtt)
    #[command(visible_alias = "download")]
    Dl(DownloadArgs),

    /// Manage and play your dedicated Offline video library
    Offline(OfflineArgs),

    /// Identify songs in a video (YouTube Content ID + pure-Rust Shazam v2 audio fingerprint)
    #[command(name = "music-id", visible_alias = "shazam")]
    MusicId(MusicIdArgs),

    /// Translate text via Google Translate or Bing Translator (supports stdin piping)
    #[command(visible_alias = "tr")]
    Translate(TranslateArgs),

    /// Start a private LAN Cast receiver and print a scannable Unicode QR code
    Cast(CastArgs),

    /// Receive & play live audio from a remote `stube --ssh-audio` session (via `ssh -L`)
    #[command(name = "audio-recv", visible_alias = "recv")]
    AudioRecv(AudioRecvArgs),

    /// Manage YouTube account login, browser cookies session, and channel profiles
    Auth(AuthArgs),

    /// Import subscriptions, history, playlists, or FreeTube blocked channels
    Import(ImportArgs),

    /// Export full backup JSON or subscriptions (JSON / CSV / OPML)
    Export(ExportArgs),

    /// View or modify StreamTube settings and inspect storage paths
    Config(ConfigArgs),

    /// Generate shell completion scripts (powershell, bash, zsh, fish, elvish)
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SearchSort {
    Relevance,
    Rating,
    Date,
    Views,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SearchDate {
    Any,
    Hour,
    Today,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SearchKind {
    Any,
    Video,
    Channel,
    Playlist,
    Movie,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SearchDuration {
    Any,
    Short,
    Medium,
    Long,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Search keywords
    #[arg(required = true, num_args = 1..)]
    pub query: Vec<String>,

    /// Sort order
    #[arg(long, value_enum, default_value_t = SearchSort::Relevance)]
    pub sort: SearchSort,

    /// Upload date filter
    #[arg(long, value_enum, default_value_t = SearchDate::Any)]
    pub date: SearchDate,

    /// Result type filter
    #[arg(long, value_enum, default_value_t = SearchKind::Any)]
    pub kind: SearchKind,

    /// Video duration filter
    #[arg(long, value_enum, default_value_t = SearchDuration::Any)]
    pub duration: SearchDuration,

    /// Only HD videos
    #[arg(long)]
    pub hd: bool,

    /// Only videos with subtitles/CC
    #[arg(long)]
    pub subtitles: bool,

    /// Only Creative Commons videos
    #[arg(long)]
    pub cc: bool,

    /// Only active live streams
    #[arg(long)]
    pub live: bool,

    /// Only 4K videos
    #[arg(long = "4k")]
    pub four_k: bool,

    /// Only HDR videos
    #[arg(long)]
    pub hdr: bool,

    /// Maximum number of results to display
    #[arg(short = 'n', long, default_value_t = 20)]
    pub limit: usize,

    /// Immediately play the first matching video
    #[arg(long, conflicts_with = "listen")]
    pub play: bool,

    /// Immediately listen (audio-only) to the first matching video
    #[arg(long)]
    pub listen: bool,
}

#[derive(Args, Debug)]
pub struct InfoArgs {
    /// YouTube video URL or 11-character video ID
    pub target: String,
}

#[derive(Args, Debug)]
pub struct WatchArgs {
    /// YouTube video/playlist URL, video ID, or local media file path
    pub target: String,

    /// Preferred max video height (e.g. 2160, 1440, 1080, 720, 480, 360)
    #[arg(short = 'q', long)]
    pub quality: Option<u32>,

    /// Render video inline in terminal (ASCII/half-block preview)
    #[arg(long, conflicts_with_all = ["window", "pip", "external", "audio_only"])]
    pub inline: bool,

    /// Open native GPU libmpv video window (default)
    #[arg(long, conflicts_with_all = ["inline", "pip", "external", "audio_only"])]
    pub window: bool,

    /// Open borderless always-on-top Picture-in-Picture corner window
    #[arg(long, conflicts_with_all = ["inline", "window", "external", "audio_only"])]
    pub pip: bool,

    /// Launch in system external player (VLC, mpv, PotPlayer, etc.)
    #[arg(long, conflicts_with_all = ["inline", "window", "pip", "audio_only"])]
    pub external: bool,

    /// Audio-only mode (vid=no)
    #[arg(short = 'a', long)]
    pub audio_only: bool,

    /// Enable subtitles in a specific language (e.g. vi, en, original)
    #[arg(long)]
    pub sub: Option<String>,

    /// Enable live bilingual subtitle translation
    #[arg(long)]
    pub sub_translate: bool,

    /// Target language for subtitle translation (defaults to Settings)
    #[arg(long)]
    pub sub_target: Option<String>,

    /// Start playback at timestamp (seconds or MM:SS / HH:MM:SS)
    #[arg(long)]
    pub start: Option<String>,

    /// Playback speed multiplier (e.g. 1.25, 1.5, 2.0)
    #[arg(long)]
    pub speed: Option<f64>,

    /// Audio equalizer preset (flat, bass, voice, treble, warm)
    #[arg(long)]
    pub eq: Option<String>,

    /// Disable SponsorBlock auto-skipping for this session
    #[arg(long)]
    pub no_sponsorblock: bool,

    /// Loop playback
    #[arg(long)]
    pub r#loop: bool,

    /// Prefer or require local offline copy
    #[arg(long)]
    pub offline: bool,
}

#[derive(Args, Debug)]
pub struct ListenArgs {
    /// YouTube URL, video ID, or search keywords (auto-plays top result)
    #[arg(required = true, num_args = 1..)]
    pub target: Vec<String>,

    /// Start playback at timestamp (seconds or MM:SS / HH:MM:SS)
    #[arg(long)]
    pub start: Option<String>,

    /// Playback speed multiplier
    #[arg(long)]
    pub speed: Option<f64>,

    /// Audio equalizer preset (flat, bass, voice, treble, warm)
    #[arg(long)]
    pub eq: Option<String>,

    /// Enable subtitles/lyrics in a specific language
    #[arg(long)]
    pub sub: Option<String>,

    /// Enable live bilingual subtitle translation
    #[arg(long)]
    pub sub_translate: bool,

    /// Disable SponsorBlock auto-skipping
    #[arg(long)]
    pub no_sponsorblock: bool,

    /// Loop audio playback
    #[arg(long)]
    pub r#loop: bool,
}

#[derive(Args, Debug)]
pub struct ShortsArgs {
    /// Optional seed Short video ID or URL
    pub target: Option<String>,

    /// Load Shorts from a specific channel (UC..., @handle, or URL)
    #[arg(long)]
    pub channel: Option<String>,

    /// Maximum number of Shorts to list (when using --json or --list)
    #[arg(short = 'n', long, default_value_t = 15)]
    pub limit: usize,

    /// List Shorts without launching playback
    #[arg(long)]
    pub list: bool,

    /// Play audio-only
    #[arg(short = 'a', long)]
    pub audio_only: bool,
}

#[derive(Args, Debug)]
pub struct SubsArgs {
    /// Show currently live channels & active streams
    #[arg(long)]
    pub live: bool,

    /// Show upcoming premieres and scheduled livestreams
    #[arg(long)]
    pub upcoming: bool,

    /// Show channels with unread new uploads
    #[arg(long)]
    pub new: bool,

    /// Show channels inactive for at least N days (default 180)
    #[arg(long, num_args = 0..=1, default_missing_value = "180")]
    pub inactive: Option<u64>,

    /// Show deleted / terminated dead channels
    #[arg(long)]
    pub dead: bool,

    /// List subscribed channels instead of recent feed videos
    #[arg(long)]
    pub channels: bool,

    /// Refresh subscription feeds & probe live tabs before displaying
    #[arg(short = 'r', long)]
    pub refresh: bool,

    /// Scan all subscribed channels to detect inactive & dead channels
    #[arg(long)]
    pub scan: bool,

    /// Maximum number of entries to display
    #[arg(short = 'n', long, default_value_t = 30)]
    pub limit: usize,

    #[command(subcommand)]
    pub action: Option<SubsAction>,
}

#[derive(Subcommand, Debug)]
pub enum SubsAction {
    /// Subscribe to a channel (UC..., @handle, or URL)
    Add { target: String },
    /// Unsubscribe from a channel (UC...)
    Remove { channel_id: String },
    /// Unsubscribe from all detected dead/deleted channels
    PruneDead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ChannelTabArg {
    Videos,
    Shorts,
    Live,
    Playlists,
    Featured,
}

#[derive(Args, Debug)]
pub struct ChannelArgs {
    /// Channel ID (UC...), @handle, URL, or display name
    pub target: String,

    /// Channel tab to inspect
    #[arg(long, value_enum, default_value_t = ChannelTabArg::Videos)]
    pub tab: ChannelTabArg,

    /// Search within this channel
    #[arg(long)]
    pub search: Option<String>,

    /// Maximum number of items to show
    #[arg(short = 'n', long, default_value_t = 25)]
    pub limit: usize,
}

#[derive(Args, Debug)]
pub struct PlaylistArgs {
    /// Playlist ID/URL, local playlist ID/name, or omit with --local to list local playlists
    pub target: Option<String>,

    /// Inspect local saved playlists (Watch later, Favorites, custom playlists)
    #[arg(long)]
    pub local: bool,

    /// Play playlist as a video queue
    #[arg(long, conflicts_with = "listen")]
    pub play: bool,

    /// Play playlist as an audio-only queue
    #[arg(long)]
    pub listen: bool,

    /// Shuffle queue order when playing
    #[arg(long)]
    pub shuffle: bool,

    /// Maximum number of items to display
    #[arg(short = 'n', long, default_value_t = 50)]
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum TranscriptFormat {
    Txt,
    Srt,
    Vtt,
}

#[derive(Args, Debug)]
pub struct DownloadArgs {
    /// YouTube video URL or video ID
    pub target: String,

    /// Download format (1080, 720, 480, best, mp4, mp4-720, mp4-480, mp4-360, audio, single)
    #[arg(short = 'f', long)]
    pub format: Option<String>,

    /// Audio-only shortcut (equivalent to --format audio)
    #[arg(short = 'a', long)]
    pub audio_only: bool,

    /// Max audio bitrate in kbps (0 = best, 160, 128, 64)
    #[arg(long, default_value_t = 0)]
    pub audio_kbps: u32,

    /// Audio track language codes (comma-separated, e.g. vi,en)
    #[arg(long, value_delimiter = ',')]
    pub audio_langs: Vec<String>,

    /// Export transcript/subtitles instead of media (txt, srt, vtt)
    #[arg(long, alias = "subs", value_enum)]
    pub transcript: Option<TranscriptFormat>,

    /// Caption language code for --transcript (e.g. vi, en, original)
    #[arg(long, default_value = "original")]
    pub lang: String,

    /// Output directory override
    #[arg(short = 'o', long)]
    pub dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct OfflineArgs {
    #[command(subcommand)]
    pub action: Option<OfflineAction>,
}

#[derive(Subcommand, Debug)]
pub enum OfflineAction {
    /// List saved offline videos
    List,
    /// Save a video into the offline library (caches video + thumbnail)
    Save {
        /// YouTube URL or video ID
        target: String,
        /// Quality preset override (low, medium, high, max)
        #[arg(short = 'q', long)]
        quality: Option<String>,
    },
    /// Play a saved offline video without internet
    Play {
        /// Video ID
        id: String,
        /// Audio-only playback
        #[arg(short = 'a', long)]
        audio_only: bool,
    },
    /// Show offline storage usage and drive capacity thresholds
    Status,
    /// Delete a specific saved offline video by video ID
    Delete { id: String },
    /// Clean failed/cancelled entries (or pass --all to delete all offline videos)
    Clean {
        #[arg(long)]
        all: bool,
    },
}

#[derive(Args, Debug)]
pub struct MusicIdArgs {
    /// YouTube video URL or video ID
    pub target: String,

    /// Timestamp in the video to listen with Shazam v2 (e.g. 01:25 or 85)
    #[arg(long)]
    pub at: Option<String>,

    /// Force Shazam v2 audio fingerprinting even if Content ID tracks exist
    #[arg(long)]
    pub shazam_only: bool,
}

#[derive(Args, Debug)]
pub struct TranslateArgs {
    /// Text to translate (if omitted, reads from stdin pipe)
    #[arg(num_args = 0..)]
    pub text: Vec<String>,

    /// Source language code ("auto" for auto-detect)
    #[arg(long, default_value = "auto")]
    pub from: String,

    /// Target language code (e.g. vi, en, ja; defaults to Settings)
    #[arg(long)]
    pub to: Option<String>,

    /// Translation engine (google or bing)
    #[arg(long)]
    pub engine: Option<String>,
}

#[derive(Args, Debug)]
pub struct CastArgs {
    /// Optional YouTube URL or video ID to also render as a direct QR code
    pub target: Option<String>,

    /// Explicit private LAN IPv4 address to bind (auto-selects first private NIC if omitted)
    #[arg(long)]
    pub ip: Option<String>,

    /// Print URL & QR code once and exit immediately without waiting for cast links
    #[arg(long)]
    pub no_wait: bool,
}

#[derive(Args, Debug)]
pub struct AudioRecvArgs {
    /// Custom stream URL (defaults to http://127.0.0.1:<port>/stream.wav)
    pub url: Option<String>,

    /// Local forwarded TCP port matching `ssh -L <port>:127.0.0.1:<port>`
    #[arg(short = 'p', long, default_value_t = crate::core::ssh_audio::DEFAULT_PORT)]
    pub port: u16,

    /// Initial playback volume (0..150)
    #[arg(short = 'v', long, default_value_t = 100)]
    pub volume: u32,
}

#[derive(Args, Debug)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub action: Option<AuthAction>,
}

#[derive(Subcommand, Debug)]
pub enum AuthAction {
    /// Sign in with YouTube TV OAuth device code
    Login {
        /// Do not auto-open the activation URL in the system browser
        #[arg(long)]
        no_browser: bool,
    },
    /// Connect YouTube website browser cookies via local browser sign-in
    Browser,
    /// Import Netscape cookies.txt file for browser session
    Cookies { path: PathBuf },
    /// Sign out of TV account and/or browser session
    Logout {
        /// Disconnect browser session only
        #[arg(long)]
        browser: bool,
        /// Sign out of both TV account and browser session
        #[arg(long)]
        all: bool,
    },
    /// Show current account, browser session, and profiles status
    Status,
    /// Manage channel profiles
    Profile {
        #[command(subcommand)]
        action: Option<ProfileAction>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ProfileAction {
    List,
    Create {
        name: String,
        #[arg(long, default_value = "3ea6ff")]
        color: String,
    },
    Delete { id: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ImportFormat {
    Auto,
    Backup,
    Takeout,
    Freetube,
    FreetubeBlocked,
}

#[derive(Args, Debug)]
pub struct ImportArgs {
    /// Path to backup JSON, Takeout CSV/JSON, NewPipe JSON, OPML, or FreeTube .db
    pub path: PathBuf,

    /// Input format hint
    #[arg(long, value_enum, default_value_t = ImportFormat::Auto)]
    pub format: ImportFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ExportKind {
    Backup,
    Subscriptions,
}

#[derive(Args, Debug)]
pub struct ExportArgs {
    /// Output file path (.json, .csv, .opml, .xml)
    pub path: PathBuf,

    /// What to export (auto-infers subscriptions for .csv/.opml/.xml)
    #[arg(long, value_enum)]
    pub kind: Option<ExportKind>,
}

#[derive(Args, Debug)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: Option<ConfigAction>,
}

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    /// Show all settings
    Show,
    /// Read a single setting by key name (e.g. default_quality, app_language)
    Get { key: String },
    /// Set a setting value (e.g. `stube config set default_quality 1080`)
    Set { key: String, value: String },
    /// Show data directory, SQLite database, settings.json, offline dir, and portable status
    Path,
    /// Reset all settings back to defaults
    Reset,
}

/// Prints shell completion scripts to stdout.
pub fn print_completions(shell: Shell) {
    let mut cmd = Cli::command();
    clap_complete::generate(shell, &mut cmd, "stube", &mut std::io::stdout());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_with_filters_and_json() {
        let cli = Cli::try_parse_from([
            "stube",
            "search",
            "rust",
            "tui",
            "--sort",
            "views",
            "--duration",
            "long",
            "--4k",
            "--live",
            "--json",
            "-n",
            "10",
        ])
        .unwrap();
        assert!(cli.json);
        let Some(Command::Search(args)) = cli.command else {
            panic!("expected search");
        };
        assert_eq!(args.query, vec!["rust", "tui"]);
        assert_eq!(args.sort, SearchSort::Views);
        assert_eq!(args.duration, SearchDuration::Long);
        assert!(args.four_k);
        assert!(args.live);
        assert_eq!(args.limit, 10);
    }

    #[test]
    fn parses_watch_and_listen_and_direct_target() {
        let direct = Cli::try_parse_from(["stube", "https://youtu.be/dQw4w9WgXcQ"]).unwrap();
        assert_eq!(direct.target.as_deref(), Some("https://youtu.be/dQw4w9WgXcQ"));
        assert!(direct.command.is_none());

        let watch = Cli::try_parse_from([
            "stube",
            "watch",
            "dQw4w9WgXcQ",
            "--quality",
            "1080",
            "--pip",
            "--sub",
            "vi",
            "--sub-translate",
        ])
        .unwrap();
        let Some(Command::Watch(w)) = watch.command else {
            panic!("expected watch");
        };
        assert_eq!(w.target, "dQw4w9WgXcQ");
        assert_eq!(w.quality, Some(1080));
        assert!(w.pip);
        assert_eq!(w.sub.as_deref(), Some("vi"));
        assert!(w.sub_translate);

        let listen = Cli::try_parse_from(["stube", "listen", "lofi", "hip", "hop", "--eq", "bass"]).unwrap();
        let Some(Command::Listen(l)) = listen.command else {
            panic!("expected listen");
        };
        assert_eq!(l.target, vec!["lofi", "hip", "hop"]);
        assert_eq!(l.eq.as_deref(), Some("bass"));
    }

    #[test]
    fn parses_dl_offline_music_id_translate_subs_and_config() {
        let dl = Cli::try_parse_from([
            "stube",
            "dl",
            "dQw4w9WgXcQ",
            "--format",
            "1080",
            "--audio-langs",
            "vi,en",
            "--transcript",
            "srt",
        ])
        .unwrap();
        let Some(Command::Dl(d)) = dl.command else {
            panic!("expected dl");
        };
        assert_eq!(d.audio_langs, vec!["vi", "en"]);
        assert_eq!(d.transcript, Some(TranscriptFormat::Srt));

        let mid = Cli::try_parse_from(["stube", "music-id", "dQw4w9WgXcQ", "--at", "01:25"]).unwrap();
        let Some(Command::MusicId(m)) = mid.command else {
            panic!("expected music-id");
        };
        assert_eq!(m.at.as_deref(), Some("01:25"));

        let subs = Cli::try_parse_from(["stube", "subs", "--live", "--refresh", "--json"]).unwrap();
        assert!(subs.json);
        let Some(Command::Subs(s)) = subs.command else {
            panic!("expected subs");
        };
        assert!(s.live && s.refresh);

        let tr = Cli::try_parse_from(["stube", "translate", "Hello", "world", "--to", "vi", "--engine", "bing"]).unwrap();
        let Some(Command::Translate(t)) = tr.command else {
            panic!("expected translate");
        };
        assert_eq!(t.text, vec!["Hello", "world"]);
        assert_eq!(t.to.as_deref(), Some("vi"));
        assert_eq!(t.engine.as_deref(), Some("bing"));

        let cfg = Cli::try_parse_from(["stube", "config", "set", "default_quality", "1440"]).unwrap();
        let Some(Command::Config(ConfigArgs { action: Some(ConfigAction::Set { key, value }) })) = cfg.command else {
            panic!("expected config set");
        };
        assert_eq!(key, "default_quality");
        assert_eq!(value, "1440");
    }

    #[test]
    fn parses_remaining_subcommands_auth_cast_offline_import_export_channel_playlist_shorts() {
        let auth = Cli::try_parse_from(["stube", "auth", "profile", "create", "Music", "--color", "ff0033"]).unwrap();
        assert!(matches!(auth.command, Some(Command::Auth(_))));

        let cast = Cli::try_parse_from(["stube", "cast", "dQw4w9WgXcQ", "--no-wait", "--json"]).unwrap();
        assert!(cast.json);
        assert!(matches!(cast.command, Some(Command::Cast(CastArgs { no_wait: true, .. }))));

        let off = Cli::try_parse_from(["stube", "offline", "save", "dQw4w9WgXcQ", "-q", "medium"]).unwrap();
        assert!(matches!(off.command, Some(Command::Offline(OfflineArgs { action: Some(OfflineAction::Save { .. }) }))));

        let ch = Cli::try_parse_from(["stube", "channel", "@Fireship", "--tab", "shorts", "--limit", "5"]).unwrap();
        assert!(matches!(ch.command, Some(Command::Channel(ChannelArgs { tab: ChannelTabArg::Shorts, limit: 5, .. }))));

        let pl = Cli::try_parse_from(["stube", "playlist", "--local", "--json"]).unwrap();
        assert!(pl.json);
        assert!(matches!(pl.command, Some(Command::Playlist(PlaylistArgs { local: true, .. }))));

        let sh = Cli::try_parse_from(["stube", "shorts", "--channel", "@Fireship", "--list"]).unwrap();
        assert!(matches!(sh.command, Some(Command::Shorts(ShortsArgs { list: true, .. }))));

        let imp = Cli::try_parse_from(["stube", "import", "backup.json", "--format", "backup"]).unwrap();
        assert!(matches!(imp.command, Some(Command::Import(ImportArgs { format: ImportFormat::Backup, .. }))));

        let exp = Cli::try_parse_from(["stube", "export", "subs.csv", "--kind", "subscriptions"]).unwrap();
        assert!(matches!(exp.command, Some(Command::Export(ExportArgs { kind: Some(ExportKind::Subscriptions), .. }))));

        let dl = Cli::try_parse_from([
            "stube",
            "download",
            "dQw4w9WgXcQ",
            "--subs",
            "srt",
            "--json",
        ])
        .unwrap();
        assert!(dl.json);
        assert!(matches!(
            dl.command,
            Some(Command::Dl(DownloadArgs {
                transcript: Some(TranscriptFormat::Srt),
                ..
            }))
        ));

        let info = Cli::try_parse_from(["stube", "info", "dQw4w9WgXcQ", "--json"]).unwrap();
        assert!(info.json);
        assert!(matches!(info.command, Some(Command::Info(_))));

        let comp = Cli::try_parse_from(["stube", "completions", "powershell"]).unwrap();
        assert!(matches!(comp.command, Some(Command::Completions { shell: Shell::PowerShell })));

        let ssh_default = Cli::try_parse_from(["stube", "--ssh-audio"]).unwrap();
        assert_eq!(ssh_default.ssh_audio, Some(9876));

        let ssh_custom = Cli::try_parse_from(["stube", "--ssh-audio", "9999", "watch", "dQw4w9WgXcQ", "--inline"]).unwrap();
        assert_eq!(ssh_custom.ssh_audio, Some(9999));

        let recv = Cli::try_parse_from(["stube", "audio-recv", "-p", "9999", "-v", "80"]).unwrap();
        assert!(matches!(
            recv.command,
            Some(Command::AudioRecv(AudioRecvArgs { port: 9999, volume: 80, .. }))
        ));
    }

    #[test]
    fn clap_definition_passes_debug_assert() {
        Cli::command().debug_assert();
    }
}

