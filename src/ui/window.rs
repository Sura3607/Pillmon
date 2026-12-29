use core::ffi::c_void;
use core::mem::{size_of, transmute};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

use windows::core::{s, w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey, MOD_ALT,
    MOD_NOREPEAT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT, VK_OEM_6, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowLongW,
    GetWindowRect, KillTimer, LoadCursorW, LoadIconW, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, CREATESTRUCTW,
    GWLP_USERDATA, GWL_STYLE, IDC_ARROW, IDC_SIZEALL, IDYES, MA_NOACTIVATE, MB_ICONINFORMATION,
    MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MSG, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CAPTURECHANGED, WM_CLOSE,
    WM_CONTEXTMENU, WM_CREATE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_NULL, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
};

const QUNS_BUSY: i32 = 2;
const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;
const QUNS_PRESENTATION_MODE: i32 = 4;

type FnSHQueryUserNotificationState = unsafe extern "system" fn(*mut i32) -> i32;
type FnSetCoalescableTimer = unsafe extern "system" fn(
    HWND,
    usize,
    u32,
    Option<unsafe extern "system" fn(HWND, u32, usize, u32)>,
    u32,
) -> usize;

static FN_SH_QUERY_STATE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static FN_SET_COALESCABLE_TIMER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn set_coalesced_timer(hwnd: HWND, id: usize, elapse_ms: u32, tolerance_ms: u32) {
    let mut ptr = FN_SET_COALESCABLE_TIMER.load(Ordering::Acquire);
    if ptr.is_null() {
        unsafe {
            if let Ok(user32) = GetModuleHandleW(w!("user32.dll")) {
                if let Some(p) = GetProcAddress(user32, s!("SetCoalescableTimer")) {
                    ptr = p as *mut c_void;
                    FN_SET_COALESCABLE_TIMER.store(ptr, Ordering::Release);
                }
            }
        }
    }
    if !ptr.is_null() {
        unsafe {
            let f: FnSetCoalescableTimer = transmute::<*mut c_void, FnSetCoalescableTimer>(ptr);
            let _ = f(hwnd, id, elapse_ms, None, tolerance_ms);
        }
    } else {
        unsafe {
            let _ = SetTimer(hwnd, id, elapse_ms, None);
        }
    }
}

#[inline]
fn is_borderless_fullscreen_style(style: u32) -> bool {
    (style & WS_CHILD.0) == 0 && (style & WS_CAPTION.0) == 0 && (style & WS_THICKFRAME.0) == 0
}

fn sh_query_user_notification_state_fn() -> Option<FnSHQueryUserNotificationState> {
    let mut ptr = FN_SH_QUERY_STATE.load(Ordering::Acquire);
    if ptr.is_null() {
        unsafe {
            let hmod = LoadLibraryW(w!("shell32.dll")).ok()?;
            let p = GetProcAddress(hmod, s!("SHQueryUserNotificationState"))?;
            ptr = p as *mut c_void;
            FN_SH_QUERY_STATE.store(ptr, Ordering::Release);
        }
    }
    unsafe {
        Some(transmute::<*mut c_void, FnSHQueryUserNotificationState>(
            ptr,
        ))
    }
}

#[inline]
fn eq_ascii_u16(a: &[u16], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(&u, &c)| u == c as u16)
}

fn is_shell_desktop_window(hwnd: HWND) -> bool {
    let mut class_buf = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut class_buf) } as usize;
    if len == 0 {
        return false;
    }
    let name = &class_buf[..len];
    eq_ascii_u16(name, b"Progman")
        || eq_ascii_u16(name, b"WorkerW")
        || eq_ascii_u16(name, b"Shell_TrayWnd")
        || eq_ascii_u16(name, b"Shell_SecondaryTrayWnd")
}

use crate::metrics::media::{
    free_unused_com_if_loaded, MediaAction, MediaBridge, WM_APP_MEDIA_UPDATED,
};
use crate::metrics::processes::self_private_working_set_bytes;
use crate::metrics::{SystemMetrics, SystemSnapshot};
use crate::modules::dev_ports::DevPortsModule;
use crate::modules::focus::FocusModule;
use crate::modules::network::NetworkModule;
use crate::modules::now_playing::NowPlayingModule;
use crate::modules::top_cpu::TopCpuModule;
use crate::modules::top_ram::TopRamModule;
use crate::modules::{hit_test, PanelModule};
use crate::updater::{UpdateBridge, UpdateEvent, CURRENT_VERSION, WM_APP_UPDATE_EVENT};

use super::canvas::{Canvas, Fonts, RectPx, Rgba};
use super::layout::{
    compute_pos_in_rect, find_snap_target, is_on_same_monitor_as_hwnd, monitor_full_rect_for_hwnd,
    monitor_work_area_for_point, primary_monitor_center, scale_px, AnchorPosition, MonitorBounds,
    PillConfig,
};
use super::tray::{TrayIcon, WM_APP_TRAY_ICON};
use super::win32_raii::OwnedMenu;

const CLASS_NAME: PCWSTR = w!("PillmonWindowClass");
const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_METRICS: usize = 1;
const TIMER_DWELL: usize = 2;
const TIMER_LEAVE_GRACE: usize = 3;
const TIMER_ANIM: usize = 4;
const TIMER_MODULE: usize = 5;
const TIMER_INIT_TRIM: usize = 6;
const TIMER_SNAP: usize = 7;

const INIT_TRIM_DELAY_MS: u32 = 2500;

const METRICS_INTERVAL_MS: u32 = 1000;
const METRICS_TOLERANCE_MS: u32 = 250;
const METRICS_FULLSCREEN_INTERVAL_MS: u32 = 2000;
const METRICS_FULLSCREEN_TOLERANCE_MS: u32 = 500;
const RAM_WATCHDOG_CHECK_TICKS: u32 = 60;
const RAM_PERIODIC_TRIM_TICKS: u32 = 300;
const RAM_SOFT_CEILING_BYTES: u64 = 2_560 * 1024;
const DWELL_MS: u32 = 350;
const LEAVE_GRACE_MS: u32 = 220;
const ANIM_INTERVAL_MS: u32 = 16;
const MODULE_INTERVAL_MS: u32 = 1500;
const MODULE_CPU_FAST_MS: u32 = 450;

const EXPAND_DURATION_S: f32 = 0.20;
const COLLAPSE_DURATION_S: f32 = 0.18;
const SNAP_DURATION_S: f32 = 0.16;

const COLLAPSED_W: i32 = 236;
const COLLAPSED_BADGE_EXTRA_W: i32 = 56;
const COLLAPSED_H: i32 = 32;
const TAB_BAR_H: i32 = 26;
const SIDE_COLLAPSED_W: i32 = 56;
const SIDE_COLLAPSED_H: i32 = 116;

const IDX_TOP_CPU: usize = 1;
const IDX_FOCUS: usize = 5;

const CMD_EXIT: usize = 1001;
const CMD_TOGGLE_VERTICAL: usize = 1002;
const CMD_TOGGLE_LOCK: usize = 1003;
const CMD_TOGGLE_STARTUP: usize = 1004;
const CMD_CHECK_UPDATE: usize = 1005;
const CMD_TOGGLE_HIDE: usize = 1006;
const CMD_SNAP_BASE: usize = 1100;
const CMD_MODULE_BASE: usize = 1200;

const HK_JUMP_MONITOR: i32 = 1;
const HK_TOGGLE_PIN: i32 = 2;
const HK_TOGGLE_HIDE: i32 = 3;
const HK_MEDIA_PLAY_PAUSE: i32 = 4;
const HK_NEXT_MODULE: i32 = 5;
const HK_TOGGLE_CAFFEINE: i32 = 6;

const MODULE_MENU_NAMES: [PCWSTR; 6] = [
    w!("Top RAM"),
    w!("Top CPU"),
    w!("Network Speed"),
    w!("Dev Ports"),
    w!("Now Playing"),
    w!("Focus & Caffeine"),
];

