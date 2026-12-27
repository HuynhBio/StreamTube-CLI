# StreamTube-CLI (`stube`)

[Tiếng Việt (Mặc định)](README.md) | **English**

[![Rust Edition 2024](https://img.shields.io/badge/Rust-Edition%202024-orange.svg)](https://www.rust-lang.org/)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Linux%20(X11%20%2F%20Wayland%20%2F%20SSH)-brightgreen.svg)](#system-requirements--dependencies)

**StreamTube-CLI** (binaries: `stube` and `streamtube-cli`) is a **dual-mode** YouTube client — combining a full-featured interactive **TUI** (`ratatui`) with a scriptable **CLI** (`--json`) — written in **Rust (Edition 2024)**.

It inherits 100% of **Stream-Tube-Desktop**'s core backend engine (`src/core/`: InnerTube API, built-in QuickJS stream challenge solver, backward-compatible SQLite storage, SponsorBlock, DeArrow, RYD, live bilingual subtitle translation, pure-Rust Shazam v2, Offline Library, LAN Cast, multi-threaded downloads) with zero GUI dependencies, crafted for keyboard-first speed across **Windows 10/11**, **Linux (X11/Wayland)**, and **SSH**.

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ stube │ [1] Explore [2] Playing [3] Shorts [4] Offline [5] Settings  │ :Cmd  │ ← 1-line Header
├───────────────┬───────────────────────────────┬──────────────────────────────┤
│ Sidebar (s)   │ Video List (Master)           │ Preview Pane / Video Frame   │
│ (hidden def.) │ > 1. Rust Async Deep Dive     │  Full untruncated title      │
│ • Home        │   2. NixOS + Niri Workflow    │  Channel • Views • Duration  │
│ • Subs        │   3. Linux Kernel 6.x Talk    │  [A] WID 4K  [B] Side Win    │
│ • Library     │   4. Terminal Graphics Guide  │  [C] Inline  [D] Audio       │
│ • History     │                               │  [Enter] Watch [a] Audio [d] │
├───────────────┴───────────────────────────────┴──────────────────────────────┤
│ ▶ Now Playing: Rust Async Deep Dive — 04:12 / 28:40 │ 1080p │ 🔊 85% │ [v]   │ ← 1-line Now Playing
└──────────────────────────────────────────────────────────────────────────────┘
```

---

## Table of Contents

1. [Feature Overview](#feature-overview)
2. [System Requirements & Dependencies](#system-requirements--dependencies)
3. [Installation](#installation)
4. [4 Video Display Modes (`[v]`) & WM Configuration](#4-video-display-modes-v--wm-configuration)
5. [TUI User Guide](#tui-user-guide)
6. [Complete 18-Command CLI & Automation Guide (`--json`)](#complete-18-command-cli--automation-guide---json)
7. [Accounts, Multi-Profiles & Privacy](#accounts-multi-profiles--privacy)
8. [Portable Mode & SQLite Storage](#portable-mode--sqlite-storage)
9. [Environment Variables](#environment-variables)
10. [Troubleshooting](#troubleshooting)
11. [Development & License](#development--license)

---

## Feature Overview

| Category | Capabilities |
| :--- | :--- |
| **Keyboard-First TUI** | Compact 1-line Header, Sidebar hidden by default (toggle with `s` or `Ctrl+B`), Master–Detail + Preview Pane showing full video titles, fixed 1-line Now Playing bar at bottom, mouse & multi-tab support (`Ctrl+T`, `Ctrl+Shift+N`, `Ctrl+W`). |
| **4 Video Modes `[v]`** | Single-key hot-switching between **Mode A (`WID 4K`)**, multi-monitor **Mode B (`Side Win`)**, **Mode C (`Inline` Kitty HD / Unicode 13 Sextant 2×3)**, and **Mode D (`Audio`)** without losing playback position. |
| **Ad-Free & Enhanced YouTube** | Built-in **AdBlock**, **SponsorBlock** (auto-skip with interactive Toast actions `1`–`4`, `u` unskip, `+`/`-` vote), **DeArrow** titles, **Return YouTube Dislike (RYD)**, **AI-video badge**, **A-B Repeat**, **Chapters**, and **Stats for nerds** (`Shift+I`). |
| **Bilingual Live Subtitles** | Real-time subtitle translation via Google Translate or Bing Translator (`T` / `Shift+C`), synced across both `libmpv` OSD and the TUI; export transcripts to `.txt`, `.srt`, or `.vtt`. |
| **Community, Live & Shorts** | **Virtualized comments** (like `l`, translate `t`, expand replies `r`, write reply `R`); real-time **Live Chat** + Premiere countdown; vertical **Shorts** with 5-item RAM preload for instant switching. |
| **Music & Song Recognition** | **Audio Mode (`vid=no`)** with ~0% video CPU, cover art, bilingual lyrics/subs, **5 EQ presets** (`flat`, `bass`, `voice`, `treble`, `warm`), **Loudness Normalization** (`N`), and **YouTube Content ID + pure-Rust Shazam v2** (`S` / `stube music-id`). |
| **Downloads & Offline Library** | Multi-threaded `yt-dlp` + `ffmpeg` downloads (up to 4K, multi-language audio tracks `--audio-langs`, clean process & `.part` cleanup on cancel). **Offline Library** auto-switches offline when disconnected, displays **TUI Donut + Bar storage charts**, and enforces warning/lock disk thresholds. |
| **LAN Cast QR** | Starts a local LAN receiver and prints a scannable **Unicode QR code** directly in your terminal (`K` / `stube cast`) to send videos from your phone. |
| **Scriptable CLI (`--json`)** | 18 subcommands outputting clean **valid JSON** to `stdout` (zero ANSI leakage), built for `jq`, `fzf`, Bash, and PowerShell pipelines. |
| **Deep Customization** | **Command Palette** (`:` / `Ctrl+P`, 25 commands), searchable **8-section Settings**, **51 custom keybindings** + **Vim mode**, **4 themes** (`Catppuccin Mocha` default, `Tokyo Night`, `Light`, `OLED`) + **7 accents** (`F2`/`F3`), and **16 languages** at 100% parity (`F4`). |

---

## System Requirements & Dependencies

### 1. Required Runtime Library (`libmpv`)

StreamTube-CLI loads `libmpv` dynamically at runtime:

- **Windows 10/11 (x64)**: requires `libmpv-2.dll` (or `mpv-2.dll`). Searched in safe trusted paths *(never searches CWD to prevent DLL hijacking)*:
  1. Alongside `stube.exe` / `streamtube-cli.exe` *(recommended)*
  2. `%SystemRoot%\System32\libmpv-2.dll`
  3. `%ProgramFiles%\mpv\libmpv-2.dll`
- **Linux (X11 / Wayland)**: requires `libmpv.so.2` (**mpv ≥ 0.35**, strongly recommended over legacy `libmpv.so.1` to prevent HLS fMP4 seek freezes).
  - Arch Linux: `sudo pacman -S mpv`
  - Debian / Ubuntu: `sudo apt install libmpv2`
  - Fedora: `sudo dnf install mpv-libs`

### 2. Optional Recommended Tools

| Tool | Purpose | Without It |
| :--- | :--- | :--- |
| **`yt-dlp`** | Downloading >360p streams, multi-audio tracks, and stream fallback if YouTube rotates signatures. | Direct streaming still works via InnerTube + embedded QuickJS; downloads limited to muxed formats. |
| **`ffmpeg`** | Muxing 1080p+/4K video+audio downloads & offline saves; audio sampling for **Shazam v2**. | Cannot mux adaptive DASH downloads or run Shazam v2 audio fingerprinting. |

### 3. Recommended Terminals

| Platform | Recommended Terminals | Best Default Video Mode |
| :--- | :--- | :--- |
| **Windows 10/11** | **Windows Terminal**, **Alacritty**, **WezTerm** | Mode A (`WID 4K` Direct3D11) or Mode B (`Side Win`) |
| **Linux (X11)** | **Alacritty**, **Kitty**, **WezTerm**, **Ghostty** | Mode A (`WID 4K` X11 subwindow) or Mode C (`Kitty HD`) |
| **Linux (Wayland / Niri / Hyprland / Sway)** | **Kitty**, **Ghostty**, **WezTerm** | Mode C (`Inline Kitty HD` via `/dev/shm` 30 FPS) or Mode B (`Side Win`) |
| **Linux (Wayland + Alacritty / Foot)** | **Alacritty**, **Foot** | Mode B (`Side Win`) or Mode C (`Sextant 2×3` TrueColor) |
| **SSH / VPS / TTY / IDE Terminal** | Any 24-bit TrueColor terminal | Mode C (`Sextant 2×3` TrueColor) or Mode D (`Audio`) |

> **IDE Integrated Terminals** (VS Code, Cursor, Antigravity, JetBrains): On Windows, `stube` detects IDE host windows automatically and disables Mode A (`WID 4K`) so it never overlays your code editor, while keeping **Mode B (`Side Win`)**, **Mode C (`Inline`)**, and **Mode D (`Audio`)** working smoothly.

### 4. Recommended Fonts (100% Icons & Sextant 2×3)

`StreamTube-CLI` uses **standard Unicode characters** (no Nerd Font Private Use Area glyphs required): Unicode Emoji/Symbols (`🏠 📺 🔍 💾 🛡 ⚙ ★ ✓`), Box Drawing & Block Elements, and **Unicode 13 *Symbols for Legacy Computing*** (`U+1FB00`–`U+1FB3B`) for inline **Sextant 2×3** video rendering.

- **Windows 10/11**: `Segoe UI Emoji` is built in; pair it with **Cascadia Mono / Cascadia Code** *(recommended, ≥ 2404)*, **JetBrainsMono Nerd Font**, or **Iosevka**:
  ```powershell
  winget install Microsoft.CascadiaCode
  ```
- **Linux**: Minimal setups (especially Arch/Niri/Hyprland/Sway) should install an Emoji + Symbols2 fallback font so icons and Sextant blocks never render as missing boxes `□`:
  ```bash
  # Arch Linux
  sudo pacman -S ttf-jetbrains-mono-nerd noto-fonts noto-fonts-emoji noto-fonts-extra

  # Ubuntu / Debian
  sudo apt install fonts-jetbrains-mono fonts-noto-color-emoji fonts-noto-core

  # Fedora
  sudo dnf install jetbrains-mono-fonts google-noto-emoji-color-fonts google-noto-sans-symbols2-fonts

  # Refresh font cache
  fc-cache -fv
  ```
- **Terminal notes**: **Kitty** & **Ghostty** render Box Drawing, Block Elements, and Sextant glyphs natively via GPU (only `noto-fonts-emoji` is needed); **WezTerm** bundles full fallback fonts out of the box; **Alacritty** picks up the installed Emoji/Symbols2 fallback automatically via `fontconfig`.

---

## Installation

Both `stube` (short alias) and `streamtube-cli` binaries are identical entrypoints.

### Windows

#### Option 1: Portable ZIP (fastest)
1. Download `streamtube-cli-<version>-windows-x86_64-portable.zip` from [Releases](https://github.com/HuynhBioPatch/StreamTube-CLI/releases).
2. Extract the **entire** archive (`stube.exe`, `streamtube-cli.exe`, and `libmpv-2.dll`) into one directory (e.g. `C:\Tools\StreamTube-CLI\`).
3. Add that directory to your `PATH`.
4. *(Optional)* Install `yt-dlp` and `ffmpeg`:
   ```powershell
   winget install yt-dlp.yt-dlp Gyan.FFmpeg
   ```

#### Option 2: Scoop / WinGet / MSI
Packaging manifests are available under `packaging/windows/`:
- **Scoop**: `packaging/windows/scoop/streamtube-cli.json`
- **WinGet**: `packaging/windows/winget/HuynhBioPatch.StreamTubeCLI.yaml`
- **MSI**: `packaging/windows/streamtube-cli.wxs`

### Linux

Packaging definitions are provided under `packaging/linux/`:
- **Arch Linux (AUR / `makepkg`)**:
  ```bash
  cd packaging/linux/aur
  makepkg -si
  ```
- **Debian / Ubuntu (`.deb`)**: see `packaging/linux/deb/control`.
- **Fedora / RHEL (`.rpm`)**: see `packaging/linux/rpm/streamtube-cli.spec`.
- **AppImage**: run `packaging/linux/appimage/build-appimage.sh` (bundles `libmpv.so.2`).

### Build from Source (Rust Edition 2024)

Requires Rust ≥ 1.85 (Edition 2024).

```bash
# 1. Install system dependencies
# Ubuntu / Debian:
sudo apt install build-essential pkg-config libmpv2 libdbus-1-dev libx11-dev

# Arch Linux:
sudo pacman -S base-devel pkgconf mpv dbus libx11

# Fedora:
sudo dnf install gcc pkgconf-pkg-config mpv-libs dbus-devel libX11-devel

# 2. Clone and build release binaries
git clone https://github.com/HuynhBioPatch/StreamTube-CLI.git
cd StreamTube-CLI
cargo build --release --bins
```

Output binaries:
- Windows: `target\release\stube.exe` & `target\release\streamtube-cli.exe` *(place `libmpv-2.dll` beside the executable or at `third_party\mpv\libmpv-2.dll` for `cargo run`)*.
- Linux: `target/release/stube` & `target/release/streamtube-cli`.

### Shell Completions

```powershell
# PowerShell (Windows)
stube completions powershell | Out-String | Invoke-Expression
```

```bash
# Bash
stube completions bash > ~/.local/share/bash-completion/completions/stube

# Zsh
mkdir -p ~/.zsh/completions
stube completions zsh > ~/.zsh/completions/_stube

# Fish
stube completions fish > ~/.config/fish/completions/stube.fish

# Elvish
stube completions elvish > ~/.config/elvish/lib/stube.elv
```

---

## 4 Video Display Modes (`[v]`) & WM Configuration

Press **`v`** anytime while a video is loaded to cycle seamlessly across all 4 modes (or use `:mode`, `:kitty`, `:audio` in the Command Palette):

| Mode | Label | Implementation | Strengths & Ideal Use |
| :--- | :--- | :--- | :--- |
| **Mode A** | `WID 4K` (`EmbeddedWid`) | Native `libmpv --wid` GPU surface aligned to terminal cells (Win32 `WS_EX_NOACTIVATE` overlay with `d3d11-flip=no` + D3D11 shader cache; Linux X11 child subwindow with `EventMask::NO_EVENT`). | **Hardware 4K60** directly inside your terminal frame while keeping **100% keyboard focus** in the TUI. Supported on standalone Windows terminals & Linux X11. |
| **Mode B** | `Side Win` (`PipWindow`) | Dedicated right-side GPU companion window (`app_id=streamtube-video`, title `StreamTube Video — ...`, locked against quality-switch auto-resizing) with 2-way TUI key sync. | **Multi-monitor accurate** (including negative coordinates on Windows/X11), always targets the monitor hosting your terminal; ideal for **Wayland (`niri`, `Hyprland`, `Sway`)**, **X11 (`i3`, `leftwm`)**, and **IDE integrated terminals**. |
| **Mode C** | `Inline` (`Kitty HD` / `Sextant 2×3`) | Renders frames directly in terminal cells: **Kitty Graphics Protocol** (`/dev/shm` `t=s` at 30 FPS up to 854×480 on Kitty/Ghostty; direct PTY `t=d` at 20 FPS up to 480×270 on WezTerm with DEC Mode 2026 Synchronized Output), with automatic **Unicode 13 Sextant 2×3 / Quadrant 2×2 / Half-block 1×2 TrueColor** fallback. | Pure single-window terminal playback on **Wayland**, **Alacritty**, **tmux**, and **SSH** with zero extra OS windows. |
| **Mode D** | `Audio` (`AudioOnly`) | `libmpv` with `vid=no`, `vo=null`. | **~0% video CPU**, ideal for music/podcasts with cover art, bilingual lyrics/subs, **5 EQ presets**, Loudness Normalization, and **Shazam v2**. |

### Optional Window Manager Rules for Mode B (`Side Win`)

Mode B automatically places itself on the right half of your terminal's active monitor and preserves focus. For explicit tiling/floating rules on Linux WMs:

<details>
<summary><b>niri (Wayland)</b> — <code>~/.config/niri/config.kdl</code></summary>

```kdl
window-rule {
    match app-id=r#"^streamtube-video$"#
    default-column-width { proportion 0.5; }
    open-focused false
}
```
</details>

<details>
<summary><b>Hyprland (Wayland)</b> — <code>~/.config/hypr/hyprland.conf</code></summary>

```ini
windowrulev2 = float, class:^(streamtube-video)$
windowrulev2 = size 48% 54%, class:^(streamtube-video)$
windowrulev2 = move 51% 23%, class:^(streamtube-video)$
windowrulev2 = noinitialfocus, class:^(streamtube-video)$
```
</details>

<details>
<summary><b>Sway (Wayland)</b> — <code>~/.config/sway/config</code></summary>

```text
for_window [app_id="streamtube-video"] floating enable, resize set 48 ppt 54 ppt, move position 51 ppt 23 ppt
no_focus [app_id="streamtube-video"]
```
</details>

<details>
<summary><b>i3 (X11)</b> — <code>~/.config/i3/config</code></summary>

```text
for_window [title="^StreamTube Video"] floating enable, resize set 48 ppt 54 ppt, move position 51 ppt 23 ppt
no_focus [title="^StreamTube Video"]
```
</details>

<details>
<summary><b>LeftWM (X11)</b> — <code>~/.config/leftwm/config.ron</code></summary>

```ron
window_rules: [
    (
        window_title: Some("StreamTube Video"),
        spawn_floating: Some(true),
    ),
],
```
</details>

---

## TUI User Guide

### Launching the TUI

```bash
stube                                       # Launch interactive TUI (Explore page)
stube --incognito                           # Launch in Incognito mode (no history writes)
stube "https://www.youtube.com/watch?v=..." # Open a video, channel, playlist, or local file directly
```

### Command Palette (`:` or `Ctrl+P`) — 25 Commands

Press `:` or `Ctrl+P` anywhere to fuzzy-search and run commands:

| Command | Action | Command | Action |
| :--- | :--- | :--- | :--- |
| `:home` | Go to Explore / Home (`1`) | `:quality` | Cycle video quality (`360p`..`2160p`) |
| `:subs` | Go to Subscriptions feed | `:cc` | Toggle subtitles / captions (`c`) |
| `:channels` | Manage subscribed channels | `:sub-translate` | Toggle bilingual subtitle translation |
| `:library` | Go to Library & local Playlists | `:loop` | Toggle video loop |
| `:history` | Go to Watch & Search History | `:shazam` | Identify song via Shazam v2 |
| `:downloads` | Go to Downloads queue | `:cast` | Open LAN Cast QR receiver |
| `:offline` | Go to Offline Library (`4`) | `:theme` | Open Theme & Accent picker (`F2`) |
| `:settings` | Open Settings (`5`) | `:lang` | Open Language picker (`F4`) |
| `:play` | Toggle Play / Pause (`Space`) | `:incognito` | Toggle Incognito mode |
| `:audio` | Toggle Audio-Only / Music mode | `:vim` | Toggle Vim navigation (`j/k/h/l`) |
| `:kitty` | Switch to `Inline (Kitty HD)` | `:sidebar` | Toggle left sidebar (`s` / `Ctrl+B`) |
| `:mode` | Cycle 4 video modes (`v`) | `:help` / `:quit` | Open Help (`?`) / Quit (`q`) |

### Complete TUI Keybindings

#### 1. Global Navigation & Pages
| Key | Action |
| :--- | :--- |
| `:` or `Ctrl+P` | Open **Command Palette** |
| `1` | **Explore / Home** *(when an actionable Toast is visible, `1`–`4` trigger Toast buttons first)* |
| `2` | **Now Playing (Watch)** |
| `3` | **Shorts** |
| `4` | **Offline** *(press `4` again to toggle **Offline ↔ Downloads**)* |
| `5` or `Ctrl+,` | **Settings (8 sections)** |
| `s` or `Ctrl+B` | Toggle **Sidebar** *(hidden by default)* |
| `/` or `Ctrl+O` | Focus **Search bar / Paste YouTube URL** |
| `v` | Cycle **4 Video Modes** (A → B → C → D) |
| `Tab` / `Shift+Tab` | Cycle focus region (`Content ↔ Sidebar ↔ Search`) |
| `Ctrl+T` / `Ctrl+Shift+N` / `Ctrl+W` | New Tab / New Incognito Tab / Close Tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next Tab / Previous Tab |
| `Alt+←` / `Alt+→` / `Ctrl+R` | Back / Forward / Refresh current view |
| `m` or `F10` | Open **Context Menu** for selected item |
| `g` *(when Vim is off)* or `Alt+L` | Open **Language & Quick Translate** modal |
| `F1` or `?` | Open **Help & 51 Shortcuts** modal |
| `F2` / `F3` / `F4` | Cycle **Theme** (4) / **Accent** (7) / **Language** (16) |
| `Esc` | Close modal / clear focus |
| `q` or `Ctrl+Q` / `Ctrl+C` | Clean exit (restores terminal raw mode & stops `libmpv`) |

#### 2. Lists, Channels & Playlists
| Key | Action |
| :--- | :--- |
| `↑` `↓` `←` `→` / `Home` / `End` / `PgUp` / `PgDn` | Navigate lists & scroll pages |
| `j` `k` `h` `l` / `g` / `G` / `Ctrl+D` / `Ctrl+U` | **Vim navigation** *(enable via `:vim` or Settings)* |
| `Enter` | Open / play selected item |
| `Ctrl+Enter` or `Alt+Enter` | Open selected item in a **background tab** |
| `a` | Play selected video in **Audio-only** mode |
| `d` | Queue selected video for **Download** |
| `f` | Focus filter/search *(Search filters, Channels, Playlist, History, Offline, Settings)* |
| `c` *(Subscriptions)* | Open **Manage Channels** (`s` scan activity, `p` pin favorite, `x`/`Del` unsubscribe) |
| `P` / `S` *(Playlist)* | Play all / Shuffle all *(local playlists also support `K`/`J` reorder and `x`/`Del` remove)* |

#### 3. Watch Page & Playback Controls
| Key | Action |
| :--- | :--- |
| `Space` or `k` | Play / Pause |
| `←` / `→` | Seek backward / forward (configurable step, default 5s) |
| `j` / `l` | Seek backward 10s / forward 10s *(outside Comments tab)* |
| `↑` / `↓` | Volume up / down |
| `m` | Mute / Unmute |
| `v` | Cycle 4 Video Modes (`WID 4K` / `Side Win` / `Inline` / `Audio`) |
| `a` | Toggle **Audio-only** mode |
| `c` | Toggle Subtitles / CC |
| `T` or `Shift+C` | Toggle **real-time bilingual subtitle translation** |
| `<` / `>` / `Backspace` | Decrease speed / Increase speed / Reset speed (`1.0x`) |
| `Ctrl+Shift+↑` / `Ctrl+Shift+↓` | Raise / Lower video quality |
| `,` / `.` | Previous frame / Next frame |
| `Ctrl+←` / `Ctrl+→` | Previous chapter / Next chapter |
| `Shift+N` / `Shift+P` | Next video / Previous video in queue |
| `Shift+L` | Toggle Loop |
| `Shift+A` / `Shift+B` / `Shift+X` | Mark A / Mark B / Clear **A-B Repeat** |
| `Shift+S` | Screenshot |
| `Shift+E` | Jump to live edge |
| `f` / `t` / `'` / `i` / `z` / `r` | Fullscreen / Theater / Fill window / Miniplayer / Aspect ratio / Rotate video |
| `Shift+I` | Toggle **Stats for nerds** |
| `e` / `N` | Cycle **EQ** (`flat`/`bass`/`voice`/`treble`/`warm`) / Toggle **Loudness Normalization** |
| `u` / `+` / `-` | **SponsorBlock**: Unskip last segment / Upvote / Downvote |
| `S` | Identify playing song via **Shazam v2** |
| `K` | Open **LAN Cast QR** modal |
| `t` / `l` / `r` / `R` *(Comments tab)* | Translate comment / Like / Toggle replies / Write reply |
| `i` *(Live Chat tab)* | Focus & send **Live Chat** message |

#### 4. Shorts, Downloads, Offline & Settings
- **Shorts (`3`)**: `↑`/`k` (prev), `↓`/`j` (next), `Space` (play/pause), `c` (toggle comments), `a` (auto-advance), `v` (cycle video mode), `T` (bilingual subs), `S` (Shazam v2), `K` (LAN Cast), `t` (translate comment).
- **Downloads (`4`)**: `a` (focus URL input), `l` (audio languages), `f` (cycle format), `c` (cancel & clean `.part`), `r` (retry), `x`/`Del` (remove).
- **Offline (`4`)**: `f` (filter), `c` (cancel save), `x`/`Del` (delete offline copy).
- **Settings (`5`)**: `f` (live search across all settings & 51 shortcuts), `1`–`8` (jump to section), `←`/`→` (adjust value), `Enter` (edit / record shortcut), `r` (reset shortcut), `Backspace`/`Del` (unbind shortcut).

### 8 Settings Sections & 16 Languages

Sections: **1. Appearance & Language**, **2. Player & Subtitles**, **3. SponsorBlock & Filters**, **4. Downloads & External**, **5. Offline Storage**, **6. Shortcuts (51)**, **7. Accounts & Profiles**, **8. Backup & Privacy**.

**16 UI Languages (`missing = 0`)**: `en`, `vi`, `es-419`, `ru`, `fr`, `de`, `tr`, `ja`, `zh-CN`, `zh-TW`, `ar`, `pl`, `pt`, `uk`, `az`, `kk`.

---

## Complete 18-Command CLI & Automation Guide (`--json`)

### Global Flags
- `--json`: Emit clean machine-readable JSON to `stdout` (zero TUI ANSI leakage).
- `--no-color`: Disable ANSI colors (also honors `NO_COLOR`).
- `--incognito`: Temporary in-memory Incognito session (no history writes, masks account).

### All 18 Subcommands

| Command | Aliases | Purpose |
| :--- | :--- | :--- |
| `stube search <query>` | `s` | Search with full filters (`--sort`, `--date`, `--kind`, `--duration`, `--hd`, `--4k`, `--hdr`, `--live`, `--subtitles`, `--cc`, `--play`, `--listen`) |
| `stube info <URL\|ID>` | — | Inspect metadata, available qualities, caption tracks, SponsorBlock segments, RYD dislikes, DeArrow title, and offline status |
| `stube watch <URL\|ID\|FILE>` | `w`, `play` | Play a video, livestream, playlist, or local file (`-q`, `--window`, `--pip`, `--inline`, `--external`, `-a`, `--sub`, `--sub-translate`, `--start`, `--speed`, `--eq`, `--no-sponsorblock`, `--loop`, `--offline`) |
| `stube listen <URL\|ID\|QUERY>` | `l`, `music` | Audio-only mode (`vid=no`); passing search terms auto-plays the top match |
| `stube shorts [URL\|ID]` | — | Browse or play Shorts (`--channel`, `--list`, `-n`, `-a`) |
| `stube subs` | `sub`, `subscriptions` | Subscription feed (`--live`, `--upcoming`, `--new`, `--inactive [N]`, `--dead`, `--channels`, `--refresh`, `--scan`, plus `add`, `remove`, `prune-dead`) |
| `stube channel <TARGET>` | `ch` | Browse channel tabs (`--tab videos\|shorts\|live\|playlists\|featured`) or search inside channel (`--search`) |
| `stube playlist [TARGET]` | `pl` | View or play online or `--local` playlists (`--play`, `--listen`, `--shuffle`) |
| `stube dl <URL\|ID>` | `download` | Download media (`-f`, `-a`, `--audio-kbps`, `--audio-langs`, `-o`) or export subtitles (`--transcript` / `--subs txt\|srt\|vtt`, `--lang`) |
| `stube offline` | — | Manage offline library: `list`, `save`, `play`, `status`, `delete`, `clean [--all]` |
| `stube music-id <URL\|ID>` | `shazam` | Identify songs via Content ID + Shazam v2 (`--at MM:SS`, `--shazam-only`) |
| `stube translate [TEXT]` | `tr` | Translate text or `stdin` pipe (`--from`, `--to`, `--engine google\|bing`) |
| `stube cast [URL\|ID]` | — | Launch LAN Cast receiver with Unicode QR code (`--ip`, `--no-wait`) |
| `stube auth` | — | Account & profile management: `login`, `browser`, `cookies <path>`, `logout`, `status`, `profile [list\|create\|delete]` |
| `stube import <PATH>` | — | Import Backup JSON, YouTube Takeout, NewPipe, OPML, FreeTube (`--format auto\|backup\|takeout\|freetube\|freetube-blocked`) |
| `stube export <PATH>` | — | Export full backup (`.json`) or subscriptions (`.json`, `.csv`, `.opml`, `.xml`) |
| `stube config` | — | Inspect or edit settings: `show`, `get <key>`, `set <key> <value>`, `path`, `reset` |
| `stube completions <SHELL>` | — | Generate shell completions (`powershell`, `bash`, `zsh`, `fish`, `elvish`) |

### Scripting Examples

```bash
# 1. Search with filters, pipe JSON into jq + fzf, and play at 1080p with bilingual subtitles
stube search "rust async" --sort views --duration long --4k --json \
  | jq -r '.items[] | "\(.id)\t\(.title)"' \
  | fzf --with-nth=2.. \
  | cut -f1 \
  | xargs -r -I{} stube watch {} -q 1080 --sub en --sub-translate --sub-target vi

# 2. Inspect video metadata, DeArrow, RYD dislikes, and SponsorBlock segments
stube info dQw4w9WgXcQ --json | jq '{title, dearrow_title, dislikes, qualities, sb_count: (.sponsorblock | length)}'

# 3. Play background music straight from a search query with bass EQ
stube listen "lofi hip hop study beats" --eq bass --loop

# 4. Download 1080p video with dual Vietnamese + English audio tracks
stube dl dQw4w9WgXcQ -f 1080 --audio-langs vi,en -o ~/Videos

# 5. Export SRT subtitles
stube dl dQw4w9WgXcQ --transcript srt --lang en

# 6. Save to Offline Library and check storage thresholds
stube offline save dQw4w9WgXcQ -q high
stube offline status
stube offline play dQw4w9WgXcQ

# 7. Check live subscribed channels or prune dead/deleted channels
stube subs --live --refresh
stube subs --scan --dead
stube subs prune-dead

# 8. Identify a song at 01:25 with Shazam v2
stube music-id dQw4w9WgXcQ --at 01:25

# 9. Translate stdin text
echo "Zero-cost abstractions in Rust" | stube tr --to vi --engine google

# 10. Manage configuration directly from CLI
stube config path
stube config set default_quality 1440
stube config set app_language en
```

---

## Accounts, Multi-Profiles & Privacy

Signing in is completely optional. When you want account sync, age-restricted access, or to avoid YouTube bot-checks:

```bash
stube auth login                 # YouTube TV OAuth device login (add --no-browser over SSH)
stube auth browser               # Local browser CDP cookie sign-in (supports authenticated proxies)
stube auth cookies cookies.txt   # Import Netscape cookies.txt
stube auth status                # View account, browser session, and profiles
stube auth logout --all          # Sign out of both TV OAuth and browser session
```

Manage isolated channel profiles:
```bash
stube auth profile create "Rust & Linux" --color 3ea6ff
stube auth profile list
stube auth profile delete 2
```

Use `--incognito`, `Ctrl+Shift+N`, or `:incognito` for a clean in-memory private session with zero SQLite history writes.

---

## Portable Mode & SQLite Storage

StreamTube-CLI shares the exact same SQLite schema (`streamtube.db`) and `settings.json` format as **Stream-Tube-Desktop** with full backward compatibility.

### Standard Data Paths
- **Windows**: `%APPDATA%\StreamTube\`
- **Linux**: `~/.local/share/StreamTube/`

Contents: `streamtube.db`, `settings.json`, `playback-cache/`, `shader-cache/`.

### Portable Mode
Place an empty marker file named **`streamtube-cli.portable`** (or **`streamtube.portable`** to share a portable folder with Stream-Tube-Desktop) next to the executable:

```text
StreamTube-CLI/
├── stube.exe                   # (or stube on Linux)
├── libmpv-2.dll                # (Windows)
├── streamtube-cli.portable     # Activates portable mode
├── config/                     # Auto-created: streamtube.db & settings.json
└── offline/                    # Auto-created: dedicated offline video library
```

*(Legacy `portable.txt` using `Data/` is also still recognized.)* Run `stube config path` to verify active paths.

---

## Environment Variables

| Variable | Example | Description |
| :--- | :--- | :--- |
| `STREAMTUBE_DATA_DIR` | `D:\MyTubeData` | Overrides the config & SQLite database directory (highest precedence). |
| `STUBE_IMAGE_PROTOCOL` | `kitty`, `sixel`, `iterm2`, `sextant`, `quadrant`, `halfblock` | Forces the TUI thumbnail & inline video rendering protocol instead of auto-detection. |
| `STREAMTUBE_MPV_LOG` | `/tmp/mpv.log` | Writes detailed `libmpv` diagnostic logs to the specified file path. |
| `STREAMTUBE_PERF` | `1` | Emits frame/render timing diagnostics to `stderr`. |
| `NO_COLOR` | `1` | Disables ANSI color output in CLI mode (same as `--no-color`). |
| `WINDOWID` | `0x04a00003` | Explicit X11 parent window ID for Mode A (`WID 4K`) on Linux X11. |

---

## Troubleshooting

1. **Missing `libmpv-2.dll` (Windows) or `libmpv.so.2` (Linux)**
   - On Windows, extract the entire portable archive so `libmpv-2.dll` sits **in the same directory** as `stube.exe`.
   - On Linux, install `libmpv2` / `mpv ≥ 0.35`. Legacy `libmpv.so.1` (FFmpeg 4.4) may freeze when seeking HLS fMP4 streams.
2. **Mode A (`WID 4K`) unavailable on Wayland or inside IDE terminals**
   - Pure Wayland compositors disallow cross-process subwindow embedding; use **Mode C (`Inline Kitty HD`)** on Kitty/Ghostty/WezTerm or press `v` for **Mode B (`Side Win`)**.
   - Inside IDE terminals (VS Code, Cursor, Antigravity, JetBrains), Mode A is intentionally disabled so it never covers your editor. Run `stube` in **Windows Terminal**, **Alacritty**, or **WezTerm** for Mode A, or use Mode B (`Side Win`) inside the IDE.
3. **Inline video (Mode C) looks blocky or fails over Alacritty / SSH / tmux**
   - Alacritty does not implement Kitty Graphics Protocol, so `stube` automatically falls back to **Unicode 13 Sextant 2×3 TrueColor** (ensure your terminal font includes *Symbols for Legacy Computing*). For crisp 30 FPS inline playback, use **Kitty**, **Ghostty**, or **WezTerm**, or override detection via `STUBE_IMAGE_PROTOCOL`.
4. **Downloads capped at 360p or YouTube bot verification errors**
   - Ensure both `yt-dlp` and `ffmpeg` are installed on `PATH`.
   - Connect cookies via `stube auth browser` or `stube auth cookies cookies.txt` (or `stube auth login`) to resolve bot challenges and age-restricted streams.
5. **Collecting `libmpv` diagnostic logs**
   ```bash
   STREAMTUBE_MPV_LOG=/tmp/stube-mpv.log stube
   ```

---

## Development & License

### Running Checks & Tests
```bash
cargo check --workspace
cargo clippy --workspace --tests
cargo test
```

### License

Distributed under the **GNU General Public License v3.0 (GPL-3.0)**. See [LICENSE](LICENSE) for full details.
