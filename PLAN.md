# Kế Hoạch Phát Triển Dự Án: StreamTube-CLI

> **Tên dự án**: `StreamTube-CLI` (lệnh thực thi: `streamtube-cli` / bí danh ngắn: `stube`)  
> **Nền tảng mục tiêu**: **Windows** (Windows 10/11 — Windows Terminal, PowerShell, WezTerm, Alacritty, ConHost) & **Linux** (X11, Wayland, TTY/SSH — Kitty, WezTerm, Foot, Ghostty, Alacritty, Konsole, GNOME Terminal)  
> **Ngôn ngữ & Nền tảng gốc**: Rust (Edition 2024), kế thừa trực tiếp lõi xử lý từ `Stream-Tube-Desktop` (`HuynhBioPatch`)  
> **Mục tiêu cốt lõi**: Mang **100% tính năng** của `Stream-Tube-Desktop` vào môi trường Terminal với hiệu năng cực cao, tiêu thụ RAM tối thiểu, kết hợp cả **Giao diện TUI tương tác toàn diện** lẫn **Lệnh CLI trực tiếp hỗ trợ kịch bản (`--json` / pipe)**.

---

## 1. Tầm Nhìn & Định Hướng Kiến Trúc

`Stream-Tube-Desktop` hiện có khoảng **80–85% mã nguồn là logic nghiệp vụ độc lập với giao diện đồ họa** (`api/*`, `store.rs`, `feed.rs`, `downloads.rs`, `offline.rs`, `ai_detect.rs`, `recommend.rs`, `import.rs`, `lan_cast.rs`, `i18n.rs`, `locale.rs`, `shortcuts.rs`, `player/mpv.rs`, `player/proxy.rs`, `player/captions.rs`, `player/shorts_preload.rs`, `mpris.rs`, `media_session.rs`, `idle_inhibit.rs`). Chỉ có tầng hiển thị (`src/ui/*` và `src/player/view.rs`) gắn với `GPUI`.

Do đó, `StreamTube-CLI` sẽ được thiết kế theo mô hình **Dual-Mode (Hai chế độ trong một tệp thực thi duy nhất)**:

1. **Chế độ TUI Tương tác (Mặc định khi gõ `stube`)**:
   - Giao diện Terminal hiện đại (hỗ trợ cả bàn phím, phím kiểu Vim tùy chọn, lẫn **thao tác chuột đầy đủ**: cuộn mượt, nhấp chọn, chuột giữa mở tab ngầm, chuột phải mở menu ngữ cảnh).
   - Có thanh điều hướng trên cùng, **hệ thống Đa Tab** (bao gồm Tab ẩn danh & phát độc lập từng tab), thanh bên thu gọn/mở rộng, hiển thị ảnh thu nhỏ ngay trong terminal, trình phát video/nhạc, phụ đề dịch song ngữ trực tiếp, Live Chat, Bình luận, Shorts, Thư viện Offline và Cài đặt 8 mục.
2. **Chế độ CLI Dòng lệnh / Headless (Khi truyền tham số, ví dụ `stube search ...`, `stube watch ...`, `stube dl ...`)**:
   - Thực thi tức thì từng tác vụ từ shell, hỗ trợ xuất bảng đẹp hoặc `--json` để kết hợp với `fzf`, `jq`, script tự động hóa, hoặc chạy trên máy chủ Linux qua SSH không có màn hình đồ họa.

---

## 2. Ngăn Xếp Công Nghệ (Tech Stack) Đề Xuất

| Thành phần | Thư viện / Công nghệ sử dụng | Vai trò trên Windows & Linux |
|---|---|---|
| **TUI Framework** | `ratatui` (v0.29+) + `crossterm` (v0.28+) | Dựng giao diện TUI tốc độ cao, hỗ trợ TrueColor 24-bit, sự kiện chuột, resize, bracketed paste đồng nhất trên Windows & Linux. |
| **Hiển thị Ảnh & Khung hình Video trong Terminal** | `ratatui-image` + bộ kết xuất **Unicode Sextant (`2×3`) / Quadrant (`2×2`) 24-bit RGB** tùy chỉnh + **Native `wid` Overlay** | Tự động nhận diện **Kitty Graphics**, **Sixel**, **iTerm2**; hỗ trợ đặc biệt cho **Alacritty** và terminal thuần văn bản bằng ký tự khối **Sextant `2×3` / Quadrant `2×2`** (gấp 3 lần độ nét Half-block) kết hợp nhúng khung `libmpv --wid` độ phân giải gốc 4K60 ngay trong khung cửa sổ Alacritty (Windows `HWND` & Linux X11 `$WINDOWID`). |
| **CLI Parser** | `clap` (v4, `derive`) + `clap_complete` | Phân tích lệnh con, cờ tùy chọn, tự sinh gợi ý lệnh cho PowerShell, Bash, Zsh, Fish. |
| **Trình phát Đa phương tiện** | `libmpv` (`src/player/mpv.rs` + `src/player/proxy.rs`) | Giữ nguyên kiến trúc nạp động `libmpv-2.dll` (Windows) / `libmpv.so.2` (Linux) + local streaming proxy vượt lỗi HTTP 403 của YouTube. |
| **Xử lý Văn bản Quốc tế & RTL** | `unicode-width`, `unicode-segmentation`, `unicode-bidi`, `tui-textarea` | Căn chỉnh chính xác độ rộng chữ tiếng Việt có dấu, CJK (Nhật/Trung/Hàn) và đảo chiều hiển thị chuẩn cho tiếng Ả Rập (RTL). |
| **Lõi Mạng, JS Solver, CSDL** | `ureq` (v3 + `socks-proxy`), `rquickjs` (0.14), `rusqlite` (`bundled`) | Kế thừa nguyên vẹn 100% từ `Stream-Tube-Desktop`. |
| **Tích hợp Hệ điều hành** | `windows` crate (SMTC, Power, Clipboard) / `zbus` (MPRIS, IdleInhibit), `arboard` + OSC 52 | Phím cứng đa phương tiện, ngăn tắt màn hình khi xem video, copy clipboard hoạt động cả cục bộ lẫn qua phiên SSH. |

---

## 3. Bốn Chế Độ Phát Video, Âm Thanh & Giải Pháp Cho Terminal Không Hỗ Trợ Ảnh (Alacritty, ConHost, TTY)

