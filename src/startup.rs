use core::ffi::c_void;
use core::mem::transmute;
use core::ptr::{null, null_mut};

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const HKEY_CURRENT_USER: isize = -2147483647; // 0x8000_0001
const KEY_QUERY_VALUE: u32 = 0x0001;
const KEY_SET_VALUE: u32 = 0x0002;
const REG_SZ: u32 = 1;
const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("pillmon");

type HKey = isize;
type FnRegOpenKeyExW = unsafe extern "system" fn(HKey, PCWSTR, u32, u32, *mut HKey) -> i32;
type FnRegQueryValueExW =
    unsafe extern "system" fn(HKey, PCWSTR, *const u32, *mut u32, *mut u8, *mut u32) -> i32;
type FnRegSetValueExW = unsafe extern "system" fn(HKey, PCWSTR, u32, u32, *const u8, u32) -> i32;
type FnRegDeleteValueW = unsafe extern "system" fn(HKey, PCWSTR) -> i32;
type FnRegCloseKey = unsafe extern "system" fn(HKey) -> i32;

struct OwnedLibrary(HMODULE);

impl Drop for OwnedLibrary {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = FreeLibrary(self.0);
            }
        }
    }
}

struct OwnedRegKey {
    key: HKey,
    close_fn: FnRegCloseKey,
}

impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        if self.key != 0 {
            unsafe {
                let _ = (self.close_fn)(self.key);
            }
        }
    }
}

fn format_quoted_exe_value(exe_path: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = Vec::with_capacity(exe_path.len() + 3);
    wide.push(b'"' as u16);
    wide.extend(exe_path.encode_utf16());
    wide.push(b'"' as u16);
    wide.push(0);
    wide
}

/// Checks whether `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\pillmon` is present.
/// Lazy-loads and immediately frees `advapi32.dll` (zero idle memory/DLL overhead).
pub fn is_enabled() -> bool {
    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("advapi32.dll")) else {
            return false;
        };
        let _lib = OwnedLibrary(hmod);

        let (Some(p_open), Some(p_query), Some(p_close)) = (
            GetProcAddress(hmod, s!("RegOpenKeyExW")),
            GetProcAddress(hmod, s!("RegQueryValueExW")),
            GetProcAddress(hmod, s!("RegCloseKey")),
        ) else {
            return false;
        };

        let open_fn: FnRegOpenKeyExW = transmute(p_open);
        let query_fn: FnRegQueryValueExW = transmute(p_query);
        let close_fn: FnRegCloseKey = transmute(p_close);

        let mut hkey: HKey = 0;
        if open_fn(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_QUERY_VALUE, &mut hkey) != ERROR_SUCCESS {
            return false;
        }
        let key_guard = OwnedRegKey {
            key: hkey,
            close_fn,
        };

        let mut reg_type: u32 = 0;
        let mut size: u32 = 0;
        let status = query_fn(
            key_guard.key,
            VALUE_NAME,
            null(),
            &mut reg_type,
            null_mut(),
            &mut size,
        );
        status == ERROR_SUCCESS && reg_type == REG_SZ && size > 2
    }
}

/// Enables or disables starting `pillmon.exe` automatically when the current user signs in.
/// Lazy-loads and immediately frees `advapi32.dll`.
pub fn set_enabled(enable: bool) -> bool {
    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("advapi32.dll")) else {
            return false;
        };
        let _lib = OwnedLibrary(hmod);

        let (Some(p_open), Some(p_set), Some(p_del), Some(p_close)) = (
            GetProcAddress(hmod, s!("RegOpenKeyExW")),
            GetProcAddress(hmod, s!("RegSetValueExW")),
            GetProcAddress(hmod, s!("RegDeleteValueW")),
            GetProcAddress(hmod, s!("RegCloseKey")),
        ) else {
            return false;
        };

        let open_fn: FnRegOpenKeyExW = transmute(p_open);
        let set_fn: FnRegSetValueExW = transmute(p_set);
        let del_fn: FnRegDeleteValueW = transmute(p_del);
        let close_fn: FnRegCloseKey = transmute(p_close);

        let mut hkey: HKey = 0;
        if open_fn(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_SET_VALUE, &mut hkey) != ERROR_SUCCESS {
            return false;
        }
        let key_guard = OwnedRegKey {
            key: hkey,
            close_fn,
        };

        if enable {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let exe_str = exe.to_string_lossy();
            let wide = format_quoted_exe_value(&exe_str);
            let bytes_len = (wide.len() * 2) as u32;
            let status = set_fn(
                key_guard.key,
                VALUE_NAME,
                0,
                REG_SZ,
                wide.as_ptr().cast::<u8>(),
                bytes_len,
            );
            let _ = null::<c_void>();
            status == ERROR_SUCCESS
        } else {
            let status = del_fn(key_guard.key, VALUE_NAME);
            status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_quoted_null_terminated_exe_value() {
        let wide =
            format_quoted_exe_value(r"C:\Users\Test\AppData\Local\Programs\pillmon\pillmon.exe");
        assert_eq!(wide.last(), Some(&0));
        let decoded = String::from_utf16_lossy(&wide[..wide.len() - 1]);
        assert_eq!(
            decoded,
            r#""C:\Users\Test\AppData\Local\Programs\pillmon\pillmon.exe""#
        );
    }
}
