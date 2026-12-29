use core::ffi::c_void;
use core::mem::transmute;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::NetworkManagement::IpHelper::{
    MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_CLASS, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

type FnGetExtendedTcpTable =
    unsafe extern "system" fn(*mut c_void, *mut u32, i32, u32, TCP_TABLE_CLASS, u32) -> u32;
type FnShellExecuteW =
    unsafe extern "system" fn(HWND, PCWSTR, PCWSTR, PCWSTR, PCWSTR, i32) -> isize;

static FN_GET_TCP_TABLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static FN_SHELL_EXECUTE_W: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn get_extended_tcp_table_fn() -> Option<FnGetExtendedTcpTable> {
    let mut ptr = FN_GET_TCP_TABLE.load(Ordering::Acquire);
    if ptr.is_null() {
        unsafe {
            let hmod = LoadLibraryW(w!("iphlpapi.dll")).ok()?;
            let p = GetProcAddress(hmod, s!("GetExtendedTcpTable"))?;
            ptr = p as *mut c_void;
            FN_GET_TCP_TABLE.store(ptr, Ordering::Release);
        }
    }
    unsafe { Some(transmute::<*mut c_void, FnGetExtendedTcpTable>(ptr)) }
}

fn shell_execute_w_fn() -> Option<FnShellExecuteW> {
    let mut ptr = FN_SHELL_EXECUTE_W.load(Ordering::Acquire);
    if ptr.is_null() {
        unsafe {
            let hmod = LoadLibraryW(w!("shell32.dll")).ok()?;
            let p = GetProcAddress(hmod, s!("ShellExecuteW"))?;
            ptr = p as *mut c_void;
            FN_SHELL_EXECUTE_W.store(ptr, Ordering::Release);
        }
    }
    unsafe { Some(transmute::<*mut c_void, FnShellExecuteW>(ptr)) }
}

use super::processes::{eq_ascii_ignore_case_u16, for_each_process_info, MAX_APP_NAME_U16};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevPortEntry {
    pub port: u16,
    pub pid: u32,
    pub name_u16: [u16; MAX_APP_NAME_U16],
    pub name_len: u8,
}

impl DevPortEntry {
    #[inline]
    pub fn name_slice(&self) -> &[u16] {
        &self.name_u16[..self.name_len as usize]
    }
}

#[inline]
pub fn decode_win32_port(raw: u32) -> u16 {
    u16::from_be((raw & 0xFFFF) as u16)
}

fn is_system_noise_name(name: &[u16]) -> bool {
    const NOISE: [&[u8]; 6] = [
        b"svchost",
        b"lsass",
        b"services",
        b"wininit",
        b"spoolsv",
        b"system",
    ];
    for item in NOISE {
        if name.len() == item.len() {
            let mut tmp = [0u16; 16];
            for (i, &b) in item.iter().enumerate() {
                tmp[i] = b as u16;
            }
            if eq_ascii_ignore_case_u16(name, &tmp[..item.len()]) {
                return true;
            }
        }
    }
    false
}

#[inline]
fn is_priority_dev_port(port: u16) -> bool {
    matches!(port, 80 | 443 | 1433 | 3000..=9999 | 27017)
}

#[inline]
fn is_dev_port_candidate(port: u16, pid: u32, name: &[u16]) -> bool {
    if pid == 0 || pid == 4 || is_system_noise_name(name) {
        return false;
    }
    matches!(port, 80 | 443 | 1433 | 1521 | 2000..=49151)
}

fn resolve_unique_pid_names(unique_pids: &[u32]) -> Vec<(u32, [u16; MAX_APP_NAME_U16], u8)> {
    let mut map = Vec::with_capacity(unique_pids.len());
    if unique_pids.is_empty() {
        return map;
    }
    let mut sys_buf = Vec::new();
    let _ = for_each_process_info(&mut sys_buf, |pid, _ws, _cpu, clean| {
        if unique_pids.binary_search(&pid).is_ok() {
            let mut name_u16 = [0u16; MAX_APP_NAME_U16];
            name_u16[..clean.len()].copy_from_slice(clean);
            map.push((pid, name_u16, clean.len() as u8));
        }
    });
    map.sort_unstable_by_key(|p| p.0);
    map
}

fn lookup_pid_name(
    pid_map: &[(u32, [u16; MAX_APP_NAME_U16], u8)],
    pid: u32,
) -> ([u16; MAX_APP_NAME_U16], u8) {
    if let Ok(idx) = pid_map.binary_search_by_key(&pid, |p| p.0) {
        (pid_map[idx].1, pid_map[idx].2)
    } else {
        let mut buf = [0u16; MAX_APP_NAME_U16];
        const UNK: &[u8] = b"?";
        buf[0] = UNK[0] as u16;
        (buf, 1)
    }
}

fn query_tcp_listeners(af: u32, buf: &mut Vec<u8>, out_pairs: &mut Vec<(u16, u32)>) {
    let Some(get_tcp_table) = get_extended_tcp_table_fn() else {
        return;
    };
    let mut size: u32 = 0;
    let _ = unsafe {
        get_tcp_table(
            null_mut(),
            &mut size,
            0,
            af,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if size == 0 {
        return;
    }

    if buf.len() < size as usize {
        buf.resize(size as usize, 0);
    }
    let status = unsafe {
        get_tcp_table(
            buf.as_mut_ptr().cast(),
            &mut size,
            0,
            af,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if status != 0 {
        return;
    }

    if af == AF_INET.0 as u32 {
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>()) };
        let count = table.dwNumEntries as usize;
        let rows = unsafe { core::slice::from_raw_parts(table.table.as_ptr(), count) };
        for row in rows {
            let port = decode_win32_port(row.dwLocalPort);
            if port > 0 {
                out_pairs.push((port, row.dwOwningPid));
            }
        }
    } else if af == AF_INET6.0 as u32 {
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>()) };
        let count = table.dwNumEntries as usize;
        let rows = unsafe { core::slice::from_raw_parts(table.table.as_ptr(), count) };
        for row in rows {
            let port = decode_win32_port(row.dwLocalPort);
            if port > 0 {
                out_pairs.push((port, row.dwOwningPid));
            }
        }
    }
}

/// On-demand TCP listener scanner (IPv4 + IPv6). Temporary buffers drop immediately.
pub fn collect_listening_ports(dev_only: bool, limit: usize, out: &mut Vec<DevPortEntry>) {
    out.clear();
    if limit == 0 {
        return;
    }

    let mut pairs: Vec<(u16, u32)> = Vec::with_capacity(64);
    let mut tcp_buf: Vec<u8> = Vec::new();
    query_tcp_listeners(AF_INET.0 as u32, &mut tcp_buf, &mut pairs);
    query_tcp_listeners(AF_INET6.0 as u32, &mut tcp_buf, &mut pairs);
    drop(tcp_buf);
    if pairs.is_empty() {
        return;
    }

    // Deduplicate dual-stack (IPv4 + IPv6) listeners on the same (port, pid).
    pairs.sort_unstable();
    pairs.dedup();

    // Resolve names ONLY for unique listening PIDs.
    let mut unique_pids: Vec<u32> = Vec::with_capacity(pairs.len());
    for &(_, pid) in &pairs {
        if !dev_only || (pid != 0 && pid != 4) {
            unique_pids.push(pid);
        }
    }
    unique_pids.sort_unstable();
    unique_pids.dedup();

    let pid_map = resolve_unique_pid_names(&unique_pids);
    let mut filtered: Vec<DevPortEntry> = Vec::with_capacity(pairs.len().min(32));
    for (port, pid) in pairs {
        if dev_only && (pid == 0 || pid == 4) {
            continue;
        }
        let (name_u16, name_len) = lookup_pid_name(&pid_map, pid);
        if dev_only && !is_dev_port_candidate(port, pid, &name_u16[..name_len as usize]) {
            continue;
        }
        filtered.push(DevPortEntry {
            port,
            pid,
            name_u16,
            name_len,
        });
    }

    filtered.sort_unstable_by_key(|e| (!is_priority_dev_port(e.port), e.port, e.pid));
    for item in filtered.into_iter().take(limit) {
        out.push(item);
    }
}

/// Opens `http://localhost:<port>` in the default browser with zero heap allocations.
pub fn open_localhost_port(port: u16) {
    const PREFIX: &[u8] = b"http://localhost:";
    let mut buf = [0u16; 32];
    let mut pos = 0usize;
    for &b in PREFIX {
        buf[pos] = b as u16;
        pos += 1;
    }
    let mut digits = [0u16; 5];
    let mut dlen = 0usize;
    let mut n = port as u32;
    if n == 0 {
        digits[0] = b'0' as u16;
        dlen = 1;
    } else {
        while n > 0 {
            digits[dlen] = (b'0' as u32 + (n % 10)) as u16;
            dlen += 1;
            n /= 10;
        }
    }
    for i in (0..dlen).rev() {
        buf[pos] = digits[i];
        pos += 1;
    }
    buf[pos] = 0; // null terminator
    if let Some(shell_exec) = shell_execute_w_fn() {
        unsafe {
            let _ = shell_exec(
                HWND(null_mut()),
                w!("open"),
                PCWSTR(buf.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_win32_port_big_endian() {
        assert_eq!(decode_win32_port(0xB80B), 3000);
        assert_eq!(decode_win32_port(0x5000), 80);
        assert_eq!(decode_win32_port(0xBB01), 443);
        assert_eq!(decode_win32_port(0x3514), 5173);
    }

    #[test]
    fn dev_port_filter_blocks_system_noise() {
        let svchost: [u16; 7] = [
            b's' as u16,
            b'v' as u16,
            b'c' as u16,
            b'h' as u16,
            b'o' as u16,
            b's' as u16,
            b't' as u16,
        ];
        let node: [u16; 4] = [b'n' as u16, b'o' as u16, b'd' as u16, b'e' as u16];
        assert!(!is_dev_port_candidate(5040, 1200, &svchost));
        assert!(!is_dev_port_candidate(3000, 4, &node));
        assert!(is_dev_port_candidate(3000, 4321, &node));
        assert!(is_dev_port_candidate(5173, 4321, &node));
        assert!(is_priority_dev_port(3000));
        assert!(is_priority_dev_port(5173));
        assert!(is_priority_dev_port(5432));
    }
}
