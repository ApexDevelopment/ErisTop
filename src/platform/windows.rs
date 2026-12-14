#![allow(non_camel_case_types)]

use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr;

use rustc_hash::{FxHashMap, FxHashSet};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetProcessTimes, GetSystemTimes, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE, SetPriorityClass, TerminateProcess,
};

use crate::config::Config;
use crate::data::{
    BatteryInfo, CpuInfo, DiskInfo, GpuCollection, History, MemInfo, NetState, ProcInfo, ProcState, floating_humanizer,
    now_ms, proc_state_str, trim_cpu_name,
};
use crate::platform::Collector;

#[inline]
fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn terminate_pid(pid: u32, _sig: i32) -> Result<(), i32> {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return Err(5);
        }
        let ok = TerminateProcess(h, 1);
        CloseHandle(h);
        if ok != 0 { Ok(()) } else { Err(5) }
    }
}

pub fn set_process_priority(pid: u32, nice: i32) -> bool {
    let class = if nice <= -15 {
        HIGH_PRIORITY_CLASS
    } else if nice < 0 {
        ABOVE_NORMAL_PRIORITY_CLASS
    } else if nice == 0 {
        NORMAL_PRIORITY_CLASS
    } else if nice < 10 {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        IDLE_PRIORITY_CLASS
    };
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = SetPriorityClass(h, class) != 0;
        CloseHandle(h);
        ok
    }
}

pub struct PlatformCollector {
    core_count: usize,
    total_mem: u64,
    old_idle: u64,
    old_kernel: u64,
    old_user: u64,
    last_sys_total: u64,
    old_proc_sys: u64,
    seen_pids: FxHashSet<u32>,
}

impl Collector for PlatformCollector {
    fn init(cfg: &mut Config, cpu: &mut CpuInfo, _gpus: &mut GpuCollection, mem: &mut MemInfo) -> Self {
        let mut si: SYSTEM_INFO = unsafe { zeroed() };
        unsafe { GetSystemInfo(&mut si) };
        let core_count = (si.dwNumberOfProcessors as usize).max(1);

        let mut ms: MEMORYSTATUSEX = unsafe { zeroed() };
        ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        unsafe { GlobalMemoryStatusEx(&mut ms) };
        let total_mem = ms.ullTotalPhys;

        let brand = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "Windows CPU".into());
        cpu.cpu_name = trim_cpu_name(&brand);
        cpu.core_count = core_count;
        cpu.core_percent = (0..core_count).map(|_| History::with_capacity(48)).collect();
        cpu.temp = (0..=core_count).map(|_| History::with_capacity(24)).collect();
        cpu.available_fields = vec!["Auto".into(), "total".into(), "user".into(), "system".into(), "idle".into()];
        cpu.available_sensors = vec!["Auto".into()];
        mem.total_mem = total_mem;

