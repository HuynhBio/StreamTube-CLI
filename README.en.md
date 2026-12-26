# StreamTube-CLI (`stube`)

> **100% of Stream-Tube-Desktop's YouTube engine inside your Terminal — fast, ad-free, 0% idle CPU, written in Rust (Edition 2024).**

[Tiếng Việt (README.md)](README.md)

---

## Highlights

- **Dual-Mode Binary (`stube` / `streamtube-cli`)**:
  - Run `stube` with no arguments for the full interactive **Ratatui TUI** (keyboard, optional **Vim mode**, full mouse clicks/scroll/right-click context menu, browser-style **multi-tabs** with background tab order, pinning, and **Incognito tabs**).
  - Run `stube <command>` for instant **CLI / headless / `--json`** scripting (`jq`, `fzf`, pipes, SSH servers).
- **4 Hot-Switchable Video Display Modes (`[v]` while watching)**:
  1. **Mode A — Embedded Native `libmpv --wid` (4K60 HDR inside Alacritty)**: Pixel-accurate borderless GPU overlay inside Windows Alacritty (`HWND` + `WS_EX_NOACTIVATE` keeping 100% focus in TUI) and Linux X11 (`$WINDOWID` subwindow). Auto-resizes and docks into a **Mini-player** when scrolling!
  2. **Mode B — Borderless PiP GPU Window**: Always-on-top native `libmpv` window with 2-way TUI shortcut sync + Hyprland/Sway pin IPC on Wayland.
  3. **Mode C — Pure Inline Terminal Video**: Kitty Graphics, Sixel, or our custom **Unicode 13 Sextant (`2×3`) TrueColor** renderer (3× sharper than Half-block — ideal for Alacritty & SSH!).
  4. **Mode D — Audio-Only / Music Mode (`vid=no`)**: ~0% video CPU with cover art, live bilingual lyrics/subtitles, EQ, loudness normalization, and Shazam v2 music ID.
- **Complete Feature Parity with Stream-Tube-Desktop**:
  - **Ad-free playback**, **SponsorBlock** (auto-skip, mute, ask, interactive `Unskip` / `Upvote` / `Downvote` toasts), **DeArrow**, **Return YouTube Dislike**, and **AI Video Detection** badges.
  - **Real-time Bilingual Subtitle Translation** (Google + Bing fallback) rendered both in the inline terminal box and synced to native `libmpv` OSD, plus the **`🌐` Quick Translate** menu.
  - **Virtualized Comments (>1,000 comments scroll instantaneously)** with **Top / Timed / Newest** sorting, per-comment translation, likes, replies, posting, and interactive descriptions (safe link opening + clickable timestamps).
  - **Real-time Live Chat** (Top/All chat, send messages, batch & per-message auto-translate, Owner/Mod/Member/Super Chat badges) + **Premiere / Upcoming Waiting Room** with local timezone countdowns.
  - **Vertical Shorts** with **5-Short RAM preloading**, auto-advance, side-by-side comments, and **Channel Shorts context preservation**.
  - **Content ID *"Music in this video"*** + **Pure-Rust Shazam v2** acoustic fingerprinting + **LAN Cast** with scannable **Unicode QR code**.
  - **Dedicated Offline Video Library** (auto-switches when internet drops, **Stacked Bar + Unicode Donut disk charts**, `%` warning & save-lock thresholds) and **Multi-threaded Downloads** (`yt-dlp` + `FFmpeg`, multi-audio languages, `.srt`/`.vtt`/`.txt` transcripts, clean `.part` & process-tree cancellation).
  - **8-Section Settings** with live instant search, **in-TUI File & Folder Browser**, external player auto-detection, **51 customizable shortcuts** + live key recorder + Vim mode, **multi-Profiles**, **OAuth TV & Browser CDP sign-in** (with authenticated proxy support), **Import/Export** (JSON, YouTube Takeout, FreeTube, OPML), **16 synced languages**, and **Portable mode** (`streamtube-cli.portable`, SQLite-compatible with Stream-Tube-Desktop).

---