Để vừa giữ được chất lượng phát **4K60 HDR / giải mã phần cứng** của bản Desktop, vừa hoạt động xuất sắc trên cả các terminal có giao thức đồ họa (Kitty, WezTerm, Windows Terminal) **lẫn các terminal thuần ký tự như Alacritty**, `StreamTube-CLI` cung cấp **4 cơ chế hiển thị tự động thích nghi (`RenderMode::Auto`)**, có thể chuyển nóng bằng một phím tắt ngay khi đang xem:

### Chế độ A — Nhúng Khung `libmpv --wid` Khớp Tọa Độ Ô Terminal (Embedded Native Overlay — Tối ưu cho Alacritty trên Windows & Linux X11)
- **Giải quyết triệt để giới hạn không có Sixel/Kitty của Alacritty trên Desktop**:
  - TUI tính toán chính xác tọa độ pixel thực `(x, y, width, height)` của khung video từ vị trí `(cột, dòng)` và kích thước vùng client của cửa sổ Terminal (`GetClientRect` trên Windows; `TIOCGWINSZ` `ws_xpixel`/`ws_ypixel` + `XGetGeometry` trên Linux X11).
  - **Trên Windows (Win32 API)**: Gắn một cửa sổ con không viền (`WS_CHILD` hoặc owned `WS_POPUP` kèm cờ **`WS_EX_NOACTIVATE`**) vào `HWND` của cửa sổ Alacritty / PowerShell và truyền vào `libmpv` qua `wid=<hwnd>` (`vo=gpu`, `hwdec=auto`). Nhờ `WS_EX_NOACTIVATE`, **100% tiêu điểm bàn phím và chuột vẫn nằm ở Alacritty TUI**!
  - **Trên Linux X11 / XWayland**: Tận dụng biến môi trường **`$WINDOWID`** do Alacritty xuất sẵn, tạo X11 subwindow không viền làm con trực tiếp của `$WINDOWID` (tương tự cơ chế của `ueberzugpp`) và gắn `libmpv --wid=<xid>`.
  - **Đồng bộ bố cục tức thì**: Khi kéo/thay đổi kích thước cửa sổ Alacritty, mở thanh bên, chuyển tab, hoặc cuộn xuống đọc bình luận (**thu nhỏ về Mini-player góc dưới phải của Alacritty**), khung video **4K60 sắc nét gốc 100%** tự co giãn/ẩn/hiện khớp từng pixel với giao diện TUI!

### Chế độ B — Cửa sổ Đôi / PiP Không Viền Đồng Bộ Phím Tắt 2 Chiều (Tối ưu cho Linux Wayland & Đa Màn Hình)
- Trên **Linux Wayland thuần** (nơi giao thức Wayland khóa việc nhúng subwindow xuyên tiến trình vì bảo mật) hoặc khi người dùng muốn tách riêng khung hình:
  - `libmpv` mở cửa sổ video gốc không viền (`vo=gpu` / `vo=gpu-next`, 4K60 HDR) nổi gọn ở góc dưới bên phải đúng màn hình (PiP) hoặc toàn màn hình; hỗ trợ thêm IPC ghim tự động (`hyprctl` / `swaymsg`) trên Hyprland / Sway.
  - Vì `libmpv` chạy **chung trong một tiến trình Rust** với TUI, mọi phím tắt (`Space`, tua, đổi chất lượng, dịch phụ đề, nhảy chương, SponsorBlock `Unskip`) được **đồng bộ 2 chiều tức thì** dù con trỏ đang ở Alacritty (để gõ Live Chat / đọc bình luận) hay ở cửa sổ video — không bao giờ phải `Alt+Tab`!
- Cửa sổ Terminal đóng vai trò trung tâm điều khiển: thanh tua kèm biểu đồ **Heatmap** (`▁▂▃▅▇█`), danh sách Chương, **Phụ đề dịch song ngữ trực tiếp**, Bình luận, Live Chat, Hàng đợi, nhận diện nhạc Shazam và bảng `Stats for nerds`.

### Chế độ C — Phát Video & Ảnh Nội Tuyến Thuần Terminal (Kitty / Sixel / Unicode Sextant `2×3` Cho Alacritty)
- Tái sử dụng trực tiếp `mpv_render_context` (`"sw"` xuất buffer BGRA) đã có sẵn trong `src/player/mpv.rs` để vẽ ngay vào lưới ô của `ratatui`:
  1. **Kitty Graphics Protocol**: Truyền bitmap trực tiếp ở **30–60 FPS** trên Kitty / WezTerm / Ghostty.
  2. **Sixel**: Hiển thị trên Windows Terminal (v1.22+), Foot, Konsole, XTerm.
  3. **Bộ Kết Xuất Ký Tự Khối Siêu Mịn Cho Alacritty (`sextant.rs`)**:
     - Alacritty (từ bản 0.11+) tự vẽ các ký tự khối bằng shader GPU nội bộ không phụ thuộc font và không hở khe:
       - **Unicode 13 Sextant (`🬀`..`🬻`, U+1FB00..U+1FB3B)**: Chia mỗi ô ký tự thành **`2×3` = 6 điểm ảnh** (tăng gấp **3 lần** độ chi tiết so với Half-block truyền thống!).
       - **Quadrant (`▘▝▀▖▌▞▛...`)**: Chia mỗi ô ký tự thành **`2×2` = 4 điểm ảnh**.
       - **Half-block (`▀` / `▄`)**: `1×2` điểm ảnh (dự phòng an toàn cho Windows ConHost cũ / font thiếu Sextant).
     - Kết hợp thuật toán **lượng tử hóa 2 màu tối ưu (`fg` + `bg` 24-bit TrueColor)** cho từng cụm `2×3` pixel: một cửa sổ Alacritty `120×34` ô đạt độ phân giải thực **`240×102` pixel**, hiển thị rõ ràng ảnh Thumbnail, Avatar xếp chồng và xem được cả video nội tuyến 30–60 FPS trên mọi nền tảng (kể cả qua SSH!).
- **Hỗ trợ Trình phát thu nhỏ khi cuộn trang (Scroll Mini-player ngay trong Terminal)**: Khi cuộn xuống đọc bình luận, khung video nội tuyến tự thu nhỏ về góc dưới bên phải của Terminal!

### Chế độ D — Chế độ Thuần Âm Thanh / Music Mode (`vid=no`), Trình Phát Ngoài & LAN Cast QR
- Tắt hoàn toàn giải mã hình ảnh (`vid=no`), tiêu thụ ~0% CPU/GPU, cực kỳ lý tưởng để nghe nhạc, podcast, radio livestream hoặc chạy qua SSH.
- Giao diện TUI chuyển sang bố cục **Music Mode** (ảnh bìa Sextant/Sixel/Kitty, lời phụ đề/bản dịch chạy trực tiếp, thanh EQ, danh sách bài hát trong video, nút nhận diện nhạc Shazam).
- Hỗ trợ mở qua **Trình phát bên ngoài** (VLC, mpv rời, PotPlayer, MPC-HC, Celluloid…) hoặc phát sang điện thoại/TV/trình duyệt qua **LAN Cast kèm mã QR Unicode** ngay trên Alacritty.

