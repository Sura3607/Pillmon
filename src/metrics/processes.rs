use core::ffi::c_void;
use core::mem::{size_of, transmute};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use windows::core::{s, w};
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::ProcessStatus::{PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GetSystemTimeAsFileTime, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
};

use crate::ui::win32_raii::OwnedHandle;

pub const MAX_APP_NAME_U16: usize = 48;

const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const INITIAL_SYSINFO_BUF_LEN: usize = 512 * 1024;
const MAX_SYSINFO_HINT_LEN: usize = 8 * 1024 * 1024;
const MAX_SYSINFO_RETRIES: usize = 8;
static LAST_SYSINFO_LEN: AtomicUsize = AtomicUsize::new(INITIAL_SYSINFO_BUF_LEN);

type FnK32GetProcessMemoryInfo =
    unsafe extern "system" fn(HANDLE, *mut PROCESS_MEMORY_COUNTERS, u32) -> i32;

static FN_K32_GET_PM_INFO: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn resolve_k32_get_process_memory_info() -> Option<FnK32GetProcessMemoryInfo> {
    let mut ptr = FN_K32_GET_PM_INFO.load(Ordering::Acquire);
    if ptr.is_null() {
        unsafe {
            let hmod = GetModuleHandleW(w!("kernel32.dll")).ok()?;
            let p = GetProcAddress(hmod, s!("K32GetProcessMemoryInfo"))?;
            ptr = p as *mut c_void;
            FN_K32_GET_PM_INFO.store(ptr, Ordering::Release);
        }
    }
    unsafe { Some(transmute::<*mut c_void, FnK32GetProcessMemoryInfo>(ptr)) }
}

/// Reads the current process Private Working Set via `kernel32.dll!K32GetProcessMemoryInfo`
/// (zero `psapi.dll` import).
pub fn self_private_working_set_bytes() -> Option<u64> {
    let get_pm_info = resolve_k32_get_process_memory_info()?;
    let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        get_pm_info(
            GetCurrentProcess(),
            (&mut ex2 as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        )
    };
    if ok != 0 {
        Some(ex2.PrivateWorkingSetSize as u64)
    } else {
        None
    }
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[repr(C)]
struct SystemProcessInfo {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::offset_of!(SystemProcessInfo, working_set_private_size) == 0x08);
    assert!(core::mem::offset_of!(SystemProcessInfo, user_time) == 0x28);
    assert!(core::mem::offset_of!(SystemProcessInfo, kernel_time) == 0x30);
    assert!(core::mem::offset_of!(SystemProcessInfo, image_name) == 0x38);
    assert!(core::mem::offset_of!(SystemProcessInfo, unique_process_id) == 0x50);
};

type FnNtQuerySystemInformation = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

fn resolve_nt_query_system_information() -> Option<FnNtQuerySystemInformation> {
    static CACHED: AtomicUsize = AtomicUsize::new(0);
    let cached = CACHED.load(Ordering::Relaxed);
    if cached != 0 {
        return if cached == 1 {
            None
        } else {
            Some(unsafe { transmute::<usize, FnNtQuerySystemInformation>(cached) })
        };
    }
    let resolved = unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            CACHED.store(1, Ordering::Relaxed);
            return None;
        };
        GetProcAddress(ntdll, s!("NtQuerySystemInformation")).map(|p| {
            transmute::<unsafe extern "system" fn() -> isize, FnNtQuerySystemInformation>(p)
        })
    };
    match resolved {
        Some(f) => {
            CACHED.store(f as usize, Ordering::Relaxed);
            Some(f)
        }
        None => {
            CACHED.store(1, Ordering::Relaxed);
            None
        }
    }
}

