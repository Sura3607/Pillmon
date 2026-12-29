use core::ffi::c_void;
use core::mem::{size_of, transmute};
use core::ptr::{null, null_mut};
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_UPDATE_EVENT: u32 = 0x8000 + 2;
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const REPO_HOST: &str = "github.com";
const LATEST_PATH: &str = "/Sura3607/Pillmon/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/Sura3607/Pillmon/releases/download/";
const UPDATER_WORKER_STACK_BYTES: usize = 256 * 1024;
const MAX_SUMS_BYTES: usize = 64 * 1024;
const MAX_BINARY_BYTES: usize = 20 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
const WINHTTP_OPTION_REDIRECT_POLICY_NEVER: u32 = 0;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_LOCATION: u32 = 33;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;

type HInternet = *mut c_void;
type BCryptHandle = *mut c_void;

type FnWinHttpOpen = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> HInternet;
type FnWinHttpConnect = unsafe extern "system" fn(HInternet, PCWSTR, u16, u32) -> HInternet;
type FnWinHttpOpenRequest = unsafe extern "system" fn(
    HInternet,
    PCWSTR,
    PCWSTR,
    PCWSTR,
    PCWSTR,
    *const PCWSTR,
    u32,
) -> HInternet;
type FnWinHttpSetOption = unsafe extern "system" fn(HInternet, u32, *const c_void, u32) -> i32;
type FnWinHttpSendRequest =
    unsafe extern "system" fn(HInternet, PCWSTR, u32, *const c_void, u32, u32, usize) -> i32;
type FnWinHttpReceiveResponse = unsafe extern "system" fn(HInternet, *mut c_void) -> i32;
type FnWinHttpQueryHeaders =
    unsafe extern "system" fn(HInternet, u32, PCWSTR, *mut c_void, *mut u32, *mut u32) -> i32;
type FnWinHttpQueryDataAvailable = unsafe extern "system" fn(HInternet, *mut u32) -> i32;
type FnWinHttpReadData = unsafe extern "system" fn(HInternet, *mut c_void, u32, *mut u32) -> i32;
type FnWinHttpCloseHandle = unsafe extern "system" fn(HInternet) -> i32;

type FnBCryptOpenAlgorithmProvider =
    unsafe extern "system" fn(*mut BCryptHandle, PCWSTR, PCWSTR, u32) -> i32;
type FnBCryptCloseAlgorithmProvider = unsafe extern "system" fn(BCryptHandle, u32) -> i32;
type FnBCryptCreateHash = unsafe extern "system" fn(
    BCryptHandle,
    *mut BCryptHandle,
    *mut u8,
    u32,
    *const u8,
    u32,
    u32,
) -> i32;
type FnBCryptHashData = unsafe extern "system" fn(BCryptHandle, *const u8, u32, u32) -> i32;
type FnBCryptFinishHash = unsafe extern "system" fn(BCryptHandle, *mut u8, u32, u32) -> i32;
type FnBCryptDestroyHash = unsafe extern "system" fn(BCryptHandle) -> i32;

type FnMoveFileExW = unsafe extern "system" fn(PCWSTR, PCWSTR, u32) -> i32;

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

struct WinHttpHandle {
    handle: HInternet,
    close_fn: FnWinHttpCloseHandle,
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = (self.close_fn)(self.handle);
            }
        }
    }
}

struct BCryptAlgHandle {
    handle: BCryptHandle,
    close_fn: FnBCryptCloseAlgorithmProvider,
}

impl Drop for BCryptAlgHandle {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = (self.close_fn)(self.handle, 0);
            }
        }
    }
}

struct BCryptHashHandle {
    handle: BCryptHandle,
    destroy_fn: FnBCryptDestroyHash,
}