### Ma Trận Tự Động Chọn Cơ Chế Hiển Thị (`RenderMode::Auto`)

| Môi trường Terminal | Hiển thị Thumbnail & Avatar trong danh sách | Hiển thị Video khi bấm phát |
|---|---|---|
| **Kitty / WezTerm / Ghostty** | Kitty Graphics Bitmap gốc | Kitty Inline Video (60fps) *hoặc* Cửa sổ `libmpv` / PiP |
| **Windows Terminal (1.22+) / Foot / Konsole** | Sixel Bitmap | Win32 / Wayland `libmpv` (Embedded `wid` hoặc PiP) *hoặc* Sixel |
| **Alacritty trên Windows 10/11** | **Unicode Sextant `2×3` TrueColor** *(tùy chọn Win32 Overlay)* | **Win32 Embedded `wid` Overlay (4K60 gốc nằm ngay trong khung Alacritty)** *(chuyển nhanh sang PiP / Sextant bằng 1 phím)* |
| **Alacritty trên Linux X11 / XWayland** | **Unicode Sextant `2×3` TrueColor** *(tùy chọn X11 `$WINDOWID` Overlay)* | **X11 `$WINDOWID` Embedded `wid` (4K60 gốc nằm ngay trong khung Alacritty)** *(hoặc PiP / Sextant)* |
| **Alacritty trên Linux Wayland thuần** | **Unicode Sextant `2×3` TrueColor** | **Cửa sổ nổi PiP đồng bộ phím 2 chiều** *(+ IPC pin trên Hyprland/Sway)* *hoặc* **Unicode Sextant `2×3`** |
| **PowerShell ConHost cũ / Linux TTY / SSH** | Quadrant `2×2` / Half-block `1×2` TrueColor | **Unicode Sextant/Half-block nội tuyến**, **Music Mode (`vid=no`)**, hoặc **LAN Cast QR** |

---

## 4. Phân Loại & Kế Thừa Mã Nguồn Từ `Stream-Tube-Desktop`

### 4.1. Nhóm Giữ Nguyên ~95–100% (Tách làm thư viện lõi `src/core/` hoặc crate `streamtube-core`)
Các module này chỉ cần gỡ bỏ vài lệnh gọi `gpui::App` (`cx.spawn`, `cx.refresh_windows`) bằng một kênh sự kiện chung `AppEventSender` (`crossbeam-channel` / `std::sync::mpsc`):

| Module gốc | Cách tái sử dụng trong `StreamTube-CLI` |
|---|---|
| `src/api/http.rs`, `json.rs`, `types.rs` | **Giữ nguyên 100%** (IPv4/IPv6 auto-switch, HTTP/SOCKS5 proxy, parser đa ngôn ngữ). |
| `src/api/innertube.rs` | **Giữ nguyên 100%** (tìm kiếm, gợi ý, trang chủ, kênh, danh sách phát, bình luận, trả lời, thả tim, shorts feed, live/premiere, avatar stack, lọc quảng cáo & video ẩn). |
| `src/api/streams.rs` | **Giữ nguyên 100%** (giải mã luồng đa client, HLS/DASH, chọn codec AV1/VP9/H.264, Enhanced Bitrate, đa luồng âm thanh, dò chất lượng tối đa & metadata Shorts). |
| `src/api/jsc.rs` | **Giữ nguyên 100%** (QuickJS tích hợp + Deno không quyền, ghim SHA-256 `yt-dlp/ejs`, tự cập nhật có kiểm soát khi giải thất bại). |
| `src/api/auth.rs`, `history.rs` | **Giữ nguyên 100%** (OAuth TV code — hiển thị mã kích hoạt & link ngay trên Terminal + tự copy/mở trình duyệt, đồng bộ lịch sử & danh sách phát tài khoản). |
| `src/api/web.rs`, `web/reporting.rs` | **Giữ nguyên 98%** (Mở trình duyệt đăng nhập qua CDP + hỗ trợ proxy xác thực `Fetch.authRequired`, báo cáo tiến trình xem YouTube thời gian thực). |
| `src/api/services.rs`, `annotations.rs` | **Giữ nguyên 100%** (SponsorBlock bỏ qua/bình chọn/thống kê, DeArrow tiêu đề & ảnh, Return YouTube Dislike, chú thích lưu trữ). |
| `src/api/translate.rs`, `locale.rs`, `i18n.rs` | **Giữ nguyên 100%** (Google + Bing fallback, tùy chọn ngôn ngữ nguồn/đích, toàn bộ **15 tệp JSON ngôn ngữ + tiếng Anh = 16 ngôn ngữ**). |
| `src/api/music_id.rs` | **Giữ nguyên 100%** (Thu thập mẫu âm thanh từ luồng và nhận diện bài hát bằng dấu vân tay **Shazam v2 thuần Rust**). |
| `src/ai_detect.rs`, `recommend.rs` | **Giữ nguyên 100%** (Phát hiện video AI / dùng AI / nghi ngờ AI; thuật toán gợi ý cục bộ & phân tán kênh). |
| `src/store.rs`, `incognito.rs`, `import.rs` | **Giữ nguyên 100%** (SQLite WAL, đa hồ sơ Profile, chế độ Portable `streamtube-cli.portable`, nhập/xuất JSON, Google Takeout, FreeTube giữ nguyên mốc thời gian). |
| `src/feed.rs` | **Giữ nguyên 100%** (Làm mới kênh đăng ký đa luồng, tách kênh Đang Live / Sắp chiếu / Video mới / Kênh lâu không đăng / Kênh đã xóa). |
| `src/player/mpv.rs`, `proxy.rs`, `captions.rs`, `aspect.rs`, `shorts_preload.rs` | **Giữ nguyên 98%** (Chỉ thay kiểu màu `Rgba` của GPUI cho `ambient` bằng struct `(u8, u8, u8)` thuần Rust để đổi màu viền khung TUI theo màu video!). |
| `src/downloads.rs`, `downloads/transcript.rs`, `offline.rs` | **Giữ nguyên 95%** (Thay `cx.prompt_for_paths` và `cx.spawn` bằng bộ chọn thư mục ngay trong TUI + worker pool nền gửi sự kiện tiến độ về TUI/CLI). |
| `src/lan_cast.rs` | **Giữ nguyên 100%** + nâng cấp thêm vẽ **mã QR bằng ký tự Unicode (`█▀▄`)** ngay trong Terminal để điện thoại/TV quét phát ngay! |
| `src/mpris.rs`, `media_session.rs`, `idle_inhibit.rs` | **Giữ nguyên 95%** (MPRIS trên Linux không cần cửa sổ; trên Windows lấy `HWND` của console `GetConsoleWindow()` hoặc cửa sổ mpv cho SMTC & `SetThreadExecutionState`). |

