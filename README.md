# StreamTube-CLI (`stube`)

> **Mang trọn vẹn 100% sức mạnh của Stream-Tube-Desktop vào Terminal — không quảng cáo, 0% CPU khi nhàn rỗi, viết bằng Rust (Edition 2024).**

[English (README.en.md)](README.en.md)

---

## Điểm Nổi Bật

- **Mô hình Hai Chế Độ trong một tệp thực thi duy nhất (`stube` / `streamtube-cli`)**:
  - Gõ `stube` để mở **Giao diện TUI chuẩn Terminal (`ratatui`)**: tối giản, ưu tiên bàn phím (**Command Palette `:` / `Ctrl+P`**, phím chuyển trang nhanh `1`–`5`, **Chế độ phím Vim**), bố cục **Master–Detail + Preview Pane** hiển thị trọn tiêu đề video, **Header 1 dòng**, ẩn Sidebar mặc định để lấy 100% chiều ngang, và **thanh Now Playing 1 dòng** ở đáy không che nội dung.
  - Gõ `stube <lệnh>` để chạy tức thì ở chế độ **CLI / `--json`**, lý tưởng cho `jq`, `fzf`, script tự động hóa hoặc chạy qua SSH.
- **4 Chế Độ Hiển Thị Video Chuyển Nóng Bằng 1 Phím (`[v]`)**:
  1. **Chế độ A — Nhúng `libmpv --wid` Khớp Tọa Độ Ô Terminal (4K60 HDR)**:
     - Trên **Windows**: cửa sổ GPU không viền với `WS_EX_NOACTIVATE` chạy trên luồng Win32 message-pump riêng (không treo khi phóng to/thu nhỏ cửa sổ), giữ 100% tiêu điểm phím cho TUI.
     - Trên **Linux X11 (`i3`, `leftwm`, `bspwm`, `dwm`, `awesomewm`, ...)**: tạo *child window* gắn trực tiếp vào `$WINDOWID` — không bị Tiling WM chia tile, tự ẩn/hiện theo workspace.
  2. **Chế độ B — Cửa sổ nổi PiP Không Viền (tối ưu cho Wayland `niri` / `Hyprland` / `Sway` & đa màn hình)**: đồng bộ phím tắt 2 chiều tức thì + tự động float/ghim qua `niri msg` / `hyprctl` / `swaymsg`.
  3. **Chế độ C — Video Nội Tuyến Thuần Terminal**:
     - **Kitty Graphics Protocol HD (`/dev/shm` `t=s`)** trên **Kitty**, **Ghostty**, **WezTerm**: phát video pixel thật khớp 100% tọa độ ô terminal ngay cả trên Wayland thuần (`niri`, `Hyprland`, `Sway`) mà không cần `--wid`!
     - Tự động fallback sang **Unicode 13 Sextant (`2×3`) 24-bit TrueColor** (nét gấp 3 lần Half-block — tối ưu cho Alacritty & SSH).
  4. **Chế độ D — Thuần Âm Thanh / Music Mode (`vid=no`)**: ~0% CPU hình ảnh, hiển thị ảnh bìa, phụ đề/lời dịch trực tiếp, EQ, chuẩn hóa âm lượng và nhận diện nhạc Shazam v2.