impl Drop for BCryptHashHandle {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = (self.destroy_fn)(self.handle);
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateEvent {
    UpToDate,
    Available { tag: String },
    ReadyToExit,
    Error(String),
}

/// Strictly on-demand GitHub Releases updater backed by lazy-loaded `winhttp.dll` and `bcrypt.dll`.
/// Zero background polling, zero idle RAM/DLL overhead.
pub struct UpdateBridge {
    in_flight: Arc<AtomicBool>,
    latest_tag: Arc<Mutex<Option<String>>>,
    pending_event: Arc<Mutex<Option<UpdateEvent>>>,
}

impl UpdateBridge {
    pub fn new() -> Self {
        Self {
            in_flight: Arc::new(AtomicBool::new(false)),
            latest_tag: Arc::new(Mutex::new(None)),
            pending_event: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.in_flight.load(Ordering::Acquire)
    }

    pub fn available_tag(&self) -> Option<String> {
        self.latest_tag.lock().ok().and_then(|g| g.clone())
    }

    pub fn take_event(&self) -> Option<UpdateEvent> {
        self.pending_event.lock().ok().and_then(|mut g| g.take())
    }

    pub fn check_for_updates(&self, hwnd: HWND) {
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let hwnd_raw = hwnd.0 as isize;
        let in_flight = Arc::clone(&self.in_flight);
        let latest_tag = Arc::clone(&self.latest_tag);
        let pending_event = Arc::clone(&self.pending_event);

        let spawned = thread::Builder::new()
            .name("pillmon-upd-chk".into())
            .stack_size(UPDATER_WORKER_STACK_BYTES)
            .spawn(move || {
                let event = match fetch_latest_tag() {
                    Ok(Some(tag)) if is_newer(&tag, CURRENT_VERSION) => {
                        if let Ok(mut g) = latest_tag.lock() {
                            *g = Some(tag.clone());
                        }
                        UpdateEvent::Available { tag }
                    }
                    Ok(_) => {
                        if let Ok(mut g) = latest_tag.lock() {
                            *g = None;
                        }
                        UpdateEvent::UpToDate
                    }
                    Err(msg) => UpdateEvent::Error(msg),
                };

                if let Ok(mut g) = pending_event.lock() {
                    *g = Some(event);
                }
                in_flight.store(false, Ordering::Release);
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut c_void),
                        WM_APP_UPDATE_EVENT,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            });

        if spawned.is_err() {
            self.in_flight.store(false, Ordering::Release);
        }
    }

    pub fn download_and_apply(&self, hwnd: HWND, tag: String) {
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let hwnd_raw = hwnd.0 as isize;
        let in_flight = Arc::clone(&self.in_flight);
        let pending_event = Arc::clone(&self.pending_event);

        let spawned = thread::Builder::new()
            .name("pillmon-upd-run".into())
            .stack_size(UPDATER_WORKER_STACK_BYTES)
            .spawn(move || {
                let event = match apply_update(&tag) {
                    Ok(()) => UpdateEvent::ReadyToExit,
                    Err(msg) => UpdateEvent::Error(msg),
                };
                if let Ok(mut g) = pending_event.lock() {
                    *g = Some(event);
                }
                in_flight.store(false, Ordering::Release);
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut c_void),
                        WM_APP_UPDATE_EVENT,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            });