/// Calls `NtQuerySystemInformation(SystemProcessInformation)` once into `buf` and invokes `f`
/// for each entry with `(pid, private_ws_bytes, cpu_time_100ns, clean_exe_name)`.
pub(crate) fn for_each_process_info<F>(buf: &mut Vec<u8>, mut f: F) -> bool
where
    F: FnMut(u32, u64, u64, &[u16]),
{
    let Some(nt_query) = resolve_nt_query_system_information() else {
        return false;
    };

    let hint = LAST_SYSINFO_LEN.load(Ordering::Relaxed);
    if buf.len() < hint {
        buf.resize(hint, 0);
    }

    let mut return_len: u32 = 0;
    let mut ok = false;
    for _ in 0..MAX_SYSINFO_RETRIES {
        let status = unsafe {
            nt_query(
                SYSTEM_PROCESS_INFORMATION,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut return_len,
            )
        };
        if status == 0 {
            let next_hint = (return_len as usize)
                .saturating_add(32 * 1024)
                .clamp(INITIAL_SYSINFO_BUF_LEN, MAX_SYSINFO_HINT_LEN);
            LAST_SYSINFO_LEN.store(next_hint, Ordering::Relaxed);
            ok = true;
            break;
        }
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let needed = (return_len as usize)
                .saturating_add(64 * 1024)
                .max(buf.len().saturating_mul(2));
            buf.resize(needed, 0);
        } else {
            return false;
        }
    }
    if !ok {
        return false;
    }

    let buf_start = buf.as_ptr() as usize;
    let buf_end = buf_start + buf.len();
    let mut offset = 0usize;
    let min_hdr = size_of::<SystemProcessInfo>();

    loop {
        if offset.saturating_add(min_hdr) > buf.len() {
            break;
        }
        // SAFETY: offset is bounds-checked for `SystemProcessInfo` within `buf`.
        let info = unsafe { &*(buf.as_ptr().add(offset).cast::<SystemProcessInfo>()) };
        let pid = info.unique_process_id as u32;
        if pid != 0 {
            let private_ws = info.working_set_private_size.max(0) as u64;
            let cpu_100ns =
                (info.kernel_time.max(0) as u64).saturating_add(info.user_time.max(0) as u64);
            let raw_name = if !info.image_name.buffer.is_null() && info.image_name.length >= 2 {
                let p = info.image_name.buffer as usize;
                let byte_len = (info.image_name.length as usize) & !1;
                if p >= buf_start && p.saturating_add(byte_len) <= buf_end && (p & 1) == 0 {
                    unsafe { core::slice::from_raw_parts(info.image_name.buffer, byte_len / 2) }
                } else {
                    &[]
                }
            } else {
                &[]
            };
            let clean = clean_exe_slice(raw_name);
            f(pid, private_ws, cpu_100ns, clean);
        }

        if info.next_entry_offset == 0 {
            break;
        }
        offset = offset.saturating_add(info.next_entry_offset as usize);
    }

    true
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppRamEntry {
    pub name_u16: [u16; MAX_APP_NAME_U16],
    pub name_len: u8,
    pub bytes: u64,
    pub proc_count: u16,
}