### 4.2. Nhóm Thiết Kế Mới Cho Terminal (`src/tui/` & `src/cli/`)
Thay thế hoàn toàn `src/ui/*` (GPUI) và `src/player/view.rs` bằng kiến trúc TUI/CLI mô-đun hóa gọn sạch:

```text
StreamTube-CLI/
├── Cargo.toml
├── build.rs                      # Tự động tìm/tải libmpv-2.dll & vulkan-1.dll trên Windows
├── PLAN.md                       # Tài liệu kế hoạch phát triển này
├── assets/licenses/              # Giấy phép đi kèm
└── src/
    ├── main.rs                   # Điểm vào: phân nhánh TUI (không đối số) vs CLI (có lệnh con)
    ├── events.rs                 # Event bus trung tâm (Input, Mpv, Network, Download, Timer, Redraw)
    ├── core/                     # Toàn bộ các module backend kế thừa từ Stream-Tube-Desktop
    │   ├── api/                  # innertube, streams, jsc, auth, web, translate, music_id, services...
    │   ├── player/               # mpv, proxy, controller, captions, aspect, shorts_preload
    │   ├── store.rs, feed.rs, downloads.rs, offline.rs, import.rs, ai_detect.rs...
    │   └── i18n/locales/*.json   # Đồng bộ 100% 16 ngôn ngữ
    ├── cli/                      # Chế độ dòng lệnh trực tiếp & xuất JSON / tích hợp script
    │   ├── mod.rs                # Định nghĩa Clap subcommands & flags
    │   ├── commands.rs           # Xử lý search, watch, listen, dl, offline, subs, cast, music-id, translate...
    │   └── output.rs             # Định dạng bảng ANSI màu sắc hoặc JSON chuẩn cho jq / fzf
    └── tui/                      # Giao diện tương tác toàn màn hình trong Terminal (Ratatui)
        ├── app.rs                # Quản lý vòng lặp, Đa Tab, Tab ẩn danh, ngăn kéo, lịch sử điều hướng
        ├── theme.rs              # Hệ chủ đề Tối / Sáng / OLED + 7 màu nhấn + hiệu ứng viền Ambient
        ├── keymap.rs             # 51 phím tắt gốc + Chế độ điều hướng Vim (j/k/h/l/g/G//) + ghi phím mới
        ├── image_pool.rs         # Bộ tải & dựng ảnh bất đồng bộ (Kitty / Sixel / iTerm2 / Sextant 2×3 / Half-block)
        ├── sextant.rs            # Thuật toán lượng tử hóa 2 màu 24-bit RGB cho Unicode Sextant (2×3) & Quadrant (2×2) trên Alacritty
        ├── video_embed.rs        # Nhúng khung libmpv --wid khớp tọa độ ô Terminal (Win32 HWND WS_EX_NOACTIVATE & Linux X11 $WINDOWID)
        ├── widgets/              # Thẻ video TUI, thanh tab, hộp gợi ý tìm kiếm, menu chuột phải, toast, QR, biểu đồ
        └── pages/                # Đầy đủ các trang tương đương 1:1 với bản Desktop
            ├── home.rs           # Trang chủ + Chip Khám phá + Mới tải lên + Gợi ý cục bộ
            ├── search.rs         # Tìm kiếm + Bộ lọc chi tiết (Sort, Date, Kind, Duration, 4K, HDR, Live...)
            ├── watch.rs          # Trình phát (Inline / Cửa sổ mpv / Audio) + Mô tả + Chương + Bình luận + Live Chat
            ├── shorts.rs         # Trình phát Shorts dọc trong Terminal + Preload + Bình luận cạnh bên
            ├── subscriptions.rs  # Đăng ký + Kênh yêu thích + Tab Đang Live / Sắp chiếu / Lọc kênh chết
            ├── channel.rs        # Trang Kênh + Banner/Avatar + Các tab + Chip sắp xếp + Tìm trong kênh
            ├── playlist.rs       # Danh sách phát trực tuyến & cục bộ + Tải/Lưu hàng loạt
            ├── library.rs        # Thư viện ("Bạn"), Lịch sử xem (tìm kiếm/xóa), Danh sách phát đã lưu
            ├── offline.rs        # Thư viện Video Offline + Biểu đồ thanh/vòng dung lượng ổ đĩa & hạn mức
            ├── downloads.rs      # Quản lý tiến trình tải xuống, chọn định dạng/luồng tiếng/phụ đề
            └── settings.rs       # Cài đặt 8 mục chia nhóm rõ ràng + Ô tìm kiếm tức thì + Trình duyệt chọn tệp TUI
```

---

## 5. Thiết Kế Trải Nghiệm Giao Diện TUI & Lệnh CLI