        if spawned.is_err() {
            self.in_flight.store(false, Ordering::Release);
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

fn path_to_wide_null(path: &std::path::Path) -> Vec<u16> {
    let mut v: Vec<u16> = path.as_os_str().encode_wide().collect();
    v.push(0);
    v
}

pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let mut parts = stripped.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

pub fn extract_tag_from_location(location: &str) -> Option<String> {
    let marker = "/releases/tag/";
    let idx = location.find(marker)?;
    let rest = &location[idx + marker.len()..];
    let tag = rest
        .split(['?', '#', '/'])
        .next()
        .map(str::trim)
        .filter(|t| !t.is_empty())?;
    parse_semver(tag)?;
    Some(tag.to_string())
}

pub fn find_sha256_in_sums(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut iter = line.split_whitespace();
        let Some(hash) = iter.next() else {
            continue;
        };
        let Some(name) = iter.next() else {
            continue;
        };
        if name.eq_ignore_ascii_case(filename)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn parse_https_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.trim().strip_prefix("https://")?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return None;
    }
    let (host, port) = match authority.rfind(':') {
        Some(idx) => {
            let p = authority[idx + 1..].parse::<u16>().ok()?;
            (&authority[..idx], p)
        }
        None => (authority, 443),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port, path.to_string()))
}

struct WinHttpApi {
    _lib: OwnedLibrary,
    open: FnWinHttpOpen,
    connect: FnWinHttpConnect,
    open_request: FnWinHttpOpenRequest,
    set_option: FnWinHttpSetOption,
    send_request: FnWinHttpSendRequest,
    receive_response: FnWinHttpReceiveResponse,
    query_headers: FnWinHttpQueryHeaders,
    query_data_available: FnWinHttpQueryDataAvailable,
    read_data: FnWinHttpReadData,
    close_handle: FnWinHttpCloseHandle,
}

impl WinHttpApi {
    fn load() -> Result<Self, String> {
        unsafe {
            let hmod = LoadLibraryW(w!("winhttp.dll"))
                .map_err(|_| "Không thể tải winhttp.dll".to_string())?;
            let lib = OwnedLibrary(hmod);

            macro_rules! proc_fn {
                ($name:literal, $ty:ty) => {{
                    let p = GetProcAddress(hmod, s!($name))
                        .ok_or_else(|| format!("Thiếu hàm {} trong winhttp.dll", $name))?;
                    transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
                }};
            }

            Ok(Self {
                open: proc_fn!("WinHttpOpen", FnWinHttpOpen),
                connect: proc_fn!("WinHttpConnect", FnWinHttpConnect),
                open_request: proc_fn!("WinHttpOpenRequest", FnWinHttpOpenRequest),
                set_option: proc_fn!("WinHttpSetOption", FnWinHttpSetOption),
                send_request: proc_fn!("WinHttpSendRequest", FnWinHttpSendRequest),
                receive_response: proc_fn!("WinHttpReceiveResponse", FnWinHttpReceiveResponse),
                query_headers: proc_fn!("WinHttpQueryHeaders", FnWinHttpQueryHeaders),
                query_data_available: proc_fn!(
                    "WinHttpQueryDataAvailable",
                    FnWinHttpQueryDataAvailable
                ),
                read_data: proc_fn!("WinHttpReadData", FnWinHttpReadData),
                close_handle: proc_fn!("WinHttpCloseHandle", FnWinHttpCloseHandle),
                _lib: lib,
            })
        }
    }

