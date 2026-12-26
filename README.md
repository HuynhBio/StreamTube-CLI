# StreamTube-CLI (`stube`)

> **Mang trọn vẹn 100% sức mạnh của Stream-Tube-Desktop vào Terminal — không quảng cáo, 0% CPU khi nhàn rỗi, viết bằng Rust (Edition 2024).**

[English (README.en.md)](README.en.md)

---

## Điểm Nổi Bật

- **Mô hình Hai Chế Độ trong một tệp thực thi duy nhất (`stube` / `streamtube-cli`)**:
  - Gõ `stube` để mở **Giao diện TUI toàn màn hình (`ratatui`)**: hỗ trợ đầy đủ bàn phím, **Chế độ phím Vim**, **thao tác chuột hoàn chỉnh** (cuộn, nhấp, chuột giữa mở tab ngầm đúng thứ tự, chuột phải mở menu ngữ cảnh), **Đa Tab kiểu trình duyệt**, ghim tab và **Tab Ẩn danh**.
  - Gõ `stube <lệnh>` để chạy tức thì ở chế độ **CLI / `--json`**, lý tưởng cho `jq`, `fzf`, script tự động hóa hoặc chạy qua SSH.
- **4 Chế Độ Hiển Thị Video Chuyển Nóng Bằng 1 Phím (`[v]`)**:
  1. **Chế độ A — Nhúng `libmpv --wid` Khớp Tọa Độ Ô Terminal (4K60 HDR ngay trong Alacritty)**:
     - Trên **Windows**: cửa sổ GPU không viền với `WS_EX_NOACTIVATE` bám sát cửa sổ Alacritty, giữ 100% tiêu điểm phím cho TUI.
     - Trên **Linux X11**: subwindow gắn trực tiếp vào `$WINDOWID`. Tự co giãn và thu gọn thành **Mini-player góc dưới-phải** khi cuộn đọc bình luận!
  2. **Chế độ B — Cửa sổ nổi PiP Không Viền (tối ưu cho Wayland & đa màn hình)**: đồng bộ phím tắt 2 chiều tức thì + tự động ghim trên Hyprland / Sway.
  3. **Chế độ C — Video & Ảnh Nội Tuyến Thuần Terminal**: tự động chọn **Kitty Graphics**, **Sixel**, hoặc bộ kết xuất **Unicode 13 Sextant (`2×3`) 24-bit TrueColor** (nét gấp 3 lần Half-block — tối ưu cho Alacritty & SSH!).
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

## Minh Họa Giao Diện TUI

```text
┌─ [≡] [←][→][↻] StreamTube ── [🔍 Tìm kiếm hoặc dán link YouTube...      ] ── [🌐 VI][+][🕵][⚙] ─┐
├─ [🏠 Trang chủ ×] [▶ Lập trình Rust - LIVE ×] [⚡ Shorts ×] [+] ────────────────────────────────┤
│ 🏠 Trang chủ     │ ┌───────────────────────────────────────┬──────────────────────────────────┐ │
│ ⚡ Shorts        │ │       ▶ [WID 4K / Inline 2×3]         │ 💬Chat │ 💬(1.2K) │ Q(12) │ 🎵(2)│ │
│ 📺 Kênh đăng ký  │ │  ┌─────────────────────────────────┐  │ [Top chat] [All chat] [🌐 ON]    │ │
│ 👤 Bạn           │ │  │ Zero-cost abstractions          │  │ 🔧alex: Great stream!            │ │
│ ── Kênh ghim ──  │ │  │ Trừu tượng không chi phí        │  │   ↳ Tuyệt vời quá!               │ │
│ 🔴 Fireship      │ │  └─────────────────────────────────┘  │ 💰$5 ★yuki: すごい！             │ │
│ 💾 Video offline │ │ ▁▂▄▇█▅▂▁▂▃▂  04:12 / 21:05 ━━━●────── │   ↳ Thật tuyệt vời!              │ │
│ ⬇ Tải xuống      │ │ [⏸][WID 4K][1080p][CC][🌐Sub][🎵][📡] │ [Nhập tin nhắn chat...   ] [Gửi] │ │
└──────────────────┴─────────────────────────────────────────┴──────────────────────────────────┘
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
| `/` hoặc `Ctrl+L` | Đưa con trỏ vào ô Tìm kiếm (dán link YouTube để mở thẳng) |
| `Tab` / `Shift+Tab` | Chuyển vùng chọn: Nội dung → Thanh bên → Tìm kiếm |
| `Ctrl+Enter` / Chuột giữa | Mở video/kênh/danh sách phát trong tab ngầm (giữ đúng thứ tự) |
| `m` / Chuột phải | Mở Menu ngữ cảnh (Phát, Tab ngầm, Ẩn danh, Chép link, Lưu Offline, Tải xuống) |
| `Space` / `k` | Phát / Tạm dừng |
| `v` | Chuyển nóng 4 chế độ video (`WID 4K` → `PiP` → `Inline Sextant 2×3` → `Audio`) |
| `T` | Bật/tắt dịch phụ đề song ngữ thời gian thực |
| `S` | Nhận diện bài hát đang phát bằng **Shazam v2** |
| `K` | Mở hộp thoại **LAN Cast** kèm mã QR Unicode |
| `Shift+I` | Bật/tắt bảng thông số `Stats for nerds` |
| `u` | SponsorBlock `Unskip` (quay lại đoạn vừa bỏ qua) |
| `e` / `N` | Chuyển chế độ EQ / Bật tắt chuẩn hóa âm lượng |
| `F2` / `F3` / `F4` | Đổi Chủ đề (Tối/Sáng/OLED) / 7 Màu nhấn / 16 Ngôn ngữ |
| `g` / `Alt+L` | Mở bảng Ngôn ngữ & Dịch nhanh `🌐` |
| `?` / `F1` | Xem toàn bộ 51 phím tắt |

Toàn bộ **51 phím tắt** đều có thể ghi lại trực tiếp trong **Cài đặt → Shortcuts (51)** cùng tùy chọn bật **Chế độ phím Vim (`j/k/h/l/g/G`)**.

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

#### Hỗ trợ Wayland (`niri` / `Hyprland` / `Sway`)
- **Video nhúng HD trong ô Terminal (Kitty Graphics SHM)**: Trên **Kitty**, **Ghostty**, **WezTerm**, nhấn `v` chọn chế độ `Inline (Kitty HD)` để phát video pixel thật qua `/dev/shm` khớp 100% tọa độ ô terminal mà không cần X11 `--wid`.
- **Cửa sổ nổi PiP 4K60 trên `niri`**: Tự động gọi `niri msg` khi có `NIRI_SOCKET`. Để ghim góc cố định và không cướp focus bàn phím, thêm vào `~/.config/niri/config.kdl`:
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
