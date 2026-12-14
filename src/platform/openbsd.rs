#![allow(non_camel_case_types)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::config::Config;
use crate::data::{
    CpuInfo, DiskInfo, GpuCollection, History, MemInfo, NetState, ProcInfo, ProcState, detect_container,
    floating_humanizer, now_ms, proc_state_str, sec_to_dhms, trim_cpu_name,
};
use crate::platform::{Collector, format_sockaddr_ip};

const CP_USER: usize = 0;
const CP_NICE: usize = 1;
const CP_SYS: usize = 2;
const CP_IDLE: usize = 5;

fn sysctl_val<T: Copy + Default>(mib: &[c_int]) -> Option<T> {
    let mut val = T::default();
    let mut sz = size_of::<T>();
    let mut m = mib.to_vec();
    if unsafe {
        libc::sysctl(m.as_mut_ptr(), m.len() as u32, &mut val as *mut T as *mut c_void, &mut sz, ptr::null_mut(), 0)
    } == 0
    {
        Some(val)
    } else {
        None
    }
}

fn sysctl_str(mib: &[c_int]) -> Option<String> {
    let mut m = mib.to_vec();
    let mut sz = 0usize;
    if unsafe { libc::sysctl(m.as_mut_ptr(), m.len() as u32, ptr::null_mut(), &mut sz, ptr::null_mut(), 0) } != 0
        || sz == 0
    {
        return None;
    }
    let mut buf = vec![0u8; sz];
    if unsafe {
        libc::sysctl(m.as_mut_ptr(), m.len() as u32, buf.as_mut_ptr() as *mut c_void, &mut sz, ptr::null_mut(), 0)
    } != 0
    {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(sz);
    Some(String::from_utf8_lossy(&buf[..len]).into_owned())
}

pub struct PlatformCollector {
    core_count: usize,
    total_slots: usize,
    page_size: u64,
    clk_tck: u64,
    kfscale: f64,
    total_mem: u64,
    cpu_old_totals: u64,
    cpu_old_idles: u64,
    cpu_old_states: [u64; 4],
    core_old_totals: Vec<u64>,
    core_old_idles: Vec<u64>,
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
}

impl Collector for PlatformCollector {
    fn init(cfg: &mut Config, cpu: &mut CpuInfo, _gpus: &mut GpuCollection, mem: &mut MemInfo) -> Self {
        let online = sysctl_val::<c_int>(&[libc::CTL_HW, libc::HW_NCPUONLINE]).unwrap_or(1).max(1) as usize;
        let total_slots =
            sysctl_val::<c_int>(&[libc::CTL_HW, libc::HW_NCPU]).unwrap_or(online as c_int).max(1) as usize;
        let page_size = (unsafe { libc::sysconf(libc::_SC_PAGE_SIZE) }).max(4096) as u64;
        let clk_tck = (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(100) as u64;
        let kfscale = sysctl_val::<c_int>(&[libc::CTL_KERN, libc::KERN_FSCALE]).unwrap_or(2048).max(1) as f64;
        let total_mem = sysctl_val::<i64>(&[libc::CTL_HW, libc::HW_PHYSMEM64]).unwrap_or(0).max(0) as u64;

        cpu.cpu_name = trim_cpu_name(&sysctl_str(&[libc::CTL_HW, libc::HW_MODEL]).unwrap_or_else(|| "CPU".into()));
        cpu.core_count = online;
        cpu.core_percent = (0..online).map(|_| History::with_capacity(48)).collect();
        cpu.temp = (0..=online).map(|_| History::with_capacity(24)).collect();
        cpu.temp_max = 100;
        cpu.available_fields =
            vec!["Auto".into(), "total".into(), "user".into(), "nice".into(), "system".into(), "idle".into()];
        cpu.available_sensors = vec!["Auto".into()];
        cpu.container_engine = detect_container();
        mem.total_mem = total_mem;

        let mut c = Self {
            core_count: online,
            total_slots,
            page_size,
            clk_tck,
            kfscale,
            total_mem,
            cpu_old_totals: 0,
            cpu_old_idles: 0,
            cpu_old_states: [0; 4],
            core_old_totals: vec![0; total_slots],
            core_old_idles: vec![0; total_slots],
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

        let mut glob_tot = 0u64;
        let mut glob_idle = 0u64;
        let mut sum = [0u64; 4];
        let mut out_idx = 0usize;

        for j in 0..self.total_slots {
            let mut cs: libc::cpustats = unsafe { std::mem::zeroed() };
            let mut sz = size_of::<libc::cpustats>();
            let mut mib = [libc::CTL_KERN, libc::KERN_CPUSTATS, j as c_int];
            if unsafe {
                libc::sysctl(mib.as_mut_ptr(), 3, &mut cs as *mut _ as *mut c_void, &mut sz, ptr::null_mut(), 0)
            } != 0
            {
                continue;
            }
            if (cs.cs_flags & libc::CPUSTATS_ONLINE) == 0 || out_idx >= self.core_count {
                continue;
            }
            let (u, ni, s, id) = (cs.cs_time[CP_USER], cs.cs_time[CP_NICE], cs.cs_time[CP_SYS], cs.cs_time[CP_IDLE]);
            sum[0] += u;
            sum[1] += ni;
            sum[2] += s;
            sum[3] += id;
            let tot = u + ni + s + id;
            glob_tot += tot;
            glob_idle += id;
            let dt = tot.saturating_sub(self.core_old_totals[j]);
            let di = id.saturating_sub(self.core_old_idles[j]);
            self.core_old_totals[j] = tot;
            self.core_old_idles[j] = id;
            let pct = if dt == 0 { 0 } else { (((dt.saturating_sub(di)) as f64 * 100.0) / dt as f64).round() as i64 };
            cpu.core_percent[out_idx].push(pct.clamp(0, 100), 40);
            out_idx += 1;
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
        cpu.total
            .push((((dt.saturating_sub(di)) as f64 * 100.0) / dt as f64).round().clamp(0.0, 100.0) as i64, hist_cap);

        if cfg.show_cpu_freq
            && let Some(mhz) = sysctl_val::<c_int>(&[libc::CTL_HW, libc::HW_CPUSPEED])
            && mhz > 0
        {
            cpu.cpu_hz = format!("{:.1} GHz", mhz as f64 / 1000.0);
        }
    }

    fn collect_gpus(&mut self, _cfg: &Config, _gpus: &mut GpuCollection, _max_width: usize) {}

    fn collect_mem(&mut self, cfg: &Config, mem: &mut MemInfo, max_width: usize) {
        let hist_cap = (max_width * 2).max(64);
        mem.total_mem = self.total_mem;
        mem.disks_changed = false;

        let mut uvm: libc::uvmexp = unsafe { std::mem::zeroed() };
        let mut sz = size_of::<libc::uvmexp>();
        let mut mib = [libc::CTL_VM, libc::VM_UVMEXP];
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 2, &mut uvm as *mut _ as *mut c_void, &mut sz, ptr::null_mut(), 0) }
            == 0
        {
            let ps = self.page_size;
            let active = (uvm.active as u64) * ps;
            let wired = (uvm.wired as u64) * ps;
            mem.used = active;
            mem.available = self.total_mem.saturating_sub(active + wired);
            mem.free = mem.available;
            mem.swap_total = (uvm.swpages as u64) * ps;
            mem.swap_used = (uvm.swpgonly as u64) * ps;
            mem.swap_free = mem.swap_total.saturating_sub(mem.swap_used);
        }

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
                    if matches!(fstype.as_ref(), "autofs" | "devfs" | "procfs" | "tmpfs" | "fdescfs") {
                        continue;
                    }
                    let mp = unsafe { CStr::from_ptr(e.f_mntonname.as_ptr()) }.to_string_lossy().into_owned();
                    let dev = unsafe { CStr::from_ptr(e.f_mntfromname.as_ptr()) }.to_string_lossy().into_owned();
                    found.push(mp.clone());
                    let d = mem.disks.entry(mp.clone()).or_insert_with(|| {
                        let name = PathBuf::from(&mp)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| if mp == "/" { "root".into() } else { mp.clone() });
                        DiskInfo { dev: PathBuf::from(dev), name, fstype: fstype.into_owned(), ..Default::default() }
                    });
                    if let Ok(c_mp) = CString::new(mp.as_str()) {
                        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
                        if unsafe { libc::statvfs(c_mp.as_ptr(), &mut vfs) } == 0 {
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
            let fset: FxHashSet<&str> = found.iter().map(|s| s.as_str()).collect();
            mem.disks.retain(|k, _| fset.contains(k.as_str()));
            mem.disks_order = found;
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
        let esz = size_of::<libc::kinfo_proc>() as c_int;
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0, esz, 0];
        let mut sz: usize = 0;
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 6, ptr::null_mut(), &mut sz, ptr::null_mut(), 0) } != 0 || sz == 0 {
            return;
        }
        let max_elems = (sz / esz as usize) + 64;
        mib[5] = max_elems as c_int;
        let mut buf = vec![0u8; max_elems * esz as usize];
        let mut got = buf.len();
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 6, buf.as_mut_ptr() as *mut c_void, &mut got, ptr::null_mut(), 0) }
            != 0
        {
            return;
        }
        let count = got / esz as usize;
        let kprocs = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const libc::kinfo_proc, count) };
        let cmult = if cfg.proc_per_core { self.core_count as f64 } else { 1.0 };
        let now_s = (now_ms() / 1000) as f64;
        let mut pid_idx: FxHashMap<u32, usize> = procs.procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
        self.seen_pids.clear();

        for kp in kprocs {
            if kp.p_pid < 1 {
                continue;
            }
            let pid = kp.p_pid as u32;
            let name = unsafe { CStr::from_ptr(kp.p_comm.as_ptr()) }.to_string_lossy();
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
                // OpenBSD KERN_PROC_ARGV writes NULL-terminated char* array pointing inside the same buffer
                let mut amib = [libc::CTL_KERN, libc::KERN_PROC_ARGS, kp.p_pid, libc::KERN_PROC_ARGV];
                let mut alen = 4096usize;
                let mut abuf = vec![0u8; alen];
                let mut cmd = String::new();
                if unsafe {
                    libc::sysctl(amib.as_mut_ptr(), 4, abuf.as_mut_ptr() as *mut c_void, &mut alen, ptr::null_mut(), 0)
                } == 0
                    && alen >= size_of::<*const c_char>()
                {
                    let base = abuf.as_ptr() as usize;
                    let end = base + alen;
                    let mut ptr_slot = abuf.as_ptr() as *const *const c_char;
                    while (ptr_slot as usize) + size_of::<*const c_char>() <= end {
                        let sptr = unsafe { *ptr_slot };
                        if sptr.is_null() {
                            break;
                        }
                        let addr = sptr as usize;
                        if addr >= base && addr < end {
                            if !cmd.is_empty() {
                                cmd.push(' ');
                            }
                            cmd.push_str(&unsafe { CStr::from_ptr(sptr) }.to_string_lossy());
                            if cmd.len() >= 1000 {
                                cmd.truncate(1000);
                                break;
                            }
                        }
                        ptr_slot = unsafe { ptr_slot.add(1) };
                    }
                }
                if cmd.is_empty() {
                    cmd = name.to_string();
                }
                let user = self.resolve_uid(kp.p_uid);
                let p = &mut procs.procs[idx];
                p.name = name.into_owned();
                p.cmd = cmd;
                p.ppid = kp.p_ppid.max(0) as u32;
                p.user = user;
                p.cpu_s = kp.p_ustart_sec as u64;
            }
            let cpu_t_us =
                (kp.p_uutime_sec + kp.p_ustime_sec) as u64 * 1_000_000 + (kp.p_uutime_usec + kp.p_ustime_usec) as u64;
            let p = &mut procs.procs[idx];
            p.threads = 1;
            p.mem = (kp.p_vm_rssize.max(0) as u64) * self.page_size;
            p.p_nice = kp.p_nice as i64 - 20;
            p.state = match kp.p_stat {
                1 => 'I',
                2 | 7 => 'R',
                3 => 'S',
                4 => 'T',
                5 => 'Z',
                6 => 'X',
                _ => 'W',
            };
            p.cpu_p = ((100.0 * kp.p_pctcpu as f64 / self.kfscale) * cmult).clamp(0.0, 100.0 * self.core_count as f64);
            p.cpu_c = ((cpu_t_us as f64) * self.clk_tck as f64 / 1_000_000.0) / (now_s - p.cpu_s as f64).max(1.0);
            p.cpu_t = cpu_t_us;
        }
        if !cfg.pause_proc_list {
            let seen = &self.seen_pids;
            procs.procs.retain(|p| seen.contains(&p.pid));
        }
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