    fn query_status_code(&self, req: HInternet) -> Result<u32, String> {
        let mut status: u32 = 0;
        let mut size = size_of::<u32>() as u32;
        let ok = unsafe {
            (self.query_headers)(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                (&mut status as *mut u32).cast::<c_void>(),
                &mut size,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err("Không đọc được mã trạng thái HTTP".to_string());
        }
        Ok(status)
    }

    fn query_location(&self, req: HInternet) -> Result<String, String> {
        let mut buf_bytes: u32 = 0;
        unsafe {
            let _ = (self.query_headers)(
                req,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                null_mut(),
                &mut buf_bytes,
                null_mut(),
            );
        }
        if buf_bytes == 0 || buf_bytes > 8192 {
            return Err("Header Location rỗng hoặc không hợp lệ".to_string());
        }
        let mut buf = vec![0u16; (buf_bytes as usize).div_ceil(2)];
        let ok = unsafe {
            (self.query_headers)(
                req,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                buf.as_mut_ptr().cast::<c_void>(),
                &mut buf_bytes,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err("Không đọc được header Location".to_string());
        }
        let chars = (buf_bytes as usize / 2).min(buf.len());
        let slice = &buf[..chars];
        let trimmed = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Ok(String::from_utf16_lossy(&slice[..trimmed]))
    }
}

fn fetch_latest_tag() -> Result<Option<String>, String> {
    let api = WinHttpApi::load()?;
    let ua = to_wide_null("pillmon-updater/0.2");
    let host = to_wide_null(REPO_HOST);
    let path = to_wide_null(LATEST_PATH);

    unsafe {
        let h_session = (api.open)(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err("Không khởi tạo được WinHTTP session".to_string());
        }
        let session = WinHttpHandle {
            handle: h_session,
            close_fn: api.close_handle,
        };

        let h_connect = (api.connect)(session.handle, PCWSTR(host.as_ptr()), 443, 0);
        if h_connect.is_null() {
            return Err("Không kết nối được tới github.com".to_string());
        }
        let connect = WinHttpHandle {
            handle: h_connect,
            close_fn: api.close_handle,
        };

        let h_req = (api.open_request)(
            connect.handle,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            return Err("Không tạo được yêu cầu HTTP".to_string());
        }
        let req = WinHttpHandle {
            handle: h_req,
            close_fn: api.close_handle,
        };

        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        let _ = (api.set_option)(
            req.handle,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&policy as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );

        if (api.send_request)(req.handle, PCWSTR::null(), 0, null(), 0, 0, 0) == 0 {
            return Err("Không gửi được yêu cầu kiểm tra cập nhật".to_string());
        }
        if (api.receive_response)(req.handle, null_mut()) == 0 {
            return Err("Không nhận được phản hồi từ GitHub".to_string());
        }

        let status = api.query_status_code(req.handle)?;
        if status == 404 {
            return Ok(None);
        }
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = api.query_location(req.handle)?;
            return Ok(extract_tag_from_location(&loc));
        }
        if status == 200 {
            return Ok(None);
        }
        Err(format!("GitHub trả về mã HTTP {status}"))
    }
}

fn http_get_bytes(initial_url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let api = WinHttpApi::load()?;
    let ua = to_wide_null("pillmon-updater/0.2");

    unsafe {
        let h_session = (api.open)(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err("Không khởi tạo được WinHTTP session".to_string());
        }
        let session = WinHttpHandle {
            handle: h_session,
            close_fn: api.close_handle,
        };

        let mut url = initial_url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let (host_str, port, path_str) = parse_https_url(&url)
                .ok_or_else(|| "URL tải về không hợp lệ (chỉ hỗ trợ HTTPS)".to_string())?;
            let host = to_wide_null(&host_str);
            let path = to_wide_null(&path_str);

            let h_connect = (api.connect)(session.handle, PCWSTR(host.as_ptr()), port, 0);
            if h_connect.is_null() {
                return Err(format!("Không kết nối được tới {host_str}"));
            }
            let connect = WinHttpHandle {
                handle: h_connect,
                close_fn: api.close_handle,
            };

            let h_req = (api.open_request)(
                connect.handle,
                w!("GET"),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                null(),
                WINHTTP_FLAG_SECURE,
            );
            if h_req.is_null() {
                return Err("Không tạo được yêu cầu tải file".to_string());
            }
            let req = WinHttpHandle {
                handle: h_req,
                close_fn: api.close_handle,
            };

            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            let _ = (api.set_option)(
                req.handle,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&policy as *const u32).cast::<c_void>(),
                size_of::<u32>() as u32,
            );

            if (api.send_request)(req.handle, PCWSTR::null(), 0, null(), 0, 0, 0) == 0 {
                return Err("Không gửi được yêu cầu tải file".to_string());
            }
            if (api.receive_response)(req.handle, null_mut()) == 0 {
                return Err("Không nhận được phản hồi tải file".to_string());
            }

            let status = api.query_status_code(req.handle)?;
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                url = api.query_location(req.handle)?;
                continue;
            }
            if status != 200 {
                return Err(format!("Tải file thất bại (HTTP {status})"));
            }

            let mut out = Vec::new();
            loop {
                let mut avail: u32 = 0;
                if (api.query_data_available)(req.handle, &mut avail) == 0 {
                    return Err("Lỗi khi đọc dữ liệu tải về".to_string());
                }
                if avail == 0 {
                    break;
                }
                if out.len().saturating_add(avail as usize) > max_bytes {
                    return Err("File tải về vượt quá giới hạn dung lượng an toàn".to_string());
                }
                let start = out.len();
                out.resize(start + avail as usize, 0);
                let mut read: u32 = 0;
                if (api.read_data)(
                    req.handle,
                    out[start..].as_mut_ptr().cast::<c_void>(),
                    avail,
                    &mut read,
                ) == 0
                {
                    return Err("Lỗi đọc stream dữ liệu".to_string());
                }
                out.truncate(start + read as usize);
                if read == 0 {
                    break;
                }
            }
            return Ok(out);
        }
        Err("Quá nhiều lần chuyển hướng HTTP".to_string())
    }
}