impl AppRamEntry {
    #[inline]
    pub fn name_slice(&self) -> &[u16] {
        &self.name_u16[..self.name_len as usize]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppCpuEntry {
    pub name_u16: [u16; MAX_APP_NAME_U16],
    pub name_len: u8,
    /// CPU usage in tenths of a percent (e.g. 184 => 18.4%).
    pub cpu_pct_x10: u16,
    pub proc_count: u16,
}

impl AppCpuEntry {
    #[inline]
    pub fn name_slice(&self) -> &[u16] {
        &self.name_u16[..self.name_len as usize]
    }
}

struct RawGroup {
    hash: u32,
    name_u16: [u16; MAX_APP_NAME_U16],
    name_len: u8,
    metric: u64,
    proc_count: u16,
}

const EMPTY_SLOT: u32 = u32::MAX;

/// Tiny open-addressed power-of-2 hash table for O(1) amortized app-name grouping.
struct GroupTable {
    groups: Vec<RawGroup>,
    slots: Vec<u32>,
}

impl GroupTable {
    fn with_capacity(cap: usize) -> Self {
        let slot_cap = if cap == 0 {
            0
        } else {
            (cap * 2).max(16).next_power_of_two()
        };
        Self {
            groups: Vec::with_capacity(cap),
            slots: vec![EMPTY_SLOT; slot_cap],
        }
    }

    fn grow_slots(&mut self) {
        let new_cap = (self.slots.len().max(16) * 2).next_power_of_two();
        self.slots.clear();
        self.slots.resize(new_cap, EMPTY_SLOT);
        let mask = new_cap - 1;
        for (idx, g) in self.groups.iter().enumerate() {
            let mut pos = (g.hash as usize) & mask;
            while self.slots[pos] != EMPTY_SLOT {
                pos = (pos + 1) & mask;
            }
            self.slots[pos] = idx as u32;
        }
    }

    #[inline]
    fn add(&mut self, slice: &[u16], metric: u64) {
        if slice.is_empty() || metric == 0 {
            return;
        }
        if self.slots.is_empty() || (self.groups.len() + 1) * 2 >= self.slots.len() {
            self.grow_slots();
        }
        let hash = hash_ascii_ignore_case_u16(slice);
        let mask = self.slots.len() - 1;
        let mut pos = (hash as usize) & mask;
        loop {
            let slot = self.slots[pos];
            if slot == EMPTY_SLOT {
                let idx = self.groups.len() as u32;
                let mut name_u16 = [0u16; MAX_APP_NAME_U16];
                name_u16[..slice.len()].copy_from_slice(slice);
                self.groups.push(RawGroup {
                    hash,
                    name_u16,
                    name_len: slice.len() as u8,
                    metric,
                    proc_count: 1,
                });
                self.slots[pos] = idx;
                return;
            }
            let g = &mut self.groups[slot as usize];
            if g.hash == hash && eq_ascii_ignore_case_u16(&g.name_u16[..g.name_len as usize], slice)
            {
                g.metric = g.metric.saturating_add(metric);
                g.proc_count = g.proc_count.saturating_add(1);
                return;
            }
            pos = (pos + 1) & mask;
        }
    }
}

#[inline]
fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

#[inline]
fn now_100ns() -> u64 {
    ft_to_u64(unsafe { GetSystemTimeAsFileTime() })
}

#[inline]
pub fn ascii_lower_u16(c: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) {
        c + 32
    } else {
        c
    }
}

#[inline]
fn hash_ascii_ignore_case_u16(slice: &[u16]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &c in slice {
        h ^= ascii_lower_u16(c) as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[inline]
pub fn eq_ascii_ignore_case_u16(a: &[u16], b: &[u16]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        if ascii_lower_u16(a[i]) != ascii_lower_u16(b[i]) {
            return false;
        }
    }
    true
}

pub fn clean_exe_slice(sz_exe: &[u16]) -> &[u16] {
    let mut end = sz_exe.iter().position(|&c| c == 0).unwrap_or(sz_exe.len());
    const EXE_SUFFIX: [u16; 4] = [b'.' as u16, b'e' as u16, b'x' as u16, b'e' as u16];
    if end > 4 && eq_ascii_ignore_case_u16(&sz_exe[end - 4..end], &EXE_SUFFIX) {
        end -= 4;
    }
    let clamped = end.min(MAX_APP_NAME_U16);
    &sz_exe[..clamped]
}

/// On-demand process scanner. Must ONLY be called when expanded.
/// Uses single-syscall `NtQuerySystemInformation` and zero `String` heap allocations.
pub fn collect_top_ram_apps(limit: usize, out: &mut Vec<AppRamEntry>) {
    out.clear();
    if limit == 0 {
        return;
    }

    let mut sys_buf = Vec::new();
    let mut table = GroupTable::with_capacity(64);
    if !for_each_process_info(&mut sys_buf, |_pid, private_ws, _cpu_100ns, clean| {
        if private_ws > 0 {
            table.add(clean, private_ws);
        }
    }) {
        return;
    }
    drop(sys_buf);

    let mut groups = table.groups;
    groups.sort_unstable_by_key(|a| core::cmp::Reverse(a.metric));
    for g in groups.into_iter().take(limit) {
        out.push(AppRamEntry {
            name_u16: g.name_u16,
            name_len: g.name_len,
            bytes: g.metric,
            proc_count: g.proc_count,
        });
    }
}

/// On-demand per-app CPU tracker. Holds zero heap memory when collapsed via `reset()`.
pub struct CpuProcessTracker {
    prev_times: Vec<(u32, u64)>,
    sys_buf: Vec<u8>,
    prev_wall_100ns: u64,
    num_cpus: u64,
}

impl CpuProcessTracker {
    pub fn new() -> Self {
        let mut sys = SYSTEM_INFO::default();
        unsafe {
            GetSystemInfo(&mut sys);
        }
        Self {
            prev_times: Vec::new(),
            sys_buf: Vec::new(),
            prev_wall_100ns: 0,
            num_cpus: (sys.dwNumberOfProcessors as u64).max(1),
        }
    }

    pub fn reset(&mut self) {
        self.prev_times = Vec::new();
        self.sys_buf = Vec::new();
        self.prev_wall_100ns = 0;
    }

    #[cfg(test)]
    pub fn prev_capacity(&self) -> usize {
        self.prev_times.capacity()
    }

    /// Returns `true` when `out` contains a valid delta sample, `false` for baseline sample.
    pub fn sample_top_cpu(&mut self, limit: usize, out: &mut Vec<AppCpuEntry>) -> bool {
        out.clear();
        if limit == 0 {
            return false;
        }

        let now = now_100ns();
        let has_baseline = self.prev_wall_100ns > 0 && now > self.prev_wall_100ns;
        let wall_denom = if has_baseline {
            (now - self.prev_wall_100ns).saturating_mul(self.num_cpus)
        } else {
            0
        };

        let mut curr_times: Vec<(u32, u64)> = Vec::with_capacity(self.prev_times.len().max(64));
        let mut table = GroupTable::with_capacity(if has_baseline { 48 } else { 0 });

        let prev_times = &self.prev_times;
        let ok = for_each_process_info(&mut self.sys_buf, |pid, _private_ws, cpu_100ns, clean| {
            curr_times.push((pid, cpu_100ns));
            if has_baseline && wall_denom > 0 {
                if let Ok(idx) = prev_times.binary_search_by_key(&pid, |p| p.0) {
                    let delta = cpu_100ns.saturating_sub(prev_times[idx].1);
                    if delta > 0 {
                        table.add(clean, delta);
                    }
                }
            }
        });
        if !ok {
            return false;
        }

        curr_times.sort_unstable_by_key(|p| p.0);
        self.prev_times = curr_times;
        self.prev_wall_100ns = now;

        if !has_baseline || wall_denom == 0 {
            return false;
        }

        let mut groups = table.groups;
        groups.sort_unstable_by_key(|a| core::cmp::Reverse(a.metric));
        for g in groups.into_iter().take(limit) {
            // Convert delta ticks into tenths of a percent (0..=1000).
            let x10 = ((g.metric.saturating_mul(1000) + wall_denom / 2) / wall_denom).min(1000);
            out.push(AppCpuEntry {
                name_u16: g.name_u16,
                name_len: g.name_len,
                cpu_pct_x10: x10 as u16,
                proc_count: g.proc_count,
            });
        }
        true
    }
}

/// Safely terminates a single PID (refuses PID 0 and current process).
pub fn terminate_pid(pid: u32) -> bool {
    let self_pid = unsafe { GetCurrentProcessId() };
    if pid == 0 || pid == 4 || pid == self_pid {
        return false;
    }
    let handle = match unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
        Ok(h) => OwnedHandle(h),
        Err(_) => return false,
    };
    unsafe { TerminateProcess(handle.0, 1).is_ok() }
}

/// Safely terminates all processes matching the given cleaned app name (case-insensitive).
pub fn terminate_app_by_name_u16(target_name: &[u16]) -> usize {
    if target_name.is_empty() {
        return 0;
    }
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut sys_buf = Vec::new();
    let mut killed = 0usize;
    let _ = for_each_process_info(&mut sys_buf, |pid, _ws, _cpu, clean| {
        if pid != 0
            && pid != 4
            && pid != self_pid
            && eq_ascii_ignore_case_u16(clean, target_name)
            && terminate_pid(pid)
        {
            killed += 1;
        }
    });
    killed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_private_working_set_returns_positive_bytes() {
        let ws = self_private_working_set_bytes().expect("K32GetProcessMemoryInfo EX2 failed");
        assert!(ws > 0, "expected positive private working set, got {ws}");
    }

    #[test]
    fn nt_query_private_ws_matches_get_process_memory_info() {
        let self_pid = unsafe { GetCurrentProcessId() };
        let mut sys_buf = Vec::new();
        let mut nt_private_ws: Option<u64> = None;

        let ok = for_each_process_info(&mut sys_buf, |pid, private_ws, _cpu, _clean| {
            if pid == self_pid {
                nt_private_ws = Some(private_ws);
            }
        });
        assert!(ok, "NtQuerySystemInformation failed");
        let nt_ws = nt_private_ws.expect("current PID missing from NtQuerySystemInformation");

        let api_ws = self_private_working_set_bytes().expect("K32GetProcessMemoryInfo EX2 failed");

        let diff = nt_ws.abs_diff(api_ws);
        let tol = (api_ws / 10).max(512 * 1024); // within 10% or 512 KB
        assert!(
            diff <= tol,
            "WorkingSetPrivateSize mismatch: nt={nt_ws}, ex2={api_ws}, diff={diff}, tol={tol}"
        );
    }
}
