use core::mem::size_of;

use windows::core::{w, PCWSTR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::ui::win32_raii::OwnedHandle;

use super::processes::{clean_exe_slice, eq_ascii_ignore_case_u16, MAX_APP_NAME_U16};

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

fn snapshot_pid_names() -> Vec<(u32, [u16; MAX_APP_NAME_U16], u8)> {
    let mut map = Vec::with_capacity(64);
    let snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => OwnedHandle(h),
        Err(_) => return map,
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut has_entry = unsafe { Process32FirstW(snap.0, &mut entry).is_ok() };
    while has_entry {
        let slice = clean_exe_slice(&entry.szExeFile);
        let mut name_u16 = [0u16; MAX_APP_NAME_U16];
        name_u16[..slice.len()].copy_from_slice(slice);
        map.push((entry.th32ProcessID, name_u16, slice.len() as u8));
        has_entry = unsafe { Process32NextW(snap.0, &mut entry).is_ok() };
    }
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

fn query_tcp_listeners(af: u32, out_pairs: &mut Vec<(u16, u32)>) {
    let mut size: u32 = 0;
    let _ =
        unsafe { GetExtendedTcpTable(None, &mut size, false, af, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if size == 0 {
        return;
    }

    let mut buf = vec![0u8; size as usize];
    let status = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            false,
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
    query_tcp_listeners(AF_INET.0 as u32, &mut pairs);
    query_tcp_listeners(AF_INET6.0 as u32, &mut pairs);
    if pairs.is_empty() {
        return;
    }

    // Deduplicate dual-stack (IPv4 + IPv6) listeners on the same (port, pid).
    pairs.sort_unstable();
    pairs.dedup();

    let pid_map = snapshot_pid_names();
    let mut filtered: Vec<DevPortEntry> = Vec::with_capacity(pairs.len().min(32));
    for (port, pid) in pairs {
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
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(buf.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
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