### 5.1. Bố cục TUI minh họa — Trang Chủ / Duyệt Video
```text
┌─ [≡] [←][→][↻] StreamTube ── [🔍 Tìm kiếm hoặc dán link YouTube...      ] ── [🌐 Dịch][+][🕵️][⚙] ─┐
├─ [🏠 Trang chủ ×] [▶ Lofi Girl - LIVE ×] [🕵️ Tìm: rust tui ×] [+] ─────────────────────────────────┤
│ 🏠 Trang chủ     │ [Tất cả] [Mới tải lên] [Âm nhạc] [Trò chơi] [Trực tiếp] [Tin tức]              │
│ ⚡ Shorts        │ ┌──────────────────────────┐ ┌──────────────────────────┐ ┌───────────────────┐ │
│ 📺 Kênh đăng ký •│ │ [Ảnh Thumbnail Sixel/▀▄] │ │ [Ảnh Thumbnail Sixel/▀▄] │ │ [Ảnh Thumbnail]   │ │
│ 👤 Bạn           │ │ [AI?]        [Online·4K] │ │              [🔴 LIVE·4K]│ │ [Offline·720p]    │ │
│ ── Kênh ghim ──  │ │ ▓▓▓▓▓▓▓▓░░░░░░░░  14:20 │ │                          │ │             08:45 │ │
│ 🔴 VTV24         │ └──────────────────────────┘ └──────────────────────────┘ └───────────────────┘ │
│ •  Fireship      │ Làm chủ Rust TUI trong 15p   lofi hip hop radio 📚        Hướng dẫn Linux tối │
│ 💾 Video offline │ Fireship • 240 N lượt xem    Lofi Girl • 18 N đang xem    LinuxVN • 2 ngày trc│
│ ⬇  Tải xuống (1) │                                                                                 │
├──────────────────┴─────────────────────────────────────────────────────────────────────────────────┤
│ [Space] Phát/Dừng  [/] Tìm kiếm  [t] Mở Tab  [g] Dịch nhanh  [Chuột phải / m] Menu  [?] Phím tắt  │
└────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### 5.2. Bố cục TUI minh họa — Trang Xem Video (`Watch`) & Live Chat / Bình Luận
```text
┌─ [≡] [←] StreamTube ── Đang phát: Lập trình hệ thống với Rust (1080p60 · VP9) ──── [🌐 VI][⚙] ────┐
│ ┌───────────────────────────────────────────────────────┬────────────────────────────────────────┐ │
│ │                                                       │ 💬 Trò chuyện trực tiếp / Hàng đợi (24)│ │
│ │       [Khung Video Nội Tuyến Kitty/Sixel/▀▄]          │ [Top chat ▾] [🌐 Tự dịch: Bật (VI)]   │ │
│ │    (Hoặc bảng thông tin khi mở cửa sổ mpv rời/PiP)    │ ────────────────────────────────────── │ │
│ │                                                       │ @alex: Great stream!                   │ │
│ │   ┌───────────────────────────────────────────────┐   │   ↳ Tuyệt vời quá!                     │ │
│ │   │ What makes Rust memory-safe without GC?       │   │ @minh: Âm thanh rõ lắm bạn ơi          │ │
│ │   │ Điều gì giúp Rust an toàn bộ nhớ không cần GC?│   │ @yuki: すごい！                         │ │
│ │   └───────────────────────────────────────────────┘   │   ↳ Thật tuyệt vời!                    │ │
│ │  ▁▁▂▄▇█▅▂▁▁▂▃▃▂▁ (Heatmap)                            │ ────────────────────────────────────── │ │
│ │  ▶ 04:12 / 21:05 ━━━━━━━━●────────── [1080p60][CC][1x]│ [Nhập tin nhắn chat...          ] [Gửi]│ │
│ └───────────────────────────────────────────────────────┴────────────────────────────────────────┘ │
│ Tiêu đề: Lập trình hệ thống với Rust  [✨ Không phát hiện AI]                                      │
│ @@ kênh_stack  Rustacean Channel (450 N đk) [Đã đăng ký 🔔]   [👍 18N | 👎 112] [🎵 Nhạc] [⬇ Tải] │
│ ── Bình luận (1.240) ── [Hàng đầu] [Theo mốc thời gian] [Mới nhất] ── [✍ Viết bình luận] ───────── │
│ @dev_vn • 3 giờ trước:  04:10 đoạn giải thích borrow checker cực dễ hiểu!   [👍 94] [Trả lời (5)] │
│   [Dịch sang Tiếng Việt]                                                                           │
└────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### 5.3. Hệ Thống Lệnh Con CLI (`stube <subcommand>`)
Ngoài giao diện TUI, người dùng có thể thao tác siêu tốc từ dòng lệnh:
- `stube` — Mở giao diện TUI đầy đủ (khôi phục các tab của phiên trước nếu bật trong cài đặt).
- `stube <URL hoặc VideoID>` / `stube watch <URL|ID> [--quality 1080] [--inline | --window | --pip] [--sub vi] [--sub-translate]` — Phát ngay một video, livestream hoặc danh sách phát.
- `stube listen <URL|ID|từ_khóa>` — Phát ở chế độ thuần âm thanh (Music/Podcast) ngay trong terminal.
- `stube search "<từ khóa>" [--sort views|date] [--duration short|medium|long] [--live] [--4k] [--json] [--play]` — Tìm kiếm trên terminal hoặc xuất JSON cho `fzf`/`jq`.
- `stube shorts [ID | --channel <UC...|@handle>]` — Mở trình lướt Shorts trong terminal.
- `stube subs [--live | --upcoming | --new | --inactive | --dead] [--refresh] [--json]` — Xem nhanh video mới từ kênh đăng ký, kênh đang Live, sắp công chiếu hoặc dọn kênh chết.
- `stube dl <URL|ID> [--format 1080p|audio|...] [--audio-langs vi,en] [--transcript srt|vtt|txt]` — Tải video/âm thanh/phụ đề trực tiếp trên terminal với thanh tiến trình đa luồng.
- `stube offline [list | save <URL|ID> | play <ID> | status | clean]` — Quản lý và phát thư viện Offline, xem báo cáo dung lượng ổ đĩa.
- `stube music-id <URL|ID> [--at 01:25]` — Liệt kê nhạc Content ID hoặc chạy nhận diện Shazam v2 ngay tại mốc thời gian chỉ định từ CLI!
- `stube translate "<văn bản>" [--from auto] [--to vi] [--engine google|bing]` — Dịch nhanh từ terminal hoặc qua `stdin` pipe (`cat sub.txt | stube translate --to vi`).
- `stube cast <URL|ID>` — Tạo luồng LAN Cast và in mã QR ngay trên terminal.
- `stube auth [login | browser | logout | status | profile <tên>]` — Quản lý tài khoản, kết nối phiên trình duyệt và chuyển đổi Hồ sơ (Profile).
- `stube import <đường_dẫn> [--format backup|takeout|freetube]` & `stube export <đường_dẫn>` — Sao lưu và nhập dữ liệu giữ nguyên mốc thời gian.

---

## 6. Bảng Đối Chiếu Bảo Toàn 100% Tính Năng (Feature Parity Matrix)

