use core::ffi::c_void;
use core::mem::{size_of, transmute};
use core::ptr::null_mut;

use windows::core::{s, w};
use windows::Win32::Foundation::{FILETIME, HANDLE, LUID};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

const MAX_ENUM_ADAPTERS: usize = 16;
const MAX_TRACKED_ADAPTERS: usize = 4;
const MAX_TRACKED_NODES: usize = 32;
const DORMANT_SWEEP_INTERVAL: u32 = 6;
const IDLE_BEFORE_DORMANT_TICKS: u8 = 2;

const KMTQAITYPE_ADAPTERTYPE: u32 = 15;
const D3DKMT_QUERYSTATISTICS_ADAPTER: u32 = 0;
const D3DKMT_QUERYSTATISTICS_NODE: u32 = 5;

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct D3dkmtAdapterInfo {
    h_adapter: u32,
    adapter_luid: LUID,
    num_of_sources: u32,
    b_precise_present_regions_preferred: i32,
}

#[repr(C)]
struct D3dkmtEnumAdapters {
    num_adapters: u32,
    adapters: [D3dkmtAdapterInfo; MAX_ENUM_ADAPTERS],
}

#[repr(C)]
struct D3dkmtEnumAdapters2 {
    num_adapters: u32,
    p_adapters: *mut D3dkmtAdapterInfo,
}

#[repr(C)]
struct D3dkmtCloseAdapter {
    h_adapter: u32,
}

#[repr(C)]
struct D3dkmtQueryAdapterInfo {
    h_adapter: u32,
    type_: u32,
    p_private_driver_data: *mut c_void,
    private_driver_data_size: u32,
}

#[repr(C)]
struct D3dkmtQueryStatistics {
    type_: u32,              // offset 0
    adapter_luid: LUID,      // offset 4
    h_process: HANDLE,       // offset 16 (after 4-byte alignment padding)
    query_result: [u64; 97], // offset 24..800 (776 = 0x308 bytes)
    query_node_id: u32,      // offset 800 (0x320)
    _pad_end: u32,           // offset 804..808
}

const _: () = assert!(size_of::<D3dkmtQueryStatistics>() == 808);

type FnEnumAdapters = unsafe extern "system" fn(*mut D3dkmtEnumAdapters) -> i32;
type FnEnumAdapters2 = unsafe extern "system" fn(*mut D3dkmtEnumAdapters2) -> i32;
type FnCloseAdapter = unsafe extern "system" fn(*const D3dkmtCloseAdapter) -> i32;
type FnQueryAdapterInfo = unsafe extern "system" fn(*const D3dkmtQueryAdapterInfo) -> i32;
type FnQueryStatistics = unsafe extern "system" fn(*mut D3dkmtQueryStatistics) -> i32;

struct OwnedD3dAdapter {
    handle: u32,
    close_fn: FnCloseAdapter,
}

impl Drop for OwnedD3dAdapter {
    fn drop(&mut self) {
        if self.handle != 0 {
            let close = D3dkmtCloseAdapter {
                h_adapter: self.handle,
            };
            unsafe {
                let _ = (self.close_fn)(&close);
            }
        }
    }
}

#[derive(Copy, Clone)]
struct AdapterTrack {
    luid: LUID,
    node_count: u32,
    active_mask: u32,
    prev_running: [i64; MAX_TRACKED_NODES],
    idle_ticks: [u8; MAX_TRACKED_NODES],
}

impl Default for AdapterTrack {
    fn default() -> Self {
        Self {
            luid: LUID::default(),
            node_count: 0,
            active_mask: u32::MAX,
            prev_running: [0; MAX_TRACKED_NODES],
            idle_ticks: [0; MAX_TRACKED_NODES],
        }
    }
}

/// Zero-PDH, zero-heap-allocation GPU utilization reader backed by D3DKMT in `gdi32.dll`.
/// Tracks hardware adapters (iGPU + dGPU) via kernel node running times without waking dGPU.
pub struct GpuReader {
    adapters: [AdapterTrack; MAX_TRACKED_ADAPTERS],
    adapter_count: usize,
    prev_time_100ns: u64,
    last_sweep_time_100ns: u64,
    sample_tick: u32,
    query_stats_fn: Option<FnQueryStatistics>,
}

