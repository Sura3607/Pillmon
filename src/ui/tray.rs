use core::ffi::c_void;
use core::mem::{size_of, transmute, zeroed};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

use windows::core::{s, w, GUID};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::HICON;

pub const WM_APP_TRAY_ICON: u32 = 0x8000 + 3;

const TRAY_ICON_ID: u32 = 1;
const NIM_ADD: u32 = 0x0000_0000;
const NIM_DELETE: u32 = 0x0000_0002;
const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: HWND,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: HICON,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_timeout_or_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: GUID,
    h_balloon_icon: HICON,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<NotifyIconDataW>() == 976);

type FnShellNotifyIconW = unsafe extern "system" fn(u32, *const NotifyIconDataW) -> i32;

static FN_SHELL_NOTIFY_ICON_W: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn shell_notify_icon_fn() -> Option<FnShellNotifyIconW> {
    let mut ptr = FN_SHELL_NOTIFY_ICON_W.load(Ordering::Acquire);
    if ptr.is_null() {
        unsafe {
            let hmod = LoadLibraryW(w!("shell32.dll")).ok()?;
            let p = GetProcAddress(hmod, s!("Shell_NotifyIconW"))?;
            ptr = p as *mut c_void;
            FN_SHELL_NOTIFY_ICON_W.store(ptr, Ordering::Release);
        }
    }
    unsafe { Some(transmute::<*mut c_void, FnShellNotifyIconW>(ptr)) }
}

fn copy_tooltip_w(dst: &mut [u16; 128], text: &str) {
    let mut i = 0usize;
    for unit in text.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = unit;
        i += 1;
    }
    dst[i] = 0;
}

/// RAII wrapper around a Windows notification area (System Tray) icon.
/// Lazy-loads `Shell_NotifyIconW` from `shell32.dll` (zero static import) and removes
/// the icon automatically on drop so no ghost icon lingers after exit.
pub struct TrayIcon {
    hwnd: HWND,
    icon: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, icon: HICON) -> Self {
        let mut tray = Self {
            hwnd,
            icon,
            added: false,
        };
        tray.add();
        tray
    }

    pub fn add(&mut self) -> bool {
        let Some(notify) = shell_notify_icon_fn() else {
            return false;
        };
        let mut nid: NotifyIconDataW = unsafe { zeroed() };
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = self.hwnd;
        nid.u_id = TRAY_ICON_ID;
        nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.u_callback_message = WM_APP_TRAY_ICON;
        nid.h_icon = self.icon;
        let tip = concat!("pillmon v", env!("CARGO_PKG_VERSION"), " — Dynamic Island");
        copy_tooltip_w(&mut nid.sz_tip, tip);

        let ok = unsafe { notify(NIM_ADD, &nid) != 0 };
        self.added = ok;
        ok
    }

    pub fn remove(&mut self) {
        if !self.added {
            return;
        }
        if let Some(notify) = shell_notify_icon_fn() {
            let mut nid: NotifyIconDataW = unsafe { zeroed() };
            nid.cb_size = size_of::<NotifyIconDataW>() as u32;
            nid.hwnd = self.hwnd;
            nid.u_id = TRAY_ICON_ID;
            unsafe {
                let _ = notify(NIM_DELETE, &nid);
            }
        }
        self.added = false;
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_icon_data_size_matches_win32_abi() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<NotifyIconDataW>(), 976);
    }

    #[test]
    fn tooltip_encoding_is_null_terminated_and_bounded() {
        let mut buf = [0xFFFFu16; 128];
        let text = concat!("pillmon v", env!("CARGO_PKG_VERSION"), " — Dynamic Island");
        copy_tooltip_w(&mut buf, text);
        let null_pos = buf.iter().position(|&c| c == 0).expect("null terminator");
        assert!(null_pos < 128);
        assert_eq!(String::from_utf16_lossy(&buf[..null_pos]), text);

        // Overlong tooltip truncates safely while keeping trailing null.
        let long = "a".repeat(200);
        copy_tooltip_w(&mut buf, &long);
        assert_eq!(buf[127], 0);
    }
}
