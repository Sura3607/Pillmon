pub mod cpu;
pub mod gpu;
pub mod media;
pub mod net;
pub mod ports;
pub mod processes;
pub mod ram;

use cpu::CpuReader;
use gpu::GpuReader;
use ram::sample_ram;

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct SystemSnapshot {
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub gpu_pct: u8,
}

pub struct SystemMetrics {
    cpu: CpuReader,
    gpu: GpuReader,
}

impl SystemMetrics {
    pub fn new() -> Self {
        Self {
            cpu: CpuReader::new(),
            gpu: GpuReader::new(),
        }
    }

    pub fn sample(&mut self) -> SystemSnapshot {
        let cpu_pct = self.cpu.sample();
        let ram = sample_ram();
        let gpu_pct = self.gpu.sample();
        SystemSnapshot {
            cpu_pct,
            ram_pct: ram.percent,
            ram_used_bytes: ram.used_bytes,
            ram_total_bytes: ram.total_bytes,
            gpu_pct,
        }
    }
}