- **Bảo Toàn 100% Ma Trận Tính Năng Của Bản Desktop**:
  - **Chặn quảng cáo**, **SponsorBlock** (tự bỏ qua, tắt tiếng, hỏi, Toast tương tác `Unskip` / `Upvote` / `Downvote`), **DeArrow**, **Return YouTube Dislike** và **Gắn nhãn Video AI**.
  - **Dịch phụ đề thời gian thực & Song ngữ** (Google + Bing fallback) hiển thị cả trong khung video nội tuyến lẫn đồng bộ OSD cho cửa sổ `mpv` rời, kèm menu Dịch nhanh `🌐`.
  - **Bình luận ảo hóa (>1.000 bình luận cuộn tức thì)** hỗ trợ **Hàng đầu / Theo mốc thời gian (Timed) / Mới nhất**, dịch từng bình luận, thả thích, xem/đăng câu trả lời, và **Mô tả tương tác** (chặn link độc hại, nhảy timestamp).
  - **Live Chat thời gian thực** (Top/All chat, gửi tin nhắn, dịch tự động theo lô hoặc từng tin, huy hiệu Owner/Mod/Member/Super Chat) + **Màn hình chờ Công chiếu** đếm ngược theo múi giờ máy.
  - **Shorts dọc trong Terminal** với **Preload 5 Shorts vào RAM**, tự lướt, giữ nguyên **ngữ cảnh Shorts của kênh**, và khung bình luận cạnh bên.
  - Thẻ ***Nhạc trong video này* (Content ID)** + **Nhận diện nhạc Shazam v2 thuần Rust** + hộp thoại **LAN Cast** kèm **mã QR Unicode** quét trực tiếp từ điện thoại.
  - **Thư viện Video Offline** (tự chuyển sang chế độ Offline khi mất mạng, bảng quản lý dung lượng ổ đĩa với **Biểu đồ Thanh & Biểu đồ Vòng/Donut TUI**, cảnh báo & khóa lưu khi chạm ngưỡng %) và **Trang Tải xuống đa luồng** (`yt-dlp` + `FFmpeg`, chọn nhiều luồng âm thanh, xuất bản chép lời `.srt`/`.vtt`/`.txt`, hủy sạch tiến trình & tệp `.part`).
  - **Cài đặt 8 mục** có ô tìm kiếm tức thì, **Trình duyệt chọn thư mục/tệp ngay trong TUI**, tự nhận diện trình phát ngoài, **trình ghi 51 phím tắt tùy chỉnh** + phím Vim, **đa Hồ sơ (Profiles)**, **đăng nhập OAuth TV & kết nối Trình duyệt CDP** (hỗ trợ proxy có mật khẩu), **Nhập/Xuất** (JSON, Google Takeout, FreeTube, OPML), đồng bộ **16 ngôn ngữ** (`missing = 0`), và **Chế độ Portable** (`streamtube-cli.portable`, tương thích ngược SQLite với `Stream-Tube-Desktop`).

---

## Minh Họa Giao Diện TUI (Terminal-Native)

```text
 ▶ StreamTube ▸ Trang chủ   / Tìm kiếm hoặc dán link YouTube...              [: Cmd] [?]
┌────────────────────────────────────────────────────────┬───────────────────────────────┐
│ ▸ Lập trình Rust Systems 2024 [OFF]              18:42 │ ┌───────────────────────────┐ │
│   Fireship • 420K lượt xem • 2 ngày trước • ▶ 35%      │ │   [Thumbnail Preview]     │ │
│   Xây dựng TUI không tốn CPU với Ratatui         24:10 │ │   (Kitty/Sixel/Sextant)   │ │
│   No Boilerplate • 180K lượt xem • 1 tuần trước        │ └───────────────────────────┘ │
│   Live Coding StreamTube-CLI [LIVE]            ● LIVE  │ Lập trình Rust Systems 2024   │
│   HuynhBioPatch • 1.2K đang xem                        │ Fireship • 18:42 • 420K views │
│                                                        │ ━━━━━━━━━───────────────────  │
│                                                        │ Enter:Xem a:Nhạc m:Menu d:Tải │
└────────────────────────────────────────────────────────┴───────────────────────────────┘
 ♪ ⏸ Lập trình Rust Systems — Fireship                 [06:15/18:42] [Enter:Watch] [×]
 1-5:Trang  /:Tìm  ::Cmd  m:Menu  ?:Phím tắt  q:Thoát          [VIM] [🖼 Kitty] [Dark]
```

---

## Danh Sách Lệnh CLI (`stube`)

