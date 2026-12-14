#![allow(non_camel_case_types)]

use std::ffi::{CStr, CString, c_int, c_long, c_void};
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::config::Config;
use crate::data::{
    BatteryInfo, CpuInfo, DiskInfo, GpuCollection, History, MemInfo, NetState, ProcInfo, ProcState, detect_container,
    floating_humanizer, now_ms, proc_state_str, sec_to_dhms, trim_cpu_name,
};
use crate::platform::{Collector, format_sockaddr_ip};

const CPUSTATES: usize = 5;
const CP_USER: usize = 0;
const CP_NICE: usize = 1;
const CP_SYS: usize = 2;
const CP_IDLE: usize = 4;

#[repr(C)]
#[derive(Default)]
struct XswDev {
    xsw_version: u32,
    xsw_dev: u64,
    xsw_flags: i32,
    xsw_nblks: i32,
    xsw_used: i32,
}

fn sysctl_byname_val<T: Copy + Default>(name: &CStr) -> Option<T> {
    let mut val = T::default();
    let mut sz = size_of::<T>();
    let rc =
        unsafe { libc::sysctlbyname(name.as_ptr(), &mut val as *mut T as *mut c_void, &mut sz, ptr::null_mut(), 0) };
    if rc == 0 { Some(val) } else { None }
}

fn sysctl_byname_str(name: &CStr) -> Option<String> {
    let mut sz: usize = 0;
    if unsafe { libc::sysctlbyname(name.as_ptr(), ptr::null_mut(), &mut sz, ptr::null_mut(), 0) } != 0 || sz == 0 {
        return None;
    }
    let mut buf = vec![0u8; sz];
    if unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut sz, ptr::null_mut(), 0) } != 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(sz);
    Some(String::from_utf8_lossy(&buf[..len]).into_owned())
}

pub struct PlatformCollector {
    core_count: usize,
    page_size: u64,
    clk_tck: u64,
    kfscale: f64,
    total_mem: u64,
    cpu_old_totals: u64,
    cpu_old_idles: u64,
    cpu_old_states: [u64; 4],
    core_old_totals: Vec<u64>,
    core_old_idles: Vec<u64>,
    has_battery: bool,
    last_found_disks: Vec<String>,
    uid_cache: FxHashMap<u32, String>,
    seen_pids: FxHashSet<u32>,
}

impl PlatformCollector {
    fn resolve_uid(&mut self, uid: u32) -> String {
        if let Some(u) = self.uid_cache.get(&uid) {
            return u.clone();
        }
        let pwd = unsafe { libc::getpwuid(uid) };
        let name = if !pwd.is_null() && !unsafe { (*pwd).pw_name }.is_null() {
            unsafe { CStr::from_ptr((*pwd).pw_name) }.to_string_lossy().into_owned()
        } else {
            uid.to_string()
        };
        self.uid_cache.insert(uid, name.clone());
        name
    }

    fn query_battery(&mut self) -> BatteryInfo {
        if !self.has_battery {
            return BatteryInfo::default();
        }
        let Some(pct) = sysctl_byname_val::<i32>(c"hw.acpi.battery.life") else {
            self.has_battery = false;
            return BatteryInfo::default();
        };
        if pct < 0 {
            self.has_battery = false;
            return BatteryInfo::default();
        }
        let mins = sysctl_byname_val::<i32>(c"hw.acpi.battery.time").unwrap_or(-1);
        let seconds = if mins >= 0 { (mins as i64) * 60 } else { -1 };
        let rate_mw = sysctl_byname_val::<i32>(c"hw.acpi.battery.rate").unwrap_or(-1);
        let watts = if rate_mw > 0 { rate_mw as f32 / 1000.0 } else { -1.0 };
        let st = sysctl_byname_val::<i32>(c"hw.acpi.battery.state").unwrap_or(0);
        let status = if pct == 100 {
            "full"
        } else if (st & 0x02) != 0 {
            "charging"
        } else {
            "discharging"
        };
        BatteryInfo { present: true, percent: pct.clamp(0, 100), watts, seconds, status: status.into() }
    }
}

