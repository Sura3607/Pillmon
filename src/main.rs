#![cfg_attr(not(test), windows_subsystem = "windows")]

mod metrics;
mod modules;
mod ui;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::Ime::ImmDisableIME;

use ui::win32_raii::OwnedHandle;

fn main() {
    let _instance_guard = unsafe {
        let h = CreateMutexW(None, false, w!("Local\\PillmonSingleInstance"));
        match h {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = OwnedHandle(handle);
                    return;
                }
                Some(OwnedHandle(handle))
            }
            Err(_) => None,
        }
    };

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Disable IME/TSF across all threads to avoid loading MSCTF.dll (~1.4 MB).
        let _ = ImmDisableIME(u32::MAX);
    }
    let _ = ui::run();
}
