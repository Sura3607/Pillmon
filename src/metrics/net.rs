use core::ptr::null_mut;

use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::SystemInformation::GetTickCount;

struct OwnedMibTable(*mut MIB_IF_TABLE2);

impl Drop for OwnedMibTable {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeMibTable(self.0.cast());
            }
        }
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct NetSample {
    pub down_bps: u64,
    pub up_bps: u64,
    pub session_down: u64,
    pub session_up: u64,
}

#[inline]
pub fn compute_rate_bps(delta_bytes: u64, elapsed_ms: u32) -> u64 {
    if elapsed_ms == 0 {
        return 0;
    }
    delta_bytes.saturating_mul(1000) / elapsed_ms as u64
}

/// Zero-heap-allocation network throughput reader backed by `GetIfTable2`.
pub struct NetReader {
    prev_in: u64,
    prev_out: u64,
    prev_tick_ms: u32,
    initialized: bool,
    session_down: u64,
    session_up: u64,
}

impl NetReader {
    pub fn new() -> Self {
        Self {
            prev_in: 0,
            prev_out: 0,
            prev_tick_ms: 0,
            initialized: false,
            session_down: 0,
            session_up: 0,
        }
    }

    pub fn reset_baseline(&mut self) {
        self.initialized = false;
    }

    pub fn reset_session(&mut self) {
        self.session_down = 0;
        self.session_up = 0;
    }

    fn read_totals() -> Option<(u64, u64)> {
        let mut ptr: *mut MIB_IF_TABLE2 = null_mut();
        let err = unsafe { GetIfTable2(&mut ptr) };
        if err.0 != 0 || ptr.is_null() {
            return None;
        }
        let table = OwnedMibTable(ptr);
        let tbl_ref = unsafe { &*table.0 };
        let count = tbl_ref.NumEntries as usize;
        let rows = unsafe { core::slice::from_raw_parts(tbl_ref.Table.as_ptr(), count) };

        let mut total_in = 0u64;
        let mut total_out = 0u64;
        for row in rows {
            // Skip down interfaces, software loopback (24), tunnel (131), and virtual adapters without MAC.
            if row.OperStatus != IfOperStatusUp
                || row.Type == 24
                || row.Type == 131
                || row.PhysicalAddressLength == 0
            {
                continue;
            }
            total_in = total_in.saturating_add(row.InOctets);
            total_out = total_out.saturating_add(row.OutOctets);
        }
        Some((total_in, total_out))
    }

    pub fn sample(&mut self) -> NetSample {
        let now = unsafe { GetTickCount() };
        let Some((in_bytes, out_bytes)) = Self::read_totals() else {
            return NetSample {
                down_bps: 0,
                up_bps: 0,
                session_down: self.session_down,
                session_up: self.session_up,
            };
        };

        if !self.initialized {
            self.prev_in = in_bytes;
            self.prev_out = out_bytes;
            self.prev_tick_ms = now;
            self.initialized = true;
            return NetSample {
                down_bps: 0,
                up_bps: 0,
                session_down: self.session_down,
                session_up: self.session_up,
            };
        }

        let elapsed_ms = now.wrapping_sub(self.prev_tick_ms);
        let d_in = in_bytes.saturating_sub(self.prev_in);
        let d_out = out_bytes.saturating_sub(self.prev_out);

        self.prev_in = in_bytes;
        self.prev_out = out_bytes;
        self.prev_tick_ms = now;
        self.session_down = self.session_down.saturating_add(d_in);
        self.session_up = self.session_up.saturating_add(d_out);

        NetSample {
            down_bps: compute_rate_bps(d_in, elapsed_ms),
            up_bps: compute_rate_bps(d_out, elapsed_ms),
            session_down: self.session_down,
            session_up: self.session_up,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_calculation_handles_normal_and_zero_elapsed() {
        assert_eq!(compute_rate_bps(1024, 0), 0);
        assert_eq!(compute_rate_bps(2048, 1000), 2048);
        assert_eq!(compute_rate_bps(1500, 1500), 1000);
        assert_eq!(compute_rate_bps(512, 500), 1024);
    }
}