const SNAP_MENU_ITEMS: [(AnchorPosition, PCWSTR); 12] = [
    (AnchorPosition::TopLeft, w!("Góc trên bên trái")),
    (AnchorPosition::TopCenter, w!("Giữa phía trên")),
    (AnchorPosition::TopRight, w!("Góc trên bên phải")),
    (AnchorPosition::LeftTop, w!("Cạnh trái — trên")),
    (AnchorPosition::LeftCenter, w!("Cạnh trái — giữa")),
    (AnchorPosition::LeftBottom, w!("Cạnh trái — dưới")),
    (AnchorPosition::RightTop, w!("Cạnh phải — trên")),
    (AnchorPosition::RightCenter, w!("Cạnh phải — giữa")),
    (AnchorPosition::RightBottom, w!("Cạnh phải — dưới")),
    (AnchorPosition::BottomLeft, w!("Góc dưới bên trái")),
    (AnchorPosition::BottomCenter, w!("Giữa phía dưới")),
    (AnchorPosition::BottomRight, w!("Góc dưới bên phải")),
];

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum PanelState {
    Collapsed,
    Expanding,
    Expanded,
    Collapsing,
}

struct AppState {
    hwnd: HWND,
    dpi: u32,
    anchor: AnchorPosition,
    monitor_pt: POINT,
    cached_work_area: Option<MonitorBounds>,
    vertical_on_sides: bool,
    locked: bool,
    canvas: Canvas,
    fonts: Fonts,
    metrics: SystemMetrics,
    snapshot: SystemSnapshot,
    media_bridge: MediaBridge,
    update_bridge: UpdateBridge,
    tray: TrayIcon,
    taskbar_created_msg: u32,
    modules: Vec<Box<dyn PanelModule>>,
    active_idx: usize,
    cpu_fast_pending: bool,
    pinned: bool,
    hidden_manual: bool,
    hidden_fullscreen: bool,
    state: PanelState,
    progress: f32, // 0.0 = collapsed, 1.0 = expanded
    anim_start_tick: u32,
    anim_from: f32,
    tracking_mouse: bool,
    dwell_armed: bool,
    // Multi-monitor drag & snap state
    drag_pending: bool,
    dragging: bool,
    drag_press_cursor: POINT,
    last_drag_cursor: POINT,
    drag_win_origin: (i32, i32),
    float_pos: (i32, i32),
    drag_preview_anchor: Option<AnchorPosition>,
    snapping: bool,
    snap_start_tick: u32,
    snap_from: (i32, i32),
    snap_to: (i32, i32),
    idle_watchdog_ticks: u32,
}

impl AppState {
    fn new(hwnd: HWND) -> Self {
        let cfg = PillConfig::load_config();
        let hicon = unsafe {
            GetModuleHandleW(None)
                .ok()
                .and_then(|h| LoadIconW(h, PCWSTR(core::ptr::without_provenance(1))).ok())
                .unwrap_or_default()
        };
        let tray = TrayIcon::new(hwnd, hicon);
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let monitor_pt = if cfg.has_monitor {
            POINT {
                x: cfg.monitor_x,
                y: cfg.monitor_y,
            }
        } else {
            primary_monitor_center()
        };

        let mut dpi = unsafe {
            let d = GetDpiForWindow(hwnd);
            if d == 0 {
                96
            } else {
                d
            }
        };

        let init_logical = if cfg.anchor.is_side() && cfg.vertical_on_sides {
            (SIDE_COLLAPSED_W, SIDE_COLLAPSED_H)
        } else {
            (COLLAPSED_W, COLLAPSED_H)
        };
        let (init_work, _) = monitor_work_area_for_point(monitor_pt);
        let (init_x, init_y) = compute_pos_in_rect(
            init_work,
            cfg.anchor,
            scale_px(init_logical.0, dpi),
            scale_px(init_logical.1, dpi),
            dpi,
        );
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                init_x,
                init_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let updated_dpi = GetDpiForWindow(hwnd);
            if updated_dpi > 0 {
                dpi = updated_dpi;
            }
        }

        let mut metrics = SystemMetrics::new();
        let snapshot = metrics.sample();
        let media_bridge = MediaBridge::new();

        let modules: Vec<Box<dyn PanelModule>> = vec![
            Box::new(TopRamModule::new()),
            Box::new(TopCpuModule::new()),
            Box::new(NetworkModule::new()),
            Box::new(DevPortsModule::new()),
            Box::new(NowPlayingModule::new(media_bridge.clone())),
            Box::new(FocusModule::new()),
        ];
        let active_idx = cfg.active_module.min(modules.len() - 1);

