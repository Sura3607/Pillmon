#![cfg_attr(not(test), windows_subsystem = "windows")]

mod metrics;
mod modules;
mod startup;
mod ui;
mod updater;

use core::ffi::c_void;
use core::mem::{size_of, transmute};

use windows::core::{s, w};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcess, SetPriorityClass, WaitForSingleObject,
    BELOW_NORMAL_PRIORITY_CLASS, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::Ime::ImmDisableIME;

use ui::win32_raii::OwnedHandle;

#[repr(C)]
struct ProcessPowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

type FnSetProcessInformation = unsafe extern "system" fn(HANDLE, u32, *const c_void, u32) -> i32;

const PROCESS_POWER_THROTTLING: u32 = 4;
const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 1;

fn configure_gaming_friendly_qos() {
    unsafe {
        let proc_handle = GetCurrentProcess();
        let _ = SetPriorityClass(proc_handle, BELOW_NORMAL_PRIORITY_CLASS);

        if let Ok(kernel32) = GetModuleHandleW(w!("kernel32.dll")) {
            if let Some(p) = GetProcAddress(kernel32, s!("SetProcessInformation")) {
                let set_proc_info: FnSetProcessInformation =
                    transmute::<unsafe extern "system" fn() -> isize, FnSetProcessInformation>(p);
                let state = ProcessPowerThrottlingState {
                    version: 1,
                    control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                    state_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                };
                let _ = set_proc_info(
                    proc_handle,
                    PROCESS_POWER_THROTTLING,
                    (&state as *const ProcessPowerThrottlingState).cast::<c_void>(),
                    size_of::<ProcessPowerThrottlingState>() as u32,
                );
            }
        }
    }
}

fn wait_for_parent_if_requested() {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--wait-pid" {
            if let Some(pid_str) = args.next() {
                if let Ok(pid) = pid_str.parse::<u32>() {
                    unsafe {
                        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                            let guard = OwnedHandle(handle);
                            let _ = WaitForSingleObject(guard.0, 5000);
                        }
                    }
                }
            }
            break;
        }
    }
}

fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let old = dir.join("pillmon.exe.old");
            if old.exists() {
                let _ = std::fs::remove_file(old);
            }
        }
    }
}

fn main() {
    wait_for_parent_if_requested();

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

    cleanup_old_binary();

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Disable IME/TSF across all threads to avoid loading MSCTF.dll (~1.4 MB).
        let _ = ImmDisableIME(u32::MAX);
    }
    configure_gaming_friendly_qos();
    let _ = ui::run();
}
