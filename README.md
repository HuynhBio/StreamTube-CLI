# StreamTube-CLI (`stube`)

**Tiếng Việt (Mặc định)** | [English](README.en.md)

[![Rust Edition 2024](https://img.shields.io/badge/Rust-Edition%202024-orange.svg)](https://www.rust-lang.org/)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Linux%20(X11%20%2F%20Wayland%20%2F%20SSH)-brightgreen.svg)](#yêu-cầu-hệ-thống--phụ-thuộc)

**StreamTube-CLI** (tên lệnh ngắn `stube` hoặc `streamtube-cli`) là ứng dụng khách YouTube hoạt động ở **2 chế độ song song** — **TUI tương tác** (`ratatui`) và **CLI thuần cho script/automation** (`--json`) — được viết bằng **Rust (Edition 2024)**.

Dự án kế thừa 100% lõi nghiệp vụ (`src/core/`) từ **Stream-Tube-Desktop** (InnerTube API, giải thử thách JS nội bộ bằng QuickJS, SQLite tương thích ngược, SponsorBlock, DeArrow, RYD, phụ đề song ngữ thời gian thực, Shazam v2, thư viện Offline, LAN Cast, tải xuống đa luồng), tách bỏ hoàn toàn phụ thuộc GUI để mang lại trải nghiệm nhanh, nhẹ, ưu tiên bàn phím trên **Windows 10/11**, **Linux (X11/Wayland)** và **SSH**.

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ stube │ [1] Khám phá [2] Đang phát [3] Shorts [4] Offline [5] Cài đặt │ :Cmd │ ← Header 1 dòng
├───────────────┬───────────────────────────────┬──────────────────────────────┤
│ Sidebar (s)   │ Danh sách video (Master)      │ Preview Pane / Khung Video   │
│ (ẩn mặc định) │ > 1. Rust Async Deep Dive     │  Tiêu đề đầy đủ không cắt    │
│ • Trang chủ   │   2. NixOS + Niri Workflow    │  Kênh • Lượt xem • Thời lượng│
│ • Kênh ĐK     │   3. Linux Kernel 6.x Talk    │  [A] WID 4K  [B] Side Win    │
│ • Thư viện    │   4. Terminal Graphics Guide  │  [C] Inline  [D] Audio       │
│ • Lịch sử     │                               │  [Enter] Xem [a] Nghe [d] Tải│
├───────────────┴───────────────────────────────┴──────────────────────────────┤
│ ▶ Đang phát: Rust Async Deep Dive — 04:12 / 28:40 │ 1080p │ 🔊 85% │ [v] WID │ ← Now Playing 1 dòng
└──────────────────────────────────────────────────────────────────────────────┘
```

---

## Mục lục

1. [Tính năng nổi bật](#tính-năng-nổi-bật)
2. [Yêu cầu hệ thống & Phụ thuộc](#yêu-cầu-hệ-thống--phụ-thuộc)
3. [Hướng dẫn Cài đặt](#hướng-dẫn-cài-đặt)
4. [4 Chế Độ Hiển Thị Video (`[v]`) & Cấu Hình WM](#4-chế-độ-hiển-thị-video-v--cấu-hình-wm)
5. [Hướng dẫn Sử dụng Giao diện TUI](#hướng-dẫn-sử-dụng-giao-diện-tui)
6. [Hướng dẫn Đầy đủ 18 Lệnh CLI & Tự động hóa (`--json`)](#hướng-dẫn-đầy-đủ-18-lệnh-cli--tự-động-hóa---json)
7. [Đăng nhập Tài khoản, Đa Hồ sơ & Quyền riêng tư](#đăng-nhập-tài-khoản-đa-hồ-sơ--quyền-riêng-tư)
8. [Chế độ Portable & Lưu trữ SQLite](#chế-độ-portable--lưu-trữ-sqlite)
9. [Biến Môi Trường (Environment Variables)](#biến-môi-trường-environment-variables)
10. [Khắc phục Sự cố (Troubleshooting)](#khắc-phục-sự-cố-troubleshooting)
11. [Phát triển & Giấy phép](#phát-triển--giấy-phép)

---

## Tính năng nổi bật

| Nhóm | Tính năng chi tiết |
| :--- | :--- |
| **Giao diện TUI tối ưu** | Header 1 dòng gọn gàng, Sidebar ẩn mặc định (bật/tắt bằng `s` hoặc `Ctrl+B`), bố cục Master–Detail kèm Preview Pane hiển thị đầy đủ tiêu đề video, thanh `Now Playing` 1 dòng cố định ở đáy, hỗ trợ chuột & đa Tab (`Ctrl+T`, `Ctrl+Shift+N`, `Ctrl+W`). |
| **4 Chế độ phát Video `[v]`** | Chuyển đổi nóng 1 phím giữa **Mode A (`WID 4K`)**, **Mode B (`Side Win`)** đa màn hình, **Mode C (`Inline` Kitty HD / Unicode 13 Sextant 2×3)** và **Mode D (`Audio`)** mà không mất vị trí đang phát. |
| **Chặn quảng cáo & Tinh chỉnh YouTube** | **AdBlock** tự động, **SponsorBlock** (tự bỏ qua quảng cáo tài trợ, intro, filler… kèm Toast tương tác `1`–`4`, phím `u` quay lại đoạn vừa bỏ qua, `+`/`-` bình chọn), **DeArrow** (tiêu đề chống giật tít), **Return YouTube Dislike (RYD)**, **nhãn phát hiện video AI**, vòng lặp **A-B Repeat**, **Chapters**, **Stats for nerds** (`Shift+I`). |
| **Phụ đề song ngữ thời gian thực** | Dịch phụ đề trực tiếp qua Google Translate hoặc Bing Translator (`T` / `Shift+C`), đồng bộ giữa OSD của `libmpv` và giao diện TUI; hỗ trợ tải/xuất transcript ra `.txt`, `.srt`, `.vtt`. |
| **Cộng đồng, Live & Shorts** | **Bình luận ảo hóa** (cuộn mượt hàng nghìn bình luận, thích `l`, dịch `t`, mở rộng phản hồi `r`, viết trả lời `R`); **Live Chat** gửi/nhận thời gian thực + đếm ngược Premiere; **Shorts dọc** nạp sẵn 5 mục trong RAM để lướt tức thì. |
| **Âm nhạc & Nhận diện bài hát** | **Chế độ Audio (`vid=no`)** tiêu tốn ~0% CPU video, hiển thị ảnh bìa & lời/phụ đề song ngữ, **EQ 5 preset** (`flat`, `bass`, `voice`, `treble`, `warm`), chuẩn hóa âm lượng (**Loudness Normalization** `N`), nhận diện nhạc **YouTube Content ID + Shazam v2 thuần Rust** (`S` hoặc `stube music-id`). |
| **Tải xuống & Thư viện Offline** | Tải đa luồng bằng `yt-dlp` + `ffmpeg` (chọn độ phân giải tới 4K, đa track âm thanh `--audio-langs`, hủy tải dọn sạch tiến trình con & file `.part`). **Thư viện Offline** tự động chuyển sang chế độ ngoại tuyến khi mất mạng, trực quan hóa ổ cứng bằng **biểu đồ Donut + Bar**, khóa tải tự động khi vượt ngưỡng cảnh báo/ngưỡng khóa. |
| **LAN Cast QR** | Mở máy chủ nhận liên kết cục bộ trong mạng LAN và vẽ trực tiếp **mã QR Unicode** ngay trong terminal (`K` hoặc `stube cast`) để gửi video từ điện thoại lên máy tính. |
| **CLI Scriptable (`--json`)** | 18 lệnh con đầy đủ xuất **JSON chuẩn** ra `stdout` (không rò rỉ ký tự ANSI của TUI), phối hợp trực tiếp với `jq`, `fzf`, shell script và PowerShell pipeline. |
| **Tùy biến sâu & Đa ngôn ngữ** | **Command Palette** (`:` / `Ctrl+P`, 25 lệnh), **8 mục Cài đặt** có ô tìm kiếm nhanh, **51 phím tắt tùy chỉnh** + chế độ **Vim**, **4 giao diện** (`Catppuccin Mocha` mặc định, `Tokyo Night`, `Light`, `OLED`) + **7 màu nhấn** (`F2`/`F3`), **16 ngôn ngữ** đồng bộ 100% (`F4`). |

---

## Yêu cầu hệ thống & Phụ thuộc

### 1. Thư viện bắt buộc (`libmpv`)

StreamTube-CLI tải động `libmpv` lúc chạy (không cần biên dịch tĩnh kèm FFmpeg):

- **Windows 10/11 (x64)**: cần `libmpv-2.dll` (hoặc `mpv-2.dll`). Ứng dụng tìm theo thứ tự an toàn sau *(không quét thư mục hiện hành CWD để tránh lỗ hổng DLL hijacking)*:
  1. Cùng thư mục với `stube.exe` / `streamtube-cli.exe` *(khuyến nghị)*
  2. `%SystemRoot%\System32\libmpv-2.dll`
  3. `%ProgramFiles%\mpv\libmpv-2.dll`
- **Linux (X11 / Wayland)**: cần `libmpv.so.2` (**mpv ≥ 0.35**, khuyến nghị mạnh thay cho `libmpv.so.1` cũ để tránh lỗi đứng hình khi tua stream HLS fMP4).
  - Arch Linux: `sudo pacman -S mpv`
  - Debian / Ubuntu: `sudo apt install libmpv2`
  - Fedora: `sudo dnf install mpv-libs`

### 2. Công cụ khuyến nghị (tùy chọn)

| Công cụ | Vai trò | Nếu không cài |
| :--- | :--- | :--- |
| **`yt-dlp`** | Tải video chất lượng >360p, tải nhiều track âm thanh, làm nguồn dự phòng giải stream khi YouTube đổi chữ ký. | Vẫn phát trực tiếp được qua InnerTube + QuickJS nội bộ; tải xuống giới hạn luồng cơ bản. |
| **`ffmpeg`** | Ghép hình + tiếng cho video 1080p/4K khi tải xuống hoặc lưu Offline; trích xuất mẫu âm thanh cho **Shazam v2**. | Không ghép được video tách luồng (DASH) và không chạy được Shazam v2 audio fingerprint. |

### 3. Terminal khuyến nghị

| Nền tảng | Terminal khuyên dùng | Chế độ video mặc định tối ưu |
| :--- | :--- | :--- |
| **Windows 10/11** | **Windows Terminal**, **Alacritty**, **WezTerm** | Mode A (`WID 4K` Direct3D11) hoặc Mode B (`Side Win`) |
| **Linux (X11)** | **Alacritty**, **Kitty**, **WezTerm**, **Ghostty** | Mode A (`WID 4K` X11 subwindow) hoặc Mode C (`Kitty HD`) |
| **Linux (Wayland / Niri / Hyprland / Sway)** | **Kitty**, **Ghostty**, **WezTerm** | Mode C (`Inline Kitty HD` via `/dev/shm` 30 FPS) hoặc Mode B (`Side Win`) |
| **Linux (Wayland + Alacritty / Foot)** | **Alacritty**, **Foot** | Mode B (`Side Win`) hoặc Mode C (`Sextant 2×3` TrueColor) |
| **SSH / VPS / TTY / IDE Terminal** | Mọi terminal hỗ trợ TrueColor (24-bit) | Mode C (`Sextant 2×3` TrueColor) hoặc Mode D (`Audio`) |

> **Lưu ý với Terminal tích hợp trong IDE** (VS Code, Cursor, Antigravity, JetBrains): Trên Windows, `stube` tự động nhận diện cửa sổ IDE và tắt Mode A (`WID 4K`) để không bao giờ đè video lên vùng soạn thảo code, đồng thời vẫn cho phép dùng mượt **Mode B (`Side Win`)**, **Mode C (`Inline`)** và **Mode D (`Audio`)**.

### 4. Font khuyến nghị (hiển thị đủ 100% icon & Sextant 2×3)

`StreamTube-CLI` sử dụng **100% ký tự Unicode chuẩn** (không phụ thuộc ký tự riêng của Nerd Fonts), gồm: icon Emoji/Symbols (`🏠 📺 🔍 💾 🛡 ⚙ ★ ✓`), khung viền Box Drawing & dấu tiếng Việt, và khối **Unicode 13 *Symbols for Legacy Computing*** (`U+1FB00`–`U+1FB3B`) cho video Inline **Sextant 2×3**.

- **Windows 10/11**: Hệ thống đã có sẵn `Segoe UI Emoji` cho biểu tượng; chỉ cần dùng 1 font lập trình hỗ trợ tốt tiếng Việt và Sextant như **Cascadia Mono / Cascadia Code** *(khuyên dùng, bản ≥ 2404)*, **JetBrainsMono Nerd Font**, hoặc **Iosevka**:
  ```powershell
  winget install Microsoft.CascadiaCode
  ```
- **Linux**: Các bản cài tối giản (đặc biệt trên Arch/Niri/Hyprland/Sway) cần cài thêm font Emoji và Symbols2 để không bị hiện ô vuông `□`:
  ```bash
  # Arch Linux
  sudo pacman -S ttf-jetbrains-mono-nerd noto-fonts noto-fonts-emoji noto-fonts-extra

  # Ubuntu / Debian
  sudo apt install fonts-jetbrains-mono fonts-noto-color-emoji fonts-noto-core

  # Fedora
  sudo dnf install jetbrains-mono-fonts google-noto-emoji-color-fonts google-noto-sans-symbols2-fonts

  # Cập nhật cache font sau khi cài
  fc-cache -fv
  ```
- **Ghi chú theo Terminal**: **Kitty** & **Ghostty** tự vẽ sẵn Box Drawing + Block Elements + Sextant bằng GPU (chỉ cần cài `noto-fonts-emoji`); **WezTerm** đã tích hợp sẵn bộ font fallback đầy đủ; **Alacritty** sử dụng font fallback từ `fontconfig` sau khi cài các gói trên.

---

## Hướng dẫn Cài đặt

Dự án cung cấp **2 tên file thực thi tương đương**: `stube` (ngắn gọn, khuyên dùng hàng ngày) và `streamtube-cli`.

### Windows

#### Cách 1: Bản Portable ZIP (nhanh nhất)
1. Tải gói `streamtube-cli-<version>-windows-x86_64-portable.zip` từ mục [Releases](https://github.com/HuynhBioPatch/StreamTube-CLI/releases).
2. Giải nén **toàn bộ** gói (bao gồm `stube.exe`, `streamtube-cli.exe` và `libmpv-2.dll`) vào cùng một thư mục, ví dụ `C:\Tools\StreamTube-CLI\`.
3. Thêm thư mục đó vào biến môi trường `PATH`.
4. *(Tùy chọn)* Cài thêm `yt-dlp` và `ffmpeg`:
   ```powershell
   winget install yt-dlp.yt-dlp Gyan.FFmpeg
   ```

#### Cách 2: Scoop / WinGet / MSI
Các manifest đóng gói sẵn nằm trong thư mục `packaging/windows/`:
- **Scoop**: `packaging/windows/scoop/streamtube-cli.json`
- **WinGet**: `packaging/windows/winget/HuynhBioPatch.StreamTubeCLI.yaml`
- **MSI Installer**: `packaging/windows/streamtube-cli.wxs`

### Linux

Các gói đóng gói sẵn nằm trong thư mục `packaging/linux/`:
- **Arch Linux (AUR / `makepkg`)**:
  ```bash
  cd packaging/linux/aur
  makepkg -si
  ```
- **Debian / Ubuntu (`.deb`)**: xem `packaging/linux/deb/control` (`Depends: libmpv2 | libmpv1, libdbus-1-3, libx11-6`).
- **Fedora / RHEL (`.rpm`)**: xem `packaging/linux/rpm/streamtube-cli.spec`.
- **AppImage**: chạy `packaging/linux/appimage/build-appimage.sh` (tự nhúng sẵn `libmpv.so.2`).

### Tự biên dịch từ mã nguồn (Rust Edition 2024)

Yêu cầu Rust toolchain mới nhất (hỗ trợ **Edition 2024**, Rust ≥ 1.85).

```bash
# 1. Cài phụ thuộc hệ thống (chọn theo HĐH)
# Ubuntu / Debian:
sudo apt install build-essential pkg-config libmpv2 libdbus-1-dev libx11-dev

# Arch Linux:
sudo pacman -S base-devel pkgconf mpv dbus libx11

# Fedora:
sudo dnf install gcc pkgconf-pkg-config mpv-libs dbus-devel libX11-devel

# 2. Clone và biên dịch bản Release
git clone https://github.com/HuynhBioPatch/StreamTube-CLI.git
cd StreamTube-CLI
cargo build --release --bins
```

Sau khi biên dịch xong, file thực thi nằm tại:
- Windows: `target\release\stube.exe` và `target\release\streamtube-cli.exe` *(chép `libmpv-2.dll` vào cạnh file `.exe` hoặc đặt tại `third_party\mpv\libmpv-2.dll` khi chạy `cargo run`)*.
- Linux: `target/release/stube` và `target/release/streamtube-cli`.

### Cài đặt Tự động hoàn thành lệnh (Shell Completions)

```powershell
# PowerShell (Windows)
stube completions powershell | Out-String | Invoke-Expression
# Hoặc thêm dòng trên vào $PROFILE để bật vĩnh viễn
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

## 4 Chế Độ Hiển Thị Video (`[v]`) & Cấu Hình WM

Khi đang phát bất kỳ video nào trong TUI, nhấn **`v`** để chuyển đổi tức thì qua 4 chế độ (hoặc dùng Command Palette `:mode`, `:kitty`, `:audio`). Vị trí thời gian phát, âm lượng và phụ đề được giữ nguyên liên tục.

| Chế độ | Tên hiển thị | Cơ chế kỹ thuật | Điểm mạnh & Trường hợp sử dụng |
| :--- | :--- | :--- | :--- |
| **Mode A** | `WID 4K` (`EmbeddedWid`) | Nhúng trực tiếp `libmpv --wid` vào đúng tọa độ ô terminal (Win32 `WS_EX_NOACTIVATE` overlay với `d3d11-flip=no` + cache shader D3D11; Linux X11 child subwindow với `EventMask::NO_EVENT`). | **4K60 mượt bằng GPU**, cảm giác phát trực tiếp bên trong terminal, giữ **100% tiêu điểm bàn phím** ở TUI. Hoạt động trên Windows Terminal/Alacritty/WezTerm và Linux X11. |
| **Mode B** | `Side Win` (`PipWindow`) | Mở cửa sổ GPU phụ nằm **bên phải** màn hình (`app_id=streamtube-video`, tiêu đề `StreamTube Video — ...`, tắt auto-resize khi đổi chất lượng) kết hợp đồng bộ phím 2 chiều với TUI. | **Đa màn hình chính xác** (kể cả tọa độ âm trên Windows/X11), luôn mở trên đúng màn hình chứa terminal; hoạt động ổn định trên **Wayland (`niri`, `Hyprland`, `Sway`)**, **X11 (`i3`, `leftwm`)** và **IDE integrated terminal**. |
| **Mode C** | `Inline` (`Kitty HD` / `Sextant 2×3`) | Render từng khung hình trực tiếp vào terminal: **Kitty Graphics Protocol** (qua `/dev/shm` `t=s` 30 FPS tới 854×480 trên Kitty/Ghostty; truyền PTY `t=d` 20 FPS tới 480×270 trên WezTerm kèm DEC Mode 2026 Synchronized Output), tự động fallback sang **Unicode 13 Sextant 2×3 / Quadrant 2×2 / Half-block 1×2 TrueColor**. | Phát hoàn toàn bên trong cửa sổ terminal trên **Wayland**, **Alacritty**, **tmux**, **SSH** mà không tạo thêm cửa sổ OS nào. |
| **Mode D** | `Audio` (`AudioOnly`) | Khởi chạy `libmpv` với `vid=no`, `vo=null`. | **~0% CPU video**, tối ưu cho nghe nhạc/podcast, hiển thị ảnh bìa, phụ đề/lời bài hát song ngữ, **EQ 5 preset**, chuẩn hóa âm lượng và **Shazam v2**. |

### Quy tắc tự động chọn chế độ (`Auto`)
- **Windows (Terminal độc lập)** & **Linux X11**: mặc định chọn **Mode A (`WID 4K`)**; nếu chạy trong IDE terminal sẽ tự chuyển sang **Mode B (`Side Win`)**.
- **Linux Wayland + Kitty / Ghostty / WezTerm**: ưu tiên **Mode C (`Inline Kitty HD`)** cho cảm giác nhúng trực tiếp hoàn hảo; nhấn `v` bất cứ lúc nào để sang **Mode B (`Side Win`)** ở 4K60.
- **Linux Wayland + Alacritty / Foot**: mặc định **Mode B (`Side Win`)**, nhấn `v` để sang **Mode C (`Sextant 2×3`)**.
- **SSH / TTY**: mặc định **Mode C (`Inline Sextant 2×3`)** hoặc **Mode D (`Audio`)**.

### Cấu hình Window Manager tùy chọn cho Mode B (`Side Win`)

Mặc định Mode B đã tự động định vị sang nửa phải màn hình và giữ tiêu điểm ở terminal. Nếu bạn muốn ép quy tắc cố định trong WM tiling trên Linux, hãy thêm đoạn cấu hình tương ứng:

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

## Hướng dẫn Sử dụng Giao diện TUI

### Khởi chạy TUI

```bash
stube                                       # Mở giao diện TUI trang Khám phá
stube --incognito                           # Mở ở chế độ Ẩn danh (không ghi lịch sử)
stube "https://www.youtube.com/watch?v=..." # Mở trực tiếp video, kênh, playlist hoặc file nội bộ
```

### Command Palette (`:` hoặc `Ctrl+P`) — 25 Lệnh nhanh

Nhấn `:` hoặc `Ctrl+P` ở bất kỳ đâu để mở thanh lệnh, gõ lọc theo từ khóa và nhấn `Enter`:

| Lệnh | Tác dụng | Lệnh | Tác dụng |
| :--- | :--- | :--- | :--- |
| `:home` | Trang chủ / Khám phá (`1`) | `:quality` | Chuyển vòng độ phân giải (`360p`..`2160p`) |
| `:subs` | Kênh đăng ký (Subscriptions) | `:cc` | Bật/tắt phụ đề (`c`) |
| `:channels` | Quản lý danh sách kênh đăng ký | `:sub-translate` | Bật/tắt dịch phụ đề song ngữ |
| `:library` | Thư viện & Playlist cá nhân | `:loop` | Bật/tắt lặp lại video |
| `:history` | Lịch sử xem & tìm kiếm | `:shazam` | Nhận diện bài hát qua Shazam v2 |
| `:downloads` | Hàng đợi Tải xuống | `:cast` | Mở máy chủ LAN Cast QR |
| `:offline` | Thư viện Offline (`4`) | `:theme` | Đổi giao diện & màu nhấn (`F2`) |
| `:settings` | Cài đặt hệ thống (`5`) | `:lang` | Đổi ngôn ngữ giao diện (`F4`) |
| `:play` | Phát / Tạm dừng (`Space`) | `:incognito` | Bật/tắt chế độ Ẩn danh |
| `:audio` | Bật/tắt chế độ Audio-only | `:vim` | Bật/tắt điều hướng Vim (`j/k/h/l`) |
| `:kitty` | Chuyển ngay sang `Inline (Kitty HD)` | `:sidebar` | Ẩn/hiện Sidebar (`s` / `Ctrl+B`) |
| `:mode` | Chuyển vòng 4 chế độ video (`v`) | `:help` / `:quit` | Mở trợ giúp (`?`) / Thoát (`q`) |

### Bảng Phím tắt TUI Đầy đủ

#### 1. Điều hướng Toàn cục & Chuyển trang
| Phím | Chức năng |
| :--- | :--- |
| `:` hoặc `Ctrl+P` | Mở **Command Palette** |
| `1` | Trang **Khám phá / Trang chủ** *(nếu đang có Toast hành động, phím `1`–`4` ưu tiên kích hoạt nút trên Toast)* |
| `2` | Quay lại trang **Đang phát (Watch)** |
| `3` | Trang **Shorts** |
| `4` | Trang **Offline** *(nhấn `4` lần nữa để chuyển qua lại giữa **Offline ↔ Tải xuống**)* |
| `5` hoặc `Ctrl+,` | Trang **Cài đặt (8 mục)** |
| `s` hoặc `Ctrl+B` | Bật / tắt **Sidebar** bên trái *(ẩn mặc định)* |
| `/` hoặc `Ctrl+O` | Tập trung ô **Tìm kiếm / Dán URL YouTube** |
| `v` | Chuyển vòng **4 Chế độ Video** (A → B → C → D) |
| `Tab` / `Shift+Tab` | Chuyển vùng tiêu điểm (`Nội dung ↔ Sidebar ↔ Tìm kiếm`) |
| `Ctrl+T` / `Ctrl+Shift+N` / `Ctrl+W` | Mở Tab mới / Mở Tab Ẩn danh mới / Đóng Tab hiện tại |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Chuyển Tab kế tiếp / Tab trước |
| `Alt+←` / `Alt+→` / `Ctrl+R` | Quay lại / Tiến tới / Tải lại trang hiện tại |
| `m` hoặc `F10` | Mở **Menu ngữ cảnh** cho video/mục đang chọn |
| `g` *(khi tắt Vim)* hoặc `Alt+L` | Mở hộp thoại **Ngôn ngữ & Dịch nhanh** |
| `F1` hoặc `?` | Mở bảng **Trợ giúp & 51 Phím tắt** |
| `F2` / `F3` / `F4` | Đổi vòng **Theme** (4 chủ đề) / **Màu nhấn** (7 màu) / **Ngôn ngữ** (16 ngôn ngữ) |
| `Esc` | Đóng hộp thoại / hủy tìm kiếm / trả tiêu điểm về nội dung |
| `q` hoặc `Ctrl+Q` / `Ctrl+C` | Thoát sạch (tự khôi phục terminal raw mode & tắt `libmpv`) |

#### 2. Khi đang duyệt Danh sách Video / Kênh / Playlist
| Phím | Chức năng |
| :--- | :--- |
| `↑` `↓` `←` `→` / `Home` / `End` / `PgUp` / `PgDn` | Di chuyển danh sách & cuộn trang |
| `j` `k` `h` `l` / `g` / `G` / `Ctrl+D` / `Ctrl+U` | Điều hướng kiểu **Vim** *(khi bật chế độ Vim bằng `:vim` hoặc Cài đặt)* |
| `Enter` | Mở xem video/kênh/playlist đang chọn |
| `Ctrl+Enter` hoặc `Alt+Enter` | Mở mục đang chọn trong **Tab nền** |
| `a` | Nghe **Audio-only** ngay cho video đang chọn |
| `d` | Thêm video đang chọn vào hàng đợi **Tải xuống** |
| `f` | Mở bộ lọc *(Tìm kiếm, Quản lý kênh, Playlist, Lịch sử, Offline, Cài đặt)* |
| `c` *(trang Subscriptions)* | Mở trang **Quản lý kênh đăng ký** *(trong đó `s` quét kênh chết/ngừng hoạt động, `p` ghim yêu thích, `x`/`Del` hủy đăng ký)* |
| `P` / `S` *(trang Playlist)* | Phát tất cả / Trộn ngẫu nhiên toàn bộ Playlist *(playlist cục bộ hỗ trợ `K`/`J` đổi thứ tự, `x`/`Del` xóa)* |

#### 3. Màn hình Xem Video (`Watch`) & Điều khiển `libmpv`
| Phím | Chức năng |
| :--- | :--- |
| `Space` hoặc `k` | Phát / Tạm dừng |
| `←` / `→` | Tua lùi / Tua tới nhanh (theo bước cài đặt, mặc định 5 giây) |
| `j` / `l` | Tua lùi 10 giây / Tua tới 10 giây *(ngoài tab Bình luận)* |
| `↑` / `↓` | Tăng / Giảm âm lượng |
| `m` | Tắt tiếng / Bật tiếng (Mute) |
| `v` | Chuyển vòng 4 chế độ Video (`WID 4K` / `Side Win` / `Inline` / `Audio`) |
| `a` | Bật/tắt chế độ **Audio-only** |
| `c` | Bật / tắt phụ đề (CC) |
| `T` hoặc `Shift+C` | Bật / tắt **dịch phụ đề song ngữ thời gian thực** |
| `<` / `>` / `Backspace` | Giảm tốc độ / Tăng tốc độ / Đặt lại tốc độ `1.0x` |
| `Ctrl+Shift+↑` / `Ctrl+Shift+↓` | Tăng / Giảm độ phân giải video |
| `,` / `.` | Lùi 1 khung hình / Tiến 1 khung hình |
| `Ctrl+←` / `Ctrl+→` | Chương (Chapter) trước / sau |
| `Shift+N` / `Shift+P` | Video kế tiếp / trước trong hàng đợi |
| `Shift+L` | Bật / tắt lặp lại video (Loop) |
| `Shift+A` / `Shift+B` / `Shift+X` | Đánh dấu điểm A / điểm B / Xóa vòng lặp **A-B Repeat** |
| `Shift+S` | Chụp ảnh màn hình video (Screenshot) |
| `Shift+E` | Nhảy tới thời điểm trực tiếp (Jump to Live) |
| `f` / `t` / `'` / `i` / `z` / `r` | Toàn màn hình / Chế độ Rạp hát / Lấp đầy / Miniplayer / Tỷ lệ khung hình / Xoay video |
| `Shift+I` | Bật / tắt **Stats for nerds** (codec, FPS, bitrate, cache, mất khung hình) |
| `e` / `N` | Chuyển vòng **EQ** (`flat`/`bass`/`voice`/`treble`/`warm`) / Bật **Loudness Normalization** |
| `u` / `+` / `-` | **SponsorBlock**: Quay lại đoạn vừa bỏ qua (Unskip) / Upvote / Downvote |
| `S` | Nhận diện bài hát đang phát bằng **Shazam v2** |
| `K` | Mở hộp thoại **LAN Cast QR** |
| `t` / `l` / `r` / `R` *(tab Bình luận)* | Dịch bình luận / Thích / Mở rộng phản hồi / Viết trả lời |
| `i` *(tab Live Chat)* | Nhập và gửi tin nhắn **Live Chat** |

#### 4. Trang Shorts, Tải xuống, Offline & Cài đặt
- **Shorts (`3`)**: `↑`/`k` (Short trước), `↓`/`j` (Short kế), `Space` (Phát/Tạm dừng), `c` (Bật/tắt Bình luận), `a` (Tự chuyển Short), `v` (Đổi chế độ video), `T` (Dịch phụ đề), `S` (Shazam v2), `K` (LAN Cast), `t` (Dịch bình luận khi mở khung bình luận).
- **Tải xuống (`4`)**: `a` (Nhập URL cần tải), `l` (Chọn mã ngôn ngữ âm thanh), `f` (Đổi định dạng), `c` (Hủy & xóa file `.part`), `r` (Thử lại), `x`/`Del` (Xóa khỏi danh sách).
- **Offline (`4`)**: `f` (Lọc danh sách), `c` (Hủy tải offline), `x`/`Del` (Xóa bản lưu offline).
- **Cài đặt (`5`)**: `f` (Tìm kiếm toàn bộ cài đặt & 51 phím tắt), `1`–`8` (Chuyển nhanh 8 mục cài đặt), `←`/`→` (Thay đổi giá trị), `Enter` (Sửa / Ghi nhận phím tắt mới), `r` (Đặt lại phím tắt mặc định), `Backspace`/`Del` (Xóa gán phím tắt).

### 8 Mục Cài đặt & 16 Ngôn ngữ

1. **Appearance & Language**: 4 chủ đề (`Catppuccin Mocha`, `Tokyo Night`, `Light`, `OLED`), 7 màu nhấn (`Red`, `Pink`, `Purple`, `Blue`, `Teal`, `Green`, `Amber`), giao thức hiển thị ảnh, chế độ Vim, 16 ngôn ngữ.
2. **Player & Subtitles**: chất lượng mặc định, giải mã phần cứng (`hwdec`), bước tua, EQ, chuẩn hóa âm lượng, ngôn ngữ & động cơ dịch phụ đề (`Google`/`Bing`), chế độ video mặc định.
3. **SponsorBlock & Filters**: cấu hình hành động cho từng danh mục SponsorBlock, DeArrow, RYD, bộ lọc từ khóa & kênh bị chặn.
4. **Downloads & External**: thư mục tải xuống, mẫu tên file (`{title}`, `{channel}`, `{id}`), định dạng mặc định, trình phát ngoài tự động dò (VLC, mpv, PotPlayer…).
5. **Offline Storage**: thư mục lưu trữ offline, mức chất lượng (`low`, `medium`, `high`, `max`), ngưỡng cảnh báo (%) và ngưỡng khóa ổ cứng (%).
6. **Shortcuts (51)**: ghi phím trực tiếp cho toàn bộ 51 thao tác (tự động phát hiện xung đột phím).
7. **Accounts & Profiles**: đăng nhập Google OAuth TV, kết nối Browser CDP / nhập `cookies.txt`, quản lý đa hồ sơ (Profiles).
8. **Backup & Privacy**: xuất/nhập bản sao lưu, proxy (`http://` / `socks5://`), ẩn danh, kiểm tra đường dẫn dữ liệu & trạng thái Portable.

**16 ngôn ngữ giao diện đầy đủ (`missing = 0`)**:
Tiếng Việt (`vi`), English (`en`), Español Latinoamérica (`es-419`), Русский (`ru`), Français (`fr`), Deutsch (`de`), Türkçe (`tr`), 日本語 (`ja`), 简体中文 (`zh-CN`), 繁體中文 (`zh-TW`), العربية (`ar`), Polski (`pl`), Português Brasil (`pt`), Українська (`uk`), Azərbaycanca (`az`), Қазақша (`kk`).

---

## Hướng dẫn Đầy đủ 18 Lệnh CLI & Tự động hóa (`--json`)

### Cờ toàn cục (Global Flags)
- `--json`: Xuất JSON hợp lệ ra `stdout` (không có mã màu ANSI hay giao diện TUI), sẵn sàng nối vào `jq`, `fzf` hoặc script.
- `--no-color`: Tắt màu ANSI (tự động tôn trọng biến `NO_COLOR`).
- `--incognito`: Chạy phiên ẩn danh tạm thời trong RAM (không lưu lịch sử xem/tìm kiếm, che thông tin tài khoản).

### Danh sách 18 Lệnh con

| Lệnh | Bí danh (Alias) | Mô tả |
| :--- | :--- | :--- |
| `stube search <từ khóa>` | `s` | Tìm video, kênh, playlist với bộ lọc đầy đủ (`--sort`, `--date`, `--kind`, `--duration`, `--hd`, `--4k`, `--hdr`, `--live`, `--subtitles`, `--cc`, `--play`, `--listen`) |
| `stube info <URL\|ID>` | — | Xem metadata đầy đủ, danh sách chất lượng, track phụ đề, đoạn SponsorBlock, số Dislike (RYD), tiêu đề DeArrow, trạng thái Offline |
| `stube watch <URL\|ID\|FILE>` | `w`, `play` | Phát video, livestream, playlist hoặc file nội bộ (`-q`, `--window`, `--pip`, `--inline`, `--external`, `-a`, `--sub`, `--sub-translate`, `--start`, `--speed`, `--eq`, `--no-sponsorblock`, `--loop`, `--offline`) |
| `stube listen <URL\|ID\|TỪ_KHÓA>` | `l`, `music` | Phát chỉ âm thanh (`vid=no`); nếu truyền từ khóa sẽ tự tìm và phát kết quả đầu tiên |
| `stube shorts [URL\|ID]` | — | Duyệt hoặc phát luồng Shorts (`--channel`, `--list`, `-n`, `-a`) |
| `stube subs` | `sub`, `subscriptions` | Xem feed đăng ký (`--live`, `--upcoming`, `--new`, `--inactive [N]`, `--dead`, `--channels`, `--refresh`, `--scan`, lệnh con `add`, `remove`, `prune-dead`) |
| `stube channel <TARGET>` | `ch` | Xem kênh theo tab (`--tab videos\|shorts\|live\|playlists\|featured`) hoặc tìm trong kênh (`--search`) |
| `stube playlist [TARGET]` | `pl` | Xem hoặc phát playlist YouTube / playlist cục bộ (`--local`, `--play`, `--listen`, `--shuffle`) |
| `stube dl <URL\|ID>` | `download` | Tải video/audio (`-f`, `-a`, `--audio-kbps`, `--audio-langs`, `-o`) hoặc xuất phụ đề (`--transcript` / `--subs txt\|srt\|vtt`, `--lang`) |
| `stube offline` | — | Quản lý thư viện ngoại tuyến: `list`, `save`, `play`, `status`, `delete`, `clean [--all]` |
| `stube music-id <URL\|ID>` | `shazam` | Nhận diện nhạc bằng YouTube Content ID + Shazam v2 (`--at MM:SS`, `--shazam-only`) |
| `stube translate [TEXT]` | `tr` | Dịch văn bản trực tiếp hoặc đọc từ `stdin` pipe (`--from`, `--to`, `--engine google\|bing`) |
| `stube cast [URL\|ID]` | — | Khởi động máy chủ LAN Cast và in mã QR Unicode (`--ip`, `--no-wait`) |
| `stube auth` | — | Quản lý tài khoản & hồ sơ: `login`, `browser`, `cookies <path>`, `logout`, `status`, `profile [list\|create\|delete]` |
| `stube import <PATH>` | — | Nhập dữ liệu từ Backup JSON, YouTube Takeout, NewPipe, OPML, FreeTube (`--format auto\|backup\|takeout\|freetube\|freetube-blocked`) |
| `stube export <PATH>` | — | Xuất sao lưu toàn bộ (`.json`) hoặc danh sách kênh đăng ký (`.json`, `.csv`, `.opml`, `.xml`) |
| `stube config` | — | Quản lý cài đặt: `show`, `get <key>`, `set <key> <value>`, `path`, `reset` |
| `stube completions <SHELL>` | — | Sinh script tự hoàn thành lệnh (`powershell`, `bash`, `zsh`, `fish`, `elvish`) |

### Ví dụ thực tế

```bash
# 1. Tìm kiếm nâng cao & lọc bằng jq + fzf rồi phát ngay ở 1080p có phụ đề song ngữ
stube search "rust async" --sort views --duration long --4k --json \
  | jq -r '.items[] | "\(.id)\t\(.title)"' \
  | fzf --with-nth=2.. \
  | cut -f1 \
  | xargs -r -I{} stube watch {} -q 1080 --sub en --sub-translate --sub-target vi

# 2. Kiểm tra nhanh metadata, RYD dislikes, DeArrow và SponsorBlock dạng JSON
stube info dQw4w9WgXcQ --json | jq '{title, dearrow_title, dislikes, qualities, sb_count: (.sponsorblock | length)}'

# 3. Nghe nhạc nền không cần tìm link (tự tìm kết quả đầu + EQ bass + lặp lại)
stube listen "lofi hip hop study beats" --eq bass --loop

# 4. Tải video 1080p kèm 2 track âm thanh tiếng Việt + tiếng Anh
stube dl dQw4w9WgXcQ -f 1080 --audio-langs vi,en -o ~/Videos

# 5. Xuất phụ đề SRT tiếng Việt
stube dl dQw4w9WgXcQ --transcript srt --lang vi

# 6. Lưu video vào Thư viện Offline và kiểm tra dung lượng ổ cứng
stube offline save dQw4w9WgXcQ -q high
stube offline status
stube offline play dQw4w9WgXcQ

# 7. Quét các kênh đã đăng ký để xem ai đang Live hoặc kênh nào đã xóa
stube subs --live --refresh
stube subs --scan --dead
stube subs prune-dead

# 8. Nhận diện bài hát tại phút 01:25 của video bằng Shazam v2
stube music-id dQw4w9WgXcQ --at 01:25

# 9. Dịch nhanh nội dung từ pipe (stdin) sang tiếng Việt
echo "Zero-cost abstractions in Rust" | stube tr --to vi --engine google

# 10. Mở LAN Cast QR để gửi video từ điện thoại qua cùng Wi-Fi
stube cast

# 11. Xem & sửa cấu hình nhanh bằng CLI
stube config path
stube config set default_quality 1440
stube config set app_language vi
```

---

## Đăng nhập Tài khoản, Đa Hồ sơ & Quyền riêng tư

### Xác thực YouTube
StreamTube-CLI không bắt buộc đăng nhập để xem, tìm kiếm, tải xuống hay đăng ký kênh cục bộ. Khi cần đồng bộ tài khoản hoặc vượt giới hạn kiểm tra bot/giới hạn độ tuổi của YouTube, bạn có 3 cách:

1. **YouTube TV OAuth** *(khuyên dùng cho đồng bộ tài khoản)*:
   ```bash
   stube auth login           # Hiển thị mã thiết bị và tự mở trình duyệt xác nhận
   stube auth login --no-browser  # Dùng trên SSH / máy không có trình duyệt
   ```
2. **Kết nối phiên trình duyệt (Browser CDP)**:
   ```bash
   stube auth browser         # Hỗ trợ cả proxy có xác thực
   ```
3. **Nhập file `cookies.txt` định dạng Netscape**:
   ```bash
   stube auth cookies /duong/dan/cookies.txt
   ```

Kiểm tra trạng thái hoặc đăng xuất:
```bash
stube auth status
stube auth logout          # Đăng xuất TV OAuth
stube auth logout --browser # Ngắt phiên cookie trình duyệt
stube auth logout --all    # Đăng xuất cả hai
```

### Đa Hồ sơ (Channel Profiles)
Nhóm các kênh đăng ký theo chủ đề riêng (ví dụ: Công việc, Lập trình, Âm nhạc):
```bash
stube auth profile create "Rust & Linux" --color 3ea6ff
stube auth profile list
stube auth profile delete 2
```

### Chế độ Ẩn danh (Incognito)
Chạy `stube --incognito`, nhấn `Ctrl+Shift+N` hoặc gõ `:incognito` trong TUI: toàn bộ phiên lưu trong bộ nhớ tạm, không ghi vào lịch sử SQLite và không gắn danh tính tài khoản.

---

## Chế độ Portable & Lưu trữ SQLite

StreamTube-CLI sử dụng chung lược đồ SQLite (`streamtube.db`) và tệp cấu hình (`settings.json`) **tương thích 100% hai chiều** với **Stream-Tube-Desktop**.

### Đường dẫn mặc định (Standard Mode)
- **Windows**: `%APPDATA%\StreamTube\`
- **Linux**: `~/.local/share/StreamTube/`

Các tệp bên trong thư mục dữ liệu:
- `streamtube.db` — Cơ sở dữ liệu SQLite (kênh đăng ký, lịch sử, tiến độ xem, playlist cục bộ, hồ sơ, danh sách chặn).
- `settings.json` — Tệp cấu hình người dùng & 51 phím tắt tùy chỉnh.
- `playback-cache/` — Bộ nhớ đệm demuxer trên ổ cứng cho `libmpv`.
- `shader-cache/` — Bộ nhớ đệm GPU shader giúp mở video lần sau tức thì.

### Chế độ Portable (Chạy từ USB / Thư mục độc lập)
Tạo một tệp rỗng tên **`streamtube-cli.portable`** (hoặc **`streamtube.portable`** nếu dùng chung thư mục với `Stream-Tube-Desktop`) đặt ngay cạnh file thực thi `stube` / `streamtube-cli`:

```text
StreamTube-CLI/
├── stube.exe                   # (hoặc stube trên Linux)
├── libmpv-2.dll                # (Windows)
├── streamtube-cli.portable     # Tệp đánh dấu kích hoạt chế độ Portable
├── config/                     # Tự động tạo: chứa streamtube.db & settings.json
└── offline/                    # Tự động tạo: chứa toàn bộ video lưu Offline
```

*(Tệp đánh dấu cũ `portable.txt` đặt dữ liệu vào `Data/` vẫn được hỗ trợ tương thích ngược.)*

Kiểm tra đường dẫn thực tế đang dùng bất kỳ lúc nào:
```bash
stube config path
```

---

## Biến Môi Trường (Environment Variables)

| Biến | Giá trị mẫu | Tác dụng |
| :--- | :--- | :--- |
| `STREAMTUBE_DATA_DIR` | `D:\MyTubeData` | Ghi đè thư mục lưu `streamtube.db` và `settings.json` (ưu tiên cao nhất, tiện tách profile độc lập). |
| `STUBE_IMAGE_PROTOCOL` | `kitty`, `sixel`, `iterm2`, `sextant`, `quadrant`, `halfblock` | Ép giao thức hiển thị ảnh thumbnail & video nội tuyến trong TUI thay vì tự động dò. |
| `STREAMTUBE_MPV_LOG` | `C:\Temp\mpv.log` hoặc `/tmp/mpv.log` | Ghi toàn bộ log chi tiết của `libmpv` ra tệp để chẩn đoán lỗi phát video/GPU. |
| `STREAMTUBE_PERF` | `1` | Ghi log đo thời gian phản hồi/render ra `stderr` để kiểm tra hiệu năng. |
| `NO_COLOR` | `1` | Tắt màu ANSI ở đầu ra CLI (tương đương cờ `--no-color`). |
| `WINDOWID` | `0x04a00003` | Chỉ định rõ X11 parent window ID cho Mode A (`WID 4K`) trên Linux X11 nếu terminal không tự xuất. |

---

## Khắc phục Sự cố (Troubleshooting)

### 1. Lỗi thiếu `libmpv-2.dll` (Windows) hoặc `libmpv.so.2` (Linux)
- **Windows**: Đảm bảo đã giải nén toàn bộ ZIP và `libmpv-2.dll` nằm **cùng thư mục** với `stube.exe` (không chỉ để ở thư mục làm việc hiện hành).
- **Linux**: Cài bản `libmpv2` / `mpv ≥ 0.35`. Nếu hệ thống chỉ có `libmpv.so.1` cũ, việc tua video HLS có thể bị treo do giới hạn FFmpeg 4.4 — hãy nâng cấp gói `mpv` của distro hoặc dùng bản AppImage.

### 2. Chế độ `WID 4K` (Mode A) không khả dụng hoặc chạy trong IDE / Wayland
- Trên **Wayland thuần** (không phải X11), giao thức Wayland không cho phép tiến trình ngoài nhúng subwindow vào cửa sổ terminal khác — hãy dùng **Mode C (`Inline Kitty HD`)** trên Kitty/Ghostty/WezTerm hoặc nhấn `v` sang **Mode B (`Side Win`)**.
- Trong **IDE integrated terminal** (VS Code, Cursor, Antigravity, JetBrains), Mode A được tự động vô hiệu hóa để bảo vệ khung soạn thảo code. Hãy mở `stube` trong **Windows Terminal** / **Alacritty** / **WezTerm** nếu muốn dùng Mode A, hoặc dùng Mode B (`Side Win`) ngay trong IDE.

### 3. Video `Inline` (Mode C) không nét hoặc lỗi trên Alacritty / SSH / tmux
- `Alacritty` không hỗ trợ Kitty Graphics Protocol nên `stube` tự động dùng **Unicode 13 Sextant 2×3 TrueColor** (cần font chữ hỗ trợ khối ký tự *Symbols for Legacy Computing*, ví dụ Nerd Fonts / Cascadia Code / JetBrains Mono mới).
- Nếu muốn hình ảnh sắc nét 30 FPS ngay trong terminal, hãy dùng **Kitty**, **Ghostty** hoặc **WezTerm**.
- Nếu terminal bị nhận diện nhầm giao thức ảnh, thử đặt biến môi trường `STUBE_IMAGE_PROTOCOL=sextant` (hoặc `kitty`).

### 4. YouTube báo lỗi xác minh bot hoặc không tải được >360p
- Cài `yt-dlp` và `ffmpeg` trong `PATH` để hỗ trợ tải chất lượng cao và dự phòng khi YouTube thay đổi chữ ký stream.
- Kết nối cookies trình duyệt qua `stube auth browser` hoặc `stube auth cookies cookies.txt` (hoặc đăng nhập `stube auth login`) để bỏ cảnh báo bot / xem video giới hạn độ tuổi.

### 5. Thu thập log chẩn đoán lỗi phát video
```powershell
# PowerShell (Windows)
$env:STREAMTUBE_MPV_LOG = "$env:TEMP\stube-mpv.log"
stube
```
```bash
# Bash / Zsh (Linux)
STREAMTUBE_MPV_LOG=/tmp/stube-mpv.log stube
```

---

## Phát triển & Giấy phép

### Kiểm tra chất lượng mã nguồn
```bash
cargo check --workspace
cargo clippy --workspace --tests
cargo test
```

### Giấy phép

Dự án được phát hành theo giấy phép **GNU General Public License v3.0 (GPL-3.0)**. Xem chi tiết toàn văn tại tệp [LICENSE](LICENSE).
