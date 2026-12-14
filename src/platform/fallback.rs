use crate::config::Config;
use crate::data::{CpuInfo, GpuCollection, History, MemInfo, NetState, ProcState};
use crate::platform::Collector;

pub struct PlatformCollector;

impl Collector for PlatformCollector {
    fn init(_cfg: &mut Config, cpu: &mut CpuInfo, _gpus: &mut GpuCollection, mem: &mut MemInfo) -> Self {
        cpu.cpu_name = "Generic CPU".into();
        cpu.core_count = 1;
        cpu.core_percent = vec![History::with_capacity(48)];
        cpu.temp = vec![History::with_capacity(24); 2];
        cpu.available_fields = vec!["Auto".into(), "total".into()];
        cpu.available_sensors = vec!["Auto".into()];
        cpu.total.push(0, 64);
        cpu.core_percent[0].push(0, 40);
        mem.total_mem = 1;
        mem.used_pct.push(0, 64);
        mem.available_pct.push(100, 64);
        mem.cached_pct.push(0, 64);
        mem.free_pct.push(100, 64);
        Self
    }

    fn system_uptime(&self) -> f64 {
        0.0
    }
    fn collect_cpu(&mut self, _cfg: &Config, cpu: &mut CpuInfo, max_width: usize) {
        cpu.total.push(0, (max_width * 2).max(64));
        if let Some(c0) = cpu.core_percent.first_mut() {
            c0.push(0, 40);
        }
    }
    fn collect_gpus(&mut self, _cfg: &Config, _gpus: &mut GpuCollection, _max_width: usize) {}
    fn collect_mem(&mut self, _cfg: &Config, _mem: &mut MemInfo, _max_width: usize) {}
    fn collect_net(&mut self, _cfg: &Config, _net: &mut NetState, _max_width: usize) {}
    fn collect_procs(&mut self, _cfg: &Config, _procs: &mut ProcState, _total_mem: u64, _max_width: usize) {}
}
