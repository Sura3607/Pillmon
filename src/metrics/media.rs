use core::ffi::c_void;
use core::mem::{size_of, transmute};
use core::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::core::{s, w};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_VOLUME_DOWN, VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

type FnCoInitializeEx = unsafe extern "system" fn(*const c_void, u32) -> i32;
type FnCoUninitialize = unsafe extern "system" fn();
type FnCoFreeUnusedLibrariesEx = unsafe extern "system" fn(u32, u32);

static FN_CO_INIT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static FN_CO_UNINIT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
const MEDIA_WORKER_STACK_BYTES: usize = 256 * 1024;

/// Releases unused COM/WinRT DLLs and proxies ONLY if `ole32.dll` is already loaded.
pub fn free_unused_com_if_loaded() {
    unsafe {
        let Ok(ole32) = GetModuleHandleW(w!("ole32.dll")) else {
            return;
        };
        if let Some(p) = GetProcAddress(ole32, s!("CoFreeUnusedLibrariesEx")) {
            let free_fn: FnCoFreeUnusedLibrariesEx =
                transmute::<unsafe extern "system" fn() -> isize, FnCoFreeUnusedLibrariesEx>(p);
            free_fn(0, 0);
        }
    }
}

fn ole32_fns() -> Option<(FnCoInitializeEx, FnCoUninitialize)> {
    let mut pi = FN_CO_INIT.load(Ordering::Acquire);
    let mut pu = FN_CO_UNINIT.load(Ordering::Acquire);
    if pi.is_null() || pu.is_null() {
        unsafe {
            let hmod = LoadLibraryW(w!("ole32.dll")).ok()?;
            let p_init = GetProcAddress(hmod, s!("CoInitializeEx"))?;
            let p_uninit = GetProcAddress(hmod, s!("CoUninitialize"))?;
            pi = p_init as *mut c_void;
            pu = p_uninit as *mut c_void;
            FN_CO_INIT.store(pi, Ordering::Release);
            FN_CO_UNINIT.store(pu, Ordering::Release);
        }
    }
    unsafe {
        Some((
            transmute::<*mut c_void, FnCoInitializeEx>(pi),
            transmute::<*mut c_void, FnCoUninitialize>(pu),
        ))
    }
}

pub const WM_APP_MEDIA_UPDATED: u32 = 0x8000 + 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaSnapshot {
    pub title: [u16; 96],
    pub title_len: u8,
    pub artist: [u16; 96],
    pub artist_len: u8,
    pub app: [u16; 32],
    pub app_len: u8,
    pub is_playing: bool,
    pub has_session: bool,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            title: [0; 96],
            title_len: 0,
            artist: [0; 96],
            artist_len: 0,
            app: [0; 32],
            app_len: 0,
            is_playing: false,
            has_session: false,
        }
    }
}

impl MediaSnapshot {
    #[inline]
    pub fn title_slice(&self) -> &[u16] {
        &self.title[..self.title_len as usize]
    }

    #[inline]
    pub fn artist_slice(&self) -> &[u16] {
        &self.artist[..self.artist_len as usize]
    }

    #[inline]
    pub fn app_slice(&self) -> &[u16] {
        &self.app[..self.app_len as usize]
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum MediaAction {
    Prev,
    TogglePlayPause,
    Next,
    VolDown,
    VolUp,
}

struct ComGuard(bool);

impl ComGuard {
    fn new_mta() -> Self {
        let Some((co_init, _)) = ole32_fns() else {
            return Self(false);
        };
        let hr = unsafe { co_init(null_mut(), COINIT_MULTITHREADED.0 as u32) };
        Self(hr >= 0)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            if let Some((_, co_uninit)) = ole32_fns() {
                unsafe {
                    co_uninit();
                }
            }
        }
    }
}

fn copy_str_u16<const N: usize>(s: &str, out: &mut [u16; N]) -> u8 {
    let mut len = 0usize;
    for cu in s.encode_utf16() {
        if len >= N {
            break;
        }
        out[len] = cu;
        len += 1;
    }
    len as u8
}

/// Cleans Windows AUMID / executable identifiers into crisp short display names.
pub fn clean_app_id(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "";
    }
    // Store apps look like "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"
    let after_bang = trimmed.rsplit_once('!').map(|(_, r)| r).unwrap_or(trimmed);
    let base = after_bang
        .rsplit_once(['\\', '/'])
        .map(|(_, r)| r)
        .unwrap_or(after_bang);
    let no_exe = if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".exe") {
        &base[..base.len() - 4]
    } else {
        base
    };
    if no_exe.eq_ignore_ascii_case("msedge") {
        "Edge"
    } else if no_exe.eq_ignore_ascii_case("chrome") {
        "Chrome"
    } else if no_exe.eq_ignore_ascii_case("spotify") {
        "Spotify"
    } else if no_exe.eq_ignore_ascii_case("firefox") {
        "Firefox"
    } else if no_exe.eq_ignore_ascii_case("brave") {
        "Brave"
    } else {
        no_exe
    }
}

fn send_media_key_fallback(vk: VIRTUAL_KEY) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