| Lệnh | Công dụng |
|---|---|
| `stube` | Mở giao diện TUI đầy đủ (tự khôi phục các tab đã ghim) |
| `stube <URL\|ID>` | Mở và phát ngay một video, livestream hoặc danh sách phát |
| `stube watch <URL\|ID> [--quality 1080] [--inline\|--window\|--pip] [--sub vi] [--sub-translate]` | Phát video trực tiếp từ CLI kèm điều khiển phím & SMTC/MPRIS |
| `stube listen <URL\|ID\|từ_khóa>` | Nghe nhạc / podcast thuần âm thanh (`vid=no`) |
| `stube search "<từ khóa>" [--sort views\|date] [--4k] [--live] [--json] [--play]` | Tìm kiếm xuất bảng ANSI hoặc JSON cho `jq`/`fzf` |
| `stube shorts [ID] [--channel @handle]` | Lướt Shorts từ dòng lệnh |
| `stube subs [--live\|--upcoming\|--new\|--inactive\|--dead] [--refresh] [--json]` | Xem kênh đăng ký, kênh đang Live, sắp công chiếu hoặc lọc kênh chết |
| `stube channel <ID\|@handle>` | Xem video, livestream, shorts hoặc tìm kiếm trong kênh |
| `stube playlist <ID\|URL>` | Xem hoặc phát danh sách phát YouTube & cục bộ |
| `stube dl <URL\|ID> [--format 1080\|audio] [--audio-langs vi,en] [--transcript srt\|vtt\|txt]` | Tải video, nhiều luồng âm thanh hoặc bản chép lời |
| `stube offline [list\|save <ID>\|play <ID>\|status\|clean]` | Quản lý thư viện Offline & kiểm tra dung lượng ổ đĩa |
| `stube music-id <URL\|ID> [--at 01:25]` | Liệt kê nhạc Content ID hoặc nhận diện bằng Shazam v2 |
| `stube translate "<văn bản>" [--from auto] [--to vi] [--engine google\|bing]` | Dịch nhanh hoặc nhận qua pipe (`cat sub.txt \| stube translate --to vi`) |
| `stube cast` | Mở máy chủ LAN Cast nội bộ và in mã QR Unicode lên terminal |
| `stube auth [login\|browser\|logout\|status\|profile]` | Quản lý OAuth TV, cookies trình duyệt và Hồ sơ kênh |
| `stube import <tệp>` / `stube export <tệp>` | Nhập/Xuất sao lưu JSON, Takeout CSV, FreeTube `.db`, OPML |
| `stube completions <powershell\|bash\|zsh\|fish>` | Sinh tập lệnh tự động hoàn thành cho shell |

---

## Phím Tắt Nhanh Trong TUI

| Phím | Chức năng |
|---|---|
| `:` hoặc `Ctrl+P` | Mở **Command Palette** (chạy nhanh 24 lệnh: `:home`, `:subs`, `:audio`, `:mode`, `:shazam`, `:cast`, `:theme`, ...) |
| `1` – `5` | Chuyển trang tức thì: `1` Trang chủ, `2` Kênh đăng ký, `3` Thư viện, `4` Tải xuống, `5` Cài đặt |
| `/` hoặc `Ctrl+L` | Tìm kiếm (hoặc dán link YouTube bất kỳ để mở thẳng) |
| `Ctrl+B` | Bật/tắt thanh bên (Sidebar ẩn mặc định để tối ưu diện tích) |
| `a` / `d` / `m` | Trên danh sách video: `a` Nghe thuần âm thanh, `d` Tải xuống, `m` Mở Action Menu |
| `Space` / `k` | Phát / Tạm dừng |
| `v` | Chuyển nóng 4 chế độ video (`WID 4K` → `PiP` → `Inline Kitty HD / Sextant 2×3` → `Audio`) |
| `T` | Bật/tắt dịch phụ đề song ngữ thời gian thực |
| `S` / `K` | Nhận diện nhạc **Shazam v2** / Mở hộp thoại **LAN Cast** kèm mã QR |
| `Shift+I` / `u` | Bật/tắt `Stats for nerds` / SponsorBlock `Unskip` |
| `e` / `N` | Chuyển chế độ EQ / Bật tắt chuẩn hóa âm lượng |
| `F2` / `F3` / `F4` | Đổi Chủ đề (Tối/Sáng/OLED) / 7 Màu nhấn / 16 Ngôn ngữ |
| `?` / `F1` | Xem danh sách phím tắt Terminal |

Các phím tắt đều có thể tùy chỉnh trong **Cài đặt → Shortcuts** cùng tùy chọn bật **Chế độ phím Vim (`j/k/h/l/g/G`)**.