| Nhóm tính năng trên `Stream-Tube-Desktop` | Giải pháp tương đương trên `StreamTube-CLI` | Trạng thái thiết kế |
|---|---|---|
| **Chặn quảng cáo, SponsorBlock (bỏ qua, hỏi, tắt tiếng, hoàn tác `Unskip`, bình chọn, thống kê)** | Popup toast tương tác trong TUI có phím nóng nhanh để `Unskip` hoặc `Upvote/Downvote`; tự động chạy cả ở chế độ CLI `watch`/`listen`. | Bảo toàn 100% |
| **DeArrow & Return YouTube Dislike** | Thay tiêu đề/ảnh thumbnail trong danh sách TUI (có fallback ảnh gốc) + hiển thị số lượt Dislike & thanh tỷ lệ ASCII. | Bảo toàn 100% |
| **Gắn nhãn Video AI & Nhãn chất lượng `[Online · 4K]` / `[Offline · 720p]`** | Hiển thị trực tiếp bằng huy hiệu màu ANSI trên thẻ/dòng video trong TUI và cột thông tin trong CLI. | Bảo toàn 100% |
| **Đa cửa sổ, Đa Tab kiểu trình duyệt, Thứ tự tab mở ngầm, Tab Ẩn danh** | Thanh Tab TUI hỗ trợ mở tab ngầm đúng thứ tự (`Ctrl+Enter` / Chuột giữa), ghim tab, Tab ẩn danh riêng biệt, phát độc lập nhiều tab (có thời gian chờ 60s giữ tiếng), mở phiên terminal mới (`Ctrl+N`). | Bảo toàn 100% |
| **PiP & Mini-player khi cuộn trang** | Ở chế độ cửa sổ `mpv`: bật cửa sổ nổi không viền ở góc dưới phải đúng màn hình. Ở chế độ video nội tuyến: thu nhỏ khung video về góc dưới phải của Terminal khi cuộn đọc bình luận! | Bảo toàn 100% |
| **Dịch phụ đề thời gian thực (Song ngữ), Dịch Live Chat, Bình luận, Mô tả & Menu Dịch nhanh** | Khung phụ đề đè dưới video nội tuyến (hoặc đẩy phụ đề song ngữ qua OSD của cửa sổ `mpv`), nút/phím dịch từng bình luận & chat trực tiếp, menu quả địa cầu `🌐` trên thanh đỉnh TUI. | Bảo toàn 100% |
| **Nhận diện nhạc (Content ID + Shazam v2 thuần Rust)** | Thẻ *Nhạc trong video này* trong trang Xem + nút/phím `[Nhận diện nhạc]` thu mẫu âm thanh 12 giây và hiển thị kết quả kèm tìm kiếm/sao chép, cộng thêm lệnh `stube music-id`. | Bảo toàn 100% |
| **Quản lý Kênh thông minh (Kênh ghim, Đang Live, Sắp chiếu, Kênh không hoạt động, Kênh chết)** | Đầy đủ các tab lọc, đếm ngược công chiếu theo múi giờ máy, vòng đỏ `🔴` quanh kênh đang Live, công cụ kiểm tra & hủy đăng ký hàng loạt kênh bị xóa. | Bảo toàn 100% |
| **Livestream tại mép trực tiếp, Nút `LIVE`, Khung Live Chat & Số người đang xem** | Mở tại mép trực tiếp, phím/nút `LIVE` nhảy về giây mới nhất, khung chat thời gian thực cạnh video, cập nhật định kỳ số người đang xem. | Bảo toàn 100% |
| **Shorts (Tự lướt, Preload RAM, Ngày đăng & Lượt xem, Ngữ cảnh Shorts của kênh)** | Chế độ khung dọc chính giữa Terminal, bình luận mở cạnh bên, giữ nguyên danh sách Shorts của kênh khi mở từ tab Shorts của kênh. | Bảo toàn 100% |
| **Thư viện Offline, Tự chuyển khi mất mạng & Quản lý dung lượng ổ đĩa** | Tự động chuyển sang phát offline khi rớt mạng; biểu đồ Thanh & Vòng tỷ lệ ASCII/Unicode quản lý GB/% kèm ngưỡng cảnh báo & khóa tải mới. | Bảo toàn 100% |
| **Tải xuống đa luồng (`yt-dlp` + `FFmpeg`), chọn đa luồng âm thanh & xuất Transcript** | Trang Tải xuống trong TUI + lệnh `stube dl`; tự phát hiện công cụ mới cài không cần khởi động lại; hủy tải diệt trọn cây tiến trình & xóa tệp `.part`. | Bảo toàn 100% |
| **Cài đặt 8 mục có tìm kiếm tức thì, Trình chọn tệp/trình phát ngoài & 51 Phím tắt** | Trang Cài đặt 8 mục chia khung trái-phải có ô tìm kiếm trực tiếp; hộp thoại duyệt thư mục ngay trong TUI; giữ đủ 51 hành động phím tắt tùy chỉnh + gói phím Vim. | Bảo toàn 100% |
| **16 Ngôn ngữ đồng bộ, Chế độ Portable & Bảo mật (`yt-dlp/ejs` SHA-256)** | Dùng chung 100% bộ từ điển 16 ngôn ngữ, hỗ trợ tệp `streamtube-cli.portable` cạnh binary, kiểm tra SHA-256 & sandbox cho JS solver. | Bảo toàn 100% |

---

## 7. Giải Quyết Các Vấn Đề Kỹ Thuật Đặc Thù Trên Windows & Linux Terminal

1. **Xử lý sự kiện bàn phím trên Windows ConHost / PowerShell vs Linux Terminal**:
   - Trên Windows, `crossterm` phát sinh cả `KeyEventKind::Press` và `KeyEventKind::Release` (trong khi nhiều terminal Linux chỉ gửi `Press` trừ khi bật Kitty keyboard protocol).
   - **Giải pháp**: Chuẩn hóa bộ lọc chỉ nhận `KeyEventKind::Press` cho mọi phím thao tác thường, và dùng kết hợp `KeyEventKind::Release` (nơi hỗ trợ) hoặc bộ đếm nhịp lặp phím cho tính năng **nhấn giữ Space tăng tốc 2x**.
2. **Hiển thị Tiếng Việt có dấu, chữ CJK và Tiếng Ả Rập (RTL) không vỡ khung**:
   - Luôn tính độ rộng cột hiển thị bằng `unicode-width` + tách cụm ký tự bằng `unicode-segmentation` (tránh cắt đôi tổ hợp dấu tiếng Việt hoặc emoji).
   - Áp dụng `unicode-bidi` cho các đoạn văn bản khi ngôn ngữ giao diện là tiếng Ả Rập (`ar`) hoặc bình luận chứa chữ RTL.
3. **Sao chép Clipboard linh hoạt (Cục bộ & Qua SSH)**:
   - Kết hợp `arboard` (ghi trực tiếp clipboard của Windows & Linux X11/Wayland) và chuỗi thoát **OSC 52** để ngay cả khi chạy `streamtube-cli` trên máy chủ Linux từ xa qua SSH, thao tác `Copy link` vẫn chép thẳng vào clipboard máy cá nhân!
