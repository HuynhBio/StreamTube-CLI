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
        } else {
            EmbedSupport::TerminalOnly
        }
    }

    #[cfg(target_os = "linux")]
    {
        let has_x11_wid = std::env::var("WINDOWID")
            .ok()
            .and_then(|s| parse_window_id(&s))
            .is_some();
        let has_display = std::env::var_os("DISPLAY").is_some();
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if has_x11_wid && has_display {
            EmbedSupport::LinuxX11WindowId
        } else if has_wayland || has_display {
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

/// Dedicated Wayland `app_id` assigned to `libmpv` PiP windows so Wayland compositors
/// (`niri`, `Hyprland`, `Sway`) can match reliably from frame 0 before the title updates.
pub const WAYLAND_PIP_APP_ID: &str = "streamtube-pip";

/// Parses `niri msg --json windows` output and returns the numeric window `id` matching
/// `WAYLAND_PIP_APP_ID` first, then exact `window_title`, then `"StreamTube PiP"` prefix.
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
    // 3. Fallback: any StreamTube PiP window
    arr.iter().find_map(|w| {
        w.get("title")
            .and_then(|t| t.as_str())
            .filter(|t| t.starts_with("StreamTube PiP"))
            .and_then(|_| w.get("id").and_then(|v| v.as_u64()))
    })
}

/// Parses `niri msg --json focused-window` and returns the focused window's numeric `id`.
pub fn parse_niri_focused_window_id(json: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("id").and_then(|id| id.as_u64())
}

/// Parses `niri msg --json focused-output` and returns `(logical_width, logical_height)`.
pub fn parse_niri_output_size(json: &str) -> Option<(u32, u32)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let logical = v.get("logical")?;
    let w = logical.get("width").and_then(|x| x.as_u64())? as u32;
    let h = logical.get("height").and_then(|y| y.as_u64())? as u32;
    (w > 0 && h > 0).then_some((w, h))
}

/// Captures the currently focused `niri` window ID (the user's terminal) right before
/// creating a PiP window so keyboard focus can be restored automatically afterwards.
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