pub fn sha256_hex(data: &[u8]) -> Result<String, String> {
    unsafe {
        let hmod =
            LoadLibraryW(w!("bcrypt.dll")).map_err(|_| "Không thể tải bcrypt.dll".to_string())?;
        let _lib = OwnedLibrary(hmod);

        macro_rules! proc_fn {
            ($name:literal, $ty:ty) => {{
                let p = GetProcAddress(hmod, s!($name))
                    .ok_or_else(|| format!("Thiếu hàm {} trong bcrypt.dll", $name))?;
                transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
            }};
        }

        let open_alg = proc_fn!("BCryptOpenAlgorithmProvider", FnBCryptOpenAlgorithmProvider);
        let close_alg = proc_fn!(
            "BCryptCloseAlgorithmProvider",
            FnBCryptCloseAlgorithmProvider
        );
        let create_hash = proc_fn!("BCryptCreateHash", FnBCryptCreateHash);
        let hash_data = proc_fn!("BCryptHashData", FnBCryptHashData);
        let finish_hash = proc_fn!("BCryptFinishHash", FnBCryptFinishHash);
        let destroy_hash = proc_fn!("BCryptDestroyHash", FnBCryptDestroyHash);

        let mut alg_raw: BCryptHandle = null_mut();
        if open_alg(&mut alg_raw, w!("SHA256"), PCWSTR::null(), 0) < 0 {
            return Err("Không mở được SHA256 provider".to_string());
        }
        let alg = BCryptAlgHandle {
            handle: alg_raw,
            close_fn: close_alg,
        };

        let mut hash_raw: BCryptHandle = null_mut();
        if create_hash(alg.handle, &mut hash_raw, null_mut(), 0, null(), 0, 0) < 0 {
            return Err("Không tạo được SHA256 hash object".to_string());
        }
        let hash = BCryptHashHandle {
            handle: hash_raw,
            destroy_fn: destroy_hash,
        };

        let mut offset = 0usize;
        while offset < data.len() {
            let chunk = (data.len() - offset).min(u32::MAX as usize);
            if hash_data(
                hash.handle,
                data[offset..offset + chunk].as_ptr(),
                chunk as u32,
                0,
            ) < 0
            {
                return Err("Lỗi tính SHA256".to_string());
            }
            offset += chunk;
        }

        let mut digest = [0u8; 32];
        if finish_hash(hash.handle, digest.as_mut_ptr(), 32, 0) < 0 {
            return Err("Không hoàn tất được SHA256".to_string());
        }

        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(64);
        for b in digest {
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 0x0f) as usize] as char);
        }
        Ok(s)
    }
}

