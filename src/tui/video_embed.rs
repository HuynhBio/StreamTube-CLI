//! Pixel-accurate native `libmpv --wid` video embedding inside terminal cells
//! (Alacritty / Windows Terminal / WezTerm on Windows & X11/XWayland) plus Wayland PiP
//! compositor pinning helpers (Hyprland / Sway).
//!
//! - **Windows**: Creates a borderless owned `WS_POPUP` overlay with `WS_EX_NOACTIVATE |
//!   WS_EX_TOOLWINDOW` aligned to the host terminal's client area via `ClientToScreen`,
//!   keeping 100% of keyboard & mouse focus inside the terminal TUI with zero cross-process
//!   input queue deadlocks.
//! - **Linux X11 / XWayland**: Creates a borderless child X11 subwindow under `$WINDOWID`
//!   (exported by Alacritty) via `x11rb` with `EventMask::NO_EVENT` so all input remains in TUI.
//! - **Linux Wayland**: Reports [`EmbedSupport::WaylandPipOnly`] so `RenderMode::Auto`
//!   selects borderless PiP with 2-way TUI key sync + optional Hyprland/Sway pin IPC.
use anyhow::Result;
use ratatui::layout::Rect;

/// Exact pixel rectangle for positioning a native `libmpv --wid` surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Capabilities of the current terminal/compositor for native video embedding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedSupport {
    /// Windows host terminal `HWND` available for `WS_EX_NOACTIVATE` overlay.
    WindowsHwnd,
    /// Linux X11 / XWayland `$WINDOWID` available for child X11 subwindow.
    LinuxX11WindowId,
    /// Pure Wayland session (no cross-process subwindow embedding): prefer Mode B PiP.
    WaylandPipOnly,
    /// SSH / TTY / headless environment without a local display server.
    TerminalOnly,
}

impl EmbedSupport {
    pub fn can_embed_wid(self) -> bool {
        matches!(self, Self::WindowsHwnd | Self::LinuxX11WindowId)
    }

    pub fn can_open_native_window(self) -> bool {
        !matches!(self, Self::TerminalOnly)
    }
}

/// Detects native video embedding support for the current terminal session.
pub fn detect_embed_support() -> EmbedSupport {
    if std::env::var_os("SSH_CONNECTION").is_some()
        || std::env::var_os("SSH_TTY").is_some()
        || std::env::var_os("SSH_CLIENT").is_some()
    {
        return EmbedSupport::TerminalOnly;
    }

    #[cfg(target_os = "windows")]
    {
        if windows_impl::find_terminal_hwnd().is_some() {
            EmbedSupport::WindowsHwnd
        } else if windows_impl::find_host_window_for_monitor().is_some() {
            // Running inside an IDE integrated terminal panel (e.g. VS Code / Antigravity):
            // Mode B (`Side Win`) still works cleanly on the host monitor, while Mode A
            // `--wid` is disabled so it never overlays the IDE editor area.
            EmbedSupport::WaylandPipOnly
        } else {
            EmbedSupport::TerminalOnly
        }
    }

    #[cfg(target_os = "linux")]
    {
        let has_display = std::env::var_os("DISPLAY").is_some();
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if has_display && !has_wayland {
            let has_x11_wid = std::env::var("WINDOWID")
                .ok()
                .and_then(|s| parse_window_id(&s))
                .is_some();
            if has_x11_wid || linux_impl::X11Surface::has_terminal_x11_window() {
                return EmbedSupport::LinuxX11WindowId;
            }
        }
        if has_wayland || has_display {
            EmbedSupport::WaylandPipOnly
        } else {
            EmbedSupport::TerminalOnly
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        EmbedSupport::TerminalOnly
    }
}

/// Parses a decimal or `0x`-prefixed hexadecimal X11 `$WINDOWID` string.
pub fn parse_window_id(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).ok().filter(|&id| id != 0)
    } else {
        trimmed.parse::<u32>().ok().filter(|&id| id != 0)
    }
}

/// Maps a terminal cell rectangle `cell` inside a `(term_cols, term_rows)` terminal
/// whose client area measures `(client_w, client_h)` pixels into exact client pixels.
pub fn cell_rect_to_pixels(
    cell: Rect,
    term_cols: u16,
    term_rows: u16,
    client_w: u32,
    client_h: u32,
) -> PixelRect {
    if term_cols == 0 || term_rows == 0 || client_w == 0 || client_h == 0 || cell.width == 0 || cell.height == 0 {
        return PixelRect::default();
    }
    let cols = term_cols as u64;
    let rows = term_rows as u64;
    let cw = client_w as u64;
    let ch = client_h as u64;

    let x0 = (cell.x as u64 * cw) / cols;
    let y0 = (cell.y as u64 * ch) / rows;
    let x1 = (((cell.x as u64) + (cell.width as u64)).min(cols) * cw) / cols;
    let y1 = (((cell.y as u64) + (cell.height as u64)).min(rows) * ch) / rows;

    PixelRect {
        x: x0 as i32,
        y: y0 as i32,
        width: x1.saturating_sub(x0).max(1) as u32,
        height: y1.saturating_sub(y0).max(1) as u32,
    }
}

/// Dedicated Wayland `app_id` assigned to `libmpv` side video windows so compositors
/// (`niri`, `Hyprland`, `Sway`, GNOME, KDE) can match reliably from frame 0.
pub const WAYLAND_PIP_APP_ID: &str = "streamtube-video";

/// Parses `niri msg --json windows` output and returns the numeric window `id` matching
/// `WAYLAND_PIP_APP_ID` first, then exact `window_title`, then `"StreamTube Video"` prefix.
pub fn find_niri_window_id(windows_json: &str, window_title: &str) -> Option<u64> {
    let list: serde_json::Value = serde_json::from_str(windows_json).ok()?;
    let arr = list.as_array()?;
    // 1. Exact Wayland app_id match (available immediately at window creation)
    if let Some(id) = arr.iter().find_map(|w| {
        (w.get("app_id").and_then(|a| a.as_str()) == Some(WAYLAND_PIP_APP_ID))
            .then(|| w.get("id").and_then(|v| v.as_u64()))
            .flatten()
    }) {
        return Some(id);
    }
    // 2. Exact title match
    if let Some(id) = arr.iter().find_map(|w| {
        (w.get("title").and_then(|t| t.as_str()) == Some(window_title))
            .then(|| w.get("id").and_then(|v| v.as_u64()))
            .flatten()
    }) {
        return Some(id);
    }
    // 3. Fallback: any StreamTube Video window
    arr.iter().find_map(|w| {
        w.get("title")
            .and_then(|t| t.as_str())
            .filter(|t| t.starts_with("StreamTube Video") || t.starts_with("StreamTube PiP"))
            .and_then(|_| w.get("id").and_then(|v| v.as_u64()))
    })
}

/// Parses `niri msg --json focused-window` and returns the focused window's numeric `id`.
pub fn parse_niri_focused_window_id(json: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("id").and_then(|id| id.as_u64())
}

/// Target geometry for opening Mode B (`Side Win`) on the right half of the active monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideWindowTarget {
    /// Exact virtual-desktop pixel rectangle for the right half of the active monitor.
    pub rect: PixelRect,
    /// Optional 0-based monitor index for `mpv --screen=<idx>`.
    pub screen_index: Option<usize>,
    /// `mpv --autofit` value (`"{w}x{h}"`).
    pub autofit: String,
    /// Relative `mpv --geometry` value (`"{w}x{h}-0+50%"` on target `--screen`).
    pub geometry: String,
}

/// Captures and caches the host terminal window handle early at TUI startup, before any
/// native `mpv` window is created, so switching Mode B -> Mode A never latches onto an `mpv` window.
pub fn capture_host_terminal_handle() {
    #[cfg(target_os = "windows")]
    {
        let _ = windows_impl::find_terminal_hwnd();
        let _ = windows_impl::find_host_window_for_monitor();
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::X11Surface::capture_host_window();
    }
}