/// Attempts to float, size, corner-position, and restore terminal focus for a PiP window
/// on `niri`, `Hyprland`, or `Sway` Wayland compositors.
pub fn try_pin_wayland_pip(window_title: &str, restore_focus_id: Option<u64>) {
    #[cfg(target_os = "linux")]
    {
        let title = window_title.to_string();
        if std::env::var_os("NIRI_SOCKET").is_some() {
            let _ = std::thread::Builder::new()
                .name("niri-pip-pin".into())
                .spawn(move || {
                    const PIP_W: u32 = 480;
                    const PIP_H: u32 = 270;
                    // Poll up to ~6 seconds (40 × 150ms) so slow YouTube stream opens are always caught.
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
                                .args(["msg", "action", "move-window-to-floating", "--id", &id_s])
                                .output();
                            let _ = std::process::Command::new("niri")
                                .args([
                                    "msg",
                                    "action",
                                    "set-window-width",
                                    "--id",
                                    &id_s,
                                    &PIP_W.to_string(),
                                ])
                                .output();
                            let _ = std::process::Command::new("niri")
                                .args([
                                    "msg",
                                    "action",
                                    "set-window-height",
                                    "--id",
                                    &id_s,
                                    &PIP_H.to_string(),
                                ])
                                .output();

                            // Position cleanly at the bottom-right corner of the active output.
                            if let Ok(out_info) = std::process::Command::new("niri")
                                .args(["msg", "--json", "focused-output"])
                                .output()
                                && out_info.status.success()
                                && let Some((ow, oh)) =
                                    parse_niri_output_size(&String::from_utf8_lossy(&out_info.stdout))
                            {
                                let x = ow.saturating_sub(PIP_W + 24);
                                let y = oh.saturating_sub(PIP_H + 48);
                                let _ = std::process::Command::new("niri")
                                    .args([
                                        "msg",
                                        "action",
                                        "move-floating-window",
                                        "--id",
                                        &id_s,
                                        "-x",
                                        &x.to_string(),
                                        "-y",
                                        &y.to_string(),
                                    ])
                                    .output();
                            }

                            // Immediately return keyboard focus to the host terminal!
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
        } else if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let _ = std::thread::Builder::new()
                .name("hypr-pip-pin".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    let _ = std::process::Command::new("hyprctl")
                        .args(["dispatch", "pin", &format!("class:^{WAYLAND_PIP_APP_ID}$")])
                        .output();
                    let _ = std::process::Command::new("hyprctl")
                        .args(["dispatch", "pin", &format!("title:^{title}$")])
                        .output();
                });
        } else if std::env::var_os("SWAYSOCK").is_some() {
            let _ = std::thread::Builder::new()
                .name("sway-pip-pin".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    let safe = title.replace('"', "");
                    let _ = std::process::Command::new("swaymsg")
                        .arg(format!(
                            "[app_id=\"{WAYLAND_PIP_APP_ID}\"] floating enable, sticky enable"
                        ))
                        .output();
                    let _ = std::process::Command::new("swaymsg")
                        .arg(format!("[title=\"{safe}\"] floating enable, sticky enable"))
                        .output();
                });
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window_title, restore_focus_id);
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
        #[cfg(target_os = "windows")]
        {
            let inner = windows_impl::WinSurface::create()?;
            Ok(Self {
                inner,
                last_cell: None,
                visible: false,
            })
        }

        #[cfg(target_os = "linux")]
        {
            let inner = linux_impl::X11Surface::create()?;
            Ok(Self {
                inner,
                last_cell: None,
                visible: false,
            })
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            bail!("native wid embedding is only supported on Windows and Linux X11")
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
    use super::cell_rect_to_pixels;
    use anyhow::{Result, anyhow};
    use parking_lot::Mutex;
    use ratatui::layout::Rect;
    use std::sync::mpsc;
    use std::sync::{Arc, OnceLock};
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject, HBRUSH};
    use windows::Win32::System::Console::GetConsoleWindow;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOT, GetAncestor,
        GetClientRect, GetForegroundWindow, GetMessageW, HWND_TOP, IsIconic, IsWindow,
        IsWindowVisible, KillTimer, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
        SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos,
        ShowWindow, TranslateMessage, WM_APP, WM_DESTROY, WM_MOUSEACTIVATE, WM_NCHITTEST,
        WM_TIMER, WNDCLASSEXW, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::core::PCWSTR;

    static CLASS_ATOM: OnceLock<u16> = OnceLock::new();

    const WM_STUBE_SYNC: u32 = WM_APP + 1;
    const WM_STUBE_DESTROY: u32 = WM_APP + 2;
    const TRACK_TIMER_ID: usize = 1;
    const MA_NOACTIVATE: isize = 3;
    const HTTRANSPARENT: isize = -1;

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
            WM_DESTROY => {
                // SAFETY: Terminates this dedicated overlay thread's GetMessageW loop cleanly.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: Standard Win32 default window procedure forwarding.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    /// Finds the host terminal window (Alacritty, Windows Terminal, WezTerm, or ConHost).
    pub(super) fn find_terminal_hwnd() -> Option<HWND> {
        // SAFETY: Querying console/foreground window handles is read-only Win32 metadata.
        unsafe {
            // 1. Prefer a visible console window first (exact match for ConHost / classic terminals
            //    even if another window briefly has focus at startup).
            let con = GetConsoleWindow();
            if !con.0.is_null() && IsWindow(Some(con)).as_bool() && IsWindowVisible(con).as_bool() {
                let root = GetAncestor(con, GA_ROOT);
                if !root.0.is_null() {
                    return Some(root);
                }
                return Some(con);
            }
            // 2. For ConPTY terminals (Windows Terminal, Alacritty, WezTerm) where GetConsoleWindow()
            //    is hidden or null, use the active visible top-level foreground window.
            let fg = GetForegroundWindow();
            if !fg.0.is_null() && IsWindow(Some(fg)).as_bool() && IsWindowVisible(fg).as_bool() {
                let root = GetAncestor(fg, GA_ROOT);
                if !root.0.is_null() {
                    return Some(root);
                }
                return Some(fg);
            }
            // 3. Last-resort fallback to the console HWND if it exists.
            if !con.0.is_null() && IsWindow(Some(con)).as_bool() {
                return Some(con);
            }
            None
        }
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
            let mut client = RECT::default();
            if GetClientRect(owner, &mut client).is_err() {
                return;
            }
            let cw = (client.right - client.left).max(0) as u32;
            let ch = (client.bottom - client.top).max(0) as u32;
            if cw < 16 || ch < 16 {
                if *is_shown {
                    let _ = ShowWindow(overlay, SW_HIDE);
                    *is_shown = false;
                }
                return;
            }
            let px = cell_rect_to_pixels(desired.cell, desired.term_cols, desired.term_rows, cw, ch);
            let mut origin = POINT { x: px.x, y: px.y };
            if !ClientToScreen(owner, &mut origin).as_bool() {
                return;
            }
            let next = (
                origin.x,
                origin.y,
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
        /// overlay `HWND`. Because this thread continuously pumps `GetMessageW`, maximizing,
        /// minimizing, or resizing the host terminal NEVER deadlocks waiting on our `WndProc`.
        pub(super) fn create() -> Result<Self> {
            let owner = find_terminal_hwnd().ok_or_else(|| anyhow!("no host terminal HWND"))?;
            let owner_raw = SendHwnd(owner.0 as isize);
            let desired = Arc::new(Mutex::new(DesiredState::default()));
            let desired_bg = Arc::clone(&desired);
            let (ready_tx, ready_rx) = mpsc::channel::<Result<SendHwnd>>();

            let handle = std::thread::Builder::new()
                .name("win-vid-overlay".into())
                .spawn(move || {
                    let owner_hwnd = owner_raw.as_hwnd();
                    // SAFETY: Registers a minimal Win32 class once and creates a borderless
                    // `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT` popup owned by
                    // `owner_hwnd` on this dedicated UI thread.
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
                                lpfnWndProc: Some(overlay_wnd_proc),
                                hInstance: hinst,
                                hbrBackground: black,
                                lpszClassName: PCWSTR(CLASS_NAME_UTF16.as_ptr()),
                                ..Default::default()
                            };
                            RegisterClassExW(&wc)
                        });
                        CreateWindowExW(
                            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                            PCWSTR(CLASS_NAME_UTF16.as_ptr()),
                            PCWSTR::null(),
                            WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                            0,
                            0,
                            320,
                            180,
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

                    let mut last_rect = (0i32, 0i32, 0i32, 0i32);
                    let mut is_shown = false;
                    let mut timer_active = false;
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
                                        let _ = SetTimer(Some(overlay), TRACK_TIMER_ID, 120, None);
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
    use super::{cell_rect_to_pixels, parse_window_id};
    use anyhow::{Context, Result, anyhow};
    use ratatui::layout::Rect;
    use x11rb::COPY_DEPTH_FROM_PARENT;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, Window, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    pub(super) struct X11Surface {
        conn: RustConnection,
        parent: Window,
        child: Window,
        last_geom: (i32, i32, u32, u32),
    }

    impl X11Surface {
        pub(super) fn create() -> Result<Self> {
            let parent = std::env::var("WINDOWID")
                .ok()
                .and_then(|s| parse_window_id(&s))
                .ok_or_else(|| anyhow!("WINDOWID environment variable is not set"))?;
            let (conn, screen_num) = RustConnection::connect(None).context("connect X11")?;
            let screen = &conn.setup().roots[screen_num];
            let child = conn.generate_id()?;
            let aux = CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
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

        pub(super) fn sync(&mut self, cell: Rect, term_cols: u16, term_rows: u16, show: bool) {
            if !show {
                self.set_visible(false);
                return;
            }
            let Some(reply) = self
                .conn
                .get_geometry(self.parent)
                .ok()
                .and_then(|c| c.reply().ok())
            else {
                return;
            };
            let px = cell_rect_to_pixels(
                cell,
                term_cols,
                term_rows,
                reply.width as u32,
                reply.height as u32,
            );
            let geom = (px.x, px.y, px.width.max(16), px.height.max(16));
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
            let Some(reply) = self
                .conn
                .get_geometry(self.parent)
                .ok()
                .and_then(|c| c.reply().ok())
            else {
                return;
            };
            let px = cell_rect_to_pixels(
                cell,
                term_cols,
                term_rows,
                reply.width as u32,
                reply.height as u32,
            );
            let geom = (px.x, px.y, px.width.max(16), px.height.max(16));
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
    fn finds_niri_pip_window_id_from_json() {
        let sample = r#"[
            {"id": 11, "title": "Alacritty", "app_id": "Alacritty"},
            {"id": 42, "title": "No file - mpv", "app_id": "streamtube-pip"}
        ]"#;
        // Matches immediately by app_id even before mpv updates its window title!
        assert_eq!(
            find_niri_window_id(sample, "StreamTube PiP — Rust 2024"),
            Some(42)
        );
        let by_title = r#"[{"id": 99, "title": "StreamTube PiP — Demo", "app_id": "mpv"}]"#;
        assert_eq!(find_niri_window_id(by_title, "Other"), Some(99));
        assert_eq!(find_niri_window_id("[]", "StreamTube PiP"), None);

        assert_eq!(parse_niri_focused_window_id(r#"{"id": 11, "app_id": "Alacritty"}"#), Some(11));
        assert_eq!(
            parse_niri_output_size(r#"{"name": "DP-1", "logical": {"width": 1920, "height": 1080}}"#),
            Some((1920, 1080))
        );
    }
}