        Self {
            hwnd,
            dpi,
            anchor: cfg.anchor,
            monitor_pt,
            cached_work_area: Some(init_work),
            vertical_on_sides: cfg.vertical_on_sides,
            locked: cfg.locked,
            canvas: Canvas::new(),
            fonts: Fonts::for_dpi(dpi),
            metrics,
            snapshot,
            media_bridge,
            update_bridge: UpdateBridge::new(),
            tray,
            taskbar_created_msg,
            modules,
            active_idx,
            cpu_fast_pending: false,
            pinned: false,
            hidden_manual: false,
            hidden_fullscreen: false,
            state: PanelState::Collapsed,
            progress: 0.0,
            anim_start_tick: 0,
            anim_from: 0.0,
            tracking_mouse: false,
            dwell_armed: false,
            drag_pending: false,
            dragging: false,
            drag_press_cursor: POINT::default(),
            last_drag_cursor: POINT::default(),
            drag_win_origin: (init_x, init_y),
            float_pos: (init_x, init_y),
            drag_preview_anchor: None,
            snapping: false,
            snap_start_tick: 0,
            snap_from: (init_x, init_y),
            snap_to: (init_x, init_y),
            idle_watchdog_ticks: 0,
        }
    }

    fn work_area(&mut self) -> MonitorBounds {
        if let Some(work) = self.cached_work_area {
            return work;
        }
        let (work, _) = monitor_work_area_for_point(self.monitor_pt);
        self.cached_work_area = Some(work);
        work
    }

    fn save_config(&self) {
        PillConfig {
            anchor: self.anchor,
            monitor_x: self.monitor_pt.x,
            monitor_y: self.monitor_pt.y,
            has_monitor: true,
            vertical_on_sides: self.vertical_on_sides,
            locked: self.locked,
            active_module: self.active_idx,
        }
        .save_config();
    }

    fn register_hotkeys(hwnd: HWND) {
        let mods = MOD_WIN | MOD_ALT | MOD_NOREPEAT;
        unsafe {
            let _ = RegisterHotKey(hwnd, HK_JUMP_MONITOR, mods, b'M' as u32);
            let _ = RegisterHotKey(hwnd, HK_TOGGLE_PIN, mods, b'P' as u32);
            let _ = RegisterHotKey(hwnd, HK_TOGGLE_HIDE, mods, b'H' as u32);
            let _ = RegisterHotKey(hwnd, HK_MEDIA_PLAY_PAUSE, mods, VK_SPACE.0 as u32);
            let _ = RegisterHotKey(hwnd, HK_NEXT_MODULE, mods, VK_OEM_6.0 as u32);
            let _ = RegisterHotKey(hwnd, HK_TOGGLE_CAFFEINE, mods, b'C' as u32);
        }
    }

    fn unregister_hotkeys(hwnd: HWND) {
        for id in [
            HK_JUMP_MONITOR,
            HK_TOGGLE_PIN,
            HK_TOGGLE_HIDE,
            HK_MEDIA_PLAY_PAUSE,
            HK_NEXT_MODULE,
            HK_TOGGLE_CAFFEINE,
        ] {
            unsafe {
                let _ = UnregisterHotKey(hwnd, id);
            }
        }
    }

    #[inline]
    fn ease_out_cubic(t: f32) -> f32 {
        let inv = 1.0 - t.clamp(0.0, 1.0);
        1.0 - inv * inv * inv
    }

    #[inline]
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }

    #[inline]
    fn is_vertical_mode(&self) -> bool {
        self.anchor.is_side() && self.vertical_on_sides && !self.dragging
    }

    fn focus_badge(&self, out: &mut [u16; 16]) -> (usize, Rgba) {
        self.modules[IDX_FOCUS].compact_badge(out)
    }

    fn collapsed_logical_size(&self) -> (i32, i32) {
        if self.is_vertical_mode() {
            return (SIDE_COLLAPSED_W, SIDE_COLLAPSED_H);
        }
        let mut badge_buf = [0u16; 16];
        let (blen, _) = self.focus_badge(&mut badge_buf);
        let extra = if blen > 0 { COLLAPSED_BADGE_EXTRA_W } else { 0 };
        (COLLAPSED_W + extra, COLLAPSED_H)
    }

    fn current_size_px(&self) -> (i32, i32) {
        let (cw, ch) = self.collapsed_logical_size();
        if self.state == PanelState::Collapsed || self.dragging {
            return (scale_px(cw, self.dpi), scale_px(ch, self.dpi));
        }
        let (exp_w, exp_h) = self.modules[self.active_idx].expanded_size();
        let w = Self::lerp(cw as f32, exp_w as f32, self.progress).round() as i32;
        let h = Self::lerp(ch as f32, exp_h as f32, self.progress).round() as i32;
        (scale_px(w, self.dpi), scale_px(h, self.dpi))
    }

    fn is_fullscreen_busy(&self) -> bool {
        // Pure user32.dll pre-filter: only lazy-load shell32.dll when a real
        // foreground window on this monitor actually covers the full monitor rect.
        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null() || fg == self.hwnd {
            return false;
        }
        if !is_on_same_monitor_as_hwnd(self.hwnd, fg) || is_shell_desktop_window(fg) {
            return false;
        }
        let mut fg_rc = RECT::default();
        if unsafe { GetWindowRect(fg, &mut fg_rc) }.is_err() {
            return false;
        }
        let Some(mon) = monitor_full_rect_for_hwnd(fg) else {
            return false;
        };
        let covers_monitor = fg_rc.left <= mon.left
            && fg_rc.top <= mon.top
            && fg_rc.right >= mon.right
            && fg_rc.bottom >= mon.bottom;
        if !covers_monitor {
            return false;
        }
        // Fast path: catch DX12/Vulkan borderless fullscreen games & F11 video
        // without even loading shell32.dll.
        let style = unsafe { GetWindowLongW(fg, GWL_STYLE) as u32 };
        if is_borderless_fullscreen_style(style) {
            return true;
        }
        let Some(query_state) = sh_query_user_notification_state_fn() else {
            return false;
        };
        let mut state: i32 = 0;
        if unsafe { query_state(&mut state) } < 0 {
            return false;
        }
        matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
        )
    }

    fn is_cursor_inside(&self) -> bool {
        let mut pt = POINT::default();
        let mut rc = RECT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() || GetWindowRect(self.hwnd, &mut rc).is_err() {
                return false;
            }
        }
        pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
    }

    fn start_mouse_track(&mut self) {
        if self.tracking_mouse {
            return;
        }
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        if unsafe { TrackMouseEvent(&mut tme).is_ok() } {
            self.tracking_mouse = true;
        }
    }

    fn value_color(pct: u8) -> Rgba {
        if pct >= 85 {
            Rgba::new(248, 113, 113, 255)
        } else if pct >= 70 {
            Rgba::new(251, 191, 36, 255)
        } else {
            Rgba::new(242, 244, 248, 255)
        }
    }

    fn fmt_pct_utf16(val: u8, buf: &mut [u16; 8]) -> usize {
        let mut n = val.min(100);
        let mut digits = [0u16; 3];
        let mut dlen = 0usize;
        if n == 0 {
            digits[0] = b'0' as u16;
            dlen = 1;
        } else {
            while n > 0 {
                digits[dlen] = (b'0' + (n % 10)) as u16;
                dlen += 1;
                n /= 10;
            }
        }
        let mut out = 0usize;
        for i in (0..dlen).rev() {
            buf[out] = digits[i];
            out += 1;
        }
        buf[out] = b'%' as u16;
        out + 1
    }

    fn render_summary_row(&mut self, w: i32, top_h: i32, alpha: f32) {
        let label_color = Rgba::new(152, 160, 178, 255).with_alpha(alpha);
        let dot_color = Rgba::new(100, 108, 126, 220).with_alpha(alpha);

        let mut badge_buf = [0u16; 16];
        let (badge_len, badge_col) = self.focus_badge(&mut badge_buf);
        let show_badge =
            badge_len > 0 && self.state == PanelState::Collapsed && !self.is_vertical_mode();
        let badge_area_w = if show_badge {
            scale_px(COLLAPSED_BADGE_EXTRA_W, self.dpi)
        } else {
            0
        };

        let pad_x = scale_px(12, self.dpi);
        let inner_w = (w - pad_x * 2 - badge_area_w).max(1);
        let seg_w = inner_w / 3;

        const CPU_LBL: [u16; 3] = [b'C' as u16, b'P' as u16, b'U' as u16];
        const RAM_LBL: [u16; 3] = [b'R' as u16, b'A' as u16, b'M' as u16];
        const GPU_LBL: [u16; 3] = [b'G' as u16, b'P' as u16, b'U' as u16];
        const DOT: [u16; 1] = [0x00B7];

        let items: [(&[u16], u8); 3] = [
            (&CPU_LBL, self.snapshot.cpu_pct),
            (&RAM_LBL, self.snapshot.ram_pct),
            (&GPU_LBL, self.snapshot.gpu_pct),
        ];

        let mut pct_buf = [0u16; 8];
        let lbl_w = scale_px(26, self.dpi);
        let gap = scale_px(4, self.dpi);
        let val_draw_w = scale_px(34, self.dpi);

        for (i, (label, pct)) in items.iter().enumerate() {
            let sx = pad_x + i as i32 * seg_w;
            let sw = if i == 2 {
                inner_w - i as i32 * seg_w
            } else {
                seg_w
            };

            let vlen = Self::fmt_pct_utf16(*pct, &mut pct_buf);
            let val_vis_w = if vlen <= 2 {
                scale_px(18, self.dpi)
            } else if vlen == 3 {
                scale_px(25, self.dpi)
            } else {
                scale_px(32, self.dpi)
            };
            let pair_w = lbl_w + gap + val_vis_w;
            let pair_x = sx + (sw - pair_w) / 2;

            self.canvas.draw_text(
                label,
                RectPx::new(pair_x, 0, lbl_w, top_h),
                self.fonts.label.0,
                label_color,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            self.canvas.draw_text(
                &pct_buf[..vlen],
                RectPx::new(pair_x + lbl_w + gap, 0, val_draw_w, top_h),
                self.fonts.value.0,
                Self::value_color(*pct).with_alpha(alpha),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            if i < 2 {
                let dot_x = sx + sw - scale_px(5, self.dpi);
                self.canvas.draw_text(
                    &DOT,
                    RectPx::new(dot_x, 0, scale_px(10, self.dpi), top_h),
                    self.fonts.label.0,
                    dot_color,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
        }

        if show_badge {
            let bx = w - pad_x - badge_area_w;
            self.canvas.draw_text(
                &DOT,
                RectPx::new(bx - scale_px(5, self.dpi), 0, scale_px(10, self.dpi), top_h),
                self.fonts.label.0,
                dot_color,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            self.canvas.draw_text(
                &badge_buf[..badge_len],
                RectPx::new(
                    bx + scale_px(4, self.dpi),
                    0,
                    badge_area_w - scale_px(4, self.dpi),
                    top_h,
                ),
                self.fonts.value.0,
                badge_col.with_alpha(alpha),
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        if self.pinned && self.state != PanelState::Collapsed {
            let dot_sz = scale_px(5, self.dpi).max(4);
            self.canvas.fill_rounded_rect(
                RectPx::new(
                    w - scale_px(14, self.dpi),
                    (top_h - dot_sz) / 2,
                    dot_sz,
                    dot_sz,
                ),
                dot_sz as f32 * 0.5,
                Rgba::new(96, 165, 250, 240).with_alpha(alpha),
            );
        }
    }

    fn render_vertical_summary(&mut self, w: i32, h: i32, alpha: f32) {
        let label_color = Rgba::new(152, 160, 178, 255).with_alpha(alpha);
        let div_color = Rgba::new(255, 255, 255, 22).with_alpha(alpha);

        const CPU_LBL: [u16; 3] = [b'C' as u16, b'P' as u16, b'U' as u16];
        const RAM_LBL: [u16; 3] = [b'R' as u16, b'A' as u16, b'M' as u16];
        const GPU_LBL: [u16; 3] = [b'G' as u16, b'P' as u16, b'U' as u16];

        let items: [(&[u16], u8); 3] = [
            (&CPU_LBL, self.snapshot.cpu_pct),
            (&RAM_LBL, self.snapshot.ram_pct),
            (&GPU_LBL, self.snapshot.gpu_pct),
        ];

        let pad_y = scale_px(8, self.dpi);
        let inner_h = (h - pad_y * 2).max(1);
        let cell_h = inner_h / 3;
        let lbl_h = (cell_h * 45) / 100;
        let val_h = cell_h - lbl_h;
        let mut pct_buf = [0u16; 8];
        let div_pad_x = scale_px(12, self.dpi);

        for (i, (label, pct)) in items.iter().enumerate() {
            let cy = pad_y + i as i32 * cell_h;
            self.canvas.draw_text(
                label,
                RectPx::new(0, cy, w, lbl_h),
                self.fonts.label.0,
                label_color,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let vlen = Self::fmt_pct_utf16(*pct, &mut pct_buf);
            self.canvas.draw_text(
                &pct_buf[..vlen],
                RectPx::new(0, cy + lbl_h - scale_px(1, self.dpi), w, val_h),
                self.fonts.value.0,
                Self::value_color(*pct).with_alpha(alpha),
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            if i < 2 {
                let div_y = cy + cell_h;
                self.canvas
                    .draw_hline(div_pad_x, w - div_pad_x, div_y, div_color);
            }
        }
    }

    fn tab_rect(&self, idx: usize, w: i32, top_h: i32) -> RectPx {
        let pad_x = scale_px(10, self.dpi);
        let tab_h = scale_px(TAB_BAR_H, self.dpi);
        let inner_w = (w - pad_x * 2).max(1);
        let n = self.modules.len() as i32;
        let tw = inner_w / n;
        let tx = pad_x + idx as i32 * tw;
        let actual_w = if idx + 1 == self.modules.len() {
            inner_w - idx as i32 * tw
        } else {
            tw
        };
        RectPx::new(tx, top_h + 1, actual_w, tab_h)
    }

    fn render_tab_bar(&mut self, w: i32, top_h: i32, alpha: f32) {
        let active_bg = Rgba::new(96, 165, 250, 46).with_alpha(alpha);
        let active_fg = Rgba::new(242, 244, 248, 255).with_alpha(alpha);
        let muted_fg = Rgba::new(132, 140, 158, 255).with_alpha(alpha);
        let pad_y = scale_px(4, self.dpi);

        for i in 0..self.modules.len() {
            let r = self.tab_rect(i, w, top_h);
            let pill = RectPx::new(
                r.x + scale_px(2, self.dpi),
                r.y + pad_y,
                (r.w - scale_px(4, self.dpi)).max(1),
                (r.h - pad_y * 2).max(1),
            );
            if i == self.active_idx {
                self.canvas
                    .fill_rounded_rect(pill, scale_px(6, self.dpi) as f32, active_bg);
            }
            let lbl = self.modules[i].short_label();
            self.canvas.draw_text(
                lbl,
                pill,
                self.fonts.title_hfont(),
                if i == self.active_idx {
                    active_fg
                } else {
                    muted_fg
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn body_rect(&self, w: i32, h: i32) -> RectPx {
        let top_h = scale_px(COLLAPSED_H, self.dpi);
        let tab_h = scale_px(TAB_BAR_H, self.dpi);
        let y0 = top_h + 1 + tab_h + 1;
        RectPx::new(0, y0, w, (h - y0).max(0))
    }

    fn render_snap_edge_indicator(&mut self, w: i32, h: i32, anchor: AnchorPosition) {
        let glow = Rgba::new(96, 165, 250, 235);
        let thick = scale_px(2, self.dpi).max(2);
        let pad_x = scale_px(14, self.dpi);
        let pad_y = scale_px(8, self.dpi);

        if anchor.is_side() {
            let x = if anchor.is_left() {
                scale_px(2, self.dpi)
            } else {
                w - scale_px(2, self.dpi) - thick
            };
            self.canvas
                .fill_rect(RectPx::new(x, pad_y, thick, (h - pad_y * 2).max(1)), glow);
        } else if anchor.is_bottom() {
            let y = h - scale_px(2, self.dpi) - thick;
            self.canvas
                .fill_rect(RectPx::new(pad_x, y, (w - pad_x * 2).max(1), thick), glow);
        } else {
            let y = scale_px(2, self.dpi);
            self.canvas
                .fill_rect(RectPx::new(pad_x, y, (w - pad_x * 2).max(1), thick), glow);
        }
    }

    fn trim_working_set() {
        free_unused_com_if_loaded();
        unsafe {
            if let Ok(heap) = GetProcessHeap() {
                let _ = HeapCompact(heap, HEAP_FLAGS(0));
            }
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    fn render(&mut self) {
        if self.hidden_fullscreen || self.hidden_manual {
            return;
        }
        if self.fonts.dpi != self.dpi {
            self.canvas.reset_font_cache();
            self.fonts.ensure_dpi(self.dpi);
        }
        let (w, h) = self.current_size_px();
        let (alloc_w, alloc_h) = if self.state == PanelState::Collapsed || self.dragging {
            (w, h)
        } else {
            let (exp_w, exp_h) = self.modules[self.active_idx].expanded_size();
            (scale_px(exp_w, self.dpi), scale_px(exp_h, self.dpi))
        };
        if !self.canvas.prepare_frame(w, h, alloc_w, alloc_h) {
            return;
        }

        let top_h = scale_px(COLLAPSED_H, self.dpi);
        let is_vert = self.is_vertical_mode();
        let radius_collapsed = if is_vert {
            scale_px(16, self.dpi) as f32
        } else {
            top_h as f32 * 0.5
        };
        let radius_expanded = scale_px(16, self.dpi) as f32;
        let radius = Self::lerp(radius_collapsed, radius_expanded, self.progress);

        let bg = Rgba::new(18, 18, 22, 236);
        let border = if self.dragging {
            Rgba::new(96, 165, 250, 210)
        } else if self.pinned && self.state != PanelState::Collapsed {
            Rgba::new(96, 165, 250, 110)
        } else {
            Rgba::new(255, 255, 255, 36)
        };
        self.canvas.clear_and_draw_pill(radius, bg, border);

        if is_vert && self.progress < 0.25 {
            let v_alpha = (1.0 - self.progress / 0.25).clamp(0.0, 1.0);
            self.render_vertical_summary(w, h, v_alpha);
        } else {
            let h_alpha = if is_vert {
                ((self.progress - 0.25) / 0.25).clamp(0.0, 1.0)
            } else {
                1.0
            };
            self.render_summary_row(w, top_h, h_alpha);
        }

        if let Some(preview) = self.drag_preview_anchor {
            if self.dragging {
                self.render_snap_edge_indicator(w, h, preview);
            }
        }

        if self.progress > 0.05 && !self.dragging {
            let content_alpha = ((self.progress - 0.15) / 0.85).clamp(0.0, 1.0);
            let sep_color = Rgba::new(255, 255, 255, 20).with_alpha(content_alpha);
            let pad_x = scale_px(14, self.dpi);
            self.canvas.draw_hline(pad_x, w - pad_x, top_h, sep_color);

            self.render_tab_bar(w, top_h, content_alpha);

            let tab_sep_y = top_h + 1 + scale_px(TAB_BAR_H, self.dpi);
            self.canvas
                .draw_hline(pad_x, w - pad_x, tab_sep_y, sep_color);

            let body = self.body_rect(w, h);
            self.modules[self.active_idx].render(
                &mut self.canvas,
                &self.fonts,
                body,
                self.dpi,
                &self.snapshot,
                content_alpha,
            );
        }

        let (wx, wy) = if self.dragging || self.snapping {
            self.float_pos
        } else {
            let work = self.work_area();
            compute_pos_in_rect(work, self.anchor, w, h, self.dpi)
        };
        self.canvas.present(self.hwnd, wx, wy);
    }

    fn schedule_module_timer(&mut self) {
        let interval = if self.active_idx == IDX_TOP_CPU {
            self.cpu_fast_pending = true;
            MODULE_CPU_FAST_MS
        } else {
            self.cpu_fast_pending = false;
            MODULE_INTERVAL_MS
        };
        unsafe {
            SetTimer(self.hwnd, TIMER_MODULE, interval, None);
        }
    }

    fn begin_expand(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_DWELL);
            let _ = KillTimer(self.hwnd, TIMER_LEAVE_GRACE);
        }
        self.dwell_armed = false;
        if self.dragging || matches!(self.state, PanelState::Expanded | PanelState::Expanding) {
            return;
        }
        self.fonts.ensure_expanded();
        self.idle_watchdog_ticks = 0;
        self.modules[self.active_idx].on_expand(self.hwnd);
        self.state = PanelState::Expanding;
        self.anim_from = self.progress;
        self.anim_start_tick = unsafe { GetTickCount() };
        unsafe {
            SetTimer(self.hwnd, TIMER_ANIM, ANIM_INTERVAL_MS, None);
        }
        self.schedule_module_timer();
        self.render();
    }

    fn begin_collapse(&mut self, immediate: bool) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_DWELL);
            let _ = KillTimer(self.hwnd, TIMER_LEAVE_GRACE);
            let _ = KillTimer(self.hwnd, TIMER_MODULE);
        }
        self.dwell_armed = false;
        self.cpu_fast_pending = false;
        self.pinned = false;

        if immediate {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.progress = 0.0;
            self.state = PanelState::Collapsed;
            self.modules[self.active_idx].on_collapse();
            self.canvas.reset_font_cache();
            self.fonts.drop_expanded();
            let (w, h) = self.current_size_px();
            self.canvas.shrink_to(w, h);
            Self::trim_working_set();
            return;
        }

        if matches!(self.state, PanelState::Collapsed | PanelState::Collapsing) {
            return;
        }
        self.state = PanelState::Collapsing;
        self.anim_from = self.progress;
        self.anim_start_tick = unsafe { GetTickCount() };
        unsafe {
            SetTimer(self.hwnd, TIMER_ANIM, ANIM_INTERVAL_MS, None);
        }
    }

    fn switch_module(&mut self, new_idx: usize) {
        let idx = new_idx.min(self.modules.len() - 1);
        if idx == self.active_idx && self.state != PanelState::Collapsed {
            return;
        }
        let was_open = matches!(self.state, PanelState::Expanded | PanelState::Expanding);
        if idx != self.active_idx {
            if was_open {
                self.modules[self.active_idx].on_collapse();
            }
            self.active_idx = idx;
            self.save_config();
            if was_open {
                self.modules[self.active_idx].on_expand(self.hwnd);
                self.schedule_module_timer();
                self.render();
                return;
            }
        }
        if !was_open {
            if self.hidden_manual {
                self.hidden_manual = false;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
            self.begin_expand();
        }
    }

    fn start_snap_glide(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.snap_from = from;
        self.snap_to = to;
        self.float_pos = from;
        if from == to {
            self.snapping = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_SNAP);
            }
            return;
        }
        self.snapping = true;
        self.snap_start_tick = unsafe { GetTickCount() };
        unsafe {
            SetTimer(self.hwnd, TIMER_SNAP, ANIM_INTERVAL_MS, None);
        }
    }

    fn snap_to_anchor(&mut self, new_anchor: AnchorPosition) {
        let mut rc = RECT::default();
        let cur_origin = if unsafe { GetWindowRect(self.hwnd, &mut rc).is_ok() } {
            (rc.left, rc.top)
        } else {
            self.float_pos
        };
        if self.state != PanelState::Collapsed {
            self.begin_collapse(true);
        }
        self.anchor = new_anchor;
        self.cached_work_area = None;
        self.save_config();
        let (nw, nh) = self.current_size_px();
        let work = self.work_area();
        let dest = compute_pos_in_rect(work, self.anchor, nw, nh, self.dpi);
        self.start_snap_glide(cur_origin, dest);
        self.render();
    }

    fn jump_to_cursor_monitor(&mut self) {
        if self.hidden_manual {
            self.hidden_manual = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        let mut cur = POINT::default();
        if unsafe { GetCursorPos(&mut cur).is_err() } {
            return;
        }
        let mut rc = RECT::default();
        let cur_origin = if unsafe { GetWindowRect(self.hwnd, &mut rc).is_ok() } {
            (rc.left, rc.top)
        } else {
            self.float_pos
        };
        if self.state != PanelState::Collapsed {
            self.begin_collapse(true);
        }
        let (dw, dh) = (
            scale_px(COLLAPSED_W, self.dpi),
            scale_px(COLLAPSED_H, self.dpi),
        );
        let side_px = if self.vertical_on_sides {
            (
                scale_px(SIDE_COLLAPSED_W, self.dpi),
                scale_px(SIDE_COLLAPSED_H, self.dpi),
            )
        } else {
            (dw, dh)
        };
        let (new_mon_pt, _) = find_snap_target(cur, (dw, dh), side_px, self.dpi);
        self.monitor_pt = new_mon_pt;
        self.cached_work_area = None;
        self.save_config();

        let (nw, nh) = self.current_size_px();
        let work = self.work_area();
        let dest = compute_pos_in_rect(work, self.anchor, nw, nh, self.dpi);
        self.start_snap_glide(cur_origin, dest);
        self.render();
    }

    fn finish_drag(&mut self) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        self.drag_preview_anchor = None;

        let (dw, dh) = (
            scale_px(COLLAPSED_W, self.dpi),
            scale_px(COLLAPSED_H, self.dpi),
        );
        let side_px = if self.vertical_on_sides {
            (
                scale_px(SIDE_COLLAPSED_W, self.dpi),
                scale_px(SIDE_COLLAPSED_H, self.dpi),
            )
        } else {
            (dw, dh)
        };
        let (new_mon_pt, new_anchor) =
            find_snap_target(self.last_drag_cursor, (dw, dh), side_px, self.dpi);
        self.monitor_pt = new_mon_pt;
        self.anchor = new_anchor;
        self.cached_work_area = None;
        self.save_config();

        let (nw, nh) = self.current_size_px();
        let work = self.work_area();
        let dest = compute_pos_in_rect(work, self.anchor, nw, nh, self.dpi);
        let old_cx = self.float_pos.0 + dw / 2;
        let old_cy = self.float_pos.1 + dh / 2;
        let glide_from = (old_cx - nw / 2, old_cy - nh / 2);
        self.start_snap_glide(glide_from, dest);
        self.render();
    }

    fn on_hotkey(&mut self, id: i32) {
        match id {
            HK_JUMP_MONITOR => self.jump_to_cursor_monitor(),
            HK_TOGGLE_PIN => {
                if self.hidden_manual {
                    self.hidden_manual = false;
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    }
                    self.pinned = true;
                    self.begin_expand();
                    return;
                }
                match self.state {
                    PanelState::Collapsed | PanelState::Collapsing => {
                        self.pinned = true;
                        self.begin_expand();
                    }
                    PanelState::Expanded | PanelState::Expanding => {
                        self.pinned = false;
                        self.begin_collapse(false);
                    }
                }
            }
            HK_TOGGLE_HIDE => {
                self.toggle_manual_hide();
            }
            HK_MEDIA_PLAY_PAUSE => {
                self.media_bridge
                    .trigger_action(self.hwnd, MediaAction::TogglePlayPause);
            }
            HK_NEXT_MODULE => {
                let next = (self.active_idx + 1) % self.modules.len();
                self.pinned = true;
                self.switch_module(next);
            }
            HK_TOGGLE_CAFFEINE => {
                if self.modules[IDX_FOCUS].on_hotkey_toggle() {
                    self.render();
                }
            }
            _ => {}
        }
    }

    fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_METRICS => {
                let focus_changed = self.modules[IDX_FOCUS].tick_collapsed();

                if self.hidden_manual {
                    return;
                }

                let fs = self.is_fullscreen_busy();
                if fs {
                    if !self.hidden_fullscreen {
                        self.hidden_fullscreen = true;
                        self.begin_collapse(true);
                        self.canvas.release_hidden_buffers();
                        unsafe {
                            let _ = ShowWindow(self.hwnd, SW_HIDE);
                        }
                        set_coalesced_timer(
                            self.hwnd,
                            TIMER_METRICS,
                            METRICS_FULLSCREEN_INTERVAL_MS,
                            METRICS_FULLSCREEN_TOLERANCE_MS,
                        );
                        Self::trim_working_set();
                    }
                    return;
                } else if self.hidden_fullscreen {
                    self.hidden_fullscreen = false;
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    }
                    set_coalesced_timer(
                        self.hwnd,
                        TIMER_METRICS,
                        METRICS_INTERVAL_MS,
                        METRICS_TOLERANCE_MS,
                    );
                    self.snapshot = self.metrics.sample();
                    self.render();
                    return;
                }

                if self.state == PanelState::Collapsed && !self.dragging && !self.snapping {
                    self.idle_watchdog_ticks = self.idle_watchdog_ticks.wrapping_add(1);
                    let periodic_due = self.idle_watchdog_ticks >= RAM_PERIODIC_TRIM_TICKS;
                    let over_ceiling = self
                        .idle_watchdog_ticks
                        .is_multiple_of(RAM_WATCHDOG_CHECK_TICKS)
                        && self_private_working_set_bytes()
                            .is_some_and(|ws| ws > RAM_SOFT_CEILING_BYTES);
                    if periodic_due || over_ceiling {
                        self.idle_watchdog_ticks = 0;
                        Self::trim_working_set();
                    }
                }

                let prev = self.snapshot;
                let next = self.metrics.sample();
                self.snapshot = next;

                let needs_render = if self.state == PanelState::Collapsed {
                    (prev.cpu_pct, prev.ram_pct, prev.gpu_pct)
                        != (next.cpu_pct, next.ram_pct, next.gpu_pct)
                        || focus_changed
                } else {
                    prev != next || focus_changed
                };
                if needs_render {
                    self.render();
                }
            }
            TIMER_DWELL => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_DWELL);
                }
                self.dwell_armed = false;
                if !self.dragging && self.state == PanelState::Collapsed && self.is_cursor_inside()
                {
                    self.begin_expand();
                }
            }
            TIMER_LEAVE_GRACE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_LEAVE_GRACE);
                }
                if !self.pinned
                    && matches!(self.state, PanelState::Expanded | PanelState::Expanding)
                    && !self.is_cursor_inside()
                {
                    self.begin_collapse(false);
                }
            }
            TIMER_ANIM => {
                let now = unsafe { GetTickCount() };
                let elapsed_s = now.wrapping_sub(self.anim_start_tick) as f32 / 1000.0;
                match self.state {
                    PanelState::Expanding => {
                        let t = (elapsed_s / EXPAND_DURATION_S).clamp(0.0, 1.0);
                        let eased = Self::ease_out_cubic(t);
                        self.progress = Self::lerp(self.anim_from, 1.0, eased);
                        self.render();
                        if t >= 1.0 {
                            self.progress = 1.0;
                            self.state = PanelState::Expanded;
                            unsafe {
                                let _ = KillTimer(self.hwnd, TIMER_ANIM);
                            }
                        }
                    }
                    PanelState::Collapsing => {
                        let t = (elapsed_s / COLLAPSE_DURATION_S).clamp(0.0, 1.0);
                        let eased = Self::ease_out_cubic(t);
                        self.progress = Self::lerp(self.anim_from, 0.0, eased);
                        self.render();
                        if t >= 1.0 {
                            self.progress = 0.0;
                            self.state = PanelState::Collapsed;
                            self.modules[self.active_idx].on_collapse();
                            self.canvas.reset_font_cache();
                            self.fonts.drop_expanded();
                            unsafe {
                                let _ = KillTimer(self.hwnd, TIMER_ANIM);
                            }
                            let (cw, ch) = self.current_size_px();
                            self.canvas.shrink_to(cw, ch);
                            self.render();
                            Self::trim_working_set();
                        }
                    }
                    _ => unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_ANIM);
                    },
                }
            }
            TIMER_SNAP => {
                let now = unsafe { GetTickCount() };
                let elapsed_s = now.wrapping_sub(self.snap_start_tick) as f32 / 1000.0;
                let t = (elapsed_s / SNAP_DURATION_S).clamp(0.0, 1.0);
                let eased = Self::ease_out_cubic(t);
                let nx = Self::lerp(self.snap_from.0 as f32, self.snap_to.0 as f32, eased).round()
                    as i32;
                let ny = Self::lerp(self.snap_from.1 as f32, self.snap_to.1 as f32, eased).round()
                    as i32;
                self.float_pos = (nx, ny);
                self.render();
                if t >= 1.0 {
                    self.snapping = false;
                    self.float_pos = self.snap_to;
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_SNAP);
                        let new_dpi = GetDpiForWindow(self.hwnd);
                        if new_dpi > 0 && new_dpi != self.dpi {
                            self.dpi = new_dpi;
                        }
                    }
                    let (cw, ch) = self.current_size_px();
                    self.canvas.shrink_to(cw, ch);
                    self.render();
                    Self::trim_working_set();
                }
            }
            TIMER_MODULE => {
                if self.cpu_fast_pending {
                    self.cpu_fast_pending = false;
                    unsafe {
                        SetTimer(self.hwnd, TIMER_MODULE, MODULE_INTERVAL_MS, None);
                    }
                }
                if self.state == PanelState::Expanded
                    && self.modules[self.active_idx].update(self.hwnd, &self.snapshot)
                {
                    self.render();
                }
            }
            TIMER_INIT_TRIM => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_INIT_TRIM);
                }
                if self.state == PanelState::Collapsed {
                    Self::trim_working_set();
                }
            }
            _ => {}
        }
    }

    fn on_lbutton_down(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_DWELL);
            let _ = KillTimer(self.hwnd, TIMER_LEAVE_GRACE);
        }
        self.dwell_armed = false;

        let mut pt = POINT::default();
        let mut rc = RECT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let _ = GetWindowRect(self.hwnd, &mut rc);
        }
        self.drag_press_cursor = pt;
        self.last_drag_cursor = pt;
        self.drag_win_origin = (rc.left, rc.top);
        self.drag_pending = true;
        if !self.locked {
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        }
    }

    fn on_lbutton_up(&mut self) {
        let was_pending = self.drag_pending;
        let was_dragging = self.dragging;
        self.drag_pending = false;

        if !self.locked && (was_pending || was_dragging) {
            unsafe {
                let _ = ReleaseCapture();
            }
        }

        if was_dragging {
            self.finish_drag();
            return;
        }
        if !was_pending {
            return;
        }

        let mut cur = POINT::default();
        let mut rc = RECT::default();
        let (lx, ly) = if unsafe {
            GetCursorPos(&mut cur).is_ok() && GetWindowRect(self.hwnd, &mut rc).is_ok()
        } {
            (cur.x - rc.left, cur.y - rc.top)
        } else {
            (0, 0)
        };

        let top_h = scale_px(COLLAPSED_H, self.dpi);
        let (w, h) = self.current_size_px();

        if self.state == PanelState::Expanded && ly > top_h {
            // Check tab bar clicks first.
            let tab_h = scale_px(TAB_BAR_H, self.dpi);
            if ly <= top_h + 1 + tab_h {
                for i in 0..self.modules.len() {
                    if hit_test(lx, ly, self.tab_rect(i, w, top_h)) {
                        self.pinned = true;
                        self.switch_module(i);
                        return;
                    }
                }
                return;
            }
            // Forward click into active module body.
            let body = self.body_rect(w, h);
            if self.modules[self.active_idx].on_click(self.hwnd, lx, ly, body, self.dpi) {
                self.pinned = true;
                self.render();
            }
            return;
        }

        // Click on top summary bar: toggle expand/pin cleanly.
        match self.state {
            PanelState::Collapsed | PanelState::Collapsing => {
                self.pinned = true;
                self.begin_expand();
            }
            PanelState::Expanded | PanelState::Expanding => {
                if self.pinned {
                    self.pinned = false;
                    self.begin_collapse(false);
                } else {
                    self.pinned = true;
                    self.render();
                }
            }
        }
    }

    fn on_mouse_wheel(&mut self, wparam: WPARAM) {
        let delta = ((wparam.0 >> 16) as u16) as i16;
        if delta == 0 {
            return;
        }
        let n = self.modules.len();
        let next = if delta < 0 {
            (self.active_idx + 1) % n
        } else {
            (self.active_idx + n - 1) % n
        };
        self.switch_module(next);
    }

    fn on_mouse_move(&mut self) {
        if self.drag_pending && !self.locked {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur).is_ok() } {
                let dx = cur.x - self.drag_press_cursor.x;
                let dy = cur.y - self.drag_press_cursor.y;
                let thresh = scale_px(4, self.dpi);
                if dx.abs() >= thresh || dy.abs() >= thresh {
                    self.drag_pending = false;
                    self.dragging = true;
                    self.snapping = false;
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_SNAP);
                        let _ = KillTimer(self.hwnd, TIMER_DWELL);
                        let _ = KillTimer(self.hwnd, TIMER_LEAVE_GRACE);
                    }
                    self.dwell_armed = false;

                    let was_expanded = self.state != PanelState::Collapsed;
                    let was_vertical = self.anchor.is_side() && self.vertical_on_sides;
                    if was_expanded {
                        self.begin_collapse(true);
                    }
                    let (dw, dh) = (
                        scale_px(COLLAPSED_W, self.dpi),
                        scale_px(COLLAPSED_H, self.dpi),
                    );
                    if was_expanded || was_vertical {
                        self.drag_win_origin = (
                            self.drag_press_cursor.x - dw / 2,
                            self.drag_press_cursor.y - dh / 2,
                        );
                    }
                    unsafe {
                        if let Ok(hcur) = LoadCursorW(None, IDC_SIZEALL) {
                            let _ = SetCursor(hcur);
                        }
                    }
                }
            }
        }

        if self.dragging {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur).is_ok() } {
                self.last_drag_cursor = cur;
                let dx = cur.x - self.drag_press_cursor.x;
                let dy = cur.y - self.drag_press_cursor.y;
                self.float_pos = (self.drag_win_origin.0 + dx, self.drag_win_origin.1 + dy);

                let new_dpi = unsafe { GetDpiForWindow(self.hwnd) };
                if new_dpi > 0 && new_dpi != self.dpi {
                    self.dpi = new_dpi;
                }

                let (dw, dh) = (
                    scale_px(COLLAPSED_W, self.dpi),
                    scale_px(COLLAPSED_H, self.dpi),
                );
                let side_px = if self.vertical_on_sides {
                    (
                        scale_px(SIDE_COLLAPSED_W, self.dpi),
                        scale_px(SIDE_COLLAPSED_H, self.dpi),
                    )
                } else {
                    (dw, dh)
                };
                let (_, preview) = find_snap_target(cur, (dw, dh), side_px, self.dpi);
                self.drag_preview_anchor = Some(preview);
                self.render();
            }
            return;
        }

        self.start_mouse_track();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_LEAVE_GRACE);
        }
        if self.state == PanelState::Collapsed && !self.dwell_armed {
            self.dwell_armed = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_DWELL, DWELL_MS, None);
            }
        } else if self.state == PanelState::Collapsing {
            self.begin_expand();
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        if self.dragging || self.pinned {
            return;
        }
        if self.dwell_armed {
            self.dwell_armed = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_DWELL);
            }
        }
        if matches!(self.state, PanelState::Expanded | PanelState::Expanding) {
            unsafe {
                SetTimer(self.hwnd, TIMER_LEAVE_GRACE, LEAVE_GRACE_MS, None);
            }
        }
    }

    fn toggle_manual_hide(&mut self) {
        self.hidden_manual = !self.hidden_manual;
        if self.hidden_manual {
            self.begin_collapse(true);
            self.canvas.release_hidden_buffers();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            Self::trim_working_set();
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.snapshot = self.metrics.sample();
            self.render();
        }
    }

    fn show_context_menu(&mut self) {
        let hmenu = match unsafe { CreatePopupMenu() } {
            Ok(m) => OwnedMenu(m),
            Err(_) => return,
        };
        unsafe {
            if let Ok(sub_mod) = CreatePopupMenu() {
                for (idx, label) in MODULE_MENU_NAMES.iter().enumerate() {
                    let flags = if self.active_idx == idx {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    let _ = AppendMenuW(sub_mod, flags, CMD_MODULE_BASE + idx, *label);
                }
                let _ = AppendMenuW(hmenu.0, MF_POPUP, sub_mod.0 as usize, w!("Module"));
            }

            if let Ok(sub_pos) = CreatePopupMenu() {
                for (idx, (anchor, label)) in SNAP_MENU_ITEMS.iter().enumerate() {
                    let flags = if self.anchor == *anchor {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    let _ = AppendMenuW(sub_pos, flags, CMD_SNAP_BASE + idx, *label);
                }
                let _ = AppendMenuW(hmenu.0, MF_POPUP, sub_pos.0 as usize, w!("Vị trí nhanh"));
            }

            let vert_flags = if self.vertical_on_sides {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                hmenu.0,
                vert_flags,
                CMD_TOGGLE_VERTICAL,
                w!("Thu gọn dọc ở cạnh bên"),
            );

            let lock_flags = if self.locked {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(hmenu.0, lock_flags, CMD_TOGGLE_LOCK, w!("Khóa vị trí"));

            let startup_enabled = crate::startup::is_enabled();
            let startup_flags = if startup_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                hmenu.0,
                startup_flags,
                CMD_TOGGLE_STARTUP,
                w!("Khởi động cùng Windows"),
            );

            if let Ok(sub_hk) = CreatePopupMenu() {
                let _ = AppendMenuW(
                    sub_hk,
                    MF_STRING | MF_GRAYED,
                    0,
                    w!("Win+Alt+M  Nhảy màn hình"),
                );
                let _ = AppendMenuW(
                    sub_hk,
                    MF_STRING | MF_GRAYED,
                    0,
                    w!("Win+Alt+P  Bung / Ghim"),
                );
                let _ = AppendMenuW(sub_hk, MF_STRING | MF_GRAYED, 0, w!("Win+Alt+H  Ẩn / Hiện"));
                let _ = AppendMenuW(
                    sub_hk,
                    MF_STRING | MF_GRAYED,
                    0,
                    w!("Win+Alt+Space  Play / Pause"),
                );
                let _ = AppendMenuW(
                    sub_hk,
                    MF_STRING | MF_GRAYED,
                    0,
                    w!("Win+Alt+]  Đổi module"),
                );
                let _ = AppendMenuW(
                    sub_hk,
                    MF_STRING | MF_GRAYED,
                    0,
                    w!("Win+Alt+C  Bật/tắt Caffeine"),
                );
                let _ = AppendMenuW(hmenu.0, MF_POPUP, sub_hk.0 as usize, w!("Phím tắt"));
            }

            let _ = AppendMenuW(hmenu.0, MF_SEPARATOR, 0, None);
            let hide_label = if self.hidden_manual {
                w!("Hiện pill")
            } else {
                w!("Ẩn pill")
            };
            let _ = AppendMenuW(hmenu.0, MF_STRING, CMD_TOGGLE_HIDE, hide_label);
            let avail_tag = self.update_bridge.available_tag();
            let (upd_flags, upd_label) = if self.update_bridge.is_busy() {
                (
                    MF_STRING | MF_GRAYED,
                    "Đang kiểm tra cập nhật...".to_string(),
                )
            } else if let Some(ref tag) = avail_tag {
                (MF_STRING, format!("Cập nhật lên {tag}"))
            } else {
                (MF_STRING, format!("Kiểm tra cập nhật (v{CURRENT_VERSION})"))
            };
            let upd_wide: Vec<u16> = upd_label
                .encode_utf16()
                .chain(core::iter::once(0))
                .collect();
            let _ = AppendMenuW(
                hmenu.0,
                upd_flags,
                CMD_CHECK_UPDATE,
                PCWSTR(upd_wide.as_ptr()),
            );
            let _ = AppendMenuW(hmenu.0, MF_STRING, CMD_EXIT, w!("Thoát pillmon"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                hmenu.0,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(self.hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let id = cmd.0 as usize;
            if id == CMD_EXIT {
                PostQuitMessage(0);
            } else if id == CMD_TOGGLE_HIDE {
                self.toggle_manual_hide();
            } else if id == CMD_TOGGLE_VERTICAL {
                self.vertical_on_sides = !self.vertical_on_sides;
                self.save_config();
                self.snap_to_anchor(self.anchor);
            } else if id == CMD_TOGGLE_LOCK {
                self.locked = !self.locked;
                self.save_config();
            } else if id == CMD_TOGGLE_STARTUP {
                let _ = crate::startup::set_enabled(!startup_enabled);
            } else if id == CMD_CHECK_UPDATE {
                if let Some(tag) = avail_tag {
                    let msg = format!(
                        "Tải và cập nhật pillmon lên {tag} ngay bây giờ?\n\nỨng dụng sẽ tự đóng và mở lại sau khi cập nhật xong."
                    );
                    let msg_w: Vec<u16> = msg.encode_utf16().chain(core::iter::once(0)).collect();
                    let res = MessageBoxW(
                        self.hwnd,
                        PCWSTR(msg_w.as_ptr()),
                        w!("Cập nhật pillmon"),
                        MB_YESNO | MB_ICONQUESTION,
                    );
                    if res == IDYES {
                        self.update_bridge.download_and_apply(self.hwnd, tag);
                    }
                } else {
                    self.update_bridge.check_for_updates(self.hwnd);
                }
            } else if id >= CMD_MODULE_BASE && id < CMD_MODULE_BASE + MODULE_MENU_NAMES.len() {
                self.pinned = true;
                self.switch_module(id - CMD_MODULE_BASE);
            } else if id >= CMD_SNAP_BASE && id < CMD_SNAP_BASE + SNAP_MENU_ITEMS.len() {
                let target = SNAP_MENU_ITEMS[id - CMD_SNAP_BASE].0;
                self.snap_to_anchor(target);
            }
        }
    }

    fn on_update_event(&mut self) {
        let Some(event) = self.update_bridge.take_event() else {
            return;
        };
        unsafe {
            match event {
                UpdateEvent::UpToDate => {
                    let msg = format!("pillmon v{CURRENT_VERSION} là phiên bản mới nhất.");
                    let msg_w: Vec<u16> = msg.encode_utf16().chain(core::iter::once(0)).collect();
                    let _ = MessageBoxW(
                        self.hwnd,
                        PCWSTR(msg_w.as_ptr()),
                        w!("Cập nhật pillmon"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                UpdateEvent::Available { tag } => {
                    let msg = format!(
                        "Đã có phiên bản mới: {tag} (hiện tại: v{CURRENT_VERSION}).\n\nTải về, xác thực SHA-256 và cập nhật ngay?"
                    );
                    let msg_w: Vec<u16> = msg.encode_utf16().chain(core::iter::once(0)).collect();
                    let res = MessageBoxW(
                        self.hwnd,
                        PCWSTR(msg_w.as_ptr()),
                        w!("Cập nhật pillmon"),
                        MB_YESNO | MB_ICONQUESTION,
                    );
                    if res == IDYES {
                        self.update_bridge.download_and_apply(self.hwnd, tag);
                    }
                }
                UpdateEvent::ReadyToExit => {
                    PostQuitMessage(0);
                }
                UpdateEvent::Error(err) => {
                    let msg = format!("Cập nhật thất bại:\n{err}");
                    let msg_w: Vec<u16> = msg.encode_utf16().chain(core::iter::once(0)).collect();
                    let _ = MessageBoxW(
                        self.hwnd,
                        PCWSTR(msg_w.as_ptr()),
                        w!("Cập nhật pillmon"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let _cs = lparam.0 as *const CREATESTRUCTW;
        let state = Box::new(AppState::new(hwnd));
        let ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        let state_ref = &mut *ptr;
        AppState::register_hotkeys(hwnd);
        state_ref.render();
        set_coalesced_timer(
            hwnd,
            TIMER_METRICS,
            METRICS_INTERVAL_MS,
            METRICS_TOLERANCE_MS,
        );
        SetTimer(hwnd, TIMER_INIT_TRIM, INIT_TRIM_DELAY_MS, None);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_HOTKEY => {
            state.on_hotkey(wparam.0 as i32);
            LRESULT(0)
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_APP_TRAY_ICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => state.toggle_manual_hide(),
                WM_RBUTTONUP | WM_CONTEXTMENU => state.show_context_menu(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_UPDATE_EVENT => {
            state.on_update_event();
            LRESULT(0)
        }
        WM_APP_MEDIA_UPDATED => {
            if state.modules[state.active_idx].on_async_ready()
                && state.state == PanelState::Expanded
            {
                state.render();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            state.on_timer(wparam.0);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            state.on_lbutton_down();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            state.on_lbutton_up();
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            state
                .media_bridge
                .trigger_action(hwnd, MediaAction::TogglePlayPause);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            state.on_mouse_wheel(wparam);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            state.on_mouse_move();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.on_mouse_leave();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            state.drag_pending = false;
            if state.dragging {
                state.finish_drag();
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if state.dragging {
                if let Ok(hcur) = LoadCursorW(None, IDC_SIZEALL) {
                    let _ = SetCursor(hcur);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_RBUTTONUP => {
            state.show_context_menu();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            state.cached_work_area = None;
            if new_dpi > 0 {
                state.dpi = new_dpi;
                state.render();
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            state.cached_work_area = None;
            let new_dpi = GetDpiForWindow(hwnd);
            if new_dpi > 0 && new_dpi != state.dpi {
                state.dpi = new_dpi;
            }
            if state.state == PanelState::Collapsed {
                let (cw, ch) = state.current_size_px();
                state.canvas.shrink_to(cw, ch);
            }
            state.render();
            LRESULT(0)
        }
        WM_NCDESTROY => {
            AppState::unregister_hotkeys(hwnd);
            let _ = KillTimer(hwnd, TIMER_METRICS);
            let _ = KillTimer(hwnd, TIMER_DWELL);
            let _ = KillTimer(hwnd, TIMER_LEAVE_GRACE);
            let _ = KillTimer(hwnd, TIMER_ANIM);
            let _ = KillTimer(hwnd, TIMER_MODULE);
            let _ = KillTimer(hwnd, TIMER_INIT_TRIM);
            let _ = KillTimer(hwnd, TIMER_SNAP);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            LRESULT(0)
        }
        _ => {
            if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
                state.tray.add();
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

pub fn run() -> Result<()> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: CLASS_NAME,
            hIcon: LoadIconW(hinstance, PCWSTR(core::ptr::without_provenance(1)))
                .unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex_style,
            CLASS_NAME,
            w!("pillmon"),
            WS_POPUP,
            0,
            0,
            COLLAPSED_W,
            COLLAPSED_H,
            None,
            None,
            hinstance,
            Some(null_mut()),
        )?;

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borderless_fullscreen_style_detection() {
        // Normal maximized window has WS_CAPTION + WS_THICKFRAME.
        assert!(!is_borderless_fullscreen_style(
            WS_CAPTION.0 | WS_THICKFRAME.0
        ));
        assert!(!is_borderless_fullscreen_style(WS_CAPTION.0));
        // Borderless fullscreen DX12/Vulkan game / F11 video.
        assert!(is_borderless_fullscreen_style(WS_POPUP.0));
        assert!(is_borderless_fullscreen_style(0));
        // Child window should never count as fullscreen.
        assert!(!is_borderless_fullscreen_style(WS_CHILD.0 | WS_POPUP.0));
    }
}