---

## Cài Đặt

### Windows (10/11 — Alacritty, Windows Terminal, PowerShell, WezTerm)
- **Bản Portable `.zip`**: Tải `streamtube-cli-*-windows-x86_64-portable.zip` tại [Releases](https://github.com/HuynhBioPatch/StreamTube-CLI/releases) (đã đi kèm `stube.exe`, `libmpv-2.dll`, `vulkan-1.dll` và `streamtube-cli.portable`).
- **Scoop**: `scoop install packaging/windows/scoop/streamtube-cli.json`
- **WinGet / MSI**: Tải gói cài đặt `.msi` hoặc dùng manifest WinGet tại `packaging/windows/winget/`.

### Linux (X11, Wayland / niri / Hyprland / Sway, Kitty, Ghostty, WezTerm, Alacritty, Foot, SSH)
- **Debian / Ubuntu**: `sudo apt install ./streamtube-cli_*_amd64.deb`
- **Fedora / RHEL**: `sudo dnf install ./streamtube-cli-*.rpm`
- **Arch Linux (AUR)**: Dùng `packaging/linux/aur/PKGBUILD` (`makepkg -si`)
- **AppImage / Tarball**: Tải `.AppImage` hoặc `.tar.gz` tại Releases (cần cài sẵn `libmpv`).

#### Hỗ trợ X11 Tiling WM (`i3` / `leftwm` / `bspwm` / `dwm`)
- **Nhúng `--wid` Native**: Trên X11, `StreamTube-CLI` tạo *child window* gắn vào `$WINDOWID` (Alacritty, Kitty, XTerm, urxvt, st) nên **không bị Tiling WM chia tile** và tự ẩn/hiện theo workspace.
- **Tùy chọn rule cho `PipWindow`** (khi nhấn `v` chuyển sang PiP):
  - **`i3`** (`~/.config/i3/config`): `for_window [title="^StreamTube PiP"] floating enable, sticky enable, border none`
  - **`leftwm`** (`~/.config/leftwm/config.ron`): `window_rules: [ (window_title: "StreamTube PiP", spawn_floating: true) ]`
  - **`bspwm`**: `bspc rule -a mpv state=floating sticky=on border=off`

#### Hỗ trợ Wayland (`niri` / `Hyprland` / `Sway`)
- **Video nhúng HD trong ô Terminal (Kitty Graphics SHM)**: Trên **Kitty**, **Ghostty**, **WezTerm**, nhấn `v` chọn chế độ `Inline (Kitty HD)` để phát video pixel thật qua `/dev/shm` khớp 100% tọa độ ô terminal mà không cần X11 `--wid`.
- **Cửa sổ nổi PiP 4K60 trên `niri`**: Tự động gọi `niri msg` khi có `NIRI_SOCKET`. Để ghim góc cố định và không cướp focus bàn phím, thêm vào `~/.config/niri/config.kdl`:
  ```kdl
  window-rule {
      match app-id="^streamtube-pip$"
      open-floating true
      open-focused false
      default-column-width { fixed 480; }
      default-window-height { fixed 270; }
      default-floating-position x=24 y=48 relative-to="bottom-right"
  }
  ```

### Tự Biên Dịch Từ Mã Nguồn (Rust 1.85+ / Edition 2024)
```bash
git clone https://github.com/HuynhBioPatch/StreamTube-CLI.git
cd StreamTube-CLI
cargo test
cargo build --release --bins
# Tệp thực thi: target/release/stube và target/release/streamtube-cli
```

> **Chế độ Portable**: Tạo tệp trống `streamtube-cli.portable` cạnh tệp `stube` để lưu toàn bộ cài đặt, lịch sử SQLite và thư viện offline ngay trong `./data` và `./offline`.

## Giấy Phép

Phát hành theo giấy phép **GNU General Public License v3.0 (GPL-3.0)** — xem chi tiết tại tệp [LICENSE](LICENSE). Kế thừa trực tiếp lõi xử lý Rust từ [Stream-Tube-Desktop](https://github.com/HuynhBioPatch/Stream-Tube-Desktop).