## TUI Showcase

```text
┌─ [≡] [←][→][↻] StreamTube ── [🔍 Search or paste YouTube URL...        ] ── [🌐 EN][+][🕵][⚙] ─┐
├─ [🏠 Home ×] [▶ Rust Systems - LIVE ×] [⚡ Shorts ×] [+] ───────────────────────────────────────┤
│ 🏠 Home          │ ┌───────────────────────────────────────┬──────────────────────────────────┐ │
│ ⚡ Shorts        │ │       ▶ [WID 4K / Inline 2×3]         │ 💬Chat │ 💬(1.2K) │ Q(12) │ 🎵(2)│ │
│ 📺 Subscriptions │ │  ┌─────────────────────────────────┐  │ [Top chat] [All chat] [🌐 ON]    │ │
│ 👤 You           │ │  │ Zero-cost abstractions          │  │ 🔧alex: Great stream!            │ │
│ ── Pinned ──     │ │  │ Trừu tượng không chi phí        │  │   ↳ Tuyệt vời quá!               │ │
│ 🔴 Fireship      │ │  └─────────────────────────────────┘  │ 💰$5 ★yuki: すごい！             │ │
│ 💾 Offline       │ │ ▁▂▄▇█▅▂▁▂▃▂  04:12 / 21:05 ━━━●────── │   ↳ Thật tuyệt vời!              │ │
│ ⬇ Downloads      │ │ [⏸][WID 4K][1080p][CC][🌐Sub][🎵][📡] │ [Type chat message...    ] [Send]│ │
└──────────────────┴─────────────────────────────────────────┴──────────────────────────────────┘
```

---

## CLI Command Reference

| Command | Description |
|---|---|
| `stube` | Launch the full interactive TUI (restores pinned tabs) |
| `stube <URL\|ID>` | Immediately play a video, livestream, or playlist |
| `stube watch <URL\|ID> [--quality 1080] [--inline\|--window\|--pip] [--sub vi] [--sub-translate]` | Play directly from CLI with terminal controls + SMTC/MPRIS |
| `stube listen <URL\|ID\|query>` | Audio-only Music/Podcast playback (`vid=no`) |
| `stube search "<query>" [--sort views\|date] [--4k] [--live] [--json] [--play]` | Search YouTube (ANSI table or JSON for `jq`/`fzf`) |
| `stube shorts [ID] [--channel @handle]` | Browse or play vertical Shorts |
| `stube subs [--live\|--upcoming\|--new\|--inactive\|--dead] [--refresh] [--json]` | Smart subscription feed & dead-channel audit |
| `stube channel <ID\|@handle>` | Inspect a channel's videos, live streams, shorts, or search |
| `stube playlist <ID\|URL>` | Inspect or play online & local playlists |
| `stube dl <URL\|ID> [--format 1080\|audio] [--audio-langs vi,en] [--transcript srt\|vtt\|txt]` | Download video, multi-audio tracks, or transcripts |
| `stube offline [list\|save <ID>\|play <ID>\|status\|clean]` | Manage offline library & inspect disk usage |
| `stube music-id <URL\|ID> [--at 01:25]` | List Content ID tracks or run Shazam v2 fingerprint |
| `stube translate "<text>" [--from auto] [--to vi] [--engine google\|bing]` | Translate text or `stdin` pipe (`cat sub.txt \| stube translate --to vi`) |
| `stube cast` | Start private LAN Cast server & print scannable Unicode QR |
| `stube auth [login\|browser\|logout\|status\|profile]` | Manage OAuth TV, Browser CDP cookies, and channel Profiles |
| `stube import <path>` / `stube export <path>` | Import/Export StreamTube JSON, Takeout CSV, FreeTube `.db`, OPML |
| `stube completions <powershell\|bash\|zsh\|fish>` | Generate shell completion scripts |

---

## Essential TUI Keybindings