/// Walks a `pid -> (parent_pid, exe_name)` table upward from `start_pid`, returning closest
/// ancestors first and stopping before OS desktop/session shells (such as `explorer.exe`).
pub(crate) fn walk_ancestor_pids(
    start_pid: u32,
    table: &std::collections::HashMap<u32, (u32, String)>,
) -> Vec<(u32, String)> {
    let mut chain = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut cur = start_pid;
    visited.insert(cur);
    for _ in 0..16 {
        let Some((ppid, _)) = table.get(&cur) else {
            break;
        };
        if *ppid == 0 || !visited.insert(*ppid) {
            break;
        }
        let exe = table
            .get(ppid)
            .map(|(_, name)| name.to_ascii_lowercase())
            .unwrap_or_default();
        if is_system_shell_exe(&exe) {
            break;
        }
        chain.push((*ppid, exe));
        cur = *ppid;
    }
    chain
}

pub(crate) fn is_system_shell_exe(exe_lower: &str) -> bool {
    matches!(
        exe_lower,
        "explorer.exe"
            | "services.exe"
            | "svchost.exe"
            | "winlogon.exe"
            | "wininit.exe"
            | "csrss.exe"
            | "smss.exe"
            | "sihost.exe"
            | "dwm.exe"
            | "lsass.exe"
            | "systemd"
            | "init"
    )
}

/// Returns `true` when `exe_lower` is an IDE/editor hosting a sub-panel integrated terminal
/// (whose outer window client area is the entire IDE, not the terminal grid).
pub(crate) fn is_ide_host_exe(exe_lower: &str) -> bool {
    matches!(
        exe_lower,
        "code.exe"
            | "code - insiders.exe"
            | "cursor.exe"
            | "antigravity.exe"
            | "windsurf.exe"
            | "zed.exe"
            | "idea64.exe"
            | "clion64.exe"
            | "rustrover64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
            | "goland64.exe"
            | "rider64.exe"
            | "devenv.exe"
            | "code"
            | "cursor"
            | "antigravity"
    )
}

/// Computes the active monitor target for Mode B (`Side Win`) so multi-monitor setups
/// (including monitors positioned left/above primary with negative X/Y coordinates)
/// always open the 2nd video window on the right half of the SAME monitor as the terminal.
pub fn side_window_target_for_active_monitor() -> Option<SideWindowTarget> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::active_monitor_target()
            .map(|(idx, work)| build_side_window_target(work, idx))
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return None;
        }
        linux_impl::X11Surface::active_monitor_target()
            .map(|(idx, work)| build_side_window_target(work, Some(idx)))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

/// Builds a [`SideWindowTarget`] for the right half of `monitor_work`.
///
/// Uses `--screen=<idx>` + `--geometry={w}x{h}-0+50%` (right-aligned, vertically centered on
/// that specific monitor) instead of raw `-X` pixel offsets, because `mpv` interprets `-X`
/// as an offset from the right edge of screen 0 rather than a negative virtual coordinate.
pub fn build_side_window_target(
    monitor_work: PixelRect,
    screen_index: Option<usize>,
) -> SideWindowTarget {
    let w = (monitor_work.width / 2).max(320);
    let h = ((monitor_work.height as u64 * 92) / 100).max(240) as u32;
    let x = monitor_work.x + (monitor_work.width.saturating_sub(w) as i32);
    let y = monitor_work.y + ((monitor_work.height.saturating_sub(h) / 2) as i32);
    let rect = PixelRect {
        x,
        y,
        width: w,
        height: h,
    };
    let autofit = format!("{w}x{h}");
    // When we know the target monitor's `--screen=<idx>`, `-0+50%` aligns cleanly to that
    // monitor's right edge regardless of whether its virtual desktop X/Y is positive or negative.
    // Without `--screen`, use explicit signed `+-X+-Y` syntax (`+-` for negative coords in mpv).
    let geometry = if screen_index.is_some() {
        format!("{w}x{h}-0+50%")
    } else {
        format!("{w}x{h}+{x}+{y}")
    };
    SideWindowTarget {
        rect,
        screen_index,
        autofit,
        geometry,
    }
}

/// Parses `xrandr --listmonitors` output into monitor rectangles `(x, y, width, height)`,
/// supporting both positive and negative X/Y offsets (e.g. `1920/527x1080/296-1920+0`).
pub fn parse_xrandr_monitors(output: &str) -> Vec<PixelRect> {
    let mut out = Vec::new();
    for line in output.lines() {
        for token in line.split_whitespace() {
            if let Some(rect) = parse_xrandr_geom_token(token) {
                out.push(rect);
                break;
            }
        }
    }
    out
}

fn parse_xrandr_geom_token(token: &str) -> Option<PixelRect> {
    // Format: `<w>[/<mm_w>]x<h>[/<mm_h>][+-]<x>[+-]<y>`
    let x_sep = token.find('x')?;
    let w_raw = &token[..x_sep];
    let after_x = &token[x_sep + 1..];
    let off_pos = after_x.find(['+', '-'])?;
    let h_raw = &after_x[..off_pos];
    let offsets = &after_x[off_pos..];
    // Find second sign (`+` or `-`) after index 0.
    let y_rel = offsets[1..].find(['+', '-'])? + 1;
    let x_str = &offsets[..y_rel];
    let y_str = &offsets[y_rel..];

    let width = w_raw.split('/').next()?.parse::<u32>().ok()?;
    let height = h_raw.split('/').next()?.parse::<u32>().ok()?;
    let x = x_str.parse::<i32>().ok()?;
    let y = y_str.parse::<i32>().ok()?;
    (width > 0 && height > 0).then_some(PixelRect {
        x,
        y,
        width,
        height,
    })
}

/// Picks the `(monitor_index, monitor_rect)` containing point `(px, py)`, falling back to monitor 0.
pub fn pick_monitor_for_point(monitors: &[PixelRect], px: i32, py: i32) -> Option<(usize, PixelRect)> {
    monitors
        .iter()
        .copied()
        .enumerate()
        .find(|(_, m)| {
            px >= m.x
                && px < m.x + (m.width as i32)
                && py >= m.y
                && py < m.y + (m.height as i32)
        })
        .or_else(|| monitors.first().copied().map(|m| (0, m)))
}

/// Captures the currently focused `niri` window ID (the user's terminal) right before
/// creating the right-side video window so keyboard focus returns to the terminal cleanly.
pub fn capture_wayland_focused_window() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("NIRI_SOCKET").is_some()
            && let Ok(out) = std::process::Command::new("niri")
                .args(["msg", "--json", "focused-window"])
                .output()
            && out.status.success()
        {
            return parse_niri_focused_window_id(&String::from_utf8_lossy(&out.stdout));
        }
    }
    None
}