impl GpuReader {
    #[inline]
    fn now_100ns() -> u64 {
        let ft: FILETIME = unsafe { GetSystemTimeAsFileTime() };
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    pub fn new() -> Self {
        let now = Self::now_100ns();
        let mut reader = Self {
            adapters: [AdapterTrack::default(); MAX_TRACKED_ADAPTERS],
            adapter_count: 0,
            prev_time_100ns: now,
            last_sweep_time_100ns: now,
            sample_tick: 0,
            query_stats_fn: None,
        };

        let gdi32 = match unsafe { GetModuleHandleW(w!("gdi32.dll")) } {
            Ok(h) => h,
            Err(_) => return reader,
        };

        let (enum1_fn, enum2_fn, close_fn, qinfo_fn, qstats_fn): (
            Option<FnEnumAdapters>,
            Option<FnEnumAdapters2>,
            FnCloseAdapter,
            FnQueryAdapterInfo,
            FnQueryStatistics,
        ) = unsafe {
            let p_enum1 = GetProcAddress(gdi32, s!("D3DKMTEnumAdapters"))
                .map(|p| transmute::<unsafe extern "system" fn() -> isize, FnEnumAdapters>(p));
            let p_enum2 = GetProcAddress(gdi32, s!("D3DKMTEnumAdapters2"))
                .map(|p| transmute::<unsafe extern "system" fn() -> isize, FnEnumAdapters2>(p));
            let Some(p_close) = GetProcAddress(gdi32, s!("D3DKMTCloseAdapter")) else {
                return reader;
            };
            let Some(p_qinfo) = GetProcAddress(gdi32, s!("D3DKMTQueryAdapterInfo")) else {
                return reader;
            };
            let Some(p_qstats) = GetProcAddress(gdi32, s!("D3DKMTQueryStatistics")) else {
                return reader;
            };
            (
                p_enum1,
                p_enum2,
                transmute::<unsafe extern "system" fn() -> isize, FnCloseAdapter>(p_close),
                transmute::<unsafe extern "system" fn() -> isize, FnQueryAdapterInfo>(p_qinfo),
                transmute::<unsafe extern "system" fn() -> isize, FnQueryStatistics>(p_qstats),
            )
        };

        reader.query_stats_fn = Some(qstats_fn);

        let mut info_buf = [D3dkmtAdapterInfo::default(); MAX_ENUM_ADAPTERS];
        let mut actual: usize = 0;

        // Prefer D3DKMTEnumAdapters (v1) first to avoid triggering dxcore.dll / CRYPT32.dll loads.
        if let Some(enum_fn) = enum1_fn {
            let mut enum_req = D3dkmtEnumAdapters {
                num_adapters: MAX_ENUM_ADAPTERS as u32,
                adapters: [D3dkmtAdapterInfo::default(); MAX_ENUM_ADAPTERS],
            };
            if unsafe { enum_fn(&mut enum_req) } == 0 && enum_req.num_adapters > 0 {
                actual = (enum_req.num_adapters as usize).min(MAX_ENUM_ADAPTERS);
                info_buf[..actual].copy_from_slice(&enum_req.adapters[..actual]);
            }
        }

        // Fallback to D3DKMTEnumAdapters2 if v1 is unavailable or returned 0 adapters.
        if actual == 0 {
            if let Some(enum_fn) = enum2_fn {
                let mut enum_req = D3dkmtEnumAdapters2 {
                    num_adapters: 0,
                    p_adapters: null_mut(),
                };
                if unsafe { enum_fn(&mut enum_req) } == 0 && enum_req.num_adapters > 0 {
                    let count = (enum_req.num_adapters as usize).min(MAX_ENUM_ADAPTERS);
                    enum_req.num_adapters = count as u32;
                    enum_req.p_adapters = info_buf.as_mut_ptr();
                    if unsafe { enum_fn(&mut enum_req) } == 0 {
                        actual = (enum_req.num_adapters as usize).min(count);
                    }
                }
            }
        }

        if actual == 0 {
            return reader;
        }

        for info in &info_buf[..actual] {
            let adapter = OwnedD3dAdapter {
                handle: info.h_adapter,
                close_fn,
            };

            // Filter out software adapters (e.g. Microsoft Basic Render Driver).
            let mut adapter_type_bits: u32 = 0;
            let qinfo = D3dkmtQueryAdapterInfo {
                h_adapter: adapter.handle,
                type_: KMTQAITYPE_ADAPTERTYPE,
                p_private_driver_data: (&mut adapter_type_bits as *mut u32).cast::<c_void>(),
                private_driver_data_size: size_of::<u32>() as u32,
            };
            if unsafe { qinfo_fn(&qinfo) } == 0 {
                let render_supported = (adapter_type_bits & 1) != 0;
                let software_device = (adapter_type_bits & 4) != 0;
                if !render_supported || software_device {
                    continue;
                }
            }

            if reader.adapter_count >= MAX_TRACKED_ADAPTERS {
                break;
            }

            let mut q = D3dkmtQueryStatistics {
                type_: D3DKMT_QUERYSTATISTICS_ADAPTER,
                adapter_luid: info.adapter_luid,
                h_process: HANDLE::default(),
                query_result: [0u64; 97],
                query_node_id: 0,
                _pad_end: 0,
            };
            if unsafe { qstats_fn(&mut q) } != 0 {
                continue;
            }

            let node_count = ((q.query_result[0] >> 32) as u32).min(MAX_TRACKED_NODES as u32);
            if node_count == 0 {
                continue;
            }

            let mut track = AdapterTrack {
                luid: info.adapter_luid,
                node_count,
                active_mask: u32::MAX,
                prev_running: [0; MAX_TRACKED_NODES],
                idle_ticks: [0; MAX_TRACKED_NODES],
            };

            for node_id in 0..node_count {
                let mut nq = D3dkmtQueryStatistics {
                    type_: D3DKMT_QUERYSTATISTICS_NODE,
                    adapter_luid: info.adapter_luid,
                    h_process: HANDLE::default(),
                    query_result: [0u64; 97],
                    query_node_id: node_id,
                    _pad_end: 0,
                };
                if unsafe { qstats_fn(&mut nq) } == 0 {
                    track.prev_running[node_id as usize] = nq.query_result[0] as i64;
                }
            }

            reader.adapters[reader.adapter_count] = track;
            reader.adapter_count += 1;
        }

        let now = Self::now_100ns();
        reader.prev_time_100ns = now;
        reader.last_sweep_time_100ns = now;
        reader
    }

    pub fn sample(&mut self) -> u8 {
        let Some(qstats_fn) = self.query_stats_fn else {
            return 0;
        };
        if self.adapter_count == 0 {
            return 0;
        }

        let now = Self::now_100ns();
        let elapsed = now.saturating_sub(self.prev_time_100ns);
        let sweep_elapsed = now.saturating_sub(self.last_sweep_time_100ns);
        self.prev_time_100ns = now;
        if elapsed == 0 {
            return 0;
        }

        let sweep_all = self.sample_tick.is_multiple_of(DORMANT_SWEEP_INTERVAL);
        self.sample_tick = self.sample_tick.wrapping_add(1);
        if sweep_all {
            self.last_sweep_time_100ns = now;
        }

        let mut max_util: u64 = 0;
        // Hoist 808-byte query struct outside loops to avoid zero-filling up to 64x/sec.
        let mut q = D3dkmtQueryStatistics {
            type_: D3DKMT_QUERYSTATISTICS_NODE,
            adapter_luid: LUID::default(),
            h_process: HANDLE::default(),
            query_result: [0u64; 97],
            query_node_id: 0,
            _pad_end: 0,
        };

        for adapter in &mut self.adapters[..self.adapter_count] {
            for node_id in 0..adapter.node_count {
                let bit = 1u32 << node_id;
                let was_active = (adapter.active_mask & bit) != 0;
                if !sweep_all && !was_active {
                    continue;
                }

                q.adapter_luid = adapter.luid;
                q.query_node_id = node_id;
                q.query_result[0] = 0;
                if unsafe { qstats_fn(&mut q) } != 0 {
                    continue;
                }
                let running = q.query_result[0] as i64;
                let idx = node_id as usize;
                let prev = adapter.prev_running[idx];
                adapter.prev_running[idx] = running;

                let delta = running.saturating_sub(prev);
                if delta > 0 {
                    adapter.active_mask |= bit;
                    adapter.idle_ticks[idx] = 0;
                    let d = delta as u64;
                    let denom = (if was_active { elapsed } else { sweep_elapsed }).max(1);
                    let util = if d >= denom {
                        100
                    } else {
                        (d.saturating_mul(100) + denom / 2) / denom
                    };
                    if util > max_util {
                        max_util = util;
                    }
                } else {
                    let idle = adapter.idle_ticks[idx].saturating_add(1);
                    adapter.idle_ticks[idx] = idle;
                    if idle >= IDLE_BEFORE_DORMANT_TICKS {
                        adapter.active_mask &= !bit;
                    }
                }
            }
        }

        max_util.min(100) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d3dkmt_enumerates_and_samples() {
        let mut reader = GpuReader::new();
        let total_nodes: u32 = reader.adapters[..reader.adapter_count]
            .iter()
            .map(|a| a.node_count)
            .sum();
        println!(
            "D3DKMT adapters={}, total_nodes={}",
            reader.adapter_count, total_nodes
        );
        for (i, a) in reader.adapters[..reader.adapter_count].iter().enumerate() {
            println!(
                "  adapter[{i}] luid=0x{:X}:0x{:X} nodes={}",
                a.luid.HighPart, a.luid.LowPart, a.node_count
            );
        }
        if reader.adapter_count == 0 {
            assert!(
                std::env::var_os("CI").is_some(),
                "expected at least 1 GPU adapter on non-CI hosts"
            );
            assert_eq!(reader.sample(), 0);
            return;
        }
        assert!(total_nodes > 0, "expected at least 1 GPU node");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let util = reader.sample();
        println!("GPU sample={}%", util);
        assert!(util <= 100);
    }
}