4. **Dọn sạch trạng thái Terminal khi thoát hoặc gặp lỗi (`Panic Hook`)**:
   - Đăng ký `std::panic::set_hook` và xử lý tín hiệu `Ctrl+C` / `SIGTERM` để luôn tắt Raw Mode, rời Alternate Screen, tắt bắt chuột, lưu tiến trình video đang xem (`save_progress(true)`), đóng sạch `libmpv` và hủy mọi cây tiến trình `yt-dlp` con trước khi thoát.
5. **Hiệu năng & Tiết kiệm CPU khi nhàn rỗi (0% Idle CPU)**:
   - Vòng lặp TUI hoạt động hoàn toàn hướng sự kiện (**Event-Driven**): chỉ vẽ lại màn hình khi có sự kiện phím/chuột, thay đổi thuộc tính `mpv`, khung hình mới hoặc bộ đếm thời gian đang mở — tuyệt đối không quay vòng lặp polling 60Hz khi màn hình đứng yên!

---

## 8. Lộ Trình Triển Khai Chi Tiết (8 Giai Đoạn)

### Giai đoạn 1: Khởi tạo Dự án & Tách Lõi `core` Không Phụ Thuộc GPUI
- [ ] Khởi tạo `Cargo.toml` tại `F:\Git\StreamTube-CLI` và `build.rs` (tự động nạp/tải `libmpv-2.dll` & `vulkan-1.dll` trên Windows; liên kết động `libmpv.so.2` trên Linux).
- [ ] Chuyển toàn bộ các module backend (`api/*`, `store.rs`, `feed.rs`, `recommend.rs`, `ai_detect.rs`, `import.rs`, `incognito.rs`, `i18n.rs`, `locale.rs`, `shortcuts.rs`, `lan_cast.rs`) sang `src/core/` và thay thế mọi tham chiếu GPUI (`SharedString`, `Rgba`, `Pixels`, `cx.spawn`) bằng kiểu Rust chuẩn + `EventBus`.
- [ ] Đảm bảo chế độ Portable (`streamtube-cli.portable`) và khả năng đọc chung/tương thích định dạng cơ sở dữ liệu SQLite với bản Desktop.
- [ ] **Nghiệm thu GĐ 1**: Toàn bộ >250 bài kiểm thử đơn vị của tầng backend biên dịch sạch và vượt qua 100% với **0 phụ thuộc GUI**.

### Giai đoạn 2: Xây dựng Giao diện CLI Dòng Lệnh & Đầu Ra `--json`
- [ ] Tích hợp `clap` v4 với hệ thống lệnh con (`search`, `watch`, `listen`, `shorts`, `subs`, `channel`, `playlist`, `dl`, `offline`, `music-id`, `translate`, `cast`, `auth`, `import`, `export`, `config`).
- [ ] Xây dựng bộ kết xuất bảng ANSI cho terminal và chế độ `--json` chuẩn hóa cho scripting / `fzf`.
- [ ] Tích hợp phát trực tiếp từ CLI (`stube watch <url>` và `stube listen <url>`) với điều khiển phím ngay trên dòng trạng thái terminal + MPRIS (Linux) & Windows SMTC + `idle_inhibit`.
- [ ] **Nghiệm thu GĐ 2**: Có thể tìm kiếm, nghe nhạc, xem video, tải xuống, dịch thuật và nhận diện nhạc Shazam hoàn chỉnh từ dòng lệnh trên cả Windows PowerShell và Linux Bash/Zsh.

### Giai đoạn 3: Khung Sườn TUI, Đa Tab, Chủ Đề & Hiển Thị Ảnh Terminal (Kể Cả Alacritty)
- [ ] Xây dựng vòng lặp sự kiện `ratatui` + `crossterm` (0% CPU khi nhàn rỗi, Panic Hook an toàn, hỗ trợ đầy đủ bàn phím + chuột).
- [ ] Xây dựng khung giao diện chính: Thanh trên cùng co giãn thông minh, hộp tìm kiếm kèm gợi ý trực tiếp, **Thanh Đa Tab** (giữ thứ tự mở ngầm, ghim tab, Tab ẩn danh), Thanh bên (thu gọn có chú giải / mở rộng / ngăn kéo trượt), hệ thống Toast có nút hành động và Menu ngữ cảnh chuột phải.
- [ ] Xây dựng `sextant.rs` (bộ kết xuất **Unicode 13 Sextant `2×3` & Quadrant `2×2` TrueColor** chuyên dụng cho **Alacritty**) tích hợp cùng `image_pool.rs` (tự động nhận diện Kitty / Sixel / iTerm2 / Sextant `2×3` / Half-block `1×2`).
- [ ] Tích hợp hệ thống Chủ đề (Tối, Sáng, Đen OLED + 7 màu nhấn) và đồng bộ đầy đủ 16 ngôn ngữ.
- [ ] **Nghiệm thu GĐ 3**: Mở `stube` lên giao diện TUI mượt mà, chuyển tab, tìm kiếm có gợi ý, hiển thị rõ ảnh thumbnail ngay trên **cả Alacritty**, Windows Terminal và Kitty/WezTerm.

### Giai đoạn 4: Các Trang Duyệt Nội Dung, Kênh Đăng Ký Thông Minh & Danh Sách Phát
- [ ] Hoàn thiện `HomePage` (chip Tất cả, Mới tải lên, Khám phá, gợi ý cục bộ, khử trùng lặp, cuộn ảo hóa mượt).
- [ ] Hoàn thiện `SearchPage` kèm thanh bộ lọc đầy đủ (sắp xếp, thời gian, loại, thời lượng, 4K, HDR, Live, Phụ đề...).
- [ ] Hoàn thiện `SubscriptionsPage` & `ChannelPage` (Kênh yêu thích đã ghim, tách tab **Đang trực tiếp** & **Sắp phát/Công chiếu** kèm đếm ngược múi giờ máy, lọc kênh lâu không đăng, quét & hủy đăng ký hàng loạt kênh chết, tìm kiếm trong kênh).
- [ ] Hoàn thiện `PlaylistPage` và `LibraryPage` (Lịch sử xem có tìm kiếm/xóa, Watch Later, Favorites, danh sách phát YouTube đồng bộ tài khoản).
- [ ] **Nghiệm thu GĐ 4**: Trải nghiệm duyệt, lọc và quản lý kênh trong TUI đạt 100% tính năng so với bản Desktop.