/// Snapshots any currently visible own-process Mode B `mpv` window handles before creating
/// a new Mode B instance, so rapid `[v]` mode switches never match a dying previous window.
pub fn snapshot_existing_side_windows() -> Vec<isize> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::list_own_mpv_windows()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// Places the 2nd side-by-side video window cleanly on the right half of the active monitor
/// and returns keyboard focus to the host terminal:
/// - **Windows**: Waits for the newly created own-process `mpv` window (ignoring any dying
///   windows in `exclude_hwnds`), corrects its monitor via `SetWindowPos` if it landed on the
///   wrong display, and restores keyboard focus to the host terminal `HWND`.
/// - **Linux `niri`**: Sets the tiled companion column width to `50%` and focuses the terminal.
pub fn try_place_side_window_right(
    window_title: &str,
    restore_focus_id: Option<u64>,
    target: Option<SideWindowTarget>,
    exclude_hwnds: Vec<isize>,
) {
    #[cfg(target_os = "windows")]
    {
        let _ = restore_focus_id;
        if let Some(target) = target {
            windows_impl::place_side_window_on_monitor(window_title, target.rect, exclude_hwnds);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (target, exclude_hwnds);
        if std::env::var_os("NIRI_SOCKET").is_some() {
            let title = window_title.to_string();
            let _ = std::thread::Builder::new()
                .name("niri-side-win".into())
                .spawn(move || {
                    for _ in 0..40 {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        let Ok(out) = std::process::Command::new("niri")
                            .args(["msg", "--json", "windows"])
                            .output()
                        else {
                            return;
                        };
                        if !out.status.success() {
                            continue;
                        }
                        let json = String::from_utf8_lossy(&out.stdout);
                        if let Some(id) = find_niri_window_id(&json, &title) {
                            let id_s = id.to_string();
                            let _ = std::process::Command::new("niri")
                                .args(["msg", "action", "set-window-width", "--id", &id_s, "50%"])
                                .output();
                            if let Some(term_id) = restore_focus_id
                                && term_id != id
                            {
                                let _ = std::process::Command::new("niri")
                                    .args([
                                        "msg",
                                        "action",
                                        "focus-window",
                                        "--id",
                                        &term_id.to_string(),
                                    ])
                                    .output();
                            }
                            return;
                        }
                    }
                });
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (window_title, restore_focus_id, target, exclude_hwnds);
    }
}

/// Live OS-native embedded video surface handle (`HWND` on Windows, X11 `Window` on Linux).
/// Automatically hides and destroys the native window when dropped.
pub struct EmbeddedSurface {
    #[cfg(target_os = "windows")]
    inner: windows_impl::WinSurface,
    #[cfg(target_os = "linux")]
    inner: linux_impl::X11Surface,
    last_cell: Option<(Rect, u16, u16)>,
    visible: bool,
}

impl EmbeddedSurface {
    /// Creates a native borderless video surface attached to the host terminal window.
    pub fn create() -> Result<Self> {
        Self::create_with_initial(None)
    }

    /// Creates a native borderless video surface pre-positioned on the active terminal monitor
    /// and (when `initial` is provided) aligned to the exact cell viewport before `libmpv`
    /// initializes D3D11/OpenGL.
    pub fn create_with_initial(initial: Option<(Rect, u16, u16)>) -> Result<Self> {
        #[cfg(target_os = "windows")]
        {
            let inner = windows_impl::WinSurface::create(initial)?;
            Ok(Self {
                inner,
                last_cell: initial,
                visible: initial.is_some(),
            })
        }

        #[cfg(target_os = "linux")]
        {
            let mut inner = linux_impl::X11Surface::create()?;
            if let Some((cell, cols, rows)) = initial {
                inner.sync(cell, cols, rows, true);
            }
            Ok(Self {
                inner,
                last_cell: initial,
                visible: initial.is_some(),
            })
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            let _ = initial;
            anyhow::bail!("native wid embedding is only supported on Windows and Linux X11")
        }
    }

    /// Returns the raw platform window identifier formatted for `libmpv`'s `wid` option.
    pub fn wid_string(&self) -> String {
        #[cfg(target_os = "windows")]
        {
            self.inner.wid().to_string()
        }
        #[cfg(target_os = "linux")]
        {
            self.inner.wid().to_string()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            String::new()
        }
    }

    /// Synchronizes the native video window bounds to match `cell` inside `(term_cols, term_rows)`.
    /// Also hides the overlay automatically if the terminal window is minimized or occluded.
    pub fn sync_bounds(&mut self, cell: Rect, term_cols: u16, term_rows: u16, show: bool) {
        if !show || cell.width < 4 || cell.height < 2 {
            self.set_visible(false);
            return;
        }
        let key = (cell, term_cols, term_rows);
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            let moved = self.last_cell != Some(key);
            if moved || !self.visible {
                self.inner.sync(cell, term_cols, term_rows, true);
                self.last_cell = Some(key);
                self.visible = true;
            } else {
                // Keep tracking terminal window drags/minimizes cheaply.
                self.inner.track_owner_position(cell, term_cols, term_rows);
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            let _ = key;
        }
    }

    /// Shows or hides the embedded native window without destroying `libmpv`.
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            self.inner.set_visible(visible);
        }
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::{PixelRect, cell_rect_to_pixels, is_ide_host_exe, walk_ancestor_pids};
    use anyhow::{Result, anyhow};
    use parking_lot::Mutex;
    use ratatui::layout::Rect;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, OnceLock};
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BLACK_BRUSH, ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, GetStockObject, HBRUSH,
        HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::System::Console::GetConsoleWindow;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_OWNDC, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, EnumChildWindows, EnumWindows, GA_ROOT, GA_ROOTOWNER, GWL_EXSTYLE,
        GW_OWNER, GetAncestor, GetClassNameW, GetClientRect, GetForegroundWindow, GetMessageW,
        GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
        HWND_TOP, IsIconic, IsWindow, IsWindowVisible, KillTimer, MSG, PostMessageW,
        PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
        SWP_NOZORDER, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
        WM_APP, WM_DESTROY, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_TIMER, WNDCLASSEXW,
        WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use windows::core::{BOOL, PCWSTR};

    static CLASS_ATOM: OnceLock<u16> = OnceLock::new();
    /// Cached standalone terminal `HWND` for Mode A (`EmbeddedWid`) — guaranteed to belong to
    /// our actual ancestor terminal process (never a random foreground app or our own `mpv`).
    static HOST_TERMINAL_HWND: AtomicIsize = AtomicIsize::new(0);
    /// Cached host window `HWND` (may be an IDE window) used to pick the right monitor for Mode B.
    static HOST_MONITOR_HWND: AtomicIsize = AtomicIsize::new(0);

    const WM_STUBE_SYNC: u32 = WM_APP + 1;
    const WM_STUBE_DESTROY: u32 = WM_APP + 2;
    const TRACK_TIMER_ID: usize = 1;
    const MA_NOACTIVATE: isize = 3;
    const HTTRANSPARENT: isize = -1;

    const CLASS_NAME_STR: &str = "StreamTubeVidOvl";
    const CLASS_NAME_UTF16: &[u16] = &[
        b'S' as u16, b't' as u16, b'r' as u16, b'e' as u16, b'a' as u16, b'm' as u16, b'T' as u16,
        b'u' as u16, b'b' as u16, b'e' as u16, b'V' as u16, b'i' as u16, b'd' as u16, b'O' as u16,
        b'v' as u16, b'l' as u16, 0,
    ];

    /// Coalesced desired bounds shared between the TUI thread and the dedicated Win32 UI thread.
    #[derive(Clone, Copy, Debug, Default)]
    struct DesiredState {
        cell: Rect,
        term_cols: u16,
        term_rows: u16,
        show: bool,
    }

    /// Wraps raw `HWND` pointers solely for cross-thread message posting (`PostMessageW` is thread-safe).
    #[derive(Clone, Copy)]
    struct SendHwnd(isize);

    impl SendHwnd {
        fn as_hwnd(self) -> HWND {
            HWND(self.0 as *mut std::ffi::c_void)
        }
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            // Never steal focus or intercept clicks from the host terminal.
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT),
            // Let libmpv's D3D11/OpenGL swapchain own every pixel without GDI black-flash erasures.
            WM_ERASEBKGND => LRESULT(1),
            WM_DESTROY => {
                // SAFETY: Terminates this dedicated overlay thread's GetMessageW loop cleanly.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: Standard Win32 default window procedure forwarding.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn is_own_process_window(hwnd: HWND) -> bool {
        // SAFETY: Read-only Win32 PID query.
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            pid != 0 && pid == GetCurrentProcessId()
        }
    }

    struct MonitorSearch {
        target: HMONITOR,
        current_idx: usize,
        found_idx: Option<usize>,
    }

    unsafe extern "system" fn enum_monitors_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        // SAFETY: `lparam` points to stack-local `MonitorSearch` for the duration of `EnumDisplayMonitors`.
        let st = unsafe { &mut *(lparam.0 as *mut MonitorSearch) };
        if hmon == st.target {
            st.found_idx = Some(st.current_idx);
            return BOOL(0);
        }
        st.current_idx += 1;
        BOOL(1)
    }

    /// Returns `(mpv_screen_index, rcWork)` for the monitor currently hosting the terminal.
    pub(super) fn active_monitor_target() -> Option<(Option<usize>, PixelRect)> {
        let hwnd = find_terminal_hwnd().or_else(find_host_window_for_monitor)?;
        // SAFETY: Read-only Win32 monitor metadata query for a valid HWND.
        unsafe {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon.0.is_null() {
                return None;
            }
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut info).as_bool() {
                return None;
            }
            let r = info.rcWork;
            let w = (r.right - r.left).max(0) as u32;
            let h = (r.bottom - r.top).max(0) as u32;
            if w < 320 || h < 240 {
                return None;
            }
            let mut search = MonitorSearch {
                target: hmon,
                current_idx: 0,
                found_idx: None,
            };
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(enum_monitors_proc),
                LPARAM(&mut search as *mut MonitorSearch as isize),
            );
            Some((
                search.found_idx,
                PixelRect {
                    x: r.left,
                    y: r.top,
                    width: w,
                    height: h,
                },
            ))
        }
    }

    fn snapshot_process_table() -> HashMap<u32, (u32, String)> {
        let mut table = HashMap::new();
        // SAFETY: Read-only Win32 process snapshot properly closed via `CloseHandle`.
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return table;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let nul = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..nul]);
                    table.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        table
    }

    fn window_class_name(hwnd: HWND) -> String {
        // SAFETY: Read-only Win32 class query into fixed stack buffer.
        unsafe {
            let mut buf = [0u16; 96];
            let len = GetClassNameW(hwnd, &mut buf) as usize;
            String::from_utf16_lossy(&buf[..len])
        }
    }

    fn is_viable_top_window(hwnd: HWND) -> bool {
        // SAFETY: Read-only Win32 window style/geometry checks.
        unsafe {
            if hwnd.0.is_null()
                || !IsWindow(Some(hwnd)).as_bool()
                || !IsWindowVisible(hwnd).as_bool()
                || is_own_process_window(hwnd)
            {
                return false;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 {
                return false;
            }
            let cls = window_class_name(hwnd);
            if cls == CLASS_NAME_STR
                || cls == "IME"
                || cls == "MSCTFIME UI"
                || cls == "Default IME"
                || cls == "PseudoConsoleWindow"
                || cls.starts_with("GDI+ Hook")
            {
                return false;
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return false;
            }
            (r.right - r.left) >= 160 && (r.bottom - r.top) >= 100
        }
    }

    struct PidWindowCollect {
        target_pid: Option<u32>,
        required_class: Option<&'static str>,
        windows: Vec<HWND>,
    }

    unsafe extern "system" fn collect_matching_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to stack-local `PidWindowCollect` during `EnumWindows`.
        let st = unsafe { &mut *(lparam.0 as *mut PidWindowCollect) };
        if !is_viable_top_window(hwnd) {
            return BOOL(1);
        }
        if let Some(want_pid) = st.target_pid {
            let mut pid = 0u32;
            // SAFETY: Read-only PID lookup.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != want_pid {
                return BOOL(1);
            }
        }
        if let Some(want_cls) = st.required_class
            && window_class_name(hwnd) != want_cls
        {
            return BOOL(1);
        }
        st.windows.push(hwnd);
        BOOL(1)
    }

    fn collect_windows(target_pid: Option<u32>, required_class: Option<&'static str>) -> Vec<HWND> {
        let mut st = PidWindowCollect {
            target_pid,
            required_class,
            windows: Vec::new(),
        };
        // SAFETY: Enumerates top-level windows in Z-order (topmost first).
        unsafe {
            let _ = EnumWindows(
                Some(collect_matching_windows_proc),
                LPARAM(&mut st as *mut PidWindowCollect as isize),
            );
        }
        st.windows
    }

    /// Picks the best window from `candidates` (which ALREADY belong strictly to the host
    /// terminal process/class): prefers the foreground window if it is among `candidates`,
    /// otherwise the topmost Z-order candidate (never an unrelated app like Chrome/Explorer).
    fn pick_best_candidate(candidates: &[HWND]) -> Option<HWND> {
        if candidates.is_empty() {
            return None;
        }
        // SAFETY: Read-only foreground handle check.
        let fg_root = unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                HWND::default()
            } else {
                let r = GetAncestor(fg, GA_ROOT);
                if r.0.is_null() { fg } else { r }
            }
        };
        if !fg_root.0.is_null() && candidates.contains(&fg_root) {
            return Some(fg_root);
        }
        candidates.first().copied()
    }

    fn resolve_host_window(allow_ide: bool) -> Option<HWND> {
        // SAFETY: Read-only Win32 console/process/window hierarchy inspection.
        unsafe {
            let table = snapshot_process_table();
            let is_allowed_hwnd = |hwnd: HWND| -> bool {
                if allow_ide {
                    return true;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                table
                    .get(&pid)
                    .is_none_or(|(_, exe)| !is_ide_host_exe(&exe.to_ascii_lowercase()))
            };

            // 1. Classic ConHost visible console window or Windows 11 ConPTY owner window.
            let con = GetConsoleWindow();
            if !con.0.is_null() && IsWindow(Some(con)).as_bool() && !is_own_process_window(con) {
                if IsWindowVisible(con).as_bool() && is_viable_top_window(con) && is_allowed_hwnd(con) {
                    let root = GetAncestor(con, GA_ROOT);
                    return Some(if root.0.is_null() { con } else { root });
                }
                // On Windows 11 ConPTY, the hidden PseudoConsoleWindow's owner points directly
                // to the exact Windows Terminal window hosting this tab (even with multiple WT windows).
                for candidate in [
                    GetWindow(con, GW_OWNER).ok(),
                    Some(GetAncestor(con, GA_ROOTOWNER)),
                ]
                .into_iter()
                .flatten()
                {
                    if candidate != con
                        && is_viable_top_window(candidate)
                        && is_allowed_hwnd(candidate)
                    {
                        let root = GetAncestor(candidate, GA_ROOT);
                        return Some(if root.0.is_null() { candidate } else { root });
                    }
                }
            }

            // 2. Deterministic ancestor process-tree walk from GetCurrentProcessId() upward.
            //    This finds the exact terminal process (`WindowsTerminal.exe`, `alacritty.exe`,
            //    `wezterm-gui.exe`, `mintty.exe`, `tabby.exe`, etc.) even if another window has focus!
            let ancestors = walk_ancestor_pids(GetCurrentProcessId(), &table);
            for (pid, exe) in &ancestors {
                if !allow_ide && is_ide_host_exe(exe) {
                    // Stop walking upward past an IDE integrated terminal: we must not attach
                    // Mode A `--wid` to the IDE's outer editor frame.
                    return None;
                }
                let req_cls = if exe == "windowsterminal.exe" {
                    Some("CASCADIA_HOSTING_WINDOW_CLASS")
                } else {
                    None
                };
                let mut wins = collect_windows(Some(*pid), req_cls);
                if wins.is_empty() && req_cls.is_some() {
                    wins = collect_windows(Some(*pid), None);
                }
                if let Some(best) = pick_best_candidate(&wins) {
                    return Some(best);
                }
            }

            // 3. Windows Terminal DefTerm handoff (`WT_SESSION` set even when launched via Explorer,
            //    so `WindowsTerminal.exe` isn't a direct parent PID): match ONLY WT host windows.
            if std::env::var_os("WT_SESSION").is_some() {
                let wt_wins = collect_windows(None, Some("CASCADIA_HOSTING_WINDOW_CLASS"));
                if let Some(best) = pick_best_candidate(&wt_wins) {
                    return Some(best);
                }
            }

            // 4. Env-hinted standalone terminals (`wezterm-gui.exe` / `alacritty.exe`) if launched
            //    through a detached/muxed parent process.
            let hinted_exe = if std::env::var_os("WEZTERM_EXECUTABLE").is_some()
                || std::env::var_os("WEZTERM_PANE").is_some()
            {
                Some("wezterm-gui.exe")
            } else if std::env::var_os("ALACRITTY_WINDOW_ID").is_some()
                || std::env::var_os("ALACRITTY_SOCKET").is_some()
                || std::env::var_os("ALACRITTY_LOG").is_some()
            {
                Some("alacritty.exe")
            } else {
                None
            };
            if let Some(target_exe) = hinted_exe {
                let mut matching = Vec::new();
                for (&pid, (_, name)) in &table {
                    if name.eq_ignore_ascii_case(target_exe) {
                        matching.extend(collect_windows(Some(pid), None));
                    }
                }
                if let Some(best) = pick_best_candidate(&matching) {
                    return Some(best);
                }
            }

            None
        }
    }

    /// Finds the exact standalone host terminal window (`WindowsTerminal`, `Alacritty`, `WezTerm`,
    /// `ConHost`, `Mintty`, etc.) via process-tree ancestry & console ownership.
    /// NEVER blindly attaches to an unrelated foreground window (Chrome, Explorer, Antigravity).
    pub(super) fn find_terminal_hwnd() -> Option<HWND> {
        // SAFETY: Re-validating cached HWND is read-only Win32 metadata.
        unsafe {
            let cached_raw = HOST_TERMINAL_HWND.load(Ordering::Relaxed);
            if cached_raw != 0 {
                let cached = HWND(cached_raw as *mut std::ffi::c_void);
                if IsWindow(Some(cached)).as_bool() && !is_own_process_window(cached) {
                    return Some(cached);
                }
            }
        }
        let chosen = resolve_host_window(false)?;
        HOST_TERMINAL_HWND.store(chosen.0 as isize, Ordering::Relaxed);
        Some(chosen)
    }

    /// Finds the host window (including IDE windows) solely for choosing the active monitor
    /// for Mode B (`Side Win`).
    pub(super) fn find_host_window_for_monitor() -> Option<HWND> {
        // SAFETY: Re-validating cached HWND is read-only Win32 metadata.
        unsafe {
            let cached_raw = HOST_MONITOR_HWND.load(Ordering::Relaxed);
            if cached_raw != 0 {
                let cached = HWND(cached_raw as *mut std::ffi::c_void);
                if IsWindow(Some(cached)).as_bool() && !is_own_process_window(cached) {
                    return Some(cached);
                }
            }
        }
        let chosen = resolve_host_window(true)?;
        HOST_MONITOR_HWND.store(chosen.0 as isize, Ordering::Relaxed);
        Some(chosen)
    }

    struct SideWinSearch {
        pid: u32,
        title_prefix: String,
        exclude: Vec<isize>,
        found: Option<HWND>,
    }

    unsafe extern "system" fn collect_own_mpv_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to stack-local `(u32, Vec<isize>)` during `EnumWindows`.
        let st = unsafe { &mut *(lparam.0 as *mut (u32, Vec<isize>)) };
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == st.0 {
                let mut cls_buf = [0u16; 64];
                let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
                let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
                if cls != CLASS_NAME_STR {
                    st.1.push(hwnd.0 as isize);
                }
            }
            BOOL(1)
        }
    }

    pub(super) fn list_own_mpv_windows() -> Vec<isize> {
        // SAFETY: Read-only Win32 enumeration of our own process's top-level windows.
        unsafe {
            let mut state = (GetCurrentProcessId(), Vec::<isize>::new());
            let _ = EnumWindows(
                Some(collect_own_mpv_windows_proc),
                LPARAM(&mut state as *mut (u32, Vec<isize>) as isize),
            );
            state.1
        }
    }

    unsafe extern "system" fn find_own_mpv_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to stack-local `SideWinSearch` during `EnumWindows`.
        let st = unsafe { &mut *(lparam.0 as *mut SideWinSearch) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            if st.exclude.contains(&(hwnd.0 as isize)) {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != st.pid {
                return BOOL(1);
            }
            let mut cls_buf = [0u16; 64];
            let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
            let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
            if cls == CLASS_NAME_STR {
                return BOOL(1);
            }
            let mut title_buf = [0u16; 256];
            let title_len = GetWindowTextW(hwnd, &mut title_buf) as usize;
            let title = String::from_utf16_lossy(&title_buf[..title_len]);
            if title.starts_with(&st.title_prefix) || title.starts_with("StreamTube Video") {
                st.found = Some(hwnd);
                return BOOL(0);
            }
            BOOL(1)
        }
    }

    /// Ensures our newly created Mode B `mpv` window sits on the same monitor as the terminal
    /// (correcting with `SetWindowPos` only if `mpv` landed on a different display, avoiding
    /// fighting `mpv`'s own `--screen` + `--geometry` DWM frame sizing) and returns focus to
    /// the host terminal so TUI keyboard shortcuts stay active immediately.
    pub(super) fn place_side_window_on_monitor(
        window_title: &str,
        target: PixelRect,
        exclude_hwnds: Vec<isize>,
    ) {
        let title_prefix = window_title.chars().take(48).collect::<String>();
        let term_raw = find_terminal_hwnd()
            .or_else(find_host_window_for_monitor)
            .map(|h| h.0 as isize)
            .unwrap_or(0);
        let _ = std::thread::Builder::new()
            .name("win-side-win".into())
            .spawn(move || {
                // SAFETY: `GetCurrentProcessId` is thread-safe.
                let pid = unsafe { GetCurrentProcessId() };
                for _ in 0..45 {
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    let mut search = SideWinSearch {
                        pid,
                        title_prefix: title_prefix.clone(),
                        exclude: exclude_hwnds.clone(),
                        found: None,
                    };
                    // SAFETY: Enumerates top-level windows to locate our newly created mpv window.
                    unsafe {
                        let _ = EnumWindows(
                            Some(find_own_mpv_window_proc),
                            LPARAM(&mut search as *mut SideWinSearch as isize),
                        );
                    }
                    if let Some(mpv_hwnd) = search.found {
                        // SAFETY: Checks monitor affinity of our own process's mpv window and
                        // gently restores focus back to the host terminal.
                        unsafe {
                            let term_hwnd = HWND(term_raw as *mut std::ffi::c_void);
                            let same_monitor = term_raw != 0
                                && IsWindow(Some(term_hwnd)).as_bool()
                                && MonitorFromWindow(mpv_hwnd, MONITOR_DEFAULTTONEAREST)
                                    == MonitorFromWindow(term_hwnd, MONITOR_DEFAULTTONEAREST);
                            if !same_monitor {
                                let _ = SetWindowPos(
                                    mpv_hwnd,
                                    Some(HWND_TOP),
                                    target.x,
                                    target.y,
                                    (target.width as i32).max(320),
                                    (target.height as i32).max(240),
                                    SWP_NOACTIVATE,
                                );
                            }
                            if term_raw != 0 && IsWindow(Some(term_hwnd)).as_bool() {
                                let _ = SetForegroundWindow(term_hwnd);
                            }
                        }
                        return;
                    }
                }
            });
    }

    struct ViewportChildSearch {
        owner_rect: RECT,
        best: Option<RECT>,
    }

    unsafe extern "system" fn enum_terminal_viewport_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to stack-local `ViewportChildSearch` during `EnumChildWindows`.
        let st = unsafe { &mut *(lparam.0 as *mut ViewportChildSearch) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut cls_buf = [0u16; 96];
            let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
            let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
            // Windows Terminal hosts its terminal surface inside `DesktopWindowContentBridge` /
            // `TermControl` below the top tab strip.
            if cls.contains("DesktopWindowContentBridge") || cls.contains("TermControl") {
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r).is_ok() {
                    let ow = st.owner_rect.right - st.owner_rect.left;
                    let oh = st.owner_rect.bottom - st.owner_rect.top;
                    let rw = r.right - r.left;
                    let rh = r.bottom - r.top;
                    // Must cover most of the width and sit cleanly below a top tab bar.
                    if rw >= (ow * 80) / 100
                        && rh >= (oh * 60) / 100
                        && r.top > st.owner_rect.top + 8
                        && r.top < st.owner_rect.top + 120
                    {
                        let better = st.best.is_none_or(|b| {
                            (rw as i64 * rh as i64) > ((b.right - b.left) as i64 * (b.bottom - b.top) as i64)
                        });
                        if better {
                            st.best = Some(r);
                        }
                    }
                }
            }
            BOOL(1)
        }
    }

    /// Computes the screen-space `(left, top, width, height)` of the host terminal's text grid,
    /// accounting for Windows Terminal's top tab bar when present.
    unsafe fn terminal_viewport_screen_rect(owner: HWND) -> Option<(i32, i32, u32, u32)> {
        let mut client = RECT::default();
        if unsafe { GetClientRect(owner, &mut client) }.is_err() {
            return None;
        }
        let cw = (client.right - client.left).max(0) as u32;
        let ch = (client.bottom - client.top).max(0) as u32;
        if cw < 16 || ch < 16 {
            return None;
        }
        let mut top_left = POINT { x: 0, y: 0 };
        if !unsafe { ClientToScreen(owner, &mut top_left) }.as_bool() {
            return None;
        }
        let owner_screen = RECT {
            left: top_left.x,
            top: top_left.y,
            right: top_left.x + cw as i32,
            bottom: top_left.y + ch as i32,
        };
        let mut search = ViewportChildSearch {
            owner_rect: owner_screen,
            best: None,
        };
        let _ = unsafe {
            EnumChildWindows(
                Some(owner),
                Some(enum_terminal_viewport_proc),
                LPARAM(&mut search as *mut ViewportChildSearch as isize),
            )
        };
        if let Some(vp) = search.best {
            let vw = (vp.right - vp.left).max(16) as u32;
            let vh = (vp.bottom - vp.top).max(16) as u32;
            return Some((vp.left, vp.top, vw, vh));
        }
        Some((top_left.x, top_left.y, cw, ch))
    }

    fn apply_bounds_on_ui_thread(
        owner: HWND,
        overlay: HWND,
        desired: DesiredState,
        last_rect: &mut (i32, i32, i32, i32),
        is_shown: &mut bool,
    ) {
        // SAFETY: Called exclusively on the dedicated Win32 UI thread that owns `overlay`.
        unsafe {
            if !desired.show
                || desired.cell.width < 4
                || desired.cell.height < 2
                || !IsWindow(Some(owner)).as_bool()
                || !IsWindowVisible(owner).as_bool()
                || IsIconic(owner).as_bool()
            {
                if *is_shown {
                    let _ = ShowWindow(overlay, SW_HIDE);
                    *is_shown = false;
                }
                return;
            }
            let Some((vp_x, vp_y, cw, ch)) = terminal_viewport_screen_rect(owner) else {
                if *is_shown {
                    let _ = ShowWindow(overlay, SW_HIDE);
                    *is_shown = false;
                }
                return;
            };
            let px = cell_rect_to_pixels(desired.cell, desired.term_cols, desired.term_rows, cw, ch);
            let next = (
                vp_x + px.x,
                vp_y + px.y,
                (px.width as i32).max(16),
                (px.height as i32).max(16),
            );
            if next != *last_rect {
                *last_rect = next;
                let _ = SetWindowPos(
                    overlay,
                    Some(HWND_TOP),
                    next.0,
                    next.1,
                    next.2,
                    next.3,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            if !*is_shown {
                let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
                *is_shown = true;
            }
        }
    }

    pub(super) struct WinSurface {
        overlay: SendHwnd,
        desired: Arc<Mutex<DesiredState>>,
        ui_thread: Option<JoinHandle<()>>,
    }

    impl WinSurface {
        /// Spawns a dedicated Win32 message-pump thread that creates and owns the borderless
        /// overlay `HWND`, pre-positioned on the active terminal monitor (and exact cell bounds
        /// when `initial` is provided) BEFORE `libmpv` creates its D3D11/OpenGL swapchain.
        pub(super) fn create(initial: Option<(Rect, u16, u16)>) -> Result<Self> {
            let owner = find_terminal_hwnd().ok_or_else(|| anyhow!("no host terminal HWND"))?;
            let owner_raw = SendHwnd(owner.0 as isize);
            let init_state = match initial {
                Some((cell, term_cols, term_rows)) => DesiredState {
                    cell,
                    term_cols,
                    term_rows,
                    show: true,
                },
                None => DesiredState::default(),
            };
            let desired = Arc::new(Mutex::new(init_state));
            let desired_bg = Arc::clone(&desired);
            let (ready_tx, ready_rx) = mpsc::channel::<Result<SendHwnd>>();

            let handle = std::thread::Builder::new()
                .name("win-vid-overlay".into())
                .spawn(move || {
                    let owner_hwnd = owner_raw.as_hwnd();
                    // Compute initial screen coordinates on the host terminal's ACTUAL monitor so
                    // D3D11/DXGI queries the right display output/DPI/refresh-rate from frame 0.
                    let (init_x, init_y, init_w, init_h) = unsafe {
                        if let Some((vp_x, vp_y, cw, ch)) = terminal_viewport_screen_rect(owner_hwnd) {
                            if let Some((cell, cols, rows)) = initial {
                                let px = cell_rect_to_pixels(cell, cols, rows, cw, ch);
                                (
                                    vp_x + px.x,
                                    vp_y + px.y,
                                    (px.width as i32).max(16),
                                    (px.height as i32).max(16),
                                )
                            } else {
                                (vp_x, vp_y, (cw as i32 / 2).max(320), (ch as i32 / 2).max(180))
                            }
                        } else {
                            (0, 0, 320, 180)
                        }
                    };
                    // SAFETY: Registers a minimal Win32 class with `CS_OWNDC` once and creates a
                    // borderless `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` popup owned by `owner_hwnd`
                    // on this dedicated UI thread (no `WS_EX_TRANSPARENT`, avoiding DWM DXGI glitches;
                    // click-through is handled cleanly via `WM_NCHITTEST => HTTRANSPARENT`).
                    let create_res: Result<HWND> = unsafe {
                        let hmodule = match GetModuleHandleW(None) {
                            Ok(m) => m,
                            Err(e) => {
                                let _ = ready_tx.send(Err(anyhow!("GetModuleHandleW: {e}")));
                                return;
                            }
                        };
                        let hinst = HINSTANCE(hmodule.0);
                        let _ = CLASS_ATOM.get_or_init(|| {
                            let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                            let wc = WNDCLASSEXW {
                                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                                style: CS_OWNDC | CS_HREDRAW | CS_VREDRAW,
                                lpfnWndProc: Some(overlay_wnd_proc),
                                hInstance: hinst,
                                hbrBackground: black,
                                lpszClassName: PCWSTR(CLASS_NAME_UTF16.as_ptr()),
                                ..Default::default()
                            };
                            RegisterClassExW(&wc)
                        });
                        CreateWindowExW(
                            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                            PCWSTR(CLASS_NAME_UTF16.as_ptr()),
                            PCWSTR::null(),
                            WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                            init_x,
                            init_y,
                            init_w,
                            init_h,
                            Some(owner_hwnd),
                            None,
                            Some(hinst),
                            None,
                        )
                        .map_err(|e| anyhow!("CreateWindowExW: {e}"))
                    };

                    let overlay = match create_res {
                        Ok(hwnd) => {
                            let _ = ready_tx.send(Ok(SendHwnd(hwnd.0 as isize)));
                            hwnd
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };

                    let mut last_rect = (init_x, init_y, init_w, init_h);
                    let mut is_shown = false;
                    let mut timer_active = false;
                    if initial.is_some() {
                        // SAFETY: Show on the owning UI thread without stealing focus.
                        unsafe {
                            let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
                            let _ = SetTimer(Some(overlay), TRACK_TIMER_ID, 80, None);
                        }
                        is_shown = true;
                        timer_active = true;
                    }
                    let mut msg = MSG::default();

                    // SAFETY: Standard blocking Win32 message loop for `overlay` (0% idle CPU).
                    unsafe {
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            match msg.message {
                                WM_STUBE_SYNC => {
                                    let snap = *desired_bg.lock();
                                    apply_bounds_on_ui_thread(
                                        owner_hwnd,
                                        overlay,
                                        snap,
                                        &mut last_rect,
                                        &mut is_shown,
                                    );
                                    if snap.show && !timer_active {
                                        let _ = SetTimer(Some(overlay), TRACK_TIMER_ID, 80, None);
                                        timer_active = true;
                                    } else if !snap.show && timer_active {
                                        let _ = KillTimer(Some(overlay), TRACK_TIMER_ID);
                                        timer_active = false;
                                    }
                                }
                                WM_TIMER if msg.wParam.0 == TRACK_TIMER_ID => {
                                    let snap = *desired_bg.lock();
                                    apply_bounds_on_ui_thread(
                                        owner_hwnd,
                                        overlay,
                                        snap,
                                        &mut last_rect,
                                        &mut is_shown,
                                    );
                                }
                                WM_STUBE_DESTROY => {
                                    if timer_active {
                                        let _ = KillTimer(Some(overlay), TRACK_TIMER_ID);
                                        timer_active = false;
                                    }
                                    if IsWindow(Some(overlay)).as_bool() {
                                        let _ = DestroyWindow(overlay);
                                    }
                                }
                                _ => {
                                    let _ = TranslateMessage(&msg);
                                    DispatchMessageW(&msg);
                                }
                            }
                        }
                    }
                })?;

            let overlay = ready_rx
                .recv()
                .map_err(|_| anyhow!("win-vid-overlay thread exited unexpectedly"))??;

            Ok(Self {
                overlay,
                desired,
                ui_thread: Some(handle),
            })
        }

        pub(super) fn wid(&self) -> isize {
            self.overlay.0
        }

        fn post_sync(&self) {
            // SAFETY: `PostMessageW` is thread-safe and 100% non-blocking (never deadlocks).
            unsafe {
                let _ = PostMessageW(
                    Some(self.overlay.as_hwnd()),
                    WM_STUBE_SYNC,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }

        pub(super) fn sync(&mut self, cell: Rect, term_cols: u16, term_rows: u16, show: bool) {
            {
                let mut d = self.desired.lock();
                d.cell = cell;
                d.term_cols = term_cols;
                d.term_rows = term_rows;
                d.show = show;
            }
            self.post_sync();
        }

        pub(super) fn track_owner_position(&mut self, _cell: Rect, _term_cols: u16, _term_rows: u16) {
            // The dedicated `win-vid-overlay` UI thread already tracks owner moves,
            // maximizes, and minimizes via `WM_TIMER` without blocking the TUI loop.
        }

        pub(super) fn set_visible(&mut self, visible: bool) {
            {
                let mut d = self.desired.lock();
                d.show = visible;
            }
            self.post_sync();
        }
    }

    impl Drop for WinSurface {
        fn drop(&mut self) {
            // SAFETY: Asynchronously instructs the owning UI thread to destroy `overlay` and exit.
            unsafe {
                let _ = PostMessageW(
                    Some(self.overlay.as_hwnd()),
                    WM_STUBE_DESTROY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            if let Some(handle) = self.ui_thread.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::{
        PixelRect, cell_rect_to_pixels, parse_window_id, parse_xrandr_monitors,
        pick_monitor_for_point,
    };
    use anyhow::{Context, Result, anyhow};
    use ratatui::layout::Rect;
    use std::sync::atomic::{AtomicU32, Ordering};
    use x11rb::COPY_DEPTH_FROM_PARENT;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        AtomEnum, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, Window,
        WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    /// Cached X11 terminal window ID captured at startup so Mode B -> Mode A never latches onto mpv.
    static HOST_X11_WINDOW: AtomicU32 = AtomicU32::new(0);

    pub(super) struct X11Surface {
        conn: RustConnection,
        parent: Window,
        child: Window,
        last_geom: (i32, i32, u32, u32),
    }

    fn linux_ancestor_pids() -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = std::process::id();
        for _ in 0..16 {
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{cur}/stat")) else {
                break;
            };
            // Fields after `(<comm>)`: state, ppid, ...
            let Some(after_comm) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
                break;
            };
            let Some(ppid) = after_comm
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u32>().ok())
            else {
                break;
            };
            if ppid <= 1 || out.contains(&ppid) {
                break;
            }
            out.push(ppid);
            cur = ppid;
        }
        out
    }

    fn find_x11_window_by_ancestor_pid(conn: &RustConnection, root: Window) -> Option<Window> {
        let ancestors = linux_ancestor_pids();
        if ancestors.is_empty() {
            return None;
        }
        let client_list_atom = conn
            .intern_atom(false, b"_NET_CLIENT_LIST")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let wm_pid_atom = conn
            .intern_atom(false, b"_NET_WM_PID")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let clients = conn
            .get_property(false, root, client_list_atom, AtomEnum::WINDOW, 0, 1024)
            .ok()?
            .reply()
            .ok()?;
        let wins: Vec<Window> = clients.value32()?.collect();
        // Match closest ancestor PID first.
        for anc_pid in ancestors {
            for &win in &wins {
                let pid = conn
                    .get_property(false, win, wm_pid_atom, AtomEnum::CARDINAL, 0, 1)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|r| r.value32()?.next());
                if pid == Some(anc_pid) {
                    return Some(win);
                }
            }
        }
        None
    }

    /// Walks up from tiny 1x1 GTK/Qt focus-proxy windows to a real sized window.
    fn resolve_sized_window(conn: &RustConnection, root: Window, mut win: Window) -> Option<Window> {
        for _ in 0..8 {
            if win <= 1 || win == root {
                return None;
            }
            if let Some(g) = conn.get_geometry(win).ok().and_then(|c| c.reply().ok())
                && g.width >= 64
                && g.height >= 64
            {
                return Some(win);
            }
            let parent = conn
                .query_tree(win)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|t| t.parent)?;
            if parent == root || parent == win {
                return None;
            }
            win = parent;
        }
        None
    }

    fn find_x11_terminal_window(conn: &RustConnection, root: Window) -> Option<Window> {
        if let Some(wid) = std::env::var("WINDOWID")
            .ok()
            .and_then(|s| parse_window_id(&s))
            && conn.get_geometry(wid).ok().and_then(|c| c.reply().ok()).is_some()
        {
            HOST_X11_WINDOW.store(wid, Ordering::Relaxed);
            return Some(wid);
        }
        let cached = HOST_X11_WINDOW.load(Ordering::Relaxed);
        if cached > 1
            && conn
                .get_geometry(cached)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some()
        {
            return Some(cached);
        }
        if let Some(by_pid) = find_x11_window_by_ancestor_pid(conn, root) {
            HOST_X11_WINDOW.store(by_pid, Ordering::Relaxed);
            return Some(by_pid);
        }
        let focused = conn
            .get_input_focus()
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.focus)
            .and_then(|w| resolve_sized_window(conn, root, w))?;
        HOST_X11_WINDOW.store(focused, Ordering::Relaxed);
        Some(focused)
    }

    impl X11Surface {
        pub(super) fn capture_host_window() {
            if let Ok((conn, screen_num)) = RustConnection::connect(None) {
                let root = conn.setup().roots[screen_num].root;
                let _ = find_x11_terminal_window(&conn, root);
            }
        }

        pub(super) fn active_monitor_target() -> Option<(usize, PixelRect)> {
            let out = std::process::Command::new("xrandr")
                .arg("--listmonitors")
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let monitors = parse_xrandr_monitors(&String::from_utf8_lossy(&out.stdout));
            if monitors.is_empty() {
                return None;
            }
            let (conn, screen_num) = RustConnection::connect(None).ok()?;
            let root = conn.setup().roots[screen_num].root;
            let win = find_x11_terminal_window(&conn, root)?;
            let (cx, cy) = conn
                .get_geometry(win)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|g| ((g.width / 2) as i16, (g.height / 2) as i16))
                .unwrap_or((0, 0));
            let coords = conn
                .translate_coordinates(win, root, cx, cy)
                .ok()
                .and_then(|c| c.reply().ok())?;
            pick_monitor_for_point(&monitors, coords.dst_x as i32, coords.dst_y as i32)
        }

        pub(super) fn has_terminal_x11_window() -> bool {
            let Ok((conn, screen_num)) = RustConnection::connect(None) else {
                return false;
            };
            let root = conn.setup().roots[screen_num].root;
            find_x11_terminal_window(&conn, root).is_some()
        }

        pub(super) fn create() -> Result<Self> {
            let (conn, screen_num) = RustConnection::connect(None).context("connect X11")?;
            let root = conn.setup().roots[screen_num].root;
            let parent = find_x11_terminal_window(&conn, root)
                .ok_or_else(|| anyhow!("no X11 terminal window ID found"))?;
            let screen = &conn.setup().roots[screen_num];
            let child = conn.generate_id()?;
            let aux = CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
                .border_pixel(0)
                .event_mask(EventMask::NO_EVENT);
            conn.create_window(
                COPY_DEPTH_FROM_PARENT,
                child,
                parent,
                0,
                0,
                320,
                180,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &aux,
            )?;
            conn.flush()?;
            Ok(Self {
                conn,
                parent,
                child,
                last_geom: (0, 0, 320, 180),
            })
        }

        pub(super) fn wid(&self) -> u32 {
            self.child
        }

        fn compute_child_geom(&self, cell: Rect, term_cols: u16, term_rows: u16) -> Option<(i32, i32, u32, u32)> {
            let reply = self
                .conn
                .get_geometry(self.parent)
                .ok()
                .and_then(|c| c.reply().ok())?;
            let parent_w = reply.width as u32;
            let parent_h = reply.height as u32;
            // Prefer exact TIOCGWINSZ text-area pixels when reported by the terminal so
            // tab bars / menu bars / padding don't shift the embedded video upward.
            let (grid_w, grid_h, off_x, off_y) = match crossterm::terminal::window_size() {
                Ok(ws) if ws.width > 0 && ws.height > 0 && (ws.width as u32) <= parent_w && (ws.height as u32) <= parent_h => {
                    let gw = ws.width as u32;
                    let gh = ws.height as u32;
                    let ox = ((parent_w - gw) / 2) as i32;
                    // Top chrome (menubar/tabbar) sits above the text grid; symmetrical padding is tiny.
                    let oy = if parent_h - gh > 24 {
                        (parent_h - gh) as i32
                    } else {
                        ((parent_h - gh) / 2) as i32
                    };
                    (gw, gh, ox, oy)
                }
                _ => (parent_w, parent_h, 0, 0),
            };
            let px = cell_rect_to_pixels(cell, term_cols, term_rows, grid_w, grid_h);
            Some((
                off_x + px.x,
                off_y + px.y,
                px.width.max(16),
                px.height.max(16),
            ))
        }

        pub(super) fn sync(&mut self, cell: Rect, term_cols: u16, term_rows: u16, show: bool) {
            if !show {
                self.set_visible(false);
                return;
            }
            let Some(geom) = self.compute_child_geom(cell, term_cols, term_rows) else {
                return;
            };
            self.last_geom = geom;
            let aux = ConfigureWindowAux::new()
                .x(geom.0)
                .y(geom.1)
                .width(geom.2)
                .height(geom.3);
            let _ = self.conn.configure_window(self.child, &aux);
            let _ = self.conn.map_window(self.child);
            let _ = self.conn.flush();
        }

        pub(super) fn track_owner_position(&mut self, cell: Rect, term_cols: u16, term_rows: u16) {
            let Some(geom) = self.compute_child_geom(cell, term_cols, term_rows) else {
                return;
            };
            if geom != self.last_geom {
                self.last_geom = geom;
                let aux = ConfigureWindowAux::new()
                    .x(geom.0)
                    .y(geom.1)
                    .width(geom.2)
                    .height(geom.3);
                let _ = self.conn.configure_window(self.child, &aux);
                let _ = self.conn.flush();
            }
        }

        pub(super) fn set_visible(&mut self, visible: bool) {
            if visible {
                let _ = self.conn.map_window(self.child);
            } else {
                let _ = self.conn.unmap_window(self.child);
            }
            let _ = self.conn.flush();
        }
    }

    impl Drop for X11Surface {
        fn drop(&mut self) {
            let _ = self.conn.destroy_window(self.child);
            let _ = self.conn.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_full_and_miniplayer_cell_rects_to_exact_pixels() {
        // 120x34 Alacritty window with 960x680 client pixels (8x20 px cells).
        let full = cell_rect_to_pixels(Rect::new(24, 3, 60, 18), 120, 34, 960, 680);
        assert_eq!(full, PixelRect { x: 192, y: 60, width: 480, height: 360 });

        // Bottom-right mini-player rect (36x10 cells).
        let mini = cell_rect_to_pixels(Rect::new(82, 22, 36, 10), 120, 34, 960, 680);
        assert_eq!(mini, PixelRect { x: 656, y: 440, width: 288, height: 200 });

        // Zero-sized inputs never panic or divide by zero.
        assert_eq!(cell_rect_to_pixels(Rect::new(0, 0, 0, 0), 120, 34, 960, 680), PixelRect::default());
        assert_eq!(cell_rect_to_pixels(Rect::new(0, 0, 10, 10), 0, 0, 960, 680), PixelRect::default());
    }

    #[test]
    fn parses_decimal_and_hex_x11_window_ids() {
        assert_eq!(parse_window_id("12582914"), Some(12582914));
        assert_eq!(parse_window_id("0x00c00002"), Some(0x00c00002));
        assert_eq!(parse_window_id("0"), None);
        assert_eq!(parse_window_id("not-a-wid"), None);
    }

    #[test]
    fn finds_niri_side_window_id_from_json() {
        let sample = r#"[
            {"id": 11, "title": "Alacritty", "app_id": "Alacritty"},
            {"id": 42, "title": "No file - mpv", "app_id": "streamtube-video"}
        ]"#;
        assert_eq!(
            find_niri_window_id(sample, "StreamTube Video — Rust 2024"),
            Some(42)
        );
        let by_title = r#"[{"id": 99, "title": "StreamTube Video — Demo", "app_id": "mpv"}]"#;
        assert_eq!(find_niri_window_id(by_title, "Other"), Some(99));
        assert_eq!(find_niri_window_id("[]", "StreamTube Video"), None);

        assert_eq!(
            parse_niri_focused_window_id(r#"{"id": 11, "app_id": "Alacritty"}"#),
            Some(11)
        );
    }

    #[test]
    fn computes_multi_monitor_side_window_geometry_including_negative_offsets() {
        let xrandr = "\
Monitors: 3
 0: +*DP-1 1920/527x1080/296+0+0  DP-1
 1: +HDMI-1 2560/597x1440/336+1920+0  HDMI-1
 2: +DP-2 1920/527x1080/296-1920+0  DP-2
";
        let mons = parse_xrandr_monitors(xrandr);
        assert_eq!(mons.len(), 3);

        // Right secondary monitor (+1920, 0) -> screen_index = 1
        let (idx2, m2) = pick_monitor_for_point(&mons, 2100, 200).unwrap();
        assert_eq!(idx2, 1);
        assert_eq!(m2, PixelRect { x: 1920, y: 0, width: 2560, height: 1440 });
        let t2 = build_side_window_target(m2, Some(idx2));
        assert_eq!(t2.screen_index, Some(1));
        assert_eq!(t2.autofit, "1280x1324");
        assert_eq!(t2.geometry, "1280x1324-0+50%");
        assert_eq!(t2.rect, PixelRect { x: 3200, y: 58, width: 1280, height: 1324 });

        // Left secondary monitor (-1920, 0) -> screen_index = 2, exact negative virtual rect!
        let (idx3, m3) = pick_monitor_for_point(&mons, -500, 300).unwrap();
        assert_eq!(idx3, 2);
        assert_eq!(m3, PixelRect { x: -1920, y: 0, width: 1920, height: 1080 });
        let t3 = build_side_window_target(m3, Some(idx3));
        assert_eq!(t3.screen_index, Some(2));
        assert_eq!(t3.autofit, "960x993");
        assert_eq!(t3.geometry, "960x993-0+50%");
        assert_eq!(t3.rect, PixelRect { x: -960, y: 43, width: 960, height: 993 });
    }

    #[test]
    fn walks_ancestor_process_chain_stopping_before_system_shell_and_detects_ides() {
        let mut table = std::collections::HashMap::new();
        table.insert(100, (1, "explorer.exe".into()));
        table.insert(200, (100, "WindowsTerminal.exe".into()));
        table.insert(300, (200, "OpenConsole.exe".into()));
        table.insert(400, (300, "pwsh.exe".into()));
        table.insert(500, (400, "stube.exe".into()));

        let chain = walk_ancestor_pids(500, &table);
        assert_eq!(
            chain,
            vec![
                (400, "pwsh.exe".to_string()),
                (300, "openconsole.exe".to_string()),
                (200, "windowsterminal.exe".to_string()),
            ]
        );
        assert!(is_ide_host_exe("code.exe"));
        assert!(is_ide_host_exe("antigravity.exe"));
        assert!(!is_ide_host_exe("windowsterminal.exe"));
        assert!(!is_ide_host_exe("alacritty.exe"));
        assert!(!is_ide_host_exe("wezterm-gui.exe"));
    }
}