fn query_smtc_snapshot() -> MediaSnapshot {
    let mut snap = MediaSnapshot::default();
    let Ok(mgr_op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return snap;
    };
    let Ok(mgr) = mgr_op.get() else {
        return snap;
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return snap;
    };
    snap.has_session = true;

    if let Ok(info) = session.GetPlaybackInfo() {
        if let Ok(status) = info.PlaybackStatus() {
            snap.is_playing =
                status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        }
    }

    if let Ok(aumid) = session.SourceAppUserModelId() {
        let raw = aumid.to_string_lossy();
        let clean = clean_app_id(&raw);
        snap.app_len = copy_str_u16(clean, &mut snap.app);
    }

    if let Ok(props_op) = session.TryGetMediaPropertiesAsync() {
        if let Ok(props) = props_op.get() {
            if let Ok(t) = props.Title() {
                snap.title_len = copy_str_u16(&t.to_string_lossy(), &mut snap.title);
            }
            if let Ok(a) = props.Artist() {
                snap.artist_len = copy_str_u16(&a.to_string_lossy(), &mut snap.artist);
            }
        }
    }

    snap
}

fn execute_smtc_action(action: MediaAction) -> bool {
    let Ok(mgr_op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = mgr_op.get() else {
        return false;
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    let op = match action {
        MediaAction::Prev => session.TrySkipPreviousAsync(),
        MediaAction::TogglePlayPause => session.TryTogglePlayPauseAsync(),
        MediaAction::Next => session.TrySkipNextAsync(),
        MediaAction::VolDown | MediaAction::VolUp => return false,
    };
    match op {
        Ok(o) => o.get().unwrap_or(false),
        Err(_) => false,
    }
}

/// Non-blocking bridge to Windows SMTC (runs async WinRT queries on short-lived MTA threads).
#[derive(Clone)]
pub struct MediaBridge {
    latest: Arc<Mutex<MediaSnapshot>>,
    in_flight: Arc<AtomicBool>,
    action_in_flight: Arc<AtomicBool>,
}

impl MediaBridge {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(MediaSnapshot::default())),
            in_flight: Arc::new(AtomicBool::new(false)),
            action_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.latest.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn clear_cached(&self) {
        if let Ok(mut g) = self.latest.lock() {
            *g = MediaSnapshot::default();
        }
    }

    pub fn request_refresh(&self, hwnd: HWND) {
        if self.in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        let hwnd_raw = hwnd.0 as usize;
        let latest = Arc::clone(&self.latest);
        let in_flight = Arc::clone(&self.in_flight);

        let spawned = thread::Builder::new()
            .stack_size(MEDIA_WORKER_STACK_BYTES)
            .spawn(move || {
                let _com = ComGuard::new_mta();
                let snap = query_smtc_snapshot();
                if let Ok(mut g) = latest.lock() {
                    *g = snap;
                }
                in_flight.store(false, Ordering::Release);
                unsafe {
                    let target = HWND(hwnd_raw as *mut c_void);
                    let _ = PostMessageW(target, WM_APP_MEDIA_UPDATED, WPARAM(0), LPARAM(0));
                }
            });
        if spawned.is_err() {
            self.in_flight.store(false, Ordering::Release);
        }
    }

    pub fn trigger_action(&self, hwnd: HWND, action: MediaAction) {
        match action {
            MediaAction::VolDown => {
                send_media_key_fallback(VK_VOLUME_DOWN);
                return;
            }
            MediaAction::VolUp => {
                send_media_key_fallback(VK_VOLUME_UP);
                return;
            }
            _ => {}
        }

        if self.action_in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        let hwnd_raw = hwnd.0 as usize;
        let latest = Arc::clone(&self.latest);
        let in_flight = Arc::clone(&self.in_flight);
        let action_in_flight = Arc::clone(&self.action_in_flight);

        let spawned = thread::Builder::new()
            .stack_size(MEDIA_WORKER_STACK_BYTES)
            .spawn(move || {
                let _com = ComGuard::new_mta();
                if !execute_smtc_action(action) {
                    let vk = match action {
                        MediaAction::Prev => VK_MEDIA_PREV_TRACK,
                        MediaAction::TogglePlayPause => VK_MEDIA_PLAY_PAUSE,
                        MediaAction::Next => VK_MEDIA_NEXT_TRACK,
                        MediaAction::VolDown => VK_VOLUME_DOWN,
                        MediaAction::VolUp => VK_VOLUME_UP,
                    };
                    send_media_key_fallback(vk);
                }
                thread::sleep(Duration::from_millis(140));
                let snap = query_smtc_snapshot();
                if let Ok(mut g) = latest.lock() {
                    *g = snap;
                }
                in_flight.store(false, Ordering::Release);
                action_in_flight.store(false, Ordering::Release);
                unsafe {
                    let target = HWND(hwnd_raw as *mut c_void);
                    let _ = PostMessageW(target, WM_APP_MEDIA_UPDATED, WPARAM(0), LPARAM(0));
                }
            });
        if spawned.is_err() {
            self.action_in_flight.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_app_id_strips_aumid_and_exe() {
        assert_eq!(
            clean_app_id("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            "Spotify"
        );
        assert_eq!(clean_app_id("Spotify.exe"), "Spotify");
        assert_eq!(clean_app_id("chrome.exe"), "Chrome");
        assert_eq!(clean_app_id("C:\\Program Files\\msedge.exe"), "Edge");
        assert_eq!(clean_app_id("vlc.exe"), "vlc");
        assert_eq!(clean_app_id("   "), "");
    }
}
