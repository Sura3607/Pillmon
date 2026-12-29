use core::mem::size_of;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct RamSnapshot {
    pub percent: u8,
    pub used_bytes: u64,
    pub total_bytes: u64,
}

pub fn sample_ram() -> RamSnapshot {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut mem) };
    if ok.is_err() || mem.ullTotalPhys == 0 {
        return RamSnapshot::default();
    }
    let used = mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys);
    let pct = mem.dwMemoryLoad.min(100) as u8;
    RamSnapshot {
        percent: pct,
        used_bytes: used,
        total_bytes: mem.ullTotalPhys,
    }
}