fn move_file_replace(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    unsafe {
        let kernel32 = GetModuleHandleW(w!("kernel32.dll"))
            .map_err(|_| "Không lấy được kernel32.dll".to_string())?;
        let p = GetProcAddress(kernel32, s!("MoveFileExW"))
            .ok_or_else(|| "Thiếu hàm MoveFileExW".to_string())?;
        let move_fn: FnMoveFileExW = transmute(p);
        let src = path_to_wide_null(from);
        let dst = path_to_wide_null(to);
        if move_fn(
            PCWSTR(src.as_ptr()),
            PCWSTR(dst.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        ) == 0
        {
            return Err("Không thể thay thế file thực thi".to_string());
        }
        Ok(())
    }
}

fn apply_update(tag: &str) -> Result<(), String> {
    parse_semver(tag).ok_or_else(|| format!("Tag phiên bản không hợp lệ: {tag}"))?;

    let sums_url = format!("{DOWNLOAD_PREFIX}{tag}/SHA256SUMS.txt");
    let sums_bytes = http_get_bytes(&sums_url, MAX_SUMS_BYTES)?;
    let sums_text = String::from_utf8(sums_bytes)
        .map_err(|_| "SHA256SUMS.txt không đúng định dạng UTF-8".to_string())?;

    let exe_path =
        std::env::current_exe().map_err(|_| "Không xác định được đường dẫn exe".to_string())?;
    let exe_dir = exe_path
        .parent()
        .map(PathBuf::from)
        .ok_or_else(|| "Không xác định được thư mục cài đặt".to_string())?;

    let is_installed = exe_dir.join("unins000.exe").exists();
    let asset_name = if is_installed {
        format!("pillmon-setup-{tag}-x86_64-windows.exe")
    } else {
        format!("pillmon-{tag}-x86_64-windows.exe")
    };

    let expected_hash = find_sha256_in_sums(&sums_text, &asset_name)
        .ok_or_else(|| format!("Không tìm thấy mã SHA-256 cho {asset_name}"))?;

    let asset_url = format!("{DOWNLOAD_PREFIX}{tag}/{asset_name}");
    let asset_bytes = http_get_bytes(&asset_url, MAX_BINARY_BYTES)?;
    let actual_hash = sha256_hex(&asset_bytes)?;
    if actual_hash != expected_hash {
        return Err("Xác thực SHA-256 thất bại — đã hủy cập nhật để đảm bảo an toàn.".to_string());
    }

    if is_installed {
        let setup_path = std::env::temp_dir().join(&asset_name);
        fs::write(&setup_path, &asset_bytes)
            .map_err(|_| "Không ghi được file cài đặt vào thư mục tạm".to_string())?;
        Command::new(&setup_path)
            .args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/CLOSEAPPLICATIONS",
                "/RESTARTAPPLICATIONS",
            ])
            .spawn()
            .map_err(|_| "Không khởi chạy được trình cài đặt cập nhật".to_string())?;
    } else {
        let new_path = exe_dir.join("pillmon.exe.new");
        let old_path = exe_dir.join("pillmon.exe.old");
        fs::write(&new_path, &asset_bytes)
            .map_err(|_| "Không ghi được file bản mới cạnh pillmon.exe".to_string())?;

        if let Err(e) = move_file_replace(&exe_path, &old_path) {
            let _ = fs::remove_file(&new_path);
            return Err(e);
        }
        if let Err(e) = move_file_replace(&new_path, &exe_path) {
            let _ = move_file_replace(&old_path, &exe_path);
            let _ = fs::remove_file(&new_path);
            return Err(e);
        }

        Command::new(&exe_path)
            .args(["--wait-pid", &std::process::id().to_string()])
            .spawn()
            .map_err(|_| "Đã thay file nhưng không khởi động lại được pillmon".to_string())?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver_tags() {
        assert_eq!(parse_semver("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("0.10.3"), Some((0, 10, 3)));
        assert_eq!(parse_semver("v1.2"), None);
        assert_eq!(parse_semver("not-a-ver"), None);
        assert!(is_newer("v0.2.0", "0.1.2"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
    }

    #[test]
    fn extracts_release_tag_from_redirect_location() {
        assert_eq!(
            extract_tag_from_location("https://github.com/Sura3607/Pillmon/releases/tag/v0.2.0"),
            Some("v0.2.0".to_string())
        );
        assert_eq!(
            extract_tag_from_location(
                "https://github.com/Sura3607/Pillmon/releases/tag/v1.3.4?foo=bar"
            ),
            Some("v1.3.4".to_string())
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/Sura3607/Pillmon/releases"),
            None
        );
    }

    #[test]
    fn finds_matching_sha256_in_sums_file() {
        let sample = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  pillmon-v0.2.0-x86_64-windows.exe\n\
                      BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB  pillmon-setup-v0.2.0-x86_64-windows.exe\n";
        assert_eq!(
            find_sha256_in_sums(sample, "pillmon-setup-v0.2.0-x86_64-windows.exe"),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string())
        );
        assert_eq!(find_sha256_in_sums(sample, "missing.exe"), None);
    }

    #[test]
    fn parses_https_url_and_rejects_http() {
        assert_eq!(
            parse_https_url("https://github.com/Sura3607/Pillmon/releases/latest"),
            Some((
                "github.com".to_string(),
                443,
                "/Sura3607/Pillmon/releases/latest".to_string()
            ))
        );
        assert_eq!(
            parse_https_url("http://github.com/Sura3607/Pillmon/releases/latest"),
            None
        );
    }

    #[test]
    fn bcrypt_sha256_matches_known_vector() {
        let hash = sha256_hex(b"hello world").expect("sha256 should succeed");
        assert_eq!(
            hash,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
    }
}
