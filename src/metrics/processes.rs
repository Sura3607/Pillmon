use core::mem::size_of;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GetSystemTimeAsFileTime, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

use crate::ui::win32_raii::OwnedHandle;

pub const MAX_APP_NAME_U16: usize = 48;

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

#[inline]
fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

#[inline]
fn now_100ns() -> u64 {
    ft_to_u64(unsafe { GetSystemTimeAsFileTime() })
}

fn read_process_private_ws(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let handle = OwnedHandle(handle);

    let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let ok_ex2 = unsafe {
        GetProcessMemoryInfo(
            handle.0,
            (&mut ex2 as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        )
    };
    if ok_ex2.is_ok() {
        return Some(ex2.PrivateWorkingSetSize as u64);
    }

    let mut basic = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let ok_basic = unsafe {
        GetProcessMemoryInfo(
            handle.0,
            &mut basic,
            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    if ok_basic.is_ok() {
        return Some(basic.WorkingSetSize as u64);
    }

    None
}

fn read_process_cpu_time_100ns(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let handle = OwnedHandle(handle);

    let mut create = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe { GetProcessTimes(handle.0, &mut create, &mut exit, &mut kernel, &mut user).is_ok() }
    {
        Some(ft_to_u64(kernel).saturating_add(ft_to_u64(user)))
    } else {
        None
    }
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
/// Zero `String` heap allocations: groups and returns fixed UTF-16 buffers.
pub fn collect_top_ram_apps(limit: usize, out: &mut Vec<AppRamEntry>) {
    out.clear();
    if limit == 0 {
        return;
    }

    let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => OwnedHandle(h),
        Err(_) => return,
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut has_entry = unsafe { Process32FirstW(snap.0, &mut entry).is_ok() };
    let mut groups: Vec<RawGroup> = Vec::with_capacity(64);

    while has_entry {
        let pid = entry.th32ProcessID;
        if let Some(bytes) = read_process_private_ws(pid) {
            if bytes > 0 {
                let slice = clean_exe_slice(&entry.szExeFile);
                if !slice.is_empty() {
                    let hash = hash_ascii_ignore_case_u16(slice);
                    if let Some(g) = groups.iter_mut().find(|g| {
                        g.hash == hash
                            && eq_ascii_ignore_case_u16(&g.name_u16[..g.name_len as usize], slice)
                    }) {
                        g.metric = g.metric.saturating_add(bytes);
                        g.proc_count = g.proc_count.saturating_add(1);
                    } else {
                        let mut name_u16 = [0u16; MAX_APP_NAME_U16];
                        name_u16[..slice.len()].copy_from_slice(slice);
                        groups.push(RawGroup {
                            hash,
                            name_u16,
                            name_len: slice.len() as u8,
                            metric: bytes,
                            proc_count: 1,
                        });
                    }
                }
            }
        }
        has_entry = unsafe { Process32NextW(snap.0, &mut entry).is_ok() };
    }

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
            prev_wall_100ns: 0,
            num_cpus: (sys.dwNumberOfProcessors as u64).max(1),
        }
    }

    pub fn reset(&mut self) {
        self.prev_times = Vec::new();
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

        let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
            Ok(h) => OwnedHandle(h),
            Err(_) => return false,
        };

        let now = now_100ns();
        let has_baseline = self.prev_wall_100ns > 0 && now > self.prev_wall_100ns;
        let wall_denom = if has_baseline {
            (now - self.prev_wall_100ns).saturating_mul(self.num_cpus)
        } else {
            0
        };

        let mut curr_times: Vec<(u32, u64)> = Vec::with_capacity(self.prev_times.len().max(64));
        let mut groups: Vec<RawGroup> = Vec::with_capacity(if has_baseline { 48 } else { 0 });

        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut has_entry = unsafe { Process32FirstW(snap.0, &mut entry).is_ok() };

        while has_entry {
            let pid = entry.th32ProcessID;
            if let Some(cpu_100ns) = read_process_cpu_time_100ns(pid) {
                curr_times.push((pid, cpu_100ns));
                if has_baseline && wall_denom > 0 {
                    if let Ok(idx) = self.prev_times.binary_search_by_key(&pid, |p| p.0) {
                        let prev = self.prev_times[idx].1;
                        let delta = cpu_100ns.saturating_sub(prev);
                        if delta > 0 {
                            let slice = clean_exe_slice(&entry.szExeFile);
                            if !slice.is_empty() {
                                let hash = hash_ascii_ignore_case_u16(slice);
                                if let Some(g) = groups.iter_mut().find(|g| {
                                    g.hash == hash
                                        && eq_ascii_ignore_case_u16(
                                            &g.name_u16[..g.name_len as usize],
                                            slice,
                                        )
                                }) {
                                    g.metric = g.metric.saturating_add(delta);
                                    g.proc_count = g.proc_count.saturating_add(1);
                                } else {
                                    let mut name_u16 = [0u16; MAX_APP_NAME_U16];
                                    name_u16[..slice.len()].copy_from_slice(slice);
                                    groups.push(RawGroup {
                                        hash,
                                        name_u16,
                                        name_len: slice.len() as u8,
                                        metric: delta,
                                        proc_count: 1,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            has_entry = unsafe { Process32NextW(snap.0, &mut entry).is_ok() };
        }

        curr_times.sort_unstable_by_key(|p| p.0);
        self.prev_times = curr_times;
        self.prev_wall_100ns = now;

        if !has_baseline || wall_denom == 0 {
            return false;
        }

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
    let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => OwnedHandle(h),
        Err(_) => return 0,
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut has_entry = unsafe { Process32FirstW(snap.0, &mut entry).is_ok() };
    let mut killed = 0usize;

    while has_entry {
        let pid = entry.th32ProcessID;
        if pid != 0 && pid != 4 && pid != self_pid {
            let slice = clean_exe_slice(&entry.szExeFile);
            if eq_ascii_ignore_case_u16(slice, target_name) && terminate_pid(pid) {
                killed += 1;
            }
        }
        has_entry = unsafe { Process32NextW(snap.0, &mut entry).is_ok() };
    }
    killed
}