| Key | Action |
|---|---|
| `/` or `Ctrl+L` | Focus Search bar (paste any YouTube URL to navigate directly) |
| `Tab` / `Shift+Tab` | Cycle focus: Content → Sidebar → Search |
| `Ctrl+Enter` / Middle Click | Open video/channel/playlist in a background tab (preserves order) |
| `m` / Right Click | Open Context Menu (Play, Background tab, Incognito, Copy, Save Offline, Download) |
| `Space` / `k` | Play / Pause |
| `v` | Hot-switch display mode (`WID 4K` → `PiP` → `Inline Sextant 2×3` → `Audio`) |
| `T` | Toggle real-time bilingual subtitle translation |
| `S` | Identify playing song with **Shazam v2** |
| `K` | Open **LAN Cast** modal with Unicode QR code |
| `Shift+I` | Toggle `Stats for nerds` overlay |
| `u` | SponsorBlock `Unskip` last skipped segment |
| `e` / `N` | Cycle EQ preset / Toggle loudness normalization |
| `F2` / `F3` / `F4` | Cycle Theme (Dark/Light/OLED) / 7 Accents / 16 Languages |
| `g` / `Alt+L` | Open `🌐` Language & Quick Translate modal |
| `?` / `F1` | Open full 51-shortcut Help modal |

All **51 shortcuts** are customizable via the live key recorder in **Settings → Shortcuts (51)**, where you can also toggle **Vim navigation (`j/k/h/l/g/G`)**.

---

## Installation

### Windows (10/11 — Alacritty, Windows Terminal, PowerShell, WezTerm)
- **Portable ZIP**: Download `streamtube-cli-*-windows-x86_64-portable.zip` from [Releases](https://github.com/HuynhBioPatch/StreamTube-CLI/releases) (bundles `stube.exe`, `libmpv-2.dll`, `vulkan-1.dll`, and `streamtube-cli.portable`).
- **Scoop**: `scoop install packaging/windows/scoop/streamtube-cli.json`
- **WinGet / MSI**: Download the `.msi` installer from Releases or apply the WinGet manifest in `packaging/windows/winget/`.

### Linux (X11, Wayland / niri / Hyprland / Sway, Kitty, Ghostty, WezTerm, Alacritty, Foot, SSH)
- **Debian / Ubuntu**: `sudo apt install ./streamtube-cli_*_amd64.deb`
- **Fedora / RHEL**: `sudo dnf install ./streamtube-cli-*.rpm`
- **Arch Linux (AUR)**: Build with `packaging/linux/aur/PKGBUILD` (`makepkg -si`)
- **AppImage / Tarball**: Download `.AppImage` or `.tar.gz` from Releases (`libmpv` required for playback).

#### Wayland Support (`niri` / `Hyprland` / `Sway`)
- **HD Inline Video inside Terminal Cells (Kitty Graphics SHM)**: On **Kitty**, **Ghostty**, or **WezTerm**, press `v` to select `Inline (Kitty HD)` for pixel-accurate `/dev/shm` video aligned to terminal cells without X11 `--wid`.
- **4K60 GPU PiP on `niri`**: Automatically floats via `niri msg` when `NIRI_SOCKET` is set. For corner pinning without stealing terminal keyboard focus, add to `~/.config/niri/config.kdl`:
  ```kdl
  window-rule {
      match title="^StreamTube PiP"
      open-floating true
      open-focused false
      default-column-width { fixed 640; }
      default-window-height { fixed 360; }
      default-floating-position x=24 y=48 relative-to="bottom-right"
  }
  ```

### Build From Source (Rust 1.85+ / Edition 2024)
```bash
git clone https://github.com/HuynhBioPatch/StreamTube-CLI.git
cd StreamTube-CLI
cargo test
cargo build --release --bins
# Binaries: target/release/stube and target/release/streamtube-cli
```

> **Portable Mode**: Place an empty file named `streamtube-cli.portable` beside `stube` to keep settings, SQLite history, and the offline library inside `./data` and `./offline`.

## License

Licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see [LICENSE](LICENSE) for full terms. Inherits the core Rust engine of [Stream-Tube-Desktop](https://github.com/HuynhBioPatch/Stream-Tube-Desktop).