### Giai đoạn 5: Trình Phát Video Đầy Đủ (Nhúng `wid` Cho Alacritty + Cửa Sổ PiP + Video Nội Tuyến + Mini-Player)
- [ ] Xây dựng `video_embed.rs`: nhúng khung `libmpv --wid` không viền khớp chính xác tọa độ pixel của ô khung TUI bên trong cửa sổ **Alacritty** trên Windows (`HWND` + `WS_EX_NOACTIVATE` giữ nguyên phím cho TUI) và Linux X11 (`$WINDOWID` subwindow), tự co giãn theo sự kiện resize/cuộn trang.
- [ ] Kết nối `Player` controller vào TUI hỗ trợ chuyển nóng giữa **4 chế độ hiển thị** (Nhúng `wid` 4K60 trong khung Terminal, Cửa sổ nổi PiP đồng bộ phím 2 chiều cho Wayland/đa màn hình, Video nội tuyến Kitty/Sixel/Sextant `2×3`, và Thuần Âm thanh / Music Mode).
- [ ] Hoàn thiện trang `WatchPage` trong TUI: thanh tiến trình + **Heatmap** ASCII/Braille, danh sách Chương, Hàng đợi (kéo/di chuyển, trộn bài giữ bài đang phát ở đầu, tự bỏ qua video lỗi, xóa video đã xem), lặp A-B, xoay video, cắt viền đen, EQ + chuẩn hóa âm lượng, và bảng `Stats for nerds`.
- [ ] Triển khai **Mini-player tự động ngay trong Terminal** khi người dùng cuộn xuống phần mô tả/bình luận (hoạt động cho cả khung nhúng `wid` trên Alacritty lẫn khung video nội tuyến!), và tích hợp thông báo tương tác **SponsorBlock** (`Unskip`, `Upvote`, `Downvote`).
- [ ] Tích hợp phát độc lập trên từng Tab (kèm thời gian chờ 60 giây giữ âm thanh không khựng khi chuyển tab) và tự khôi phục khi rớt mạng/đổi tai nghe.
- [ ] **Nghiệm thu GĐ 5**: Xem video 4K60 sắc nét nằm gọn ngay trong Alacritty (Windows/X11), PiP mượt trên Wayland, hoặc xem thuần ký tự Sextant `2×3` ở tốc độ 1x–4x đầy đủ điều khiển nâng cao.

### Giai đoạn 6: Phụ Đề Song Ngữ, Dịch Thuật, Bình Luận, Live Chat, Shorts & Shazam Music ID
- [ ] Tích hợp **Dịch phụ đề thời gian thực & Song ngữ** (vẽ khung phụ đề song ngữ căn lề chuẩn trong khung video nội tuyến VÀ đồng bộ OSD cho cửa sổ `mpv` rời), kèm menu Dịch nhanh `🌐` trên thanh đỉnh.
- [ ] Hoàn thiện khu vực **Bình luận ảo hóa** (>1.000 bình luận vẫn cuộn tức thì, hỗ trợ Hàng đầu / Mới nhất / **Theo mốc thời gian - Timed**, dịch từng bình luận, đăng bình luận/trả lời/thả thích) và mô tả tương tác (mở link an toàn, nhảy timestamp).
- [ ] Hoàn thiện khung **Live Chat** thời gian thực (Top/All chat, gửi tin nhắn, dịch tự động theo lô hoặc từng tin) và màn hình chờ Công chiếu.
- [ ] Hoàn thiện trang **Shorts** trong Terminal (khung dọc, preload 5 Shorts vào RAM, tự lướt, giữ ngữ cảnh Shorts của kênh, khung bình luận cạnh bên).
- [ ] Tích hợp thẻ *Nhạc trong video này* + nút **Nhận diện nhạc Shazam v2** và hộp thoại **LAN Cast** kèm mã QR Unicode.
- [ ] **Nghiệm thu GĐ 6**: Mọi tính năng tương tác cộng đồng, dịch thuật đa luồng, Shorts và nhận diện nhạc hoạt động trọn vẹn.

### Giai đoạn 7: Thư Viện Offline, Tải Xuống, Cài Đặt 8 Mục, Tài Khoản & Sao Lưu
- [ ] Hoàn thiện trang **Tải xuống** (hàng đợi `yt-dlp` + `FFmpeg`, chọn chất lượng/codec/nhiều luồng âm thanh, tải bản chép lời `.srt`/`.vtt`/`.txt`, hủy sạch cây tiến trình & tệp `.part`).
- [ ] Hoàn thiện trang **Thư viện Video Offline** (tự động chuyển chế độ offline khi mất mạng, bảng quản lý dung lượng ổ đĩa với biểu đồ Thanh/Vòng TUI, cảnh báo & khóa khi chạm ngưỡng GB/%).
- [ ] Hoàn thiện trang **Cài đặt 8 mục** có ô tìm kiếm trực tiếp, trình duyệt chọn thư mục/tệp ngay trong TUI, tự nhận diện trình phát ngoài, trình ghi 51 phím tắt tùy chỉnh + bật/tắt chế độ phím Vim, quản lý đa Hồ sơ (Profiles), đăng nhập OAuth / kết nối Trình duyệt (hỗ trợ proxy có mật khẩu), và Nhập/Xuất (JSON, Takeout, FreeTube).
- [ ] **Nghiệm thu GĐ 7**: Hoàn tất 100% ma trận tính năng của ứng dụng.

### Giai đoạn 8: Tối Ưu Hiệu Năng, Kiểm Thử Đa Nền Tảng & Đóng Gói Phát Hành
- [ ] Kiểm thử tự động (Unit tests + Integration tests cho parser CLI, TUI snapshot tests với `ratatui::backend::TestBackend`, kiểm thử đồng bộ 16 ngôn ngữ `missing=0`, kiểm thử `libmpv` options).
- [ ] Tinh chỉnh hiệu năng bộ nhớ (mục tiêu RAM khi duyệt TUI < 35 MB, CPU nhàn rỗi = 0%) và kiểm tra tương thích thực tế trên Windows 10/11 (PowerShell 5.1/7, Windows Terminal, WezTerm) và Linux (Arch, Ubuntu/Debian, Fedora — Wayland, X11 và SSH headless).
- [ ] Thiết lập GitHub Actions CI/CD đóng gói tự động:
  - **Windows**: `.zip` Portable (kèm `libmpv-2.dll`, `vulkan-1.dll`), gói cài đặt `.msi` / WinGet / Scoop manifest.
  - **Linux**: Binary `.tar.gz`, gói `.deb`, `.rpm`, `PKGBUILD` (AUR) và AppImage.
- [ ] Viết tài liệu `README.md` & `README.vi.md` chi tiết kèm ảnh chụp/GIF demo TUI & CLI.