        let mut c = Self {
            core_count,
            total_mem,
            old_idle: 0,
            old_kernel: 0,
            old_user: 0,
            last_sys_total: 0,
            old_proc_sys: 0,
            seen_pids: FxHashSet::default(),
        };
        c.collect_cpu(cfg, cpu, 120);
        c.collect_mem(cfg, mem, 120);
        c
    }

    fn system_uptime(&self) -> f64 {
        unsafe { GetTickCount64() as f64 / 1000.0 }
    }

    fn collect_cpu(&mut self, cfg: &Config, cpu: &mut CpuInfo, max_width: usize) {
        cpu.uptime_secs = self.system_uptime();
        let hist_cap = (max_width * 2).max(64);
        let mut idle_ft: FILETIME = unsafe { zeroed() };
        let mut kern_ft: FILETIME = unsafe { zeroed() };
        let mut user_ft: FILETIME = unsafe { zeroed() };
        if unsafe { GetSystemTimes(&mut idle_ft, &mut kern_ft, &mut user_ft) } != 0 {
            let idle = ft_to_u64(idle_ft);
            let kern = ft_to_u64(kern_ft);
            let user = ft_to_u64(user_ft);
            let di = idle.saturating_sub(self.old_idle);
            let dk = kern.saturating_sub(self.old_kernel);
            let du = user.saturating_sub(self.old_user);
            self.old_idle = idle;
            self.old_kernel = kern;
            self.old_user = user;
            // On Windows, kernel time includes idle time
            let sys = dk.saturating_sub(di);
            let tot = (dk + du).max(1);
            self.last_sys_total = kern.saturating_add(user);
            let total_pct = (((tot.saturating_sub(di)) as f64 * 100.0) / tot as f64).round().clamp(0.0, 100.0) as i64;
            let user_pct = ((du as f64 * 100.0) / tot as f64).round().clamp(0.0, 100.0) as i64;
            let sys_pct = ((sys as f64 * 100.0) / tot as f64).round().clamp(0.0, 100.0) as i64;
            let idle_pct = ((di as f64 * 100.0) / tot as f64).round().clamp(0.0, 100.0) as i64;
            cpu.total.push(total_pct, hist_cap);
            cpu.user.push(user_pct, hist_cap);
            cpu.system.push(sys_pct, hist_cap);
            cpu.idle.push(idle_pct, hist_cap);
            for h in &mut cpu.core_percent {
                h.push(total_pct, 40);
            }
        }

        if cfg.show_battery {
            let mut sps: SYSTEM_POWER_STATUS = unsafe { zeroed() };
            if unsafe { GetSystemPowerStatus(&mut sps) } != 0 && sps.BatteryFlag != 128 && sps.BatteryLifePercent <= 100
            {
                let status = if sps.BatteryLifePercent == 100 {
                    "full"
                } else if sps.ACLineStatus == 1 {
                    "charging"
                } else {
                    "discharging"
                };
                cpu.battery = BatteryInfo {
                    present: true,
                    percent: sps.BatteryLifePercent as i32,
                    watts: -1.0,
                    seconds: if sps.BatteryLifeTime == u32::MAX { -1 } else { sps.BatteryLifeTime as i64 },
                    status: status.into(),
                };
            }
        }
    }

    fn collect_gpus(&mut self, _cfg: &Config, _gpus: &mut GpuCollection, _max_width: usize) {}

    fn collect_mem(&mut self, cfg: &Config, mem: &mut MemInfo, max_width: usize) {
        let hist_cap = (max_width * 2).max(64);
        let mut ms: MEMORYSTATUSEX = unsafe { zeroed() };
        ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut ms) } != 0 {
            self.total_mem = ms.ullTotalPhys;
            mem.total_mem = ms.ullTotalPhys;
            mem.available = ms.ullAvailPhys;
            mem.free = ms.ullAvailPhys;
            mem.used = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys);
            mem.swap_total = ms.ullTotalPageFile.saturating_sub(ms.ullTotalPhys);
            mem.swap_free = ms.ullAvailPageFile.saturating_sub(ms.ullAvailPhys);
            mem.swap_used = mem.swap_total.saturating_sub(mem.swap_free);
        }
        mem.has_swap = cfg.show_swap && mem.swap_total > 0;
        if mem.has_swap {
            mem.swap_used_pct.push(
                ((mem.swap_used as f64 * 100.0) / mem.swap_total as f64).round().clamp(0.0, 100.0) as i64,
                hist_cap,
            );
            mem.swap_free_pct.push(
                ((mem.swap_free as f64 * 100.0) / mem.swap_total as f64).round().clamp(0.0, 100.0) as i64,
                hist_cap,
            );
        }
        let tm = mem.total_mem.max(1) as f64;
        mem.used_pct.push(((mem.used as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.available_pct.push(((mem.available as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.cached_pct.push(0, hist_cap);
        mem.free_pct.push(((mem.free as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);

        if cfg.show_disks {
            let mask = unsafe { GetLogicalDrives() };
            let mut found = Vec::new();
            for bit in 0..26u32 {
                if (mask & (1 << bit)) == 0 {
                    continue;
                }
                let letter = (b'A' + bit as u8) as char;
                let root = format!("{letter}:\\");
                let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
                let mut avail: u64 = 0;
                let mut total: u64 = 0;
                let mut free: u64 = 0;
                if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) } != 0 && total > 0 {
                    found.push(root.clone());
                    let d = mem.disks.entry(root.clone()).or_insert_with(|| DiskInfo {
                        dev: PathBuf::from(&root),
                        name: format!("{letter}:"),
                        ..Default::default()
                    });
                    d.total = total as i64;
                    d.free = free as i64;
                    d.used = total.saturating_sub(free) as i64;
                    d.used_percent = ((d.used as f64 * 100.0) / total as f64).round().clamp(0.0, 100.0) as i32;
                    d.free_percent = 100 - d.used_percent;
                }
            }
            let fset: FxHashSet<&str> = found.iter().map(|s| s.as_str()).collect();
            mem.disks.retain(|k, _| fset.contains(k.as_str()));
            mem.disks_order = found;
            mem.apply_disks_order(&cfg.disks_order);
        }
    }

    fn collect_net(&mut self, cfg: &Config, net: &mut NetState, max_width: usize) {
        let mut tbl: *mut MIB_IF_TABLE2 = ptr::null_mut();
        if unsafe { GetIfTable2(&mut tbl) } != 0 || tbl.is_null() {
            return;
        }
        let num = unsafe { (*tbl).NumEntries as usize };
        let rows_slice = unsafe { std::slice::from_raw_parts((*tbl).Table.as_ptr() as *const MIB_IF_ROW2, num) };
        let mut rows = Vec::new();
        for r in rows_slice {
            let end = r.Alias.iter().position(|&c| c == 0).unwrap_or(r.Alias.len());
            let name = String::from_utf16_lossy(&r.Alias[..end]);
            if name.is_empty() {
                continue;
            }
            let conn = r.OperStatus == 1; // IfOperStatusUp
            rows.push((name, conn, String::new(), String::new(), r.InOctets, r.OutOctets));
        }
        unsafe { FreeMibTable(tbl as *const _) };
        net.update_counters(&rows, now_ms(), cfg, max_width);
    }

    fn collect_procs(&mut self, cfg: &Config, procs: &mut ProcState, total_mem: u64, max_width: usize) {
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut pe: PROCESSENTRY32W = unsafe { zeroed() };
        pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let dt_sys = self.last_sys_total.saturating_sub(self.old_proc_sys).max(1) as f64;
        let cmult = if cfg.proc_per_core { self.core_count as f64 } else { 1.0 };
        let mut pid_idx: FxHashMap<u32, usize> = procs.procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
        self.seen_pids.clear();

        if unsafe { Process32FirstW(snap, &mut pe) } != 0 {
            loop {
                let pid = pe.th32ProcessID;
                if pid > 0 {
                    self.seen_pids.insert(pid);
                    let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    let (idx, no_cache) = match pid_idx.get(&pid).copied() {
                        Some(i) => (i, false),
                        None => {
                            if cfg.pause_proc_list {
                                if unsafe { Process32NextW(snap, &mut pe) } == 0 {
                                    break;
                                }
                                continue;
                            }
                            let i = procs.procs.len();
                            procs.procs.push(ProcInfo { pid, ..Default::default() });
                            pid_idx.insert(pid, i);
                            (i, true)
                        }
                    };
                    if no_cache {
                        let p = &mut procs.procs[idx];
                        p.name = name.clone();
                        p.cmd = name;
                        p.ppid = pe.th32ParentProcessID;
                        p.state = 'R';
                    }
                    let mut mem_b = 0u64;
                    let mut cpu_t = procs.procs[idx].cpu_t;
                    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                    if !h.is_null() {
                        let mut pmc: PROCESS_MEMORY_COUNTERS = unsafe { zeroed() };
                        if unsafe { GetProcessMemoryInfo(h, &mut pmc, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) }
                            != 0
                        {
                            mem_b = pmc.WorkingSetSize as u64;
                        }
                        let (mut ct, mut et, mut kt, mut ut): (FILETIME, FILETIME, FILETIME, FILETIME) =
                            unsafe { zeroed() };
                        if unsafe { GetProcessTimes(h, &mut ct, &mut et, &mut kt, &mut ut) } != 0 {
                            cpu_t = ft_to_u64(kt).saturating_add(ft_to_u64(ut));
                        }
                        unsafe { CloseHandle(h) };
                    }
                    let p = &mut procs.procs[idx];
                    if no_cache {
                        p.cpu_t = cpu_t;
                    }
                    p.threads = pe.cntThreads as usize;
                    p.mem = mem_b;
                    let dc = cpu_t.saturating_sub(p.cpu_t) as f64;
                    p.cpu_p = ((dc * 100.0 / dt_sys) * cmult).clamp(0.0, 100.0 * self.core_count as f64);
                    p.cpu_c = p.cpu_p;
                    p.cpu_t = cpu_t;
                }
                if unsafe { Process32NextW(snap, &mut pe) } == 0 {
                    break;
                }
            }
        }
        unsafe { CloseHandle(snap) };
        if !cfg.pause_proc_list {
            let seen = &self.seen_pids;
            procs.procs.retain(|p| seen.contains(&p.pid));
        }
        self.old_proc_sys = self.last_sys_total;
        if cfg.show_detailed && cfg.detailed_pid > 0 {
            let dp = cfg.detailed_pid as u32;
            if let Some(entry) = procs.procs.iter().find(|p| p.pid == dp).cloned() {
                if dp != procs.detailed.last_pid {
                    procs.detailed = Default::default();
                    procs.detailed.last_pid = dp;
                }
                procs.detailed.entry = entry;
                procs
                    .detailed
                    .cpu_percent
                    .push((procs.detailed.entry.cpu_p.round() as i64).clamp(0, 100), max_width.max(32));
                procs.detailed.status = proc_state_str(procs.detailed.entry.state).to_string();
                procs.detailed.mem_bytes.push(procs.detailed.entry.mem as i64, max_width.max(32));
                procs.detailed.memory = floating_humanizer(procs.detailed.entry.mem, false, 0, false, false, cfg);
                if procs.detailed.first_mem == -1 {
                    procs.detailed.first_mem = (procs.detailed.entry.mem * 2).min(total_mem) as i64;
                }
            }
        }
    }
}
