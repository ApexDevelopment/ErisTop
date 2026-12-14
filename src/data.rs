use std::collections::VecDeque;
use std::path::PathBuf;

use regex::Regex;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::config::Config;

// ---------------------------------------------------------------------------
// Bounded numeric history (thin wrapper around VecDeque<i64>)
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
pub struct History {
    buf: VecDeque<i64>,
}

impl History {
    pub fn with_capacity(cap: usize) -> Self {
        Self { buf: VecDeque::with_capacity(cap) }
    }

    #[inline]
    pub fn push(&mut self, val: i64, max_len: usize) {
        if max_len > 0 {
            while self.buf.len() >= max_len {
                self.buf.pop_front();
            }
        }
        self.buf.push_back(val);
    }

    #[inline]
    pub fn trim_to(&mut self, max_len: usize) {
        while self.buf.len() > max_len {
            self.buf.pop_front();
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    #[inline]
    pub fn last(&self) -> i64 {
        self.buf.back().copied().unwrap_or(0)
    }

    #[inline]
    pub fn get(&self, idx: usize) -> i64 {
        self.buf.get(idx).copied().unwrap_or(0)
    }

    pub fn avg_last(&self, n: usize) -> i64 {
        if self.buf.is_empty() || n == 0 {
            return 0;
        }
        let take = n.min(self.buf.len());
        let sum: i64 = self.buf.iter().rev().take(take).copied().sum();
        sum / take as i64
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, i64> {
        self.buf.iter()
    }
}

// ---------------------------------------------------------------------------
// CPU data
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuField {
    Total,
    User,
    Nice,
    System,
    Idle,
    Iowait,
    Irq,
    Softirq,
    Steal,
    Guest,
    GuestNice,
}

impl CpuField {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "total" => Some(Self::Total),
            "user" => Some(Self::User),
            "nice" => Some(Self::Nice),
            "system" => Some(Self::System),
            "idle" => Some(Self::Idle),
            "iowait" => Some(Self::Iowait),
            "irq" => Some(Self::Irq),
            "softirq" => Some(Self::Softirq),
            "steal" => Some(Self::Steal),
            "guest" => Some(Self::Guest),
            "guest_nice" => Some(Self::GuestNice),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BatteryInfo {
    pub present: bool,
    pub percent: i32,
    pub watts: f32,
    pub seconds: i64,
    pub status: String,
}

impl Default for BatteryInfo {
    fn default() -> Self {
        Self { present: false, percent: 0, watts: -1.0, seconds: -1, status: "unknown".into() }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CpuInfo {
    pub total: History,
    pub user: History,
    pub nice: History,
    pub system: History,
    pub idle: History,
    pub iowait: History,
    pub irq: History,
    pub softirq: History,
    pub steal: History,
    pub guest: History,
    pub guest_nice: History,

    pub core_percent: Vec<History>,
    pub temp: Vec<History>,
    pub temp_max: i64,
    pub load_avg: [f64; 3],
    pub usage_watts: f32,
    pub active_cpus: Option<Vec<i32>>,

    pub cpu_name: String,
    pub cpu_hz: String,
    pub core_count: usize,
    pub got_sensors: bool,
    pub cpu_temp_only: bool,
    pub supports_watts: bool,
    pub available_fields: Vec<String>,
    pub available_sensors: Vec<String>,
    pub battery: BatteryInfo,
    pub container_engine: Option<String>,
    pub uptime_secs: f64,
}

impl CpuInfo {
    pub fn field_history(&self, name: &str) -> &History {
        match CpuField::from_str(name) {
            Some(CpuField::User) => &self.user,
            Some(CpuField::Nice) => &self.nice,
            Some(CpuField::System) => &self.system,
            Some(CpuField::Idle) => &self.idle,
            Some(CpuField::Iowait) => &self.iowait,
            Some(CpuField::Irq) => &self.irq,
            Some(CpuField::Softirq) => &self.softirq,
            Some(CpuField::Steal) => &self.steal,
            Some(CpuField::Guest) => &self.guest,
            Some(CpuField::GuestNice) => &self.guest_nice,
            _ => &self.total,
        }
    }

    pub fn is_core_active(&self, core: i32) -> bool {
        match &self.active_cpus {
            None => true,
            Some(list) => list.contains(&core),
        }
    }
}

// ---------------------------------------------------------------------------
// GPU data
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
pub struct GpuSupported {
    pub gpu_utilization: bool,
    pub mem_utilization: bool,
    pub gpu_clock: bool,
    pub mem_clock: bool,
    pub pwr_usage: bool,
    pub pwr_state: bool,
    pub temp_info: bool,
    pub mem_total: bool,
    pub mem_used: bool,
    pub pcie_txrx: bool,
    pub encoder_utilization: bool,
    pub decoder_utilization: bool,
}

impl GpuSupported {
    pub fn box_height_offset(&self) -> i32 {
        (self.gpu_utilization as i32)
            + (self.pwr_usage as i32)
            + ((self.encoder_utilization || self.decoder_utilization) as i32)
            + ((self.mem_total || self.mem_used) as i32)
                * (1 + 2 * ((self.mem_total && self.mem_used) as i32) + 2 * (self.mem_utilization as i32))
    }
}

#[derive(Debug, Clone)]
pub struct GpuInfo {
    pub name: String,
    pub gpu_totals: History,
    pub gpu_vram_totals: History,
    pub gpu_pwr_totals: History,
    pub gpu_clock_speed: u32, // MHz
    pub pwr_usage: i64,       // mW
    pub pwr_max_usage: i64,   // mW
    pub pwr_state: i64,
    pub temp: History,
    pub temp_max: i64,
    pub mem_total: i64,
    pub mem_used: i64,
    pub mem_utilization_percent: History,
    pub mem_clock_speed: i64, // MHz
    pub pcie_tx: i64,         // KB/s (-1 if disabled)
    pub pcie_rx: i64,         // KB/s (-1 if disabled)
    pub encoder_utilization: i64,
    pub decoder_utilization: i64,
    pub supported: GpuSupported,
}

impl Default for GpuInfo {
    fn default() -> Self {
        let mut temp = History::with_capacity(20);
        temp.push(0, 20);
        let mut mem_util = History::with_capacity(64);
        mem_util.push(0, 64);
        Self {
            name: String::new(),
            gpu_totals: History::with_capacity(128),
            gpu_vram_totals: History::with_capacity(64),
            gpu_pwr_totals: History::with_capacity(64),
            gpu_clock_speed: 0,
            pwr_usage: 0,
            pwr_max_usage: 255_000,
            pwr_state: 32,
            temp,
            temp_max: 110,
            mem_total: 0,
            mem_used: 0,
            mem_utilization_percent: mem_util,
            mem_clock_speed: 0,
            pcie_tx: -1,
            pcie_rx: -1,
            encoder_utilization: 0,
            decoder_utilization: 0,
            supported: GpuSupported::default(),
        }
    }
}

impl GpuInfo {
    pub fn percent_history(&self, field: &str) -> &History {
        match field {
            "gpu-vram-totals" => &self.gpu_vram_totals,
            "gpu-pwr-totals" => &self.gpu_pwr_totals,
            _ => &self.gpu_totals,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GpuCollection {
    pub gpus: Vec<GpuInfo>,
    pub shared_average: History,
    pub shared_vram_total: History,
    pub shared_pwr_total: History,
    pub pwr_total_max: i64,
    pub height_offsets: Vec<i32>,
}

impl GpuCollection {
    pub fn shared_history(&self, field: &str) -> &History {
        match field {
            "gpu-vram-total" => &self.shared_vram_total,
            "gpu-pwr-total" => &self.shared_pwr_total,
            _ => &self.shared_average,
        }
    }

    pub fn recompute_offsets(&mut self) {
        self.height_offsets = self.gpus.iter().map(|g| g.supported.box_height_offset()).collect();
    }

    pub fn update_aggregates(&mut self, max_width: usize) {
        if self.gpus.is_empty() {
            return;
        }
        let mut avg = 0i64;
        let mut mem_used_sum = 0i64;
        let mut mem_total_sum = 0i64;
        let mut pwr_sum = 0i64;
        for gpu in &mut self.gpus {
            if gpu.supported.gpu_utilization && !gpu.gpu_totals.is_empty() {
                avg += gpu.gpu_totals.last();
            }
            if gpu.supported.mem_used {
                mem_used_sum += gpu.mem_used;
            }
            if gpu.supported.mem_total {
                mem_total_sum += gpu.mem_total;
            }
            if gpu.supported.pwr_usage {
                pwr_sum += gpu.pwr_usage;
            }
            if max_width > 0 {
                gpu.gpu_totals.trim_to(max_width * 2);
                gpu.mem_utilization_percent.trim_to(max_width);
                gpu.gpu_pwr_totals.trim_to(max_width);
                gpu.temp.trim_to(18);
                gpu.gpu_vram_totals.trim_to((max_width / 2).max(16));
            }
        }
        let trim_w = if max_width > 0 { max_width * 2 } else { 256 };
        self.shared_average.push(avg / self.gpus.len() as i64, trim_w);
        if mem_total_sum > 0 {
            let pct = ((mem_used_sum as f64 * 100.0) / mem_total_sum as f64).round() as i64;
            self.shared_vram_total.push(pct.clamp(0, 100), trim_w);
        }
        if self.pwr_total_max > 0 {
            let pct = ((pwr_sum as f64 * 100.0) / self.pwr_total_max as f64).round() as i64;
            self.shared_pwr_total.push(pct.clamp(0, 100), trim_w);
        }
    }
}

// ---------------------------------------------------------------------------
// Memory & Disks data
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct DiskInfo {
    pub dev: PathBuf,
    pub name: String,
    pub fstype: String,
    pub stat_path: PathBuf,
    pub total: i64,
    pub used: i64,
    pub free: i64,
    pub used_percent: i32,
    pub free_percent: i32,
    pub old_io: [i64; 3],
    pub io_read: History,
    pub io_write: History,
    pub io_activity: History,
}

#[derive(Debug, Clone, Default)]
pub struct MemInfo {
    pub total_mem: u64,
    pub used: u64,
    pub available: u64,
    pub cached: u64,
    pub free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_free: u64,
    pub has_swap: bool,

    pub used_pct: History,
    pub available_pct: History,
    pub cached_pct: History,
    pub free_pct: History,
    pub swap_used_pct: History,
    pub swap_free_pct: History,

    pub disks: FxHashMap<String, DiskInfo>,
    pub disks_order: Vec<String>,
    pub disk_ios: i32,
    pub disks_changed: bool,
}

impl MemInfo {
    pub fn stat_by_name(&self, name: &str) -> u64 {
        match name {
            "used" => self.used,
            "available" => self.available,
            "cached" => self.cached,
            "free" => self.free,
            "swap_total" => self.swap_total,
            "swap_used" => self.swap_used,
            "swap_free" => self.swap_free,
            _ => 0,
        }
    }

    pub fn pct_by_name(&self, name: &str) -> &History {
        match name {
            "used" => &self.used_pct,
            "available" => &self.available_pct,
            "cached" => &self.cached_pct,
            "free" => &self.free_pct,
            "swap_used" => &self.swap_used_pct,
            "swap_free" => &self.swap_free_pct,
            _ => &self.used_pct,
        }
    }

    pub fn apply_disks_order(&mut self, order_cfg: &str) {
        if order_cfg.trim().is_empty() || self.disks_order.len() < 2 {
            return;
        }
        let mut new_order = Vec::with_capacity(self.disks_order.len());
        for mp in order_cfg.split_whitespace() {
            if self.disks_order.iter().any(|d| d == mp) && !new_order.iter().any(|d| d == mp) {
                new_order.push(mp.to_string());
            }
        }
        for mp in &self.disks_order {
            if !new_order.iter().any(|d| d == mp) {
                new_order.push(mp.clone());
            }
        }
        self.disks_order = new_order;
    }
}

// ---------------------------------------------------------------------------
// Network data
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
pub struct NetStat {
    pub speed: u64,
    pub top: u64,
    pub total: u64,
    pub last: u64,
    pub offset: u64,
    pub rollover: u64,
}

#[derive(Debug, Clone, Default)]
pub struct NetIfaceInfo {
    pub download_bw: History,
    pub upload_bw: History,
    pub download: NetStat,
    pub upload: NetStat,
    pub ipv4: String,
    pub ipv6: String,
    pub connected: bool,
}

#[derive(Debug, Clone)]
pub struct NetState {
    pub nets: FxHashMap<String, NetIfaceInfo>,
    pub interfaces: Vec<String>,
    pub selected_iface: String,
    pub graph_max_down: u64,
    pub graph_max_up: u64,
    pub max_count_down: [i32; 2],
    pub max_count_up: [i32; 2],
    pub rescale: bool,
    pub last_timestamp_ms: u64,
    pub needs_redraw: bool,
}

impl Default for NetState {
    fn default() -> Self {
        Self {
            nets: FxHashMap::default(),
            interfaces: Vec::new(),
            selected_iface: String::new(),
            graph_max_down: 10 << 10,
            graph_max_up: 10 << 10,
            max_count_down: [0, 0],
            max_count_up: [0, 0],
            rescale: true,
            last_timestamp_ms: 0,
            needs_redraw: false,
        }
    }
}

impl NetState {
    pub fn current(&self) -> Option<&NetIfaceInfo> {
        self.nets.get(&self.selected_iface)
    }

    pub fn update_counters(
        &mut self,
        ifaces_data: &[(String, bool, String, String, u64, u64)],
        now_ms: u64,
        cfg: &Config,
        max_width: usize,
    ) {
        let dt_ms = if self.last_timestamp_ms == 0 || now_ms <= self.last_timestamp_ms {
            cfg.update_ms.max(100) as u64
        } else {
            now_ms - self.last_timestamp_ms
        };
        let dt_sec = (dt_ms as f64 / 1000.0).max(0.001);
        let hist_cap = (max_width * 2).max(64);

        self.interfaces.clear();
        for (name, connected, ipv4, ipv6, rx, tx) in ifaces_data {
            self.interfaces.push(name.clone());
            let entry = self.nets.entry(name.clone()).or_default();
            entry.connected = *connected;
            entry.ipv4.clone_from(ipv4);
            entry.ipv6.clone_from(ipv6);

            let first_sample = self.last_timestamp_ms == 0 && entry.download.last == 0 && entry.upload.last == 0;
            for (is_down, val) in [(true, *rx), (false, *tx)] {
                let st = if is_down { &mut entry.download } else { &mut entry.upload };
                let bw = if is_down { &mut entry.download_bw } else { &mut entry.upload_bw };
                if first_sample {
                    st.last = val;
                    st.total = val;
                    st.speed = 0;
                    bw.push(0, hist_cap);
                    continue;
                }
                if val < st.last {
                    st.rollover = st.rollover.saturating_add(st.last);
                    st.last = 0;
                }
                if st.rollover.checked_add(val).is_none() {
                    st.rollover = 0;
                    st.last = 0;
                }
                let delta = val.saturating_sub(st.last);
                let speed = ((delta as f64) / dt_sec).round() as u64;
                st.speed = speed;
                if speed > st.top {
                    st.top = speed;
                }
                let abs_total = val.saturating_add(st.rollover);
                if st.offset > abs_total {
                    st.offset = 0;
                }
                st.total = abs_total - st.offset;
                st.last = val;
                bw.push(speed as i64, hist_cap);
            }

            if cfg.net_auto && self.selected_iface == *name {
                let d_speed = entry.download.speed;
                let u_speed = entry.upload.speed;
                if !(cfg.net_sync && d_speed < u_speed) {
                    if d_speed > self.graph_max_down {
                        self.max_count_down[0] += 1;
                        self.max_count_down[1] = (self.max_count_down[1] - 1).max(0);
                    } else if self.graph_max_down > (10 << 10) && d_speed < self.graph_max_down / 10 {
                        self.max_count_down[1] += 1;
                        self.max_count_down[0] = (self.max_count_down[0] - 1).max(0);
                    }
                }
                if !(cfg.net_sync && u_speed < d_speed) {
                    if u_speed > self.graph_max_up {
                        self.max_count_up[0] += 1;
                        self.max_count_up[1] = (self.max_count_up[1] - 1).max(0);
                    } else if self.graph_max_up > (10 << 10) && u_speed < self.graph_max_up / 10 {
                        self.max_count_up[1] += 1;
                        self.max_count_up[0] = (self.max_count_up[0] - 1).max(0);
                    }
                }
            }
        }

        // Prune vanished interfaces
        if self.nets.len() > self.interfaces.len() {
            let valid: FxHashSet<&str> = self.interfaces.iter().map(|s| s.as_str()).collect();
            self.nets.retain(|k, _| valid.contains(k.as_str()));
        }
        self.last_timestamp_ms = now_ms;

        self.ensure_selected_and_scale(cfg);
    }

    pub fn ensure_selected_and_scale(&mut self, cfg: &Config) {
        if self.nets.is_empty() {
            return;
        }
        if self.selected_iface.is_empty() || !self.interfaces.iter().any(|i| i == &self.selected_iface) {
            self.max_count_down = [0, 0];
            self.max_count_up = [0, 0];
            self.needs_redraw = true;
            if cfg.net_auto {
                self.rescale = true;
            }
            if !cfg.net_iface.is_empty() && self.interfaces.iter().any(|i| i == &cfg.net_iface) {
                self.selected_iface = cfg.net_iface.clone();
            } else {
                let mut sorted = self.interfaces.clone();
                sorted.sort_by(|a, b| {
                    let ta = self.nets.get(a).map(|n| n.download.total + n.upload.total).unwrap_or(0);
                    let tb = self.nets.get(b).map(|n| n.download.total + n.upload.total).unwrap_or(0);
                    tb.cmp(&ta)
                });
                self.selected_iface.clear();
                // Prefer connected non-loopback interfaces with highest traffic first
                for iface in &sorted {
                    if !iface.starts_with("lo") && self.nets.get(iface).is_some_and(|n| n.connected) {
                        self.selected_iface = iface.clone();
                        break;
                    }
                }
                if self.selected_iface.is_empty() {
                    for iface in &sorted {
                        if self.nets.get(iface).is_some_and(|n| n.connected) {
                            self.selected_iface = iface.clone();
                            break;
                        }
                    }
                }
                if self.selected_iface.is_empty()
                    && let Some(first) = sorted.first()
                {
                    self.selected_iface = first.clone();
                }
            }
        }

        if cfg.net_auto
            && let Some(cur) = self.nets.get(&self.selected_iface)
        {
            let mut synced = false;
            for is_down in [true, false] {
                let counts = if is_down { &mut self.max_count_down } else { &mut self.max_count_up };
                for sel in [0usize, 1usize] {
                    if self.rescale || counts[sel] >= 5 {
                        let bw = if is_down { &cur.download_bw } else { &cur.upload_bw };
                        let st = if is_down { &cur.download } else { &cur.upload };
                        let avg = if bw.len() > 5 { bw.avg_last(5) as u64 } else { st.speed };
                        let mult = if sel == 0 { 1.3 } else { 3.0 };
                        let new_max = ((avg as f64 * mult) as u64).max(10 << 10);
                        if is_down {
                            self.graph_max_down = new_max;
                            self.max_count_down = [0, 0];
                        } else {
                            self.graph_max_up = new_max;
                            self.max_count_up = [0, 0];
                        }
                        self.needs_redraw = true;
                        if cfg.net_sync {
                            self.graph_max_down = new_max;
                            self.graph_max_up = new_max;
                            self.max_count_down = [0, 0];
                            self.max_count_up = [0, 0];
                            synced = true;
                        }
                        break;
                    }
                }
                if synced {
                    break;
                }
            }
        }
        self.rescale = false;
    }

    pub fn toggle_zero(&mut self) {
        if let Some(ndev) = self.nets.get_mut(&self.selected_iface) {
            if ndev.download.offset + ndev.upload.offset > 0 {
                ndev.download.offset = 0;
                ndev.upload.offset = 0;
            } else {
                ndev.download.offset = ndev.download.last.saturating_add(ndev.download.rollover);
                ndev.upload.offset = ndev.upload.last.saturating_add(ndev.upload.rollover);
            }
            ndev.download.total =
                ndev.download.last.saturating_add(ndev.download.rollover).saturating_sub(ndev.download.offset);
            ndev.upload.total =
                ndev.upload.last.saturating_add(ndev.upload.rollover).saturating_sub(ndev.upload.offset);
        }
    }
}

// ---------------------------------------------------------------------------
// Processes data + Sorting + Filtering + Tree Generation
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmd: String,
    pub short_cmd: String,
    pub user: String,
    pub threads: usize,
    pub mem: u64,
    pub cpu_p: f64,
    pub cpu_c: f64,
    pub state: char,
    pub p_nice: i64,
    pub cpu_s: u64, // start time (platform unit)
    pub cpu_t: u64, // cumulative cpu ticks/ns
    pub death_time: u64,
    pub prefix: String,
    pub depth: usize,
    pub tree_index: usize,
    pub collapsed: bool,
    pub filtered: bool,
}

#[derive(Debug, Clone)]
pub struct DetailedProc {
    pub last_pid: u32,
    pub skip_smaps: bool,
    pub entry: ProcInfo,
    pub elapsed: String,
    pub parent: String,
    pub status: String,
    pub io_read: String,
    pub io_write: String,
    pub memory: String,
    pub first_mem: i64,
    pub cpu_percent: History,
    pub mem_bytes: History,
}

impl Default for DetailedProc {
    fn default() -> Self {
        Self {
            last_pid: 0,
            skip_smaps: true,
            entry: ProcInfo::default(),
            elapsed: String::new(),
            parent: String::new(),
            status: String::new(),
            io_read: String::new(),
            io_write: String::new(),
            memory: String::new(),
            first_mem: -1,
            cpu_percent: History::with_capacity(64),
            mem_bytes: History::with_capacity(64),
        }
    }
}

#[derive(Debug, Default)]
pub struct CompiledFilter {
    raw: String,
    lower: String,
    regex: Option<Regex>,
    invalid_regex: bool,
}

impl CompiledFilter {
    pub fn update(&mut self, filter: &str) -> bool {
        if self.raw == filter {
            return false;
        }
        self.raw.clear();
        self.raw.push_str(filter);
        self.regex = None;
        self.invalid_regex = false;
        self.lower.clear();

        if let Some(pat) = filter.strip_prefix('!') {
            if !pat.is_empty() {
                match Regex::new(pat) {
                    Ok(re) => self.regex = Some(re),
                    Err(_) => self.invalid_regex = true,
                }
            }
        } else {
            self.lower = filter.to_ascii_lowercase();
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    pub fn matches(&self, proc: &ProcInfo) -> bool {
        if self.raw.is_empty() {
            return true;
        }
        if self.raw.starts_with('!') {
            if self.raw.len() == 1 {
                return true;
            }
            if self.invalid_regex {
                return false;
            }
            if let Some(re) = &self.regex {
                let mut buf = itoa::Buffer::new();
                let pid_s = buf.format(proc.pid);
                return re.is_match(pid_s)
                    || re.is_match(&proc.name)
                    || re.is_match(&proc.cmd)
                    || re.is_match(&proc.user);
            }
            return false;
        }

        let mut buf = itoa::Buffer::new();
        let pid_s = buf.format(proc.pid);
        pid_s.contains(&self.raw)
            || contains_ascii_ic(&proc.name, &self.lower)
            || contains_ascii_ic(&proc.cmd, &self.lower)
            || contains_ascii_ic(&proc.user, &self.lower)
    }
}

#[inline]
fn contains_ascii_ic(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    let first = n[0];
    let limit = h.len() - n.len();
    for i in 0..=limit {
        if h[i].to_ascii_lowercase() == first {
            let mut matched = true;
            for j in 1..n.len() {
                if h[i + j].to_ascii_lowercase() != n[j] {
                    matched = false;
                    break;
                }
            }
            if matched {
                return true;
            }
        }
    }
    false
}

pub fn proc_state_str(ch: char) -> &'static str {
    match ch {
        'R' => "Running",
        'S' => "Sleeping",
        'I' => "Idle",
        'D' => "Waiting",
        'Z' => "Zombie",
        'T' => "Stopped",
        't' => "Tracing",
        'X' | 'x' => "Dead",
        'K' => "Wakekill",
        'P' => "Parked",
        _ => "Unknown",
    }
}

pub fn sort_procs(procs: &mut [ProcInfo], sorting: &str, reverse: bool, tree: bool) {
    let cmp_ord = |a: &ProcInfo, b: &ProcInfo| -> std::cmp::Ordering {
        let ord = match sorting {
            "pid" => b.pid.cmp(&a.pid),
            "name" => a.name.cmp(&b.name),
            "command" => a.cmd.cmp(&b.cmd),
            "threads" => b.threads.cmp(&a.threads),
            "user" => a.user.cmp(&b.user),
            "memory" => b.mem.cmp(&a.mem),
            "cpu direct" => b.cpu_p.total_cmp(&a.cpu_p),
            _ => b.cpu_c.total_cmp(&a.cpu_c), // "cpu lazy"
        };
        if reverse { ord.reverse() } else { ord }
    };
    procs.sort_by(cmp_ord);

    // "cpu lazy" burst-boost matching upstream btop
    if !tree && !reverse && sorting == "cpu lazy" {
        let mut max_p = 10.0f64;
        let mut target = 30.0f64;
        let mut x = 0usize;
        let mut offset = 0usize;
        for i in 0..procs.len() {
            if i <= 5 && procs[i].cpu_p > max_p {
                max_p = procs[i].cpu_p;
            } else if i == 6 {
                target = if max_p > 30.0 { max_p } else { 10.0 };
            }
            if i == offset && procs[i].cpu_p > 30.0 {
                offset += 1;
            } else if procs[i].cpu_p > target {
                procs[offset..=i].rotate_right(1);
                x += 1;
                if x > 10 {
                    break;
                }
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct ProcState {
    pub procs: Vec<ProcInfo>,
    pub detailed: DetailedProc,
    pub numpids: usize,
    pub filter_found: usize,
    pub dead_procs: FxHashSet<u32>,
    pub compiled_filter: CompiledFilter,
    pub current_sort: String,
    pub current_rev: bool,
    pub is_tree_mode: bool,

    // Tree actions requested by input
    pub collapse_pid: Option<u32>,
    pub expand_pid: Option<u32>,
    pub toggle_children_pid: Option<u32>,
    pub collapse_all_req: bool,
    pub detailed_redraw_req: bool,
}

struct TreeNode {
    idx: usize,
    children: Vec<TreeNode>,
}

impl ProcState {
    pub fn post_process(&mut self, cfg: &mut Config, no_update: bool, select_max: i32) {
        let filter_changed = self.compiled_filter.update(&cfg.proc_filter);
        let should_filter = filter_changed || !no_update;
        let sorted_change =
            cfg.proc_sorting != self.current_sort || cfg.proc_reversed != self.current_rev || filter_changed;
        let tree_mode_change = cfg.proc_tree != self.is_tree_mode;

        if sorted_change {
            self.current_sort.clone_from(&cfg.proc_sorting);
            self.current_rev = cfg.proc_reversed;
        }
        if tree_mode_change {
            self.is_tree_mode = cfg.proc_tree;
        }

        if should_filter {
            self.filter_found = 0;
            for p in &mut self.procs {
                if !cfg.proc_tree && !self.compiled_filter.is_empty() {
                    if !self.compiled_filter.matches(p) {
                        p.filtered = true;
                        self.filter_found += 1;
                    } else {
                        p.filtered = false;
                    }
                } else {
                    p.filtered = false;
                }
            }
        }

        if sorted_change || tree_mode_change || (!no_update && !cfg.pause_proc_list) {
            sort_procs(&mut self.procs, &cfg.proc_sorting, cfg.proc_reversed, cfg.proc_tree);
        }

        if cfg.proc_tree && (!no_update || should_filter || sorted_change || tree_mode_change || self.has_tree_action())
        {
            self.build_tree(cfg, no_update, should_filter, sorted_change, tree_mode_change, select_max);
        }

        self.numpids = if cfg.proc_tree {
            let max_idx = self.procs.len();
            self.procs.iter().filter(|p| !p.filtered && p.tree_index < max_idx).count()
        } else {
            self.procs.len().saturating_sub(self.filter_found)
        };
    }

    fn has_tree_action(&self) -> bool {
        self.collapse_pid.is_some()
            || self.expand_pid.is_some()
            || self.toggle_children_pid.is_some()
            || self.collapse_all_req
    }

    fn build_tree(
        &mut self,
        cfg: &mut Config,
        no_update: bool,
        should_filter: bool,
        sorted_change: bool,
        tree_mode_change: bool,
        select_max: i32,
    ) {
        let mut locate_selection = false;

        if let Some(pid) = self.toggle_children_pid.take() {
            for p in &mut self.procs {
                if p.ppid == pid {
                    p.collapsed = !p.collapsed;
                }
            }
            if cfg.proc_selected > 0 {
                locate_selection = true;
            }
        }

        if self.collapse_pid.is_some() || self.expand_pid.is_some() {
            let target = self.collapse_pid.or(self.expand_pid).unwrap();
            let toggle = self.collapse_pid == self.expand_pid;
            if let Some(p) = self.procs.iter_mut().find(|p| p.pid == target) {
                if toggle {
                    p.collapsed = !p.collapsed;
                } else {
                    p.collapsed = self.collapse_pid.is_some();
                }
                if cfg.proc_selected > 0 {
                    locate_selection = true;
                }
            }
            self.collapse_pid = None;
            self.expand_pid = None;
        }

        if self.collapse_all_req {
            self.collapse_all_req = false;
            self.toggle_tree_collapse();
            if cfg.proc_selected > 0 {
                locate_selection = true;
            }
        }

        if self.procs.is_empty() {
            self.filter_found = 0;
            return;
        }

        if should_filter || !self.compiled_filter.is_empty() {
            self.filter_found = 0;
        }

        // Normalize orphan ppids to 0
        if !cfg.pause_proc_list {
            let pid_set: FxHashSet<u32> = self.procs.iter().map(|p| p.pid).collect();
            for p in &mut self.procs {
                if p.ppid != 0 && !pid_set.contains(&p.ppid) {
                    p.ppid = 0;
                }
            }
        }

        // Auto-collapse oversized parents when entering tree mode
        if tree_mode_change && cfg.proc_tree_auto_collapse > 0 {
            let threshold = cfg.proc_tree_auto_collapse as usize;
            let mut child_counts: FxHashMap<u32, usize> = FxHashMap::default();
            for p in &self.procs {
                *child_counts.entry(p.ppid).or_insert(0) += 1;
            }
            let min_ppid = self.procs.iter().map(|p| p.ppid).min().unwrap_or(0);
            let root_pids: FxHashSet<u32> = self.procs.iter().filter(|p| p.ppid == min_ppid).map(|p| p.pid).collect();
            for p in &mut self.procs {
                if p.ppid == min_ppid || root_pids.contains(&p.ppid) {
                    continue;
                }
                if child_counts.get(&p.pid).copied().unwrap_or(0) >= threshold {
                    p.collapsed = true;
                }
            }
        }

        // Build adjacency map preserving existing sort order! O(N) instead of repeated equal_range!
        let mut children_map: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
        let mut min_ppid = u32::MAX;
        for (i, p) in self.procs.iter().enumerate() {
            if p.ppid < min_ppid {
                min_ppid = p.ppid;
            }
            children_map.entry(p.ppid).or_default().push(i);
        }

        let roots_indices = children_map.remove(&min_ppid).unwrap_or_default();
        let mut tree_roots = Vec::with_capacity(roots_indices.len());
        let mut visited = vec![false; self.procs.len()];

        for idx in roots_indices {
            if let Some(node) = self.gen_tree_node(
                idx,
                &mut children_map,
                &mut visited,
                0,
                false,
                false,
                no_update,
                should_filter,
                cfg.proc_aggregate,
            ) {
                tree_roots.push(node);
            }
        }

        let index_max = self.procs.len();
        let paused_sort = cfg.pause_proc_list && !(sorted_change || tree_mode_change);
        let mut c_index = 0usize;
        Self::sort_tree_nodes(
            &mut tree_roots,
            &mut self.procs,
            &cfg.proc_sorting,
            cfg.proc_reversed,
            paused_sort,
            &mut c_index,
            index_max,
            false,
        );

        let root_count = tree_roots.len();
        for (i, node) in tree_roots.iter().enumerate() {
            Self::collect_prefixes(node, &mut self.procs, i + 1 == root_count, "");
        }

        self.procs.sort_by_key(|p| p.tree_index);

        if locate_selection && let Some(p) = self.procs.iter().find(|p| p.pid as i32 == cfg.selected_pid) {
            let loc = p.tree_index as i32;
            if cfg.proc_start >= loc || cfg.proc_start <= loc - select_max {
                cfg.proc_start = (loc - 1).max(0);
            }
            cfg.proc_selected = loc - cfg.proc_start + 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn gen_tree_node(
        &mut self,
        idx: usize,
        children_map: &mut FxHashMap<u32, Vec<usize>>,
        visited: &mut [bool],
        mut cur_depth: usize,
        collapsed: bool,
        mut found: bool,
        no_update: bool,
        should_filter: bool,
        proc_aggregate: bool,
    ) -> Option<TreeNode> {
        if visited[idx] {
            return None;
        }
        visited[idx] = true;

        let mut filtering = false;
        if !found && (should_filter || !self.compiled_filter.is_empty()) {
            if !self.compiled_filter.matches(&self.procs[idx]) {
                filtering = true;
                self.procs[idx].filtered = true;
                self.filter_found += 1;
            } else {
                found = true;
                cur_depth = 0;
            }
        } else {
            self.procs[idx].filtered = false;
        }

        self.procs[idx].depth = cur_depth;
        if !collapsed && !filtering {
            let p = &mut self.procs[idx];
            if p.short_cmd.is_empty() && !p.cmd.is_empty() {
                let first_tok = p.cmd.split(' ').next().unwrap_or("");
                let base = first_tok.rsplit('/').next().unwrap_or(first_tok);
                p.short_cmd = base.to_string();
            }
        } else {
            self.procs[idx].tree_index = self.procs.len();
        }

        let pid = self.procs[idx].pid;
        let is_collapsed = collapsed || self.procs[idx].collapsed;
        let child_indices = children_map.remove(&pid).unwrap_or_default();
        let mut child_nodes = Vec::with_capacity(child_indices.len());

        for c_idx in child_indices {
            if collapsed && !filtering {
                self.procs[idx].filtered = true;
            }
            if let Some(child_node) = self.gen_tree_node(
                c_idx,
                children_map,
                visited,
                cur_depth + 1,
                is_collapsed,
                found,
                no_update,
                should_filter,
                proc_aggregate,
            ) {
                let child_state = self.procs[c_idx].state;
                let (c_cpu_p, c_cpu_c, c_mem, c_threads) = (
                    self.procs[c_idx].cpu_p,
                    self.procs[c_idx].cpu_c,
                    self.procs[c_idx].mem,
                    self.procs[c_idx].threads,
                );
                if !no_update && !filtering && is_collapsed {
                    if child_state != 'X' {
                        let parent = &mut self.procs[idx];
                        parent.cpu_p += c_cpu_p;
                        parent.cpu_c += c_cpu_c;
                        parent.mem += c_mem;
                        parent.threads += c_threads;
                    }
                    if !self.procs[c_idx].filtered {
                        self.filter_found += 1;
                        self.procs[c_idx].filtered = true;
                    }
                } else if !no_update && proc_aggregate && child_state != 'X' {
                    let parent = &mut self.procs[idx];
                    parent.cpu_p += c_cpu_p;
                    parent.cpu_c += c_cpu_c;
                    parent.mem += c_mem;
                    parent.threads += c_threads;
                }
                child_nodes.push(child_node);
            }
        }

        Some(TreeNode { idx, children: child_nodes })
    }

    #[allow(clippy::too_many_arguments)]
    fn sort_tree_nodes(
        nodes: &mut [TreeNode],
        procs: &mut [ProcInfo],
        sorting: &str,
        reverse: bool,
        paused: bool,
        c_index: &mut usize,
        index_max: usize,
        collapsed: bool,
    ) {
        if nodes.len() > 1 && !paused {
            match sorting {
                "threads" | "memory" | "cpu direct" | "cpu lazy" => {
                    nodes.sort_by(|a, b| {
                        let pa = &procs[a.idx];
                        let pb = &procs[b.idx];
                        let ord = match sorting {
                            "threads" => pb.threads.cmp(&pa.threads),
                            "memory" => pb.mem.cmp(&pa.mem),
                            "cpu direct" => pb.cpu_p.total_cmp(&pa.cpu_p),
                            _ => pb.cpu_c.total_cmp(&pa.cpu_c),
                        };
                        if reverse { ord.reverse() } else { ord }
                    });
                }
                _ => {}
            }
        }
        for node in nodes.iter_mut() {
            let p = &mut procs[node.idx];
            if collapsed || p.filtered {
                p.tree_index = index_max;
            } else {
                p.tree_index = *c_index;
                *c_index += 1;
            }
            let child_collapsed = collapsed || p.collapsed || p.tree_index == index_max;
            if !node.children.is_empty() {
                Self::sort_tree_nodes(
                    &mut node.children,
                    procs,
                    sorting,
                    reverse,
                    paused,
                    c_index,
                    index_max,
                    child_collapsed,
                );
            }
        }
    }

    fn collect_prefixes(node: &TreeNode, procs: &mut [ProcInfo], is_last: bool, header: &str) {
        let is_filtered = procs[node.idx].filtered;
        if is_filtered {
            procs[node.idx].depth = 0;
        }
        let has_children = !node.children.empty_or_all_missing();
        procs[node.idx].prefix = if has_children {
            format!("{header}{}", if procs[node.idx].collapsed { "[+]─" } else { "[-]─" })
        } else {
            format!("{header}{}", if is_last { " └─" } else { " ├─" })
        };
        let child_header =
            if is_filtered { String::new() } else { format!("{header}{}", if is_last { "   " } else { " │ " }) };
        let len = node.children.len();
        for (i, ch) in node.children.iter().enumerate() {
            Self::collect_prefixes(ch, procs, i + 1 == len, &child_header);
        }
    }

    fn toggle_tree_collapse(&mut self) {
        let mut pid_set = FxHashSet::default();
        let mut parent_pids = FxHashSet::default();
        for p in &self.procs {
            pid_set.insert(p.pid);
            parent_pids.insert(p.ppid);
        }
        let do_collapse =
            self.procs.iter().any(|p| parent_pids.contains(&p.pid) && pid_set.contains(&p.ppid) && !p.collapsed);
        for p in &mut self.procs {
            if !pid_set.contains(&p.ppid) {
                continue;
            }
            p.collapsed = do_collapse;
        }
    }
}

trait VecEmptyExt {
    fn empty_or_all_missing(&self) -> bool;
}

impl VecEmptyExt for Vec<TreeNode> {
    fn empty_or_all_missing(&self) -> bool {
        self.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Formatting utilities (100% btop parity)
// ---------------------------------------------------------------------------
pub fn sec_to_dhms(seconds: u64, no_days: bool, no_seconds: bool) -> String {
    let days = seconds / 86_400;
    let rem = seconds % 86_400;
    let hours = rem / 3600;
    let minutes = (rem % 3600) / 60;
    let secs = rem % 60;
    let mut out = String::with_capacity(16);
    if !no_days && days > 0 {
        let mut b = itoa::Buffer::new();
        out.push_str(b.format(days));
        out.push_str("d ");
    }
    if hours < 10 {
        out.push('0');
    }
    let mut b = itoa::Buffer::new();
    out.push_str(b.format(hours));
    out.push(':');
    if minutes < 10 {
        out.push('0');
    }
    out.push_str(b.format(minutes));
    if !no_seconds {
        out.push(':');
        if secs < 10 {
            out.push('0');
        }
        out.push_str(b.format(secs));
    }
    out
}

pub fn floating_humanizer(
    value: u64,
    shorten: bool,
    mut start: usize,
    bit: bool,
    per_second: bool,
    cfg: &Config,
) -> String {
    const MEBI_BIT: [&str; 11] = ["bit", "Kib", "Mib", "Gib", "Tib", "Pib", "Eib", "Zib", "Yib", "Rib", "Qib"];
    const MEBI_BYTE: [&str; 11] = ["Byte", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB", "RiB", "QiB"];
    const MEGA_BIT: [&str; 11] = ["bit", "kb", "Mb", "Gb", "Tb", "Pb", "Eb", "Zb", "Yb", "Rb", "Qb"];
    const MEGA_BYTE: [&str; 11] = ["Byte", "kB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB", "RB", "QB"];

    let mut mega = cfg.base_10_sizes;
    if bit && per_second {
        match cfg.base_10_bitrate.as_str() {
            "True" => mega = true,
            "False" => mega = false,
            _ => {}
        }
    }

    let units = match (bit, mega) {
        (true, true) => &MEGA_BIT,
        (true, false) => &MEBI_BIT,
        (false, true) => &MEGA_BYTE,
        (false, false) => &MEBI_BYTE,
    };

    let mut val_d = (value as f64) * if bit { 8.0 } else { 1.0 };
    if mega {
        while val_d >= 999.5 && start + 1 < units.len() {
            val_d /= 1000.0;
            start += 1;
        }
    } else {
        while val_d >= 1023.5 && start + 1 < units.len() {
            val_d /= 1024.0;
            start += 1;
        }
    }
    start = start.min(units.len() - 1);

    let mut out = if shorten {
        let mut s = if (val_d * 100.0).round() / 100.0 >= 9.95 { format!("{val_d:.0}") } else { format!("{val_d:.1}") };
        if let Some(first) = units[start].chars().next() {
            s.push(first);
        }
        s
    } else {
        let mut s = if start == 0 || (val_d * 10.0).round() / 10.0 >= 99.95 {
            format!("{val_d:.0}")
        } else if (val_d * 100.0).round() / 100.0 >= 9.995 {
            format!("{val_d:.1}")
        } else {
            format!("{val_d:.2}")
        };
        s.push(' ');
        if start == 0 && per_second {
            s.push_str(if bit { "b" } else { "B" });
        } else {
            s.push_str(units[start]);
        }
        s
    };

    if per_second {
        out.push_str(if bit { "ps" } else { "/s" });
    }
    out
}

pub fn celsius_to(celsius: i64, scale: &str) -> (i64, &'static str) {
    match scale {
        "fahrenheit" => (((celsius as f64) * 1.8 + 32.0).round() as i64, "°F"),
        "kelvin" => (((celsius as f64) + 273.15).round() as i64, "K "),
        "rankine" => (((celsius as f64) * 1.8 + 491.67).round() as i64, "°R"),
        _ => (celsius, "°C"),
    }
}

pub fn trim_cpu_name(raw: &str) -> String {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let mut name = String::new();

    if (raw.contains("Xeon") || words.contains(&"Duo")) && words.contains(&"CPU") {
        if let Some(pos) = words.iter().position(|&w| w == "CPU")
            && pos + 1 < words.len()
            && !words[pos + 1].ends_with(')')
        {
            name = words[pos + 1].to_string();
        }
    } else if let Some(ryz_pos) = words.iter().position(|&w| w == "Ryzen") {
        name.push_str("Ryzen");
        let mut tokens = 0;
        for &p in &words[ryz_pos + 1..] {
            if tokens >= 2 {
                break;
            }
            if !matches!(p, "AI" | "PRO" | "H" | "HX") {
                tokens += 1;
            }
            name.push(' ');
            name.push_str(p);
        }
    } else if raw.contains("Intel")
        && words.contains(&"CPU")
        && let Some(pos) = words.iter().position(|&w| w == "CPU")
        && pos + 1 < words.len()
        && !words[pos + 1].ends_with(')')
        && words[pos + 1] != "@"
    {
        name = words[pos + 1].to_string();
    }

    if name.is_empty() && !words.is_empty() {
        for &w in &words {
            if w == "@" {
                break;
            }
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(w);
        }
        for strip in ["Processor", "CPU", "(R)", "(TM)", "Intel", "AMD", "Apple", "Core"] {
            name = name.replace(strip, "");
            while name.contains("  ") {
                name = name.replace("  ", " ");
            }
        }
        name = name.trim().to_string();
    }
    name
}

pub fn detect_container() -> Option<String> {
    if std::path::Path::new("/run/.containerenv").exists() {
        return Some("podman".into());
    }
    if std::path::Path::new("/.dockerenv").exists() {
        return Some("docker".into());
    }
    if let Ok(content) = std::fs::read_to_string("/run/systemd/container")
        && let Some(first) = content.split_whitespace().next()
    {
        return Some(first.to_string());
    }
    None
}

pub fn hostname() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
        if rc == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            return String::from_utf8_lossy(&buf[..end]).into_owned();
        }
    }
    std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).unwrap_or_default()
}

pub fn username() -> String {
    std::env::var("LOGNAME")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("USER").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("USERNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_default()
}

pub fn strftime_now(fmt: &str) -> String {
    #[cfg(unix)]
    {
        let Ok(c_fmt) = std::ffi::CString::new(fmt) else {
            return fmt.to_string();
        };
        let mut now: libc::time_t = 0;
        unsafe { libc::time(&mut now) };
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ptr = unsafe { libc::localtime_r(&now, &mut tm) };
        if ptr.is_null() {
            return String::new();
        }
        let mut buf = [0u8; 128];
        let n = unsafe { libc::strftime(buf.as_mut_ptr() as *mut libc::c_char, buf.len(), c_fmt.as_ptr(), &tm) };
        if n > 0 {
            return String::from_utf8_lossy(&buf[..n]).into_owned();
        }
        String::new()
    }
    #[cfg(not(unix))]
    {
        // Basic fallback for Windows formatting HH:MM:SS
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let h = (secs / 3600) % 24;
        let m = (secs / 60) % 60;
        let s = secs % 60;
        fmt.replace("%X", &format!("{h:02}:{m:02}:{s:02}"))
            .replace("%H", &format!("{h:02}"))
            .replace("%M", &format!("{m:02}"))
            .replace("%S", &format!("{s:02}"))
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