impl Collector for PlatformCollector {
    fn init(cfg: &mut Config, cpu: &mut CpuInfo, _gpus: &mut GpuCollection, mem: &mut MemInfo) -> Self {
        let mut ncpu: c_int = 1;
        let mut sz = size_of::<c_int>();
        let mut mib = [libc::CTL_HW, libc::HW_NCPU];
        unsafe { libc::sysctl(mib.as_mut_ptr(), 2, &mut ncpu as *mut _ as *mut c_void, &mut sz, ptr::null_mut(), 0) };
        let core_count = ncpu.max(1) as usize;
        let page_size = (unsafe { libc::sysconf(libc::_SC_PAGE_SIZE) }).max(4096) as u64;
        let clk_tck = (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(100) as u64;

        let mut fscale: c_int = 2048;
        let mut fsz = size_of::<c_int>();
        let mut fmib = [libc::CTL_KERN, libc::KERN_FSCALE];
        unsafe {
            libc::sysctl(fmib.as_mut_ptr(), 2, &mut fscale as *mut _ as *mut c_void, &mut fsz, ptr::null_mut(), 0)
        };

        let total_mem = sysctl_byname_val::<u64>(c"hw.physmem").unwrap_or(0);
        let got_sensors = sysctl_byname_val::<i32>(c"dev.cpu.0.temperature").is_some();

        cpu.cpu_name = trim_cpu_name(&sysctl_byname_str(c"hw.model").unwrap_or_else(|| "CPU".into()));
        cpu.core_count = core_count;
        cpu.core_percent = (0..core_count).map(|_| History::with_capacity(48)).collect();
        cpu.temp = (0..=core_count).map(|_| History::with_capacity(24)).collect();
        cpu.temp_max =
            sysctl_byname_val::<i32>(c"dev.cpu.0.coretemp.tjmax").map(|dk| ((dk - 2732) / 10) as i64).unwrap_or(95);
        cpu.got_sensors = got_sensors;
        cpu.available_fields =
            vec!["Auto".into(), "total".into(), "user".into(), "nice".into(), "system".into(), "idle".into()];
        cpu.available_sensors = vec!["Auto".into()];
        cpu.container_engine = detect_container();
        mem.total_mem = total_mem;

        let mut c = Self {
            core_count,
            page_size,
            clk_tck,
            kfscale: fscale.max(1) as f64,
            total_mem,
            cpu_old_totals: 0,
            cpu_old_idles: 0,
            cpu_old_states: [0; 4],
            core_old_totals: vec![0; core_count],
            core_old_idles: vec![0; core_count],
            has_battery: true,
            last_found_disks: Vec::new(),
            uid_cache: FxHashMap::default(),
            seen_pids: FxHashSet::default(),
        };
        c.collect_cpu(cfg, cpu, 120);
        c.collect_mem(cfg, mem, 120);
        c
    }

    fn system_uptime(&self) -> f64 {
        let mut bt = libc::timeval { tv_sec: 0, tv_usec: 0 };
        let mut sz = size_of::<libc::timeval>();
        let mut mib = [libc::CTL_KERN, libc::KERN_BOOTTIME];
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 2, &mut bt as *mut _ as *mut c_void, &mut sz, ptr::null_mut(), 0) }
            == 0
        {
            let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
            unsafe { libc::gettimeofday(&mut now, ptr::null_mut()) };
            return (now.tv_sec - bt.tv_sec).max(0) as f64;
        }
        0.0
    }

    fn collect_cpu(&mut self, cfg: &Config, cpu: &mut CpuInfo, max_width: usize) {
        cpu.uptime_secs = self.system_uptime();
        unsafe { libc::getloadavg(cpu.load_avg.as_mut_ptr(), 3) };
        let hist_cap = (max_width * 2).max(64);

        let mut buf = vec![0 as c_long; self.core_count * CPUSTATES];
        let mut sz = buf.len() * size_of::<c_long>();
        if unsafe {
            libc::sysctlbyname(c"kern.cp_times".as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut sz, ptr::null_mut(), 0)
        } == 0
        {
            let mut glob_tot = 0u64;
            let mut glob_idle = 0u64;
            let mut sum = [0u64; 4];
            for i in 0..self.core_count {
                let b = i * CPUSTATES;
                let u = buf[b + CP_USER].max(0) as u64;
                let n = buf[b + CP_NICE].max(0) as u64;
                let s = buf[b + CP_SYS].max(0) as u64;
                let id = buf[b + CP_IDLE].max(0) as u64;
                sum[0] += u;
                sum[1] += n;
                sum[2] += s;
                sum[3] += id;
                let tot = u + n + s + id;
                glob_tot += tot;
                glob_idle += id;

                let dt = tot.saturating_sub(self.core_old_totals[i]);
                let di = id.saturating_sub(self.core_old_idles[i]);
                self.core_old_totals[i] = tot;
                self.core_old_idles[i] = id;
                let pct =
                    if dt == 0 { 0 } else { (((dt.saturating_sub(di)) as f64 * 100.0) / dt as f64).round() as i64 };
                cpu.core_percent[i].push(pct.clamp(0, 100), 40);
            }
            let dt = glob_tot.saturating_sub(self.cpu_old_totals).max(1);
            let di = glob_idle.saturating_sub(self.cpu_old_idles);
            self.cpu_old_totals = glob_tot;
            self.cpu_old_idles = glob_idle;
            let to_p = |v: u64, o: &mut u64| {
                let d = v.saturating_sub(*o);
                *o = v;
                ((d as f64 * 100.0) / dt as f64).round().clamp(0.0, 100.0) as i64
            };
            cpu.user.push(to_p(sum[0], &mut self.cpu_old_states[0]), hist_cap);
            cpu.nice.push(to_p(sum[1], &mut self.cpu_old_states[1]), hist_cap);
            cpu.system.push(to_p(sum[2], &mut self.cpu_old_states[2]), hist_cap);
            cpu.idle.push(to_p(sum[3], &mut self.cpu_old_states[3]), hist_cap);
            cpu.total.push(
                (((dt.saturating_sub(di)) as f64 * 100.0) / dt as f64).round().clamp(0.0, 100.0) as i64,
                hist_cap,
            );
        }

        if cfg.show_cpu_freq
            && let Some(mhz) = sysctl_byname_val::<u32>(c"dev.cpu.0.freq")
            && mhz > 0
        {
            cpu.cpu_hz = format!("{:.1} GHz", mhz as f64 / 1000.0);
        }

        if cfg.check_temp && cpu.got_sensors {
            let mut sum_t = 0i64;
            let mut cnt = 0i64;
            for i in 0..self.core_count {
                let key = CString::new(format!("dev.cpu.{i}.temperature")).unwrap();
                if let Some(dk) = sysctl_byname_val::<i32>(&key) {
                    let c = ((dk - 2732) / 10) as i64;
                    cpu.temp[i + 1].push(c, 20);
                    sum_t += c;
                    cnt += 1;
                }
            }
            let pkg = sysctl_byname_val::<i32>(c"hw.acpi.thermal.tz0.temperature")
                .map(|dk| ((dk - 2732) / 10) as i64)
                .unwrap_or_else(|| if cnt > 0 { sum_t / cnt } else { 0 });
            cpu.temp[0].push(pkg, 20);
        }

        if cfg.show_battery && self.has_battery {
            cpu.battery = self.query_battery();
        }
    }

    fn collect_gpus(&mut self, _cfg: &Config, _gpus: &mut GpuCollection, _max_width: usize) {}

    fn collect_mem(&mut self, cfg: &Config, mem: &mut MemInfo, max_width: usize) {
        let hist_cap = (max_width * 2).max(64);
        mem.total_mem = self.total_mem;
        mem.disks_changed = false;

        let active = sysctl_byname_val::<u32>(c"vm.stats.vm.v_active_count").unwrap_or(0) as u64;
        let wire = sysctl_byname_val::<u32>(c"vm.stats.vm.v_wire_count").unwrap_or(0) as u64;
        let cache = sysctl_byname_val::<u32>(c"vm.stats.vm.v_cache_count").unwrap_or(0) as u64;
        let free = sysctl_byname_val::<u32>(c"vm.stats.vm.v_free_count").unwrap_or(0) as u64;
        mem.used = (active + wire) * self.page_size;
        mem.available = self.total_mem.saturating_sub(mem.used);
        mem.cached = cache * self.page_size;
        mem.free = free * self.page_size;

        // Pure sysctl vm.swap_info (no libkvm!)
        let mut mib = [0 as c_int; 16];
        let mut mib_len: usize = 15;
        let mut sw_tot = 0u64;
        let mut sw_used = 0u64;
        if unsafe { libc::sysctlnametomib(c"vm.swap_info".as_ptr(), mib.as_mut_ptr(), &mut mib_len) } == 0 {
            for n in 0..16 {
                mib[mib_len] = n;
                let mut xsw = XswDev::default();
                let mut xsz = size_of::<XswDev>();
                if unsafe {
                    libc::sysctl(
                        mib.as_mut_ptr(),
                        (mib_len + 1) as u32,
                        &mut xsw as *mut _ as *mut c_void,
                        &mut xsz,
                        ptr::null_mut(),
                        0,
                    )
                } != 0
                {
                    break;
                }
                sw_tot += (xsw.xsw_nblks.max(0) as u64) * self.page_size;
                sw_used += (xsw.xsw_used.max(0) as u64) * self.page_size;
            }
        }
        mem.swap_total = sw_tot;
        mem.swap_used = sw_used;
        mem.swap_free = sw_tot.saturating_sub(sw_used);

        if cfg.show_swap && mem.swap_total > 0 {
            mem.swap_used_pct.push(
                ((mem.swap_used as f64 * 100.0) / mem.swap_total as f64).round().clamp(0.0, 100.0) as i64,
                hist_cap,
            );
            mem.swap_free_pct.push(
                ((mem.swap_free as f64 * 100.0) / mem.swap_total as f64).round().clamp(0.0, 100.0) as i64,
                hist_cap,
            );
            mem.has_swap = true;
        } else {
            mem.has_swap = false;
        }

        let tm = self.total_mem.max(1) as f64;
        mem.used_pct.push(((mem.used as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.available_pct.push(((mem.available as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.cached_pct.push(((mem.cached as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.free_pct.push(((mem.free as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);

        if cfg.show_disks {
            let mut stfs: *mut libc::statfs = ptr::null_mut();
            let count = unsafe { libc::getmntinfo(&mut stfs, libc::MNT_WAIT) };
            let mut found = Vec::new();
            if count > 0 && !stfs.is_null() {
                let entries = unsafe { std::slice::from_raw_parts(stfs, count as usize) };
                for e in entries {
                    let fstype = unsafe { CStr::from_ptr(e.f_fstypename.as_ptr()) }.to_string_lossy();
                    if matches!(
                        fstype.as_ref(),
                        "autofs" | "devfs" | "linprocfs" | "procfs" | "tmpfs" | "linsysfs" | "fdescfs"
                    ) {
                        continue;
                    }
                    let mp = unsafe { CStr::from_ptr(e.f_mntonname.as_ptr()) }.to_string_lossy().into_owned();
                    let dev = unsafe { CStr::from_ptr(e.f_mntfromname.as_ptr()) }.to_string_lossy().into_owned();
                    found.push(mp.clone());
                    if !mem.disks.contains_key(&mp) {
                        let name = PathBuf::from(&mp)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| if mp == "/" { "root".into() } else { mp.clone() });
                        mem.disks.insert(
                            mp.clone(),
                            DiskInfo {
                                dev: PathBuf::from(dev),
                                name,
                                fstype: fstype.into_owned(),
                                ..Default::default()
                            },
                        );
                        mem.disks_changed = true;
                    }
                    if let Ok(c_mp) = CString::new(mp.as_str()) {
                        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
                        if unsafe { libc::statvfs(c_mp.as_ptr(), &mut vfs) } == 0 {
                            let d = mem.disks.get_mut(&mp).unwrap();
                            d.total = (vfs.f_blocks as i64) * (vfs.f_frsize as i64);
                            d.free = (vfs.f_bfree as i64) * (vfs.f_frsize as i64);
                            d.used = (d.total - d.free).max(0);
                            if d.total > 0 {
                                d.used_percent =
                                    ((d.used as f64 * 100.0) / d.total as f64).round().clamp(0.0, 100.0) as i32;
                                d.free_percent = 100 - d.used_percent;
                            }
                        }
                    }
                }
            }
            if cfg.swap_disk && mem.has_swap {
                found.push("swap".into());
            }
            let fset: FxHashSet<&str> = found.iter().map(|s| s.as_str()).collect();
            mem.disks.retain(|k, _| fset.contains(k.as_str()));
            self.last_found_disks = found;
            mem.disks_order.clear();
            if mem.disks.contains_key("/") {
                mem.disks_order.push("/".into());
            }
            if cfg.swap_disk && mem.has_swap {
                mem.disks_order.push("swap".into());
                let sw = mem
                    .disks
                    .entry("swap".into())
                    .or_insert_with(|| DiskInfo { name: "swap".into(), ..Default::default() });
                sw.total = mem.swap_total as i64;
                sw.used = mem.swap_used as i64;
                sw.free = mem.swap_free as i64;
                sw.used_percent = mem.swap_used_pct.last() as i32;
                sw.free_percent = mem.swap_free_pct.last() as i32;
            }
            for mp in &self.last_found_disks {
                if mp != "/" && mp != "swap" {
                    mem.disks_order.push(mp.clone());
                }
            }
            mem.apply_disks_order(&cfg.disks_order);
        }
    }

    fn collect_net(&mut self, cfg: &Config, net: &mut NetState, max_width: usize) {
        let mut ifaddrs: *mut libc::ifaddrs = ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut ifaddrs) } != 0 || ifaddrs.is_null() {
            return;
        }
        let mut order: Vec<String> = Vec::new();
        let mut meta: FxHashMap<String, (bool, String, String, u64, u64)> = FxHashMap::default();
        let mut cur = ifaddrs;
        while !cur.is_null() {
            let ifa = unsafe { &*cur };
            if !ifa.ifa_addr.is_null() && !ifa.ifa_name.is_null() {
                let name = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_string_lossy().into_owned();
                let entry = meta.entry(name.clone()).or_insert_with(|| {
                    order.push(name);
                    ((ifa.ifa_flags & libc::IFF_RUNNING as u32) != 0, String::new(), String::new(), 0, 0)
                });
                let fam = unsafe { (*ifa.ifa_addr).sa_family as i32 };
                if fam == libc::AF_LINK && !ifa.ifa_data.is_null() {
                    let ifd = unsafe { &*(ifa.ifa_data as *const libc::if_data) };
                    entry.3 = ifd.ifi_ibytes;
                    entry.4 = ifd.ifi_obytes;
                } else if let Some((is_v6, ip)) = format_sockaddr_ip(ifa.ifa_addr) {
                    if is_v6 && entry.2.is_empty() {
                        entry.2 = ip;
                    } else if !is_v6 && entry.1.is_empty() {
                        entry.1 = ip;
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        unsafe { libc::freeifaddrs(ifaddrs) };

        let rows: Vec<_> = order
            .into_iter()
            .map(|name| {
                let (c, v4, v6, rx, tx) = meta.remove(&name).unwrap_or_default();
                (name, c, v4, v6, rx, tx)
            })
            .collect();
        net.update_counters(&rows, now_ms(), cfg, max_width);
    }

    fn collect_procs(&mut self, cfg: &Config, procs: &mut ProcState, total_mem: u64, max_width: usize) {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PROC, 0];
        let mut sz: usize = 0;
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 4, ptr::null_mut(), &mut sz, ptr::null_mut(), 0) } != 0 || sz == 0 {
            return;
        }
        let mut buf = vec![0u8; sz + sz / 8 + 4096];
        let mut got = buf.len();
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 4, buf.as_mut_ptr() as *mut c_void, &mut got, ptr::null_mut(), 0) }
            != 0
        {
            return;
        }
        let count = got / size_of::<libc::kinfo_proc>();
        let kprocs = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const libc::kinfo_proc, count) };
        let cmult = if cfg.proc_per_core { self.core_count as f64 } else { 1.0 };
        let now_s = (now_ms() / 1000) as f64;

        let mut pid_idx: FxHashMap<u32, usize> = procs.procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
        self.seen_pids.clear();
        let detailed_pid = cfg.detailed_pid as u32;
        let mut got_detailed = false;

        for kp in kprocs {
            if kp.ki_pid < 1 {
                continue;
            }
            let name = unsafe { CStr::from_ptr(kp.ki_comm.as_ptr()) }.to_string_lossy();
            if name == "idle" {
                continue;
            }
            let pid = kp.ki_pid as u32;
            self.seen_pids.insert(pid);

            let (idx, no_cache) = match pid_idx.get(&pid).copied() {
                Some(i) => (i, false),
                None => {
                    if cfg.pause_proc_list {
                        continue;
                    }
                    let i = procs.procs.len();
                    procs.procs.push(ProcInfo { pid, ..Default::default() });
                    pid_idx.insert(pid, i);
                    (i, true)
                }
            };

            if no_cache {
                let mut amib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ARGS, kp.ki_pid];
                let mut alen = 4096usize;
                let mut abuf = vec![0u8; alen];
                let cmd = if unsafe {
                    libc::sysctl(amib.as_mut_ptr(), 4, abuf.as_mut_ptr() as *mut c_void, &mut alen, ptr::null_mut(), 0)
                } == 0
                    && alen > 0
                {
                    abuf[..alen]
                        .split(|&b| b == 0)
                        .filter(|s| !s.is_empty())
                        .map(|s| String::from_utf8_lossy(s))
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    name.to_string()
                };
                let user = self.resolve_uid(kp.ki_uid);
                let p = &mut procs.procs[idx];
                p.name = name.into_owned();
                p.cmd = cmd.chars().take(1000).collect();
                p.ppid = kp.ki_ppid.max(0) as u32;
                p.user = user;
                p.cpu_s = kp.ki_start.tv_sec.max(0) as u64;
            }

            let state = match kp.ki_stat {
                2 => 'R',
                3 => 'S',
                1 => 'I',
                4 => 'T',
                5 => 'Z',
                6 | 7 => 'D',
                _ => 'W',
            };
            let cpu_t_us = (kp.ki_rusage.ru_utime.tv_sec + kp.ki_rusage.ru_stime.tv_sec).max(0) as u64 * 1_000_000
                + (kp.ki_rusage.ru_utime.tv_usec + kp.ki_rusage.ru_stime.tv_usec).max(0) as u64;

            let p = &mut procs.procs[idx];
            p.threads = kp.ki_numthreads.max(1) as usize;
            p.mem = (kp.ki_rssize.max(0) as u64) * self.page_size;
            p.p_nice = kp.ki_nice as i64;
            p.state = state;
            p.cpu_p = ((100.0 * kp.ki_pctcpu as f64 / self.kfscale) * cmult).clamp(0.0, 100.0 * self.core_count as f64);
            p.cpu_c = ((cpu_t_us as f64) * self.clk_tck as f64 / 1_000_000.0) / (now_s - p.cpu_s as f64).max(1.0);
            p.cpu_t = cpu_t_us;

            if cfg.show_detailed && pid == detailed_pid {
                got_detailed = true;
            }
        }

        if !cfg.pause_proc_list {
            let seen = &self.seen_pids;
            procs.procs.retain(|p| seen.contains(&p.pid));
        }

        if cfg.show_detailed && detailed_pid > 0 && got_detailed {
            if detailed_pid != procs.detailed.last_pid {
                procs.detailed = Default::default();
                procs.detailed.last_pid = detailed_pid;
            }
            if let Some(entry) = procs.procs.iter().find(|p| p.pid == detailed_pid).cloned() {
                procs.detailed.entry = entry;
                procs
                    .detailed
                    .cpu_percent
                    .push((procs.detailed.entry.cpu_p.round() as i64).clamp(0, 100), max_width.max(32));
                procs.detailed.elapsed =
                    sec_to_dhms((now_s as u64).saturating_sub(procs.detailed.entry.cpu_s), false, false);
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
