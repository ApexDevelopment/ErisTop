use rustc_hash::FxHashMap;

use crate::cli::VERSION;
use crate::config::Config;
use crate::data::{
    CpuInfo, GpuCollection, GpuInfo, History, MemInfo, NetIfaceInfo, NetState, ProcState, celsius_to,
    floating_humanizer, hostname, sec_to_dhms, strftime_now, username,
};
use crate::input::{InputState, MouseLoc};
use crate::term::{
    self, char_count, display_width, fx, luresize, mv_d, mv_l, mv_r, mv_to, mv_u, push_cjust, push_int, push_ljust,
    push_repeat, push_rjust, push_spaces, push_trans, replace_ascii_control, symbols, term_seq, uresize,
};
use crate::theme::{self, Gradient, Theme};

// ---------------------------------------------------------------------------
// Iconic 6-line red gradient "etop" banner (matching btop++ geometry & palette)
// ---------------------------------------------------------------------------
pub const BANNER_SRC: [(&str, &str); 6] = [
    ("#E62525", "███████╗████████╗ ██████╗ ██████╗"),
    ("#CD2121", "██╔════╝╚══██╔══╝██╔═══██╗██╔══██╗"),
    ("#B31D1D", "█████╗     ██║   ██║   ██║██████╔╝"),
    ("#9A1919", "██╔══╝     ██║   ██║   ██║██╔═══╝"),
    ("#801414", "███████╗   ██║   ╚██████╔╝██║"),
    ("#000000", "╚══════╝   ╚═╝    ╚═════╝ ╚═╝"),
];

pub const CPU_MIN_WIDTH: i32 = 60;
pub const CPU_MIN_HEIGHT: i32 = 8;
pub const GPU_MIN_WIDTH: i32 = 41;
pub const GPU_MIN_HEIGHT: i32 = 8;
pub const MEM_MIN_WIDTH: i32 = 36;
pub const MEM_MIN_HEIGHT: i32 = 10;
#[allow(dead_code)]
pub const NET_MIN_WIDTH: i32 = 36;
pub const NET_MIN_HEIGHT: i32 = 6;
pub const PROC_MIN_WIDTH: i32 = 44;
pub const PROC_MIN_HEIGHT: i32 = 16;

pub const CPU_WIDTH_P: i32 = 100;
pub const CPU_HEIGHT_P: i32 = 32;
pub const GPU_HEIGHT_P: i32 = 32;
pub const MEM_WIDTH_P: i32 = 45;
pub const NET_WIDTH_P: i32 = 45;
pub const NET_HEIGHT_P: i32 = 28;

pub fn get_min_size(boxes: &str, gpu_count: usize, gpu_height_offsets: &[i32]) -> (i32, i32) {
    let cpu = boxes.contains("cpu");
    let mem = boxes.contains("mem");
    let net = boxes.contains("net");
    let proc = boxes.contains("proc");
    let mut gpu_indices = Vec::new();
    if gpu_count > 0 {
        for i in 0..6usize {
            let tag = format!("gpu{i}");
            if boxes.contains(&tag) && i < gpu_count {
                gpu_indices.push(i);
            }
        }
    }

    let mut width = 0;
    if mem || net {
        width = MEM_MIN_WIDTH;
    }
    if proc {
        width += PROC_MIN_WIDTH;
    }
    if cpu && width < CPU_MIN_WIDTH {
        width = CPU_MIN_WIDTH;
    }
    if !gpu_indices.is_empty() && width < GPU_MIN_WIDTH {
        width = GPU_MIN_WIDTH;
    }

    let mut height = if cpu { CPU_MIN_HEIGHT } else { 0 };
    if proc {
        height += PROC_MIN_HEIGHT;
    } else {
        height += if mem { MEM_MIN_HEIGHT } else { 0 } + if net { NET_MIN_HEIGHT } else { 0 };
    }
    for idx in gpu_indices {
        let off = gpu_height_offsets.get(idx).copied().unwrap_or(4);
        height += off + 4;
    }

    (width, height)
}

// ---------------------------------------------------------------------------
// Box drawing
// ---------------------------------------------------------------------------
#[allow(clippy::too_many_arguments)]
pub fn create_box(
    out: &mut String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    line_color: &str,
    fill: bool,
    title: &str,
    title2: &str,
    num: usize,
    cfg: &Config,
    theme: &Theme,
) {
    if width < 2 || height < 2 {
        return;
    }
    let lc = if line_color.is_empty() { theme.colors.div_line.as_str() } else { line_color };
    let sharp = cfg.tty_mode || !cfg.rounded_corners;
    let lu = if sharp { symbols::LEFT_UP } else { symbols::ROUND_LEFT_UP };
    let ru = if sharp { symbols::RIGHT_UP } else { symbols::ROUND_RIGHT_UP };
    let ld = if sharp { symbols::LEFT_DOWN } else { symbols::ROUND_LEFT_DOWN };
    let rd = if sharp { symbols::RIGHT_DOWN } else { symbols::ROUND_RIGHT_DOWN };

    out.push_str(&theme.colors.reset);
    out.push_str(lc);

    // Horizontal edges
    for hpos in [y, y + height - 1] {
        mv_to(out, hpos, x);
        push_repeat(out, symbols::H_LINE, (width - 1) as usize);
    }

    // Vertical edges + optional interior clear
    for hpos in (y + 1)..(y + height - 1) {
        mv_to(out, hpos, x);
        out.push_str(symbols::V_LINE);
        if fill {
            push_spaces(out, (width - 2) as usize);
        } else {
            mv_r(out, width - 2);
        }
        out.push_str(symbols::V_LINE);
    }

    // Corners
    mv_to(out, y, x);
    out.push_str(lu);
    mv_to(out, y, x + width - 1);
    out.push_str(ru);
    mv_to(out, y + height - 1, x);
    out.push_str(ld);
    mv_to(out, y + height - 1, x + width - 1);
    out.push_str(rd);

    // Titles
    if !title.is_empty() {
        mv_to(out, y, x + 2);
        out.push_str(symbols::TITLE_LEFT);
        out.push_str(fx::B);
        if num > 0 {
            out.push_str(&theme.colors.hi_fg);
            if cfg.tty_mode {
                push_int(out, num);
            } else {
                out.push_str(symbols::SUPERSCRIPT[num.min(9)]);
            }
        }
        out.push_str(&theme.colors.title);
        out.push_str(title);
        out.push_str(fx::UB);
        out.push_str(lc);
        out.push_str(symbols::TITLE_RIGHT);
    }
    if !title2.is_empty() {
        mv_to(out, y + height - 1, x + 2);
        out.push_str(symbols::TITLE_LEFT_DOWN);
        out.push_str(fx::B);
        if num > 0 {
            out.push_str(&theme.colors.hi_fg);
            if cfg.tty_mode {
                push_int(out, num);
            } else {
                out.push_str(symbols::SUPERSCRIPT[num.min(9)]);
            }
        }
        out.push_str(&theme.colors.title);
        out.push_str(title2);
        out.push_str(fx::UB);
        out.push_str(lc);
        out.push_str(symbols::TITLE_RIGHT_DOWN);
    }

    out.push_str(&theme.colors.reset);
    mv_to(out, y + 1, x + 1);
}

// ---------------------------------------------------------------------------
// Meter (cached 0..=100 ANSI bar)
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct Meter {
    width: i32,
    gradient: Gradient,
    invert: bool,
    cache: Box<[Option<String>; 101]>,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new(0, Gradient::Cpu, false)
    }
}

impl Meter {
    pub fn new(width: i32, gradient: Gradient, invert: bool) -> Self {
        Self { width, gradient, invert, cache: Box::new(std::array::from_fn(|_| None)) }
    }

    pub fn render_into(&mut self, out: &mut String, value: i32, theme: &Theme) {
        if self.width < 1 {
            return;
        }
        let v = value.clamp(0, 100) as usize;
        if let Some(cached) = &self.cache[v] {
            out.push_str(cached);
            return;
        }
        let grad = theme.grad(self.gradient);
        let mut s = String::with_capacity(self.width as usize * 18);
        for i in 1..=self.width {
            let y = ((i as f64) * 100.0 / (self.width as f64)).round() as usize;
            if v >= y {
                let gi = if self.invert { 100usize.saturating_sub(y) } else { y.min(100) };
                s.push_str(&grad[gi]);
                s.push_str(symbols::METER);
            } else {
                s.push_str(&theme.colors.meter_bg);
                push_repeat(&mut s, symbols::METER, (self.width + 1 - i) as usize);
                break;
            }
        }
        s.push_str(&theme.colors.reset);
        out.push_str(&s);
        self.cache[v] = Some(s);
    }
}

// ---------------------------------------------------------------------------
// High-speed, zero-leak Braille / Block / TTY Graph
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct Graph {
    width: i32,
    height: i32,
    gradient: Option<Gradient>,
    symbol: symbols::GraphSymbol,
    invert: bool,
    no_zero: bool,
    max_value: i64,
    offset: i64,
    cache: String,
    dirty: bool,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            gradient: None,
            symbol: symbols::GraphSymbol::Braille,
            invert: false,
            no_zero: false,
            max_value: 0,
            offset: 0,
            cache: String::new(),
            dirty: true,
        }
    }
}

impl Graph {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        width: i32,
        height: i32,
        gradient: Option<Gradient>,
        symbol: symbols::GraphSymbol,
        invert: bool,
        no_zero: bool,
        mut max_value: i64,
        offset: i64,
    ) -> Self {
        if max_value == 0 && offset > 0 {
            max_value = 100;
        }
        Self {
            width: width.max(0),
            height: height.max(0),
            gradient,
            symbol,
            invert,
            no_zero,
            max_value,
            offset,
            cache: String::with_capacity((width.max(0) * height.max(0) * 4) as usize),
            dirty: true,
        }
    }

    #[inline]
    fn scale_val(&self, raw: i64) -> i64 {
        if self.max_value > 0 {
            (((raw + self.offset) * 100) / self.max_value).clamp(0, 100)
        } else {
            raw.clamp(0, 100)
        }
    }

    pub fn render_into(&mut self, out: &mut String, data: &History, data_same: bool, theme: &Theme) {
        if self.width < 1 || self.height < 1 {
            return;
        }
        if data_same && !self.dirty && !self.cache.is_empty() {
            out.push_str(&self.cache);
            return;
        }
        self.rebuild(data, theme);
        out.push_str(&self.cache);
    }

    pub fn render_slice_into(&mut self, out: &mut String, data: &[i64], data_same: bool, theme: &Theme) {
        if self.width < 1 || self.height < 1 {
            return;
        }
        if data_same && !self.dirty && !self.cache.is_empty() {
            out.push_str(&self.cache);
            return;
        }
        self.rebuild_with_getter(data.len(), |idx| data[idx], theme);
        out.push_str(&self.cache);
    }

    fn rebuild(&mut self, data: &History, theme: &Theme) {
        self.rebuild_with_getter(data.len(), |idx| data.get(idx), theme);
    }

    fn rebuild_with_getter<F: Fn(usize) -> i64>(&mut self, n: usize, get: F, theme: &Theme) {
        self.cache.clear();
        self.dirty = false;

        let w = self.width as usize;
        let h = self.height as usize;
        let tty = self.symbol == symbols::GraphSymbol::Tty;
        let table = self.symbol.table(self.invert);
        let grad = self.gradient.map(|g| theme.grad(g));

        if n == 0 {
            if h == 1 {
                mv_r(&mut self.cache, w as i32);
            } else {
                for row in 0..h {
                    if row > 0 {
                        mv_d(&mut self.cache, 1);
                        mv_l(&mut self.cache, w as i32);
                    }
                    push_spaces(&mut self.cache, w);
                }
            }
            return;
        }

        // Compute pairs (left_val, right_val) for each of the `w` columns.
        // Rightmost column (col = w - 1) ends at sample n - 1.
        // In non-tty mode each column steps 2 samples; in tty mode each column steps 1 sample.
        let step: isize = if tty { 1 } else { 2 };
        let mod_bias: f32 = if h == 1 { 0.3 } else { 0.1 };

        // Stack-friendly column value buffer: (left_val, right_val, present, has_left)
        let mut col_pairs: Vec<(i64, i64, bool, bool)> = Vec::with_capacity(w);
        for col in 0..w {
            let cols_from_right = (w - 1 - col) as isize;
            let right_idx = (n as isize - 1) - cols_from_right * step;
            let left_idx = right_idx - 1;
            if right_idx < 0 {
                col_pairs.push((0, 0, false, false));
            } else {
                let rv = self.scale_val(get(right_idx as usize));
                let has_left = left_idx >= 0;
                let lv = if has_left { self.scale_val(get(left_idx as usize)) } else { 0 };
                col_pairs.push((lv, rv, true, has_left));
            }
        }

        if h == 1 {
            for &(lv, rv, present, has_left) in &col_pairs {
                if !present {
                    mv_r(&mut self.cache, 1);
                    continue;
                }
                let clamp_min = if self.no_zero { 1 } else { 0 };
                let r0 = Self::cell_level(lv, 100, 0, mod_bias, if has_left { clamp_min } else { 0 });
                let r1 = Self::cell_level(rv, 100, 0, mod_bias, clamp_min);
                if r0 + r1 == 0 {
                    mv_r(&mut self.cache, 1);
                } else {
                    if let Some(g) = grad {
                        let gi = lv.max(rv).clamp(0, 100) as usize;
                        self.cache.push_str(&g[gi]);
                    }
                    self.cache.push_str(table[r0 * 5 + r1]);
                }
            }
        } else {
            for row_idx in 1..=h {
                if row_idx > 1 {
                    mv_d(&mut self.cache, 1);
                    mv_l(&mut self.cache, w as i32);
                }
                if let Some(g) = grad {
                    let gi = if self.invert {
                        (row_idx * 100 / h).min(100)
                    } else {
                        100usize.saturating_sub((row_idx - 1) * 100 / h)
                    };
                    self.cache.push_str(&g[gi]);
                }
                let horizon = if self.invert { h - row_idx } else { row_idx - 1 };
                let cur_high = ((100.0 * (h - horizon) as f64) / h as f64).round() as i64;
                let cur_low = ((100.0 * (h - (horizon + 1)) as f64) / h as f64).round() as i64;
                let is_bottom = horizon == h - 1;
                let clamp_min = if self.no_zero && is_bottom { 1 } else { 0 };

                for &(lv, rv, present, has_left) in &col_pairs {
                    if !present {
                        self.cache.push(' ');
                    } else {
                        let r0 =
                            Self::cell_level(lv, cur_high, cur_low, mod_bias, if has_left { clamp_min } else { 0 });
                        let r1 = Self::cell_level(rv, cur_high, cur_low, mod_bias, clamp_min);
                        self.cache.push_str(table[r0 * 5 + r1]);
                    }
                }
            }
        }

        if grad.is_some() {
            self.cache.push_str(&theme.colors.reset);
        }
    }

    #[inline]
    fn cell_level(val: i64, cur_high: i64, cur_low: i64, mod_bias: f32, clamp_min: usize) -> usize {
        if val >= cur_high {
            4
        } else if val <= cur_low {
            clamp_min
        } else {
            let span = (cur_high - cur_low).max(1) as f32;
            let raw = ((val - cur_low) as f32 * 4.0 / span + mod_bias).round() as i32;
            (raw.clamp(clamp_min as i32, 4)) as usize
        }
    }
}

// ---------------------------------------------------------------------------
// Persistent UI / Drawer State
// ---------------------------------------------------------------------------
#[derive(Debug, Default)]
pub struct CpuDrawState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub b_columns: i32,
    pub b_column_size: i32,
    pub b_x: i32,
    pub b_y: i32,
    pub b_width: i32,
    pub b_height: i32,
    pub graph_up_height: i32,
    pub graph_low_height: i32,
    pub graph_up_width: i32,
    pub graph_low_width: i32,
    pub shown: bool,
    pub redraw: bool,
    pub mid_line: bool,
    pub max_observed_pwr: f32,
    pub box_outline: String,
    pub graphs_upper: Vec<Graph>,
    pub graphs_lower: Vec<Graph>,
    pub cpu_meter: Meter,
    pub gpu_meters: Vec<Meter>,
    pub core_graphs: Vec<Graph>,
    pub temp_graphs: Vec<Graph>,
    pub gpu_temp_graphs: Vec<Graph>,
    pub gpu_mem_graphs: Vec<Graph>,
    pub bat_meter: Meter,
    pub bat_pos: i32,
    pub bat_len: i32,
    pub old_bat_percent: i32,
    pub old_bat_watts: f32,
    pub old_bat_seconds: i64,
    pub old_bat_status: String,
}

#[derive(Debug, Default)]
pub struct GpuDrawState {
    pub width: i32,
    pub total_height: i32,
    pub shown: usize,
    pub shown_panels: Vec<usize>,
    pub b_width: i32,
    pub x_vec: Vec<i32>,
    pub y_vec: Vec<i32>,
    pub b_x_vec: Vec<i32>,
    pub b_y_vec: Vec<i32>,
    pub b_height_vec: Vec<i32>,
    pub redraw: Vec<bool>,
    pub box_outline: Vec<String>,
    pub graph_upper: Vec<Graph>,
    pub graph_lower: Vec<Graph>,
    pub temp_graph: Vec<Graph>,
    pub mem_used_graph: Vec<Graph>,
    pub mem_util_graph: Vec<Graph>,
    pub gpu_meter: Vec<Meter>,
    pub pwr_meter: Vec<Meter>,
    pub enc_meter: Vec<Meter>,
}

#[derive(Debug, Default)]
pub struct MemDrawState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub mem_width: i32,
    pub disks_width: i32,
    pub divider: i32,
    pub item_height: i32,
    pub mem_size: i32,
    pub mem_meter_w: i32,
    pub graph_height: i32,
    pub disk_meter_w: i32,
    pub disks_io_h: i32,
    pub shown: bool,
    pub redraw: bool,
    pub box_outline: String,
    pub mem_meters: FxHashMap<String, Meter>,
    pub mem_graphs: FxHashMap<String, Graph>,
    pub disk_meters_used: FxHashMap<String, Meter>,
    pub disk_meters_free: FxHashMap<String, Meter>,
    pub io_graphs: FxHashMap<String, Graph>,
}

#[derive(Debug, Default)]
pub struct NetDrawState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub b_x: i32,
    pub b_y: i32,
    pub b_width: i32,
    pub b_height: i32,
    pub d_graph_height: i32,
    pub u_graph_height: i32,
    pub shown: bool,
    pub redraw: bool,
    pub old_ip: String,
    pub box_outline: String,
    pub down_graph: Graph,
    pub up_graph: Graph,
}

#[derive(Debug, Default)]
pub struct ProcDrawState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub select_max: i32,
    pub scroll_pos: i32,
    pub shown: bool,
    pub redraw: bool,
    pub is_last_process_in_list: bool,
    pub previous_banner_state: bool,
    pub box_outline: String,
    pub p_graphs: FxHashMap<u32, (Graph, History)>,
    pub p_counters: FxHashMap<u32, u8>,
    pub p_wide_cmd: FxHashMap<u32, bool>,
    pub gc_counter: u32,
    pub detailed_cpu_graph: Graph,
    pub detailed_mem_graph: Graph,
    pub user_size: i32,
    pub thread_size: i32,
    pub prog_size: i32,
    pub cmd_size: i32,
    pub tree_size: i32,
    pub dgraph_x: i32,
    pub dgraph_width: i32,
    pub d_width: i32,
    pub d_x: i32,
    pub d_y: i32,
}

#[derive(Debug, Default)]
pub struct DebugTimings {
    pub cpu: [u64; 2],
    pub mem: [u64; 2],
    pub net: [u64; 2],
    pub proc: [u64; 2],
    pub gpu: [u64; 2],
    pub total: [u64; 2],
}

#[derive(Debug)]
pub struct Drawer {
    pub cpu: CpuDrawState,
    pub gpu: GpuDrawState,
    pub mem: MemDrawState,
    pub net: NetDrawState,
    pub proc: ProcDrawState,
    pub banner_cache: String,
    pub banner_width: i32,
    pub clock_cache: String,
    pub clock_last_str: String,
    pub clock_last_len: usize,
    pub clock_last_sec: u64,
    pub empty_bg: String,
    pub debug_bg: String,
    pub cached_user: String,
    pub cached_host: String,
}

impl Default for Drawer {
    fn default() -> Self {
        Self {
            cpu: CpuDrawState {
                max_observed_pwr: 1.0,
                bat_meter: Meter::new(10, Gradient::Cpu, true),
                ..Default::default()
            },
            gpu: GpuDrawState::default(),
            mem: MemDrawState::default(),
            net: NetDrawState::default(),
            proc: ProcDrawState::default(),
            banner_cache: String::new(),
            banner_width: 34,
            clock_cache: String::new(),
            clock_last_str: String::new(),
            clock_last_len: 0,
            clock_last_sec: 0,
            empty_bg: String::new(),
            debug_bg: String::new(),
            cached_user: username(),
            cached_host: hostname(),
        }
    }
}

impl Drawer {
    pub fn invalidate_banner(&mut self) {
        self.banner_cache.clear();
        self.empty_bg.clear();
        self.debug_bg.clear();
        self.cpu.bat_meter = Meter::new(10, Gradient::Cpu, true);
    }

    pub fn banner_gen(
        &mut self,
        y: i32,
        x: i32,
        centered: bool,
        term_width: i32,
        cfg: &Config,
        theme: &Theme,
    ) -> String {
        if self.banner_cache.is_empty() {
            let mut max_w = 0i32;
            let mut oc = String::new();
            let low = cfg.lowcolor;
            let tty = cfg.tty_mode;

            for (z, &(hex, line)) in BANNER_SRC.iter().enumerate() {
                let w = char_count(line) as i32;
                if w > max_w {
                    max_w = w;
                }
                let (fg, bg) = if tty {
                    (
                        if z > 2 { "\x1b[31m".to_string() } else { "\x1b[91m".to_string() },
                        if z > 2 { "\x1b[90m".to_string() } else { "\x1b[37m".to_string() },
                    )
                } else {
                    let bg_i = (120 - (z as i32) * 12).max(0);
                    (theme::hex_to_color(hex, low, false), theme::dec_to_color(bg_i, bg_i, bg_i, low, false))
                };

                for ch in line.chars() {
                    if ch == ' ' {
                        mv_r(&mut self.banner_cache, 1);
                    } else {
                        let b_color = if ch == '█' { &fg } else { &bg };
                        if b_color != &oc {
                            self.banner_cache.push_str(b_color);
                            oc.clone_from(b_color);
                        }
                        self.banner_cache.push(ch);
                    }
                }
                if z + 1 < BANNER_SRC.len() {
                    mv_l(&mut self.banner_cache, w);
                    mv_d(&mut self.banner_cache, 1);
                }
            }
            mv_r(&mut self.banner_cache, 18 - VERSION.len() as i32);
            self.banner_cache.push_str(&theme.colors.main_fg);
            self.banner_cache.push_str(fx::B);
            self.banner_cache.push_str(fx::I);
            self.banner_cache.push('v');
            self.banner_cache.push_str(VERSION);
            self.banner_cache.push_str(&theme.colors.reset);
            self.banner_width = max_w;
        }
        let mut out = String::with_capacity(self.banner_cache.len() + 16);
        let col = if centered { (term_width / 2 - self.banner_width / 2).max(1) } else { x };
        mv_to(&mut out, y, col);
        out.push_str(&self.banner_cache);
        out
    }

    pub fn update_clock(&mut self, force: bool, term_width: i32, cfg: &Config, theme: &Theme, cpu: &CpuInfo) -> bool {
        if !self.cpu.shown || cfg.clock_format.is_empty() {
            if cfg.clock_format.is_empty() && !self.clock_cache.is_empty() {
                self.clock_cache.clear();
            }
            return false;
        }
        let now_s =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if !force && now_s == self.clock_last_sec {
            return false;
        }
        self.clock_last_sec = now_s;

        let mut clock_str = strftime_now(&cfg.clock_format);
        if clock_str.contains("/user") {
            clock_str = clock_str.replace("/user", &self.cached_user);
        }
        if clock_str.contains("/host") {
            clock_str = clock_str.replace("/host", &self.cached_host);
        }
        if clock_str.contains("/uptime") {
            let mut up = sec_to_dhms(cpu.uptime_secs.max(0.0) as u64, false, false);
            if up.len() > 8 {
                up.truncate(up.len() - 3);
            }
            clock_str = clock_str.replace("/uptime", &up);
        }
        if !force && clock_str == self.clock_last_str {
            return false;
        }
        self.clock_last_str = clock_str.clone();

        let bat_reserve = if term_width >= 100 && cfg.show_battery && cpu.battery.present { 22 } else { 0 };
        let max_len = (self.cpu.width - 66 - bat_reserve).max(10) as usize;
        let trimmed = uresize(&clock_str, max_len, false);
        let new_len = char_count(trimmed);

        let y = if cfg.cpu_bottom { self.cpu.y + self.cpu.height - 1 } else { self.cpu.y };
        let tl = if cfg.cpu_bottom { symbols::TITLE_LEFT_DOWN } else { symbols::TITLE_LEFT };
        let tr = if cfg.cpu_bottom { symbols::TITLE_RIGHT_DOWN } else { symbols::TITLE_RIGHT };

        self.clock_cache.clear();
        if new_len != self.clock_last_len {
            if !force && self.clock_last_len > 0 {
                mv_to(&mut self.clock_cache, y, self.cpu.x + (self.cpu.width / 2) - (self.clock_last_len as i32 / 2));
                self.clock_cache.push_str(fx::UB);
                self.clock_cache.push_str(&theme.colors.cpu_box);
                push_repeat(&mut self.clock_cache, symbols::H_LINE, self.clock_last_len + 2);
            }
            self.clock_last_len = new_len;
        }
        mv_to(&mut self.clock_cache, y, self.cpu.x + (self.cpu.width / 2) - (new_len as i32 / 2));
        self.clock_cache.push_str(fx::UB);
        self.clock_cache.push_str(&theme.colors.cpu_box);
        self.clock_cache.push_str(tl);
        self.clock_cache.push_str(&theme.colors.title);
        self.clock_cache.push_str(fx::B);
        self.clock_cache.push_str(trimmed);
        self.clock_cache.push_str(&theme.colors.cpu_box);
        self.clock_cache.push_str(fx::UB);
        self.clock_cache.push_str(tr);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn calc_sizes(
        &mut self,
        term_width: i32,
        term_height: i32,
        cfg: &Config,
        theme: &Theme,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        mem: &MemInfo,
        input: &mut InputState,
    ) {
        self.cpu.box_outline.clear();
        self.gpu.box_outline.clear();
        self.mem.box_outline.clear();
        self.net.box_outline.clear();
        self.proc.box_outline.clear();
        self.clock_cache.clear();
        self.empty_bg.clear();
        self.debug_bg.clear();
        input.mouse_mappings.clear();

        self.cpu.x = 1;
        self.cpu.y = 1;
        self.cpu.width = 0;
        self.cpu.height = 0;
        self.cpu.redraw = true;
        self.mem.x = 1;
        self.mem.y = 1;
        self.mem.width = 0;
        self.mem.height = 0;
        self.mem.redraw = true;
        self.net.x = 1;
        self.net.y = 1;
        self.net.width = 0;
        self.net.height = 0;
        self.net.redraw = true;
        self.proc.x = 1;
        self.proc.y = 1;
        self.proc.width = 0;
        self.proc.height = 0;
        self.proc.redraw = true;

        let boxes = cfg.shown_boxes.as_str();
        self.cpu.shown = boxes.contains("cpu");
        self.mem.shown = boxes.contains("mem");
        self.net.shown = boxes.contains("net");
        self.proc.shown = boxes.contains("proc");

        // GPU panels
        self.gpu.width = 0;
        self.gpu.shown_panels.clear();
        if !gpus.gpus.is_empty() {
            for tok in boxes.split_whitespace() {
                if let Some(rest) = tok.strip_prefix("gpu")
                    && let Ok(idx) = rest.parse::<usize>()
                    && idx < gpus.gpus.len()
                {
                    self.gpu.shown_panels.push(idx);
                }
            }
        }
        self.gpu.shown = self.gpu.shown_panels.len();
        self.gpu.total_height = 0;
        for &panel_idx in &self.gpu.shown_panels {
            let off = gpus.height_offsets.get(panel_idx).copied().unwrap_or(4);
            self.gpu.total_height += 4 + off;
        }

        // --- CPU box ---
        if self.cpu.shown {
            let gpu_count = gpus.gpus.len() as i32;
            let gpus_extra_height: i32 = match cfg.show_gpu_info.as_str() {
                "On" => gpu_count,
                "Auto" => (gpu_count - self.gpu.shown as i32).max(0),
                _ => 0,
            };
            let show_temp = cfg.check_temp && cpu.got_sensors;
            self.cpu.width = ((term_width as f64) * (CPU_WIDTH_P as f64) / 100.0).round() as i32;
            if self.gpu.shown != 0 && !(self.mem.shown || self.net.shown || self.proc.shown) {
                self.cpu.height = (term_height - self.gpu.total_height - gpus_extra_height).max(8);
            } else {
                let pct = if boxes.trim() == "cpu" {
                    100.0
                } else {
                    (CPU_HEIGHT_P as f64) / (self.gpu.shown as f64 + 1.0) + if self.gpu.shown != 0 { 5.0 } else { 0.0 }
                };
                self.cpu.height = (((term_height as f64) * pct / 100.0).ceil() as i32).max(8);
            }
            if self.cpu.height <= term_height - gpus_extra_height {
                self.cpu.height += gpus_extra_height;
            }
            self.cpu.x = 1;
            self.cpu.y = if cfg.cpu_bottom { term_height - self.cpu.height + 1 } else { 1 };

            let core_count = cpu.core_count.max(1) as i32;
            let avail_rows = (self.cpu.height - gpus_extra_height - 5).max(1);
            let min_cols = if gpu_count > 0 && gpus_extra_height > 0 { 2 } else { 1 };
            self.cpu.b_columns = (((core_count + 1) as f64 / avail_rows as f64).ceil() as i32).max(min_cols);

            let max_b_w = self.cpu.width - (self.cpu.width / 3);
            let t_flag = show_temp as i32;
            if self.cpu.b_columns * (21 + 12 * t_flag) < max_b_w {
                self.cpu.b_column_size = 2;
                self.cpu.b_width = ((21 + 12 * t_flag) * self.cpu.b_columns - (self.cpu.b_columns - 1)).max(29);
            } else if self.cpu.b_columns * (15 + 6 * t_flag) < max_b_w {
                self.cpu.b_column_size = 1;
                self.cpu.b_width = (15 + 6 * t_flag) * self.cpu.b_columns - (self.cpu.b_columns - 1);
            } else if self.cpu.b_columns * (8 + 6 * t_flag) < max_b_w {
                self.cpu.b_column_size = 0;
                self.cpu.b_width = (8 + 6 * t_flag) * self.cpu.b_columns + 1;
            } else {
                self.cpu.b_columns = (max_b_w / (8 + 6 * t_flag)).max(1);
                self.cpu.b_column_size = 0;
                self.cpu.b_width = (8 + 6 * t_flag) * self.cpu.b_columns + 1;
            }

            self.cpu.b_height = (self.cpu.height - 2)
                .min(((core_count as f64 / self.cpu.b_columns as f64).ceil() as i32) + 4 + gpus_extra_height);
            self.cpu.b_x = self.cpu.x + self.cpu.width - self.cpu.b_width - 1;
            self.cpu.b_y = self.cpu.y + (((self.cpu.height - 2) as f64 / 2.0).ceil() as i32)
                - ((self.cpu.b_height as f64 / 2.0).ceil() as i32)
                + 1;

            create_box(
                &mut self.cpu.box_outline,
                self.cpu.x,
                self.cpu.y,
                self.cpu.width,
                self.cpu.height,
                &theme.colors.cpu_box,
                true,
                if cfg.cpu_bottom { "" } else { "cpu" },
                if cfg.cpu_bottom { "cpu" } else { "" },
                1,
                cfg,
                theme,
            );
            let has_hz = !cpu.cpu_hz.is_empty();
            let freq_range = cfg!(target_os = "linux") && cfg.freq_mode == "range";
            let title_reserve = if cfg.show_cpu_freq && has_hz { if freq_range { 24 } else { 14 } } else { 5 };
            let raw_title =
                if cfg.custom_cpu_name.is_empty() { cpu.cpu_name.as_str() } else { cfg.custom_cpu_name.as_str() };
            let cpu_title = uresize(raw_title, (self.cpu.b_width - title_reserve).max(1) as usize, false);
            create_box(
                &mut self.cpu.box_outline,
                self.cpu.b_x,
                self.cpu.b_y,
                self.cpu.b_width,
                self.cpu.b_height,
                "",
                false,
                cpu_title,
                "",
                0,
                cfg,
                theme,
            );
        }

        // --- GPU boxes ---
        if self.gpu.shown > 0 {
            let n = self.gpu.shown;
            self.gpu.x_vec.resize(n, 1);
            self.gpu.y_vec.resize(n, 1);
            self.gpu.b_x_vec.resize(n, 1);
            self.gpu.b_y_vec.resize(n, 1);
            self.gpu.b_height_vec.resize(n, 4);
            self.gpu.box_outline.resize(n, String::new());
            self.gpu.graph_upper.resize(n, Graph::default());
            self.gpu.graph_lower.resize(n, Graph::default());
            self.gpu.temp_graph.resize(n, Graph::default());
            self.gpu.mem_used_graph.resize(n, Graph::default());
            self.gpu.mem_util_graph.resize(n, Graph::default());
            self.gpu.gpu_meter.resize(n, Meter::default());
            self.gpu.pwr_meter.resize(n, Meter::default());
            self.gpu.enc_meter.resize(n, Meter::default());
            self.gpu.redraw.resize(n, true);
            self.gpu.total_height = 0;

            for i in 0..n {
                self.gpu.redraw[i] = true;
                let panel = self.gpu.shown_panels[i];
                self.gpu.width = term_width;
                let mut h = if self.cpu.shown {
                    if !(self.mem.shown || self.net.shown || self.proc.shown) {
                        GPU_MIN_HEIGHT
                    } else {
                        self.cpu.height
                    }
                } else if !(self.mem.shown || self.net.shown || self.proc.shown) {
                    let rem = (term_height - self.gpu.total_height).max(GPU_MIN_HEIGHT);
                    let left = (n - i) as i32;
                    rem / left + if i == 0 { rem % left } else { 0 }
                } else {
                    (((term_height as f64) * (GPU_HEIGHT_P as f64) / (n as f64) / 100.0).ceil() as i32)
                        .max(GPU_MIN_HEIGHT)
                };
                let b_h = gpus.height_offsets.get(panel).copied().unwrap_or(4) + 2;
                if h + self.cpu.height == term_height - 1 {
                    h += 1;
                }
                h = h.max(b_h + 2);
                self.gpu.x_vec[i] = 1;
                self.gpu.y_vec[i] =
                    1 + self.gpu.total_height + if !cfg.cpu_bottom && self.cpu.shown { self.cpu.height } else { 0 };
                self.gpu.b_width = (self.gpu.width / 2).clamp(GPU_MIN_WIDTH, 65);
                self.gpu.total_height += h;

                self.gpu.b_x_vec[i] = self.gpu.x_vec[i] + self.gpu.width - self.gpu.b_width - 1;
                self.gpu.b_y_vec[i] = self.gpu.y_vec[i] + (((h - 2 - b_h) as f64 / 2.0).ceil() as i32) + 1;

                self.gpu.box_outline[i].clear();
                let title = format!("gpu{panel}");
                create_box(
                    &mut self.gpu.box_outline[i],
                    self.gpu.x_vec[i],
                    self.gpu.y_vec[i],
                    self.gpu.width,
                    h,
                    &theme.colors.cpu_box,
                    true,
                    &title,
                    "",
                    (panel + 5) % 10,
                    cfg,
                    theme,
                );
                let gname = if !cfg.custom_gpu_name[panel].is_empty() {
                    cfg.custom_gpu_name[panel].as_str()
                } else {
                    gpus.gpus.get(panel).map(|g| g.name.as_str()).unwrap_or("GPU")
                };
                let gname_trim = uresize(gname, (self.gpu.b_width - 5).max(1) as usize, false);
                create_box(
                    &mut self.gpu.box_outline[i],
                    self.gpu.b_x_vec[i],
                    self.gpu.b_y_vec[i],
                    self.gpu.b_width,
                    b_h,
                    "",
                    false,
                    gname_trim,
                    "",
                    0,
                    cfg,
                    theme,
                );
                self.gpu.b_height_vec[i] = h - 2;
            }
        }

        // --- MEM box ---
        if self.mem.shown {
            self.mem.width =
                ((term_width as f64) * (if self.proc.shown { MEM_WIDTH_P } else { 100 }) as f64 / 100.0).round() as i32;
            let net_frac = if self.net.shown {
                (NET_HEIGHT_P * 4) as f64 / (if self.gpu.shown != 0 && self.cpu.shown { 5.0 } else { 4.0 })
            } else {
                0.0
            };
            self.mem.height = (((term_height as f64) * (100.0 - net_frac) / 100.0).floor() as i32)
                - self.cpu.height
                - self.gpu.total_height;
            self.mem.height = self.mem.height.max(4);
            self.mem.x = if cfg.proc_left && self.proc.shown { term_width - self.mem.width + 1 } else { 1 };
            self.mem.y = if cfg.mem_below_net && self.net.shown {
                term_height - self.mem.height + 1 - if cfg.cpu_bottom { self.cpu.height } else { 0 }
            } else {
                (if cfg.cpu_bottom { 1 } else { self.cpu.height + 1 }) + self.gpu.total_height
            };

            if cfg.show_disks {
                let mut mw = (((self.mem.width - 3) as f64) / 2.0).ceil() as i32;
                mw += mw % 2;
                self.mem.mem_width = mw;
                self.mem.disks_width = (self.mem.width - mw - 2).max(1);
                self.mem.divider = self.mem.x + mw;
            } else {
                self.mem.mem_width = self.mem.width - 1;
                self.mem.disks_width = 0;
            }

            let show_inline_swap = mem.has_swap && cfg.show_swap && !cfg.swap_disk;
            self.mem.item_height = if show_inline_swap { 6 } else { 4 };
            self.mem.mem_size = if self.mem.height - if show_inline_swap { 3 } else { 2 } > 2 * self.mem.item_height {
                3
            } else if self.mem.mem_width > 25 {
                2
            } else {
                1
            };

            self.mem.mem_meter_w = (self.mem.mem_width - if self.mem.mem_size > 2 { 7 } else { 17 }).max(0);
            if self.mem.mem_size == 1 {
                self.mem.mem_meter_w += 6;
            }

            if cfg.mem_graphs {
                let avail = (self.mem.height - if show_inline_swap { 2 } else { 1 })
                    - (if self.mem.mem_size == 3 { 2 } else { 1 }) * self.mem.item_height;
                self.mem.graph_height = ((avail as f64 / self.mem.item_height as f64).round() as i32).max(1);
                if self.mem.graph_height > 1 {
                    self.mem.mem_meter_w += 6;
                }
            } else {
                self.mem.graph_height = 0;
            }

            if cfg.show_disks {
                self.mem.disk_meter_w = (self.mem.width - self.mem.mem_width - 23).max(-14);
                if self.mem.disks_width < 25 {
                    self.mem.disk_meter_w += 14;
                }
            }

            create_box(
                &mut self.mem.box_outline,
                self.mem.x,
                self.mem.y,
                self.mem.width,
                self.mem.height,
                &theme.colors.mem_box,
                true,
                "mem",
                "",
                2,
                cfg,
                theme,
            );
            let disk_btn_x = if cfg.show_disks { self.mem.divider + 2 } else { self.mem.x + self.mem.width - 9 };
            mv_to(&mut self.mem.box_outline, self.mem.y, disk_btn_x);
            self.mem.box_outline.push_str(&theme.colors.mem_box);
            self.mem.box_outline.push_str(symbols::TITLE_LEFT);
            if cfg.show_disks {
                self.mem.box_outline.push_str(fx::B);
            }
            self.mem.box_outline.push_str(&theme.colors.hi_fg);
            self.mem.box_outline.push('d');
            self.mem.box_outline.push_str(&theme.colors.title);
            self.mem.box_outline.push_str("isks");
            self.mem.box_outline.push_str(fx::UB);
            self.mem.box_outline.push_str(&theme.colors.mem_box);
            self.mem.box_outline.push_str(symbols::TITLE_RIGHT);
            input
                .mouse_mappings
                .insert("d".into(), MouseLoc { line: self.mem.y, col: disk_btn_x + 1, height: 1, width: 5 });

            if cfg.show_disks {
                mv_to(&mut self.mem.box_outline, self.mem.y, self.mem.divider);
                self.mem.box_outline.push_str(symbols::DIV_UP);
                mv_to(&mut self.mem.box_outline, self.mem.y + self.mem.height - 1, self.mem.divider);
                self.mem.box_outline.push_str(symbols::DIV_DOWN);
                self.mem.box_outline.push_str(&theme.colors.div_line);
                for i in 1..(self.mem.height - 1) {
                    mv_to(&mut self.mem.box_outline, self.mem.y + i, self.mem.divider);
                    self.mem.box_outline.push_str(symbols::V_LINE);
                }
            }
        }

        // --- NET box ---
        if self.net.shown {
            self.net.width =
                ((term_width as f64) * (if self.proc.shown { NET_WIDTH_P } else { 100 }) as f64 / 100.0).round() as i32;
            self.net.height = (term_height - self.cpu.height - self.gpu.total_height - self.mem.height).max(4);
            self.net.x = if cfg.proc_left && self.proc.shown { term_width - self.net.width + 1 } else { 1 };
            self.net.y = if cfg.mem_below_net && self.mem.shown {
                (if cfg.cpu_bottom { 1 } else { self.cpu.height + 1 }) + self.gpu.total_height
            } else {
                term_height - self.net.height + 1 - if cfg.cpu_bottom { self.cpu.height } else { 0 }
            };
            self.net.b_width = if self.net.width > 45 { 27 } else { 19 };
            self.net.b_height = if self.net.height > 10 { 9 } else { (self.net.height - 2).max(2) };
            self.net.b_x = self.net.x + self.net.width - self.net.b_width - 1;
            self.net.b_y = self.net.y + ((self.net.height - 2) / 2) - self.net.b_height / 2 + 1;
            self.net.d_graph_height = (((self.net.height - 2) as f64) / 2.0).round() as i32;
            self.net.u_graph_height = (self.net.height - 2 - self.net.d_graph_height).max(1);

            create_box(
                &mut self.net.box_outline,
                self.net.x,
                self.net.y,
                self.net.width,
                self.net.height,
                &theme.colors.net_box,
                true,
                "net",
                "",
                3,
                cfg,
                theme,
            );
            let (top_t, bot_t) = if cfg.swap_upload_download { ("upload", "download") } else { ("download", "upload") };
            create_box(
                &mut self.net.box_outline,
                self.net.b_x,
                self.net.b_y,
                self.net.b_width,
                self.net.b_height,
                "",
                false,
                top_t,
                bot_t,
                0,
                cfg,
                theme,
            );
        }

        // --- PROC box ---
        if self.proc.shown {
            let left_w = if self.mem.shown {
                self.mem.width
            } else if self.net.shown {
                self.net.width
            } else {
                0
            };
            self.proc.width = (term_width - left_w).max(20);
            self.proc.height = (term_height - self.cpu.height - self.gpu.total_height).max(8);
            self.proc.x = if cfg.proc_left { 1 } else { term_width - self.proc.width + 1 };
            self.proc.y =
                (if cfg.cpu_bottom && self.cpu.shown { 1 } else { self.cpu.height + 1 }) + self.gpu.total_height;
            self.proc.select_max = (self.proc.height - 3).max(1);

            create_box(
                &mut self.proc.box_outline,
                self.proc.x,
                self.proc.y,
                self.proc.width,
                self.proc.height,
                &theme.colors.proc_box,
                true,
                "proc",
                "",
                4,
                cfg,
                theme,
            );
        }
    }

    // -----------------------------------------------------------------------
    // CPU Box
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cpu(
        &mut self,
        out: &mut String,
        term_width: i32,
        cfg: &Config,
        theme: &Theme,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        input: &mut InputState,
        force_redraw: bool,
        data_same: bool,
    ) {
        if !self.cpu.shown || cpu.total.is_empty() || cpu.core_percent.is_empty() {
            return;
        }
        if force_redraw {
            self.cpu.redraw = true;
        }
        let show_temps = cfg.check_temp && cpu.got_sensors;
        if show_temps && cpu.temp.first().is_none_or(|t| t.is_empty()) {
            return;
        }
        let show_watts = cfg.show_cpu_watts && cpu.supports_watts;
        let single_graph = cfg.cpu_single_graph;
        let hide_cores = show_temps && (cpu.cpu_temp_only || !cfg.show_coretemp);
        let extra_width = if hide_cores {
            (6 * self.cpu.b_column_size).max(6)
        } else if self.cpu.b_columns == 1 && !show_temps {
            8
        } else {
            0
        };

        let gpu_always = cfg.show_gpu_info == "On";
        let gpu_auto = cfg.show_gpu_info == "Auto";
        let show_gpu = !gpus.gpus.is_empty() && (gpu_always || (gpu_auto && self.gpu.shown < gpus.gpus.len()));

        let graph_up_field =
            if cfg.cpu_graph_upper == "Auto" || !cpu.available_fields.iter().any(|f| f == &cfg.cpu_graph_upper) {
                "total"
            } else {
                cfg.cpu_graph_upper.as_str()
            };
        let graph_lo_field =
            if cfg.cpu_graph_lower == "Auto" || !cpu.available_fields.iter().any(|f| f == &cfg.cpu_graph_lower) {
                if show_gpu { "gpu-totals" } else { graph_up_field }
            } else {
                cfg.cpu_graph_lower.as_str()
            };

        let sym = symbols::GraphSymbol::resolve(&cfg.graph_symbol_cpu, &cfg.graph_symbol, cfg.tty_mode);
        let graph_bg = sym.bg_char();
        let safe_temp_max = if cpu.temp_max <= 0 { 90 } else { cpu.temp_max };
        let tl_sym = if cfg.cpu_bottom { symbols::TITLE_LEFT_DOWN } else { symbols::TITLE_LEFT };
        let tr_sym = if cfg.cpu_bottom { symbols::TITLE_RIGHT_DOWN } else { symbols::TITLE_RIGHT };

        if self.cpu.redraw {
            self.cpu.mid_line = !single_graph && graph_up_field != graph_lo_field;
            self.cpu.graph_up_height = if single_graph {
                self.cpu.height - 2
            } else {
                (((self.cpu.height - 2) as f64 / 2.0).ceil() as i32)
                    - if self.cpu.mid_line && self.cpu.height % 2 != 0 { 1 } else { 0 }
            };
            self.cpu.graph_low_height =
                (self.cpu.height - 2 - self.cpu.graph_up_height - if self.cpu.mid_line { 1 } else { 0 }).max(0);

            let button_y = if cfg.cpu_bottom { self.cpu.y + self.cpu.height - 1 } else { self.cpu.y };
            let is_proc_focused = (cfg.follow_process && cfg.followed_pid == cfg.detailed_pid) || cfg.proc_selected > 0;
            let dim_timer = is_proc_focused && cfg.proc_tree;

            out.push_str(&self.cpu.box_outline);

            // Title buttons: menu, preset, - update_ms +
            mv_to(out, button_y, self.cpu.x + 10);
            out.push_str(&theme.colors.cpu_box);
            out.push_str(tl_sym);
            out.push_str(&theme.colors.hi_fg);
            out.push_str(fx::B);
            out.push('m');
            out.push_str(&theme.colors.title);
            out.push_str("enu");
            out.push_str(fx::UB);
            out.push_str(&theme.colors.cpu_box);
            out.push_str(tr_sym);
            input
                .mouse_mappings
                .insert("m".into(), MouseLoc { line: button_y, col: self.cpu.x + 11, height: 1, width: 4 });

            mv_to(out, button_y, self.cpu.x + 16);
            out.push_str(&theme.colors.cpu_box);
            out.push_str(tl_sym);
            out.push_str(&theme.colors.hi_fg);
            out.push_str(fx::B);
            out.push('p');
            out.push_str(&theme.colors.title);
            out.push_str("reset ");
            match cfg.current_preset {
                Some(p) => push_int(out, p),
                None => out.push('*'),
            }
            out.push_str(fx::UB);
            out.push_str(&theme.colors.cpu_box);
            out.push_str(tr_sym);
            input
                .mouse_mappings
                .insert("p".into(), MouseLoc { line: button_y, col: self.cpu.x + 17, height: 1, width: 8 });

            let update_str = format!("{}ms", cfg.update_ms);
            let hi_c = if dim_timer { &theme.colors.inactive_fg } else { &theme.colors.hi_fg };
            let ti_c = if dim_timer { &theme.colors.inactive_fg } else { &theme.colors.title };
            mv_to(out, button_y, self.cpu.x + self.cpu.width - update_str.len() as i32 - 8);
            out.push_str(&theme.colors.cpu_box);
            out.push_str(tl_sym);
            out.push_str(fx::B);
            out.push_str(hi_c);
            out.push_str("- ");
            out.push_str(ti_c);
            out.push_str(&update_str);
            out.push_str(hi_c);
            out.push_str(" +");
            out.push_str(fx::UB);
            out.push_str(&theme.colors.cpu_box);
            out.push_str(tr_sym);
            input.mouse_mappings.insert(
                "-".into(),
                MouseLoc {
                    line: button_y,
                    col: self.cpu.x + self.cpu.width - update_str.len() as i32 - 7,
                    height: 1,
                    width: 2,
                },
            );
            input.mouse_mappings.insert(
                "+".into(),
                MouseLoc { line: button_y, col: self.cpu.x + self.cpu.width - 5, height: 1, width: 2 },
            );

            if let Some(ref engine) = cpu.container_engine {
                mv_to(out, button_y, self.cpu.x + 28);
                out.push_str(&theme.colors.cpu_box);
                out.push_str(tl_sym);
                out.push_str(&theme.colors.title);
                out.push_str(engine);
                out.push_str(&theme.colors.cpu_box);
                out.push_str(tr_sym);
            }

            let graph_default_width = (self.cpu.x + self.cpu.width - self.cpu.b_width - 3).max(1);
            let init_graph_vec = |graphs: &mut Vec<Graph>, gh: i32, gw: &mut i32, field: &str, invert: bool| {
                graphs.clear();
                if field.starts_with("gpu") && field.contains("totals") {
                    let gpu_draw_count =
                        if gpu_always { gpus.gpus.len() as i32 } else { (gpus.gpus.len() - self.gpu.shown) as i32 };
                    let drawable = (graph_default_width - (gpu_draw_count - 1).max(0)).max(1);
                    *gw = if gpu_draw_count <= 0 { graph_default_width } else { (drawable / gpu_draw_count).max(1) };
                    for (i, g) in gpus.gpus.iter().enumerate() {
                        if gpu_auto && self.gpu.shown_panels.contains(&i) {
                            graphs.push(Graph::default());
                            continue;
                        }
                        if g.supported.gpu_utilization {
                            let w = if i + 1 < gpus.gpus.len() {
                                *gw
                            } else {
                                (*gw + if gpu_draw_count > 0 { drawable % gpu_draw_count } else { 0 }).max(1)
                            };
                            graphs.push(Graph::new(w, gh, Some(Gradient::Cpu), sym, invert, true, 0, 0));
                        } else {
                            graphs.push(Graph::default());
                        }
                    }
                } else {
                    *gw = graph_default_width;
                    graphs.push(Graph::new(*gw, gh, Some(Gradient::Cpu), sym, invert, true, 0, 0));
                }
            };

            init_graph_vec(
                &mut self.cpu.graphs_upper,
                self.cpu.graph_up_height,
                &mut self.cpu.graph_up_width,
                graph_up_field,
                false,
            );
            if !single_graph {
                init_graph_vec(
                    &mut self.cpu.graphs_lower,
                    self.cpu.graph_low_height,
                    &mut self.cpu.graph_low_width,
                    graph_lo_field,
                    cfg.cpu_invert_lower,
                );
            }

            // Inline GPU meters & mini-graphs
            if show_gpu && self.cpu.b_columns > 1 {
                self.cpu.gpu_temp_graphs.resize(gpus.gpus.len(), Graph::default());
                self.cpu.gpu_mem_graphs.resize(gpus.gpus.len(), Graph::default());
                self.cpu.gpu_meters.resize(gpus.gpus.len(), Meter::default());
                let gpu_gw = if self.cpu.b_width < 42 { 4 } else { 5 };
                for (i, g) in gpus.gpus.iter().enumerate() {
                    if gpu_auto && self.gpu.shown_panels.contains(&i) {
                        continue;
                    }
                    let mut wl = self.cpu.b_width
                        - 10
                        - if gpus.gpus.len() > 9 {
                            2
                        } else if gpus.gpus.len() > 1 {
                            1
                        } else {
                            0
                        };
                    if g.supported.temp_info && show_temps {
                        self.cpu.gpu_temp_graphs[i] =
                            Graph::new(gpu_gw, 1, Some(Gradient::Temp), sym, false, false, g.temp_max, -23);
                        wl -= 11;
                    }
                    if g.supported.mem_used && g.supported.mem_total {
                        self.cpu.gpu_mem_graphs[i] =
                            Graph::new(gpu_gw, 1, Some(Gradient::Used), sym, false, false, 0, 0);
                        wl -= 5;
                    }
                    if g.supported.mem_used {
                        wl -= 5;
                    }
                    if g.supported.mem_total {
                        wl -= 6;
                    }
                    if g.supported.pwr_usage {
                        wl -= 6;
                    }
                    if g.supported.gpu_utilization {
                        self.cpu.gpu_meters[i] = Meter::new(wl.max(1), Gradient::Cpu, false);
                    }
                }
            }

            let mut cpu_meter_w = self.cpu.b_width
                - if show_temps {
                    23 - if self.cpu.b_column_size <= 1 && self.cpu.b_columns == 1 { 6 } else { 0 }
                } else {
                    11
                };
            if show_watts {
                cpu_meter_w -= 6;
            }
            self.cpu.cpu_meter = Meter::new(cpu_meter_w.max(1), Gradient::Cpu, false);

            if self.cpu.mid_line {
                let mid_y = self.cpu.y + self.cpu.graph_up_height + 1;
                mv_to(out, mid_y, self.cpu.x);
                out.push_str(fx::UB);
                out.push_str(&theme.colors.cpu_box);
                out.push_str(symbols::DIV_LEFT);
                out.push_str(&theme.colors.div_line);
                push_repeat(out, symbols::H_LINE, (self.cpu.width - self.cpu.b_width - 2).max(0) as usize);
                out.push_str(symbols::DIV_RIGHT);
                let lbl_x = self.cpu.x + ((self.cpu.width - self.cpu.b_width) / 2)
                    - ((graph_up_field.len() + graph_lo_field.len()) as i32 / 2)
                    - 4;
                mv_to(out, mid_y, lbl_x);
                out.push_str(&theme.colors.main_fg);
                out.push_str(graph_up_field);
                mv_r(out, 1);
                out.push_str("▲▼");
                mv_r(out, 1);
                out.push_str(graph_lo_field);
            }

            if self.cpu.b_column_size > 0 || extra_width > 0 {
                self.cpu.core_graphs.clear();
                let cw = 5 * self.cpu.b_column_size + extra_width;
                for _ in 0..cpu.core_percent.len() {
                    self.cpu.core_graphs.push(Graph::new(cw, 1, Some(Gradient::Cpu), sym, false, false, 0, 0));
                }
            }

            if show_temps {
                self.cpu.temp_graphs.clear();
                self.cpu.temp_graphs.push(Graph::new(
                    5,
                    1,
                    Some(Gradient::Temp),
                    sym,
                    false,
                    false,
                    safe_temp_max,
                    -23,
                ));
                if !hide_cores && self.cpu.b_column_size > 1 {
                    for _ in 1..cpu.temp.len() {
                        self.cpu.temp_graphs.push(Graph::new(
                            5,
                            1,
                            Some(Gradient::Temp),
                            sym,
                            false,
                            false,
                            safe_temp_max,
                            -23,
                        ));
                    }
                }
            }
        }

        // Battery indicator
        if cfg.show_battery && cpu.battery.present {
            let b = &cpu.battery;
            if self.cpu.redraw
                || b.percent != self.cpu.old_bat_percent
                || (cfg.show_battery_watts && (b.watts - self.cpu.old_bat_watts).abs() > 0.01)
                || b.seconds != self.cpu.old_bat_seconds
                || b.status != self.cpu.old_bat_status
            {
                self.cpu.old_bat_percent = b.percent;
                self.cpu.old_bat_watts = b.watts;
                self.cpu.old_bat_seconds = b.seconds;
                self.cpu.old_bat_status.clone_from(&b.status);

                let str_time = if b.seconds > 0 { sec_to_dhms(b.seconds as u64, false, true) } else { String::new() };
                let str_percent = format!("{}%", b.percent);
                let str_watts =
                    if b.watts >= 0.0 && cfg.show_battery_watts { format!("{:.2}W", b.watts) } else { String::new() };
                let bat_sym = match b.status.as_str() {
                    "charging" => "▲",
                    "discharging" => "▼",
                    "full" => "■",
                    _ => "○",
                };
                let upd_len = cfg.update_ms.to_string().len() as i32;
                let cur_len = (if term_width >= 100 { 11 } else { 0 })
                    + str_time.len() as i32
                    + str_percent.len() as i32
                    + str_watts.len() as i32
                    + upd_len;
                let cur_pos = term_width - cur_len - 17;
                let by = if cfg.cpu_bottom { self.cpu.y + self.cpu.height - 1 } else { self.cpu.y };

                if (self.cpu.bat_pos != cur_pos || self.cpu.bat_len != cur_len)
                    && self.cpu.bat_pos > 0
                    && !self.cpu.redraw
                {
                    mv_to(out, by, self.cpu.bat_pos);
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.cpu_box);
                    push_repeat(out, symbols::H_LINE, (self.cpu.bat_len + 4) as usize);
                }
                self.cpu.bat_pos = cur_pos;
                self.cpu.bat_len = cur_len;

                mv_to(out, by, cur_pos);
                out.push_str(&theme.colors.cpu_box);
                out.push_str(tl_sym);
                out.push_str(&theme.colors.title);
                out.push_str(fx::B);
                out.push_str("BAT");
                out.push_str(bat_sym);
                out.push(' ');
                out.push_str(&str_percent);
                if term_width >= 100 {
                    out.push_str(fx::UB);
                    out.push(' ');
                    self.cpu.bat_meter.render_into(out, b.percent, theme);
                    out.push_str(fx::B);
                }
                if !str_time.is_empty() {
                    out.push(' ');
                    out.push_str(&theme.colors.title);
                    out.push_str(&str_time);
                }
                if !str_watts.is_empty() {
                    out.push(' ');
                    out.push_str(&theme.colors.title);
                    out.push_str(fx::B);
                    out.push_str(&str_watts);
                }
                out.push_str(fx::UB);
                out.push_str(&theme.colors.cpu_box);
                out.push_str(tr_sym);
            }
        } else if self.cpu.bat_pos > 0 {
            let by = if cfg.cpu_bottom { self.cpu.y + self.cpu.height - 1 } else { self.cpu.y };
            mv_to(out, by, self.cpu.bat_pos);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.cpu_box);
            push_repeat(out, symbols::H_LINE, (self.cpu.bat_len + 4) as usize);
            self.cpu.bat_pos = 0;
            self.cpu.bat_len = 0;
        }

        // Upper & lower CPU/GPU graphs
        let no_chg = data_same && !self.cpu.redraw;
        out.push_str(fx::UB);
        mv_to(out, self.cpu.y + 1, self.cpu.x + 1);
        Self::render_cpu_graph_group(
            out,
            &mut self.cpu.graphs_upper,
            self.cpu.graph_up_height,
            self.cpu.graph_up_width,
            graph_up_field,
            cpu,
            gpus,
            gpu_auto,
            &self.gpu.shown_panels,
            no_chg,
            theme,
        );
        if !single_graph && self.cpu.graph_low_height > 0 {
            mv_to(
                out,
                self.cpu.y + self.cpu.graph_up_height + 1 + if self.cpu.mid_line { 1 } else { 0 },
                self.cpu.x + 1,
            );
            Self::render_cpu_graph_group(
                out,
                &mut self.cpu.graphs_lower,
                self.cpu.graph_low_height,
                self.cpu.graph_low_width,
                graph_lo_field,
                cpu,
                gpus,
                gpu_auto,
                &self.gpu.shown_panels,
                no_chg,
                theme,
            );
        }

        // Uptime overlay
        if cfg.show_uptime {
            let mut upstr = sec_to_dhms(cpu.uptime_secs.max(0.0) as u64, false, false);
            if upstr.len() > 8 {
                upstr.truncate(upstr.len() - 3);
            }
            let up_y = self.cpu.y + if single_graph || !cfg.cpu_invert_lower { 1 } else { self.cpu.height - 2 };
            mv_to(out, up_y, self.cpu.x + 2);
            out.push_str(&theme.colors.graph_text);
            out.push_str("up");
            mv_r(out, 1);
            push_trans(out, &upstr);
        }

        // CPU frequency badge
        let freq_range = cfg!(target_os = "linux") && cfg.freq_mode == "range";
        if cfg.show_cpu_freq && !cpu.cpu_hz.is_empty() {
            let col_off = if freq_range { 20 } else { 10 };
            let dash_base = if freq_range { 17 } else { 7 };
            mv_to(out, self.cpu.b_y, self.cpu.b_x + self.cpu.b_width - col_off);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            push_repeat(out, symbols::H_LINE, (dash_base - cpu.cpu_hz.len() as i32).max(0) as usize);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(fx::B);
            out.push_str(&theme.colors.title);
            out.push_str(&cpu.cpu_hz);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_RIGHT);
        }

        // Total CPU meter + temp + watts
        let total_pct = cpu.total.last().clamp(0, 100);
        mv_to(out, self.cpu.b_y + 1, self.cpu.b_x + 1);
        out.push_str(&theme.colors.main_fg);
        out.push_str(fx::B);
        out.push_str("CPU ");
        self.cpu.cpu_meter.render_into(out, total_pct as i32, theme);
        out.push_str(&theme.cpu[total_pct as usize]);
        let mut ib = itoa::Buffer::new();
        push_rjust(out, ib.format(total_pct), 4, false);
        out.push_str(&theme.colors.main_fg);
        out.push('%');

        if show_temps {
            let raw_t = cpu.temp[0].last();
            let (temp_val, unit) = celsius_to(raw_t, &cfg.temp_scale);
            let tc = &theme.temp[((raw_t * 100 / safe_temp_max).clamp(0, 100)) as usize];
            if (self.cpu.b_column_size > 1 || self.cpu.b_columns > 1) && !self.cpu.temp_graphs.is_empty() {
                out.push(' ');
                out.push_str(&theme.colors.inactive_fg);
                push_repeat(out, graph_bg, 5);
                mv_l(out, 5);
                out.push_str(tc);
                self.cpu.temp_graphs[0].render_into(out, &cpu.temp[0], no_chg, theme);
            }
            out.push_str(tc);
            let mut tb = itoa::Buffer::new();
            push_rjust(out, tb.format(temp_val), 4, false);
            out.push_str(&theme.colors.main_fg);
            out.push_str(unit);
        }

        if show_watts {
            let clamped = cpu.usage_watts.clamp(0.0, 999.0);
            let prec = if clamped < 9.995 {
                2
            } else if clamped < 99.95 {
                1
            } else {
                0
            };
            let cwatts = format!(" {:>4.prec$}", clamped);
            if clamped > self.cpu.max_observed_pwr {
                self.cpu.max_observed_pwr = clamped;
            }
            let pi = ((clamped / self.cpu.max_observed_pwr.max(0.001)) * 100.0).clamp(0.0, 100.0) as usize;
            out.push_str(&theme.cached[pi]);
            out.push_str(&cwatts);
            out.push_str(&theme.colors.main_fg);
            out.push('W');
        }
        out.push_str(&theme.colors.div_line);
        out.push_str(symbols::V_LINE);

        // Per-core meters/graphs & temps
        let n_gpus_to_show =
            if show_gpu { (gpus.gpus.len() - if gpu_always { 0 } else { self.gpu.shown }) as i32 } else { 0 };
        let max_row = self.cpu.b_height - 3 - n_gpus_to_show;
        let mut cx = 0i32;
        let mut cy = 1i32;
        let mut cc = 0i32;
        let mut core_width = if self.cpu.b_column_size == 0 { 2usize } else { 3usize };
        if cpu.core_count >= 100 {
            core_width += 1;
        }
        let cores_per_col = ((cpu.core_count as f64) / (self.cpu.b_columns.max(1) as f64)).ceil() as i32;

        for n in 0..cpu.core_count {
            let enabled = cpu.is_core_active(n as i32);
            let fg_c = if enabled { &theme.colors.main_fg } else { &theme.colors.inactive_fg };
            mv_to(out, self.cpu.b_y + cy + 1, self.cpu.b_x + cx + 1);
            out.push_str(fg_c);
            if cpu.core_count < 100 {
                out.push_str(fx::B);
                out.push('C');
                out.push_str(fx::UB);
            }
            let mut nb = itoa::Buffer::new();
            push_ljust(out, nb.format(n), core_width, false);

            if (self.cpu.b_column_size > 0 || extra_width > 0) && n < self.cpu.core_graphs.len() {
                let gw = (5 * self.cpu.b_column_size + extra_width) as usize;
                out.push_str(&theme.colors.inactive_fg);
                push_repeat(out, graph_bg, gw);
                mv_l(out, gw as i32);
                self.cpu.core_graphs[n].render_into(out, &cpu.core_percent[n], no_chg, theme);
            }

            let cp = cpu.core_percent[n].last().clamp(0, 100);
            if enabled {
                out.push_str(&theme.cpu[cp as usize]);
            } else {
                out.push_str(&theme.colors.inactive_fg);
            }
            let mut pb = itoa::Buffer::new();
            push_rjust(out, pb.format(cp), if self.cpu.b_column_size < 2 { 3 } else { 4 }, false);
            out.push_str(fg_c);
            out.push('%');

            if show_temps
                && !hide_cores
                && let Some(core_temps) = cpu.temp.get(n + 1)
                && !core_temps.is_empty()
            {
                let last_t = core_temps.last();
                let (tval, unit) = celsius_to(last_t, &cfg.temp_scale);
                let tcol = if enabled {
                    &theme.temp[((last_t * 100 / safe_temp_max).clamp(0, 100)) as usize]
                } else {
                    &theme.colors.inactive_fg
                };
                if self.cpu.b_column_size > 1 && n + 1 < self.cpu.temp_graphs.len() {
                    out.push(' ');
                    out.push_str(&theme.colors.inactive_fg);
                    push_repeat(out, graph_bg, 5);
                    mv_l(out, 5);
                    self.cpu.temp_graphs[n + 1].render_into(out, core_temps, no_chg, theme);
                }
                out.push_str(tcol);
                let mut tb = itoa::Buffer::new();
                push_rjust(out, tb.format(tval), 4, false);
                out.push_str(fg_c);
                out.push_str(unit);
            }

            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::V_LINE);

            cy += 1;
            if (cy > cores_per_col || cy >= max_row) && n + 1 != cpu.core_count {
                cc += 1;
                if cc >= self.cpu.b_columns {
                    break;
                }
                cy = 1;
                cx = (self.cpu.b_width / self.cpu.b_columns) * cc;
            }
        }

        // Load average
        if cy < self.cpu.b_height - 1 && cc <= self.cpu.b_columns {
            cy = self.cpu.b_height - 2 - n_gpus_to_show;
            let load_str = format!(" {:.2} {:.2} {:.2}", cpu.load_avg[0], cpu.load_avg[1], cpu.load_avg[2]);
            let pre = "Load avg:";
            let pad = (self.cpu.b_width - (pre.len() + load_str.len()) as i32 - 2).max(0) as usize;
            mv_to(out, self.cpu.b_y + cy, self.cpu.b_x + 1);
            push_spaces(out, pad);
            out.push_str(&theme.colors.main_fg);
            out.push_str(fx::B);
            out.push_str(pre);
            out.push_str(fx::UB);
            out.push_str(&load_str);
        }

        // Inline GPU summary rows
        if show_gpu {
            for (i, g) in gpus.gpus.iter().enumerate() {
                if gpu_auto && self.gpu.shown_panels.contains(&i) {
                    continue;
                }
                cy += 1;
                if cy > self.cpu.b_height - 1 {
                    break;
                }
                mv_to(out, self.cpu.b_y + cy, self.cpu.b_x + 1);
                out.push_str(&theme.colors.main_fg);
                out.push_str(fx::B);
                out.push_str("GPU");
                if gpus.gpus.len() > 1 {
                    let mut ib = itoa::Buffer::new();
                    push_rjust(out, ib.format(i), if gpus.gpus.len() > 9 { 2 } else { 1 }, false);
                }
                if g.supported.gpu_utilization {
                    let pct = g.gpu_totals.last().clamp(0, 100);
                    out.push(' ');
                    if self.cpu.b_columns > 1 && i < self.cpu.gpu_meters.len() {
                        self.cpu.gpu_meters[i].render_into(out, pct as i32, theme);
                        out.push_str(&theme.cpu[pct as usize]);
                    }
                    let mut pb = itoa::Buffer::new();
                    push_rjust(out, pb.format(pct), 3, false);
                    out.push_str(&theme.colors.main_fg);
                    out.push('%');
                    if self.cpu.b_columns == 1 {
                        out.push(' ');
                    }
                }
                if g.supported.mem_used
                    && g.supported.mem_total
                    && self.cpu.b_columns > 1
                    && i < self.cpu.gpu_mem_graphs.len()
                {
                    let vp = g.gpu_vram_totals.last().clamp(0, 100) as usize;
                    out.push(' ');
                    out.push_str(&theme.colors.inactive_fg);
                    push_repeat(out, graph_bg, 5);
                    mv_l(out, 5);
                    out.push_str(&theme.used[vp]);
                    self.cpu.gpu_mem_graphs[i].render_into(out, &g.gpu_vram_totals, no_chg, theme);
                }
                if g.supported.mem_used {
                    out.push_str(&theme.colors.main_fg);
                    let h = floating_humanizer(g.mem_used.max(0) as u64, true, 0, false, false, cfg);
                    push_rjust(out, &h, 5, false);
                }
                if g.supported.mem_total {
                    out.push_str(&theme.colors.inactive_fg);
                    out.push('/');
                    out.push_str(&theme.colors.main_fg);
                    let h = floating_humanizer(g.mem_total.max(0) as u64, true, 0, false, false, cfg);
                    push_ljust(out, &h, 4, false);
                }
                if show_temps && g.supported.temp_info {
                    let raw_t = g.temp.last();
                    let (tval, unit) = celsius_to(raw_t, &cfg.temp_scale);
                    let tc = &theme.temp[((raw_t * 100 / g.temp_max.max(1)).clamp(0, 100)) as usize];
                    out.push(' ');
                    if self.cpu.b_columns > 1 && i < self.cpu.gpu_temp_graphs.len() {
                        out.push_str(&theme.colors.inactive_fg);
                        push_repeat(out, graph_bg, 5);
                        mv_l(out, 5);
                        out.push_str(tc);
                        self.cpu.gpu_temp_graphs[i].render_into(out, &g.temp, no_chg, theme);
                    } else {
                        out.push_str(tc);
                    }
                    let mut tb = itoa::Buffer::new();
                    push_rjust(out, tb.format(tval), 3, false);
                    out.push_str(&theme.colors.main_fg);
                    out.push_str(unit);
                }
                if g.supported.pwr_usage {
                    let pp = g.gpu_pwr_totals.last().clamp(0, 100) as usize;
                    let w = g.pwr_usage as f64 / 1000.0;
                    let prec = if g.pwr_usage < 10_000 {
                        2
                    } else if g.pwr_usage < 100_000 {
                        1
                    } else {
                        0
                    };
                    out.push(' ');
                    out.push_str(&theme.cached[pp]);
                    out.push_str(&format!("{:>4.prec$}", w));
                    out.push_str(&theme.colors.main_fg);
                    out.push('W');
                }
            }
        }

        self.cpu.redraw = false;
        out.push_str(&theme.colors.reset);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_cpu_graph_group(
        out: &mut String,
        graphs: &mut [Graph],
        gh: i32,
        gw: i32,
        field: &str,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        gpu_auto: bool,
        shown_panels: &[usize],
        data_same: bool,
        theme: &Theme,
    ) {
        if field.starts_with("gpu") {
            if field.ends_with("totals") {
                let total_to_draw = gpus.gpus.len() - if gpu_auto { shown_panels.len() } else { 0 };
                let mut drawn = 0usize;
                for (i, g) in gpus.gpus.iter().enumerate() {
                    if gpu_auto && shown_panels.contains(&i) {
                        continue;
                    }
                    if i < graphs.len() {
                        graphs[i].render_into(out, g.percent_history(field), data_same, theme);
                    }
                    if total_to_draw > 1 {
                        let i_str = i.to_string();
                        mv_l(out, (gw - 1).max(0));
                        mv_u(out, gh / 2);
                        if gw > 5 {
                            out.push_str("GPU");
                        }
                        out.push_str(&i_str);
                        mv_d(out, gh / 2);
                        mv_r(out, (gw - 1 - if gw > 5 { 3 } else { 0 } - i_str.len() as i32).max(0));
                    }
                    drawn += 1;
                    if drawn < total_to_draw {
                        out.push_str(&theme.colors.div_line);
                        for _ in 0..gh {
                            out.push_str(symbols::V_LINE);
                            mv_l(out, 1);
                            mv_u(out, 1);
                        }
                        mv_r(out, 1);
                        mv_d(out, 1);
                    }
                }
            } else if let Some(gr) = graphs.first_mut() {
                gr.render_into(out, gpus.shared_history(field), data_same, theme);
            }
        } else if let Some(gr) = graphs.first_mut() {
            gr.render_into(out, cpu.field_history(field), data_same, theme);
        }
    }

    // -----------------------------------------------------------------------
    // Dedicated GPU Panels (gpu0..gpu5)
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn draw_gpu(
        &mut self,
        out: &mut String,
        gpu: &GpuInfo,
        panel_slot: usize,
        cfg: &Config,
        theme: &Theme,
        force_redraw: bool,
        data_same: bool,
    ) {
        if panel_slot >= self.gpu.shown {
            return;
        }
        if force_redraw {
            self.gpu.redraw[panel_slot] = true;
        }
        let x = self.gpu.x_vec[panel_slot];
        let y = self.gpu.y_vec[panel_slot];
        let b_x = self.gpu.b_x_vec[panel_slot];
        let b_y = self.gpu.b_y_vec[panel_slot];
        let b_width = self.gpu.b_width;
        let b_h = self.gpu.b_height_vec[panel_slot];

        let show_temps = gpu.supported.temp_info && cfg.check_temp;
        let sym = symbols::GraphSymbol::resolve(&cfg.graph_symbol_gpu, &cfg.graph_symbol, cfg.tty_mode);
        let graph_bg = sym.bg_char();
        let single_graph = !cfg.gpu_mirror_graph;
        let up_h = if single_graph { b_h } else { (b_h + 1) / 2 };
        let lo_h = if single_graph { 0 } else { b_h - up_h };

        if self.gpu.redraw[panel_slot] {
            out.push_str(&self.gpu.box_outline[panel_slot]);
            if gpu.supported.gpu_utilization {
                let gw = (x + self.gpu.width - b_width - 3).max(1);
                self.gpu.graph_upper[panel_slot] = Graph::new(gw, up_h, Some(Gradient::Cpu), sym, false, true, 0, 0);
                if !single_graph {
                    self.gpu.graph_lower[panel_slot] =
                        Graph::new(gw, lo_h, Some(Gradient::Cpu), sym, cfg.cpu_invert_lower, true, 0, 0);
                }
                self.gpu.gpu_meter[panel_slot] =
                    Meter::new((b_width - if show_temps { 25 } else { 12 }).max(1), Gradient::Cpu, false);
            }
            if gpu.supported.temp_info {
                self.gpu.temp_graph[panel_slot] =
                    Graph::new(6, 1, Some(Gradient::Temp), sym, false, false, gpu.temp_max, -23);
            }
            if gpu.supported.pwr_usage {
                let pw = b_width - if gpu.supported.pwr_state && gpu.pwr_state != 32 { 25 } else { 12 };
                self.gpu.pwr_meter[panel_slot] = Meter::new(pw.max(1), Gradient::Cached, false);
            }
            if gpu.supported.mem_utilization {
                self.gpu.mem_util_graph[panel_slot] =
                    Graph::new((b_width / 2 - 1).max(1), 2, Some(Gradient::Free), sym, false, false, 100, 4);
            }
            if gpu.supported.mem_used && gpu.supported.mem_total {
                let mh = 2 + if gpu.supported.mem_utilization { 2 } else { 0 };
                self.gpu.mem_used_graph[panel_slot] =
                    Graph::new((b_width / 2 - 2).max(1), mh, Some(Gradient::Used), sym, false, false, 0, 0);
            }
            if gpu.supported.encoder_utilization {
                self.gpu.enc_meter[panel_slot] = Meter::new((b_width / 2 - 10).max(1), Gradient::Cpu, false);
            }
        }

        let no_chg = data_same && !self.gpu.redraw[panel_slot];
        let mut rows_used = 1i32;

        if gpu.supported.gpu_utilization {
            out.push_str(fx::UB);
            mv_to(out, y + rows_used, x + 1);
            self.gpu.graph_upper[panel_slot].render_into(out, &gpu.gpu_totals, no_chg, theme);
            if !single_graph && lo_h > 0 {
                mv_to(out, y + rows_used + up_h, x + 1);
                self.gpu.graph_lower[panel_slot].render_into(out, &gpu.gpu_totals, no_chg, theme);
            }
            let pct = gpu.gpu_totals.last().clamp(0, 100);
            mv_to(out, b_y + rows_used, b_x + 1);
            out.push_str(&theme.colors.main_fg);
            out.push_str(fx::B);
            out.push_str("GPU ");
            self.gpu.gpu_meter[panel_slot].render_into(out, pct as i32, theme);
            out.push_str(&theme.cpu[pct as usize]);
            let mut pb = itoa::Buffer::new();
            push_rjust(out, pb.format(pct), 5, false);
            out.push_str(&theme.colors.main_fg);
            out.push('%');

            if show_temps {
                let raw_t = gpu.temp.last();
                let (tval, unit) = celsius_to(raw_t, &cfg.temp_scale);
                let tc = &theme.temp[((raw_t * 100 / gpu.temp_max.max(1)).clamp(0, 100)) as usize];
                out.push(' ');
                out.push_str(&theme.colors.inactive_fg);
                push_repeat(out, graph_bg, 6);
                mv_l(out, 6);
                out.push_str(tc);
                self.gpu.temp_graph[panel_slot].render_into(out, &gpu.temp, no_chg, theme);
                let mut tb = itoa::Buffer::new();
                push_rjust(out, tb.format(tval), 4, false);
                out.push_str(&theme.colors.main_fg);
                out.push_str(unit);
            }
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::V_LINE);
            rows_used += 1;
        }

        if gpu.supported.gpu_clock {
            let clk = gpu.gpu_clock_speed.to_string();
            mv_to(out, b_y, b_x + b_width - 12);
            out.push_str(&theme.colors.div_line);
            push_repeat(out, symbols::H_LINE, (5 - clk.len() as i32).max(0) as usize);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(fx::B);
            out.push_str(&theme.colors.title);
            out.push_str(&clk);
            out.push_str(" MHz");
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_RIGHT);
        }

        if gpu.supported.pwr_usage {
            let pp = gpu.gpu_pwr_totals.last().clamp(0, 100);
            let prec = if gpu.pwr_usage < 10_000 {
                2
            } else if gpu.pwr_usage < 100_000 {
                1
            } else {
                0
            };
            mv_to(out, b_y + rows_used, b_x + 1);
            out.push_str(&theme.colors.main_fg);
            out.push_str(fx::B);
            out.push_str("PWR ");
            self.gpu.pwr_meter[panel_slot].render_into(out, pp as i32, theme);
            out.push_str(&theme.cached[pp as usize]);
            out.push_str(&format!("{:>5.prec$}", gpu.pwr_usage as f64 / 1000.0));
            out.push_str(&theme.colors.main_fg);
            out.push('W');
            if gpu.supported.pwr_state && gpu.pwr_state != 32 {
                out.push_str(" P-state: ");
                if gpu.pwr_state <= 9 {
                    out.push(' ');
                }
                out.push('P');
                out.push_str(&theme.cached[gpu.pwr_state.clamp(0, 100) as usize]);
                push_int(out, gpu.pwr_state);
            }
            rows_used += 1;
        }

        if gpu.supported.encoder_utilization && gpu.supported.decoder_utilization {
            let enc = gpu.encoder_utilization.clamp(0, 100);
            let dec = gpu.decoder_utilization.clamp(0, 100);
            mv_to(out, b_y + rows_used, b_x + 1);
            out.push_str(&theme.colors.main_fg);
            out.push_str(fx::B);
            out.push_str("ENC ");
            self.gpu.enc_meter[panel_slot].render_into(out, enc as i32, theme);
            out.push_str(&theme.cpu[enc as usize]);
            let mut b = itoa::Buffer::new();
            push_rjust(out, b.format(enc), 4, false);
            out.push_str(&theme.colors.main_fg);
            out.push('%');
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::V_LINE);
            out.push_str(&theme.colors.main_fg);
            out.push_str(fx::B);
            out.push_str("DEC ");
            self.gpu.enc_meter[panel_slot].render_into(out, dec as i32, theme);
            out.push_str(&theme.cpu[dec as usize]);
            push_rjust(out, b.format(dec), 4, false);
            out.push_str(&theme.colors.main_fg);
            out.push('%');
            rows_used += 1;
        }

        if gpu.supported.mem_total || gpu.supported.mem_used {
            mv_to(out, b_y + rows_used, b_x);
            if gpu.supported.mem_total && gpu.supported.mem_used {
                let used_s = floating_humanizer(gpu.mem_used.max(0) as u64, false, 0, false, false, cfg);
                let total_s = floating_humanizer(gpu.mem_total.max(0) as u64, false, 0, false, false, cfg);
                let offset = 1 + 2 + if gpu.supported.mem_utilization { 2 } else { 0 };

                out.push_str(&theme.colors.div_line);
                out.push_str(symbols::DIV_LEFT);
                out.push_str(symbols::H_LINE);
                out.push_str(symbols::TITLE_LEFT);
                out.push_str(fx::B);
                out.push_str(&theme.colors.title);
                out.push_str("vram");
                out.push_str(&theme.colors.div_line);
                out.push_str(fx::UB);
                out.push_str(symbols::TITLE_RIGHT);
                push_repeat(out, symbols::H_LINE, (b_width / 2 - 8).max(0) as usize);
                out.push_str(symbols::DIV_UP);
                mv_d(out, offset);
                mv_l(out, 1);
                out.push_str(symbols::DIV_DOWN);
                mv_l(out, 1);
                mv_u(out, 1);
                for _ in 0..(offset - 1) {
                    out.push_str(symbols::V_LINE);
                    mv_l(out, 1);
                    mv_u(out, 1);
                }
                out.push_str(symbols::DIV_UP);
                out.push_str(symbols::H_LINE);
                out.push_str(&theme.colors.title);
                out.push_str("Used:");
                out.push_str(&theme.colors.div_line);
                push_repeat(
                    out,
                    symbols::H_LINE,
                    (b_width / 2 + b_width % 2 - 9 - used_s.len() as i32).max(0) as usize,
                );
                out.push_str(&theme.colors.title);
                out.push_str(&used_s);
                out.push_str(&theme.colors.div_line);
                out.push_str(symbols::H_LINE);
                out.push_str(symbols::DIV_RIGHT);
                mv_d(out, 1);
                mv_l(out, b_width / 2 - 1);
                self.gpu.mem_used_graph[panel_slot].render_into(out, &gpu.gpu_vram_totals, no_chg, theme);
                mv_l(out, b_width - 3);
                mv_u(out, 1 + if gpu.supported.mem_utilization { 2 } else { 0 });
                out.push_str(&theme.colors.main_fg);
                out.push_str(fx::B);
                out.push_str("Total:");
                push_rjust(out, &total_s, (b_width / 2 - 9).max(1) as usize, false);
                out.push_str(fx::UB);
                mv_r(out, 3);
                let mut vb = itoa::Buffer::new();
                push_rjust(out, vb.format(gpu.gpu_vram_totals.last()), 3, false);
                out.push('%');

                if gpu.supported.mem_utilization {
                    mv_l(out, b_width / 2 + 6);
                    mv_d(out, 1);
                    out.push_str(&theme.colors.div_line);
                    out.push_str(symbols::DIV_LEFT);
                    out.push_str(symbols::H_LINE);
                    out.push_str(&theme.colors.title);
                    out.push_str("Utilization:");
                    out.push_str(&theme.colors.div_line);
                    push_repeat(out, symbols::H_LINE, (b_width / 2 - 14).max(0) as usize);
                    out.push_str(symbols::DIV_RIGHT);
                    mv_l(out, b_width / 2);
                    mv_d(out, 1);
                    self.gpu.mem_util_graph[panel_slot].render_into(out, &gpu.mem_utilization_percent, no_chg, theme);
                    mv_l(out, b_width / 2 - 1);
                    mv_u(out, 1);
                    let mut mb = itoa::Buffer::new();
                    push_rjust(out, mb.format(gpu.mem_utilization_percent.last()), 3, false);
                    out.push('%');
                }
                if gpu.supported.mem_clock {
                    let clk = gpu.mem_clock_speed.to_string();
                    mv_to(out, b_y + rows_used, b_x + b_width / 2 - 11);
                    out.push_str(&theme.colors.div_line);
                    push_repeat(out, symbols::H_LINE, (5 - clk.len() as i32).max(0) as usize);
                    out.push_str(symbols::TITLE_LEFT);
                    out.push_str(fx::B);
                    out.push_str(&theme.colors.title);
                    out.push_str(&clk);
                    out.push_str(" MHz");
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.div_line);
                    out.push_str(symbols::TITLE_RIGHT);
                }
            } else {
                out.push_str(&theme.colors.main_fg);
                mv_r(out, 1);
                let div = if gpu.supported.mem_clock { 2 } else { 1 };
                if gpu.supported.mem_total {
                    out.push_str("VRAM total:");
                    let h = floating_humanizer(gpu.mem_total.max(0) as u64, false, 0, false, false, cfg);
                    push_rjust(out, &h, (b_width / div - 14).max(1) as usize, false);
                } else {
                    out.push_str("VRAM usage:");
                    let h = floating_humanizer(gpu.mem_used.max(0) as u64, false, 0, false, false, cfg);
                    push_rjust(out, &h, (b_width / div - 14).max(1) as usize, false);
                }
                if gpu.supported.mem_clock {
                    out.push_str("   VRAM clock:");
                    let s = format!("{} MHz", gpu.mem_clock_speed);
                    push_rjust(out, &s, (b_width / 2 - 13).max(1) as usize, false);
                }
            }
        }

        if gpu.supported.pcie_txrx && gpu.pcie_rx >= 0 && gpu.pcie_tx >= 0 {
            let tx_s = floating_humanizer(gpu.pcie_tx as u64, false, 1, false, true, cfg);
            let rx_s = floating_humanizer(gpu.pcie_rx as u64, false, 1, false, true, cfg);
            let box_h = gpu.supported.box_height_offset() + 4;
            mv_to(out, b_y + box_h - 3, b_x + 2);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_LEFT_DOWN);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            out.push_str("TX:");
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_RIGHT_DOWN);
            push_repeat(out, symbols::H_LINE, (b_width / 2 - 9 - tx_s.len() as i32).max(0) as usize);
            out.push_str(symbols::TITLE_LEFT_DOWN);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            out.push_str(&tx_s);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_RIGHT_DOWN);
            out.push_str(if gpu.supported.mem_total && gpu.supported.mem_used {
                symbols::DIV_DOWN
            } else {
                symbols::H_LINE
            });
            out.push_str(symbols::TITLE_LEFT_DOWN);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            out.push_str("RX:");
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_RIGHT_DOWN);
            push_repeat(out, symbols::H_LINE, (b_width / 2 + b_width % 2 - 9 - rx_s.len() as i32).max(0) as usize);
            out.push_str(symbols::TITLE_LEFT_DOWN);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            out.push_str(&rx_s);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.div_line);
            out.push_str(symbols::TITLE_RIGHT_DOWN);
            out.push_str(if cfg.tty_mode || !cfg.rounded_corners {
                symbols::RIGHT_DOWN
            } else {
                symbols::ROUND_RIGHT_DOWN
            });
        }

        self.gpu.redraw[panel_slot] = false;
        out.push_str(&theme.colors.reset);
    }

    // -----------------------------------------------------------------------
    // MEM & DISKS Box
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn draw_mem(
        &mut self,
        out: &mut String,
        cfg: &Config,
        theme: &Theme,
        mem: &MemInfo,
        input: &mut InputState,
        force_redraw: bool,
        data_same: bool,
    ) {
        if !self.mem.shown {
            return;
        }
        if force_redraw || mem.disks_changed {
            self.mem.redraw = true;
        }
        let sym = symbols::GraphSymbol::resolve(&cfg.graph_symbol_mem, &cfg.graph_symbol, cfg.tty_mode);
        let graph_bg = sym.bg_char();

        if self.mem.redraw {
            out.push_str(&self.mem.box_outline);
            self.mem.mem_meters.clear();
            self.mem.mem_graphs.clear();
            self.mem.disk_meters_used.clear();
            self.mem.disk_meters_free.clear();
            self.mem.io_graphs.clear();

            for &(name, grad) in &[
                ("used", Gradient::Used),
                ("available", Gradient::Available),
                ("cached", Gradient::Cached),
                ("free", Gradient::Free),
            ] {
                if cfg.mem_graphs {
                    self.mem.mem_graphs.insert(
                        name.into(),
                        Graph::new(self.mem.mem_meter_w, self.mem.graph_height, Some(grad), sym, false, false, 0, 0),
                    );
                } else {
                    self.mem.mem_meters.insert(name.into(), Meter::new(self.mem.mem_meter_w, grad, false));
                }
            }
            if cfg.show_swap && mem.has_swap {
                for &(name, grad) in &[("swap_used", Gradient::Used), ("swap_free", Gradient::Free)] {
                    if cfg.mem_graphs {
                        self.mem.mem_graphs.insert(
                            name.into(),
                            Graph::new(
                                self.mem.mem_meter_w,
                                self.mem.graph_height,
                                Some(grad),
                                sym,
                                false,
                                false,
                                0,
                                0,
                            ),
                        );
                    } else {
                        self.mem.mem_meters.insert(name.into(), Meter::new(self.mem.mem_meter_w, grad, false));
                    }
                }
            }

            if cfg.show_disks {
                if cfg.show_io_stat || cfg.io_mode {
                    let mut custom_speeds: FxHashMap<String, i64> = FxHashMap::default();
                    let mut half_height = 0i32;
                    if cfg.io_mode {
                        let min_h = if cfg.io_graph_combined { 1 } else { 2 };
                        self.mem.disks_io_h = (((self.mem.height - 2 - mem.disk_ios * 2) as f64
                            / mem.disk_ios.max(1) as f64)
                            .floor() as i32)
                            .max(min_h);
                        half_height = ((self.mem.disks_io_h as f64) / 2.0).ceil() as i32;
                        for entry in cfg.io_graph_speeds.split_whitespace() {
                            if let Some((mp, spd)) = entry.split_once(':')
                                && let Ok(v) = spd.parse::<i64>()
                            {
                                custom_speeds.insert(mp.to_string(), v);
                            }
                        }
                    }
                    for (mp, disk) in &mem.disks {
                        if disk.io_read.is_empty() {
                            continue;
                        }
                        self.mem.io_graphs.insert(
                            format!("{mp}_activity"),
                            Graph::new(
                                (self.mem.disks_width - 6).max(1),
                                1,
                                Some(Gradient::Available),
                                sym,
                                false,
                                false,
                                0,
                                0,
                            ),
                        );
                        if cfg.io_mode {
                            let speed_bytes = custom_speeds.get(mp).copied().unwrap_or(100) << 20;
                            if cfg.io_graph_combined {
                                self.mem.io_graphs.insert(
                                    mp.clone(),
                                    Graph::new(
                                        self.mem.disks_width,
                                        self.mem.disks_io_h,
                                        Some(Gradient::Available),
                                        sym,
                                        false,
                                        true,
                                        speed_bytes,
                                        0,
                                    ),
                                );
                            } else {
                                self.mem.io_graphs.insert(
                                    format!("{mp}_read"),
                                    Graph::new(
                                        self.mem.disks_width,
                                        half_height,
                                        Some(Gradient::Free),
                                        sym,
                                        false,
                                        true,
                                        speed_bytes,
                                        0,
                                    ),
                                );
                                self.mem.io_graphs.insert(
                                    format!("{mp}_write"),
                                    Graph::new(
                                        self.mem.disks_width,
                                        (self.mem.disks_io_h - half_height).max(1),
                                        Some(Gradient::Used),
                                        sym,
                                        true,
                                        true,
                                        speed_bytes,
                                        0,
                                    ),
                                );
                            }
                        }
                    }
                }

                for mp in mem.disks.keys() {
                    self.mem
                        .disk_meters_used
                        .insert(mp.clone(), Meter::new(self.mem.disk_meter_w.max(1), Gradient::Used, false));
                    if (mem.disks.len() as i32) * 3 < self.mem.height {
                        self.mem
                            .disk_meters_free
                            .insert(mp.clone(), Meter::new(self.mem.disk_meter_w.max(1), Gradient::Free, false));
                    }
                }

                mv_to(out, self.mem.y, self.mem.x + self.mem.width - 6);
                out.push_str(fx::UB);
                out.push_str(&theme.colors.mem_box);
                out.push_str(symbols::TITLE_LEFT);
                if cfg.io_mode {
                    out.push_str(fx::B);
                }
                out.push_str(&theme.colors.hi_fg);
                out.push('i');
                out.push_str(&theme.colors.title);
                out.push('o');
                out.push_str(fx::UB);
                out.push_str(&theme.colors.mem_box);
                out.push_str(symbols::TITLE_RIGHT);
                input.mouse_mappings.insert(
                    "i".into(),
                    MouseLoc { line: self.mem.y, col: self.mem.x + self.mem.width - 5, height: 1, width: 2 },
                );
            }
        }

        let no_chg = data_same && !self.mem.redraw;
        let x = self.mem.x;
        let y = self.mem.y;
        let height = self.mem.height;
        let mem_w = self.mem.mem_width;
        let gh = self.mem.graph_height;
        let big_mem = mem_w > 21;

        let mut divider_str = String::new();
        if gh > 0 {
            mv_l(&mut divider_str, 2);
            divider_str.push_str(&theme.colors.mem_box);
            divider_str.push_str(symbols::DIV_LEFT);
            divider_str.push_str(&theme.colors.div_line);
            push_repeat(&mut divider_str, symbols::H_LINE, (mem_w - 1).max(0) as usize);
            if !cfg.show_disks {
                divider_str.push_str(&theme.colors.mem_box);
            }
            divider_str.push_str(symbols::DIV_RIGHT);
            mv_l(&mut divider_str, mem_w - 1);
            divider_str.push_str(&theme.colors.main_fg);
        }

        // Total RAM header
        mv_to(out, y + 1, x + 2);
        out.push_str(&theme.colors.title);
        out.push_str(fx::B);
        out.push_str("Total:");
        let tot_h = floating_humanizer(mem.total_mem, false, 0, false, false, cfg);
        push_rjust(out, &tot_h, (mem_w - 9).max(1) as usize, false);
        out.push_str(fx::UB);
        out.push_str(&theme.colors.main_fg);

        let mut names: Vec<&str> = vec!["used", "available", "cached", "free"];
        if cfg.show_swap && mem.has_swap && !cfg.swap_disk {
            names.push("swap_used");
            names.push("swap_free");
        }

        let cx = 1i32;
        let mut cy = 1i32;
        for name in names {
            if cy > height - 4 {
                break;
            }
            let title = if name == "swap_used" {
                if cy > height - 5 {
                    break;
                }
                if height - cy > 6 {
                    if gh > 0 {
                        mv_to(out, y + 1 + cy, x + 1 + cx);
                        out.push_str(&divider_str);
                    }
                    cy += 1;
                }
                mv_to(out, y + 1 + cy, x + 1 + cx);
                out.push_str(&theme.colors.title);
                out.push_str(fx::B);
                out.push_str("Swap:");
                let sh = floating_humanizer(mem.swap_total, false, 0, false, false, cfg);
                push_rjust(out, &sh, (mem_w - 8).max(1) as usize, false);
                out.push_str(&theme.colors.main_fg);
                out.push_str(fx::UB);
                cy += 1;
                "Used"
            } else if name == "swap_free" {
                "Free"
            } else {
                match name {
                    "used" => "Used",
                    "available" => "Available",
                    "cached" => "Cached",
                    "free" => "Free",
                    _ => name,
                }
            };

            let val = mem.stat_by_name(name);
            let hist = mem.pct_by_name(name);
            let pct = hist.last().clamp(0, 100);
            let humanized = floating_humanizer(val, false, 0, false, false, cfg);
            let mut gfx = String::new();
            if cfg.mem_graphs {
                if let Some(gr) = self.mem.mem_graphs.get_mut(name) {
                    gr.render_into(&mut gfx, hist, no_chg, theme);
                }
            } else if let Some(m) = self.mem.mem_meters.get_mut(name) {
                m.render_into(&mut gfx, pct as i32, theme);
            }

            if self.mem.mem_size > 2 {
                let offset = if divider_str.is_empty() { (9 - humanized.len() as i32).max(0) } else { 0 };
                mv_to(out, y + 1 + cy, x + 1 + cx);
                out.push_str(&divider_str);
                out.push_str(&title[..title.len().min(if big_mem { 10 } else { 5 })]);
                out.push(':');
                mv_to(out, y + 1 + cy, x + cx + mem_w - 2 - humanized.len() as i32);
                if divider_str.is_empty() {
                    mv_l(out, offset);
                    push_spaces(out, offset as usize);
                    out.push_str(&humanized);
                } else {
                    push_trans(out, &humanized);
                }
                mv_to(out, y + 2 + cy, x + cx + if gh >= 2 { 0 } else { 1 });
                out.push_str(&gfx);
                if gh >= 2 {
                    mv_l(out, mem_w - 2);
                    mv_u(out, gh - 1);
                }
                let pct_s = format!("{pct}%");
                push_rjust(out, &pct_s, 4, false);
                cy += if gh == 0 { 2 } else { gh + 1 };
            } else {
                mv_to(out, y + 1 + cy, x + 1 + cx);
                push_ljust(out, title, if self.mem.mem_size > 1 { 5 } else { 1 }, false);
                if gh < 2 {
                    out.push(' ');
                }
                out.push_str(&gfx);
                out.push_str(&theme.colors.title);
                push_rjust(out, &humanized, if self.mem.mem_size > 1 { 9 } else { 7 }, false);
                cy += if gh == 0 { 1 } else { gh };
            }
        }
        if gh > 0 && cy < height - 2 {
            mv_to(out, y + 1 + cy, x + 1 + cx);
            out.push_str(&divider_str);
        }

        // Disks right pane
        if cfg.show_disks {
            let dcx = mem_w;
            let mut dcy = 0i32;
            let dw = self.mem.disks_width;
            let big_disk = dw >= 25;

            let mut d_div = String::new();
            mv_l(&mut d_div, 1);
            d_div.push_str(&theme.colors.div_line);
            d_div.push_str(symbols::DIV_LEFT);
            push_repeat(&mut d_div, symbols::H_LINE, dw.max(0) as usize);
            d_div.push_str(&theme.colors.mem_box);
            d_div.push_str(fx::UB);
            d_div.push_str(symbols::DIV_RIGHT);
            mv_l(&mut d_div, dw);

            if cfg.io_mode {
                for mp in &mem.disks_order {
                    let Some(disk) = mem.disks.get(mp) else { continue };
                    if dcy > height - 3 {
                        break;
                    }
                    if disk.io_read.is_empty() {
                        continue;
                    }
                    let total_s = floating_humanizer(disk.total.max(0) as u64, !big_disk, 0, false, false, cfg);
                    mv_to(out, y + 1 + dcy, x + 1 + dcx);
                    out.push_str(&d_div);
                    out.push_str(&theme.colors.title);
                    out.push_str(fx::B);
                    out.push_str(uresize(&disk.name, (dw - 8).max(1) as usize, false));
                    mv_to(out, y + 1 + dcy, x + dcx + dw - total_s.len() as i32);
                    push_trans(out, &total_s);
                    out.push_str(fx::UB);

                    if big_disk {
                        let up_s = disk.used_percent.to_string();
                        let mid = x + 1 + dcx + (dw as f64 / 2.0).round() as i32
                            - (up_s.len() as f64 / 2.0).round() as i32
                            - 1;
                        mv_to(out, y + 1 + dcy, mid);
                        out.push_str(&theme.colors.div_line);
                        out.push_str(symbols::H_LINE);
                        out.push_str(&theme.colors.main_fg);
                        out.push_str(&up_s);
                        out.push('%');
                        out.push_str(&theme.colors.div_line);
                        out.push_str(symbols::H_LINE);
                        out.push_str(&theme.colors.main_fg);
                    }
                    let act_key = format!("{mp}_activity");
                    if let Some(act_g) = self.mem.io_graphs.get_mut(&act_key) {
                        mv_to(out, y + 2 + dcy, x + 1 + dcx);
                        dcy += 1;
                        if big_disk {
                            out.push_str(" IO% ");
                        } else {
                            out.push_str(" IO   ");
                            mv_l(out, 2);
                        }
                        out.push_str(&theme.colors.inactive_fg);
                        push_repeat(out, graph_bg, (dw - 6).max(0) as usize);
                        mv_l(out, (dw - 6).max(0));
                        act_g.render_into(out, &disk.io_activity, no_chg, theme);
                        out.push_str(&theme.colors.main_fg);
                    }
                    dcy += 1;
                    if dcy > height - 3 {
                        break;
                    }
                    if cfg.io_graph_combined {
                        if let Some(cg) = self.mem.io_graphs.get_mut(mp) {
                            let r_last = disk.io_read.last();
                            let w_last = disk.io_write.last();
                            let comb: Vec<i64> =
                                disk.io_read.iter().zip(disk.io_write.iter()).map(|(a, b)| a + b).collect();
                            let comb_val = r_last + w_last;
                            if self.mem.disks_io_h == 1 {
                                mv_to(out, y + 1 + dcy, x + 1 + dcx);
                                push_spaces(out, 5);
                            }
                            mv_to(out, y + 1 + dcy, x + 1 + dcx);
                            cg.render_slice_into(out, &comb, no_chg, theme);
                            mv_to(out, y + 1 + dcy, x + 1 + dcx);
                            out.push_str(&theme.colors.main_fg);
                            if w_last > 0 {
                                out.push('▼');
                            }
                            if r_last > 0 {
                                out.push('▲');
                            }
                            if comb_val > 0 {
                                mv_r(out, 1);
                                out.push_str(&floating_humanizer(comb_val as u64, true, 0, false, false, cfg));
                            } else {
                                out.push_str("RW");
                            }
                            dcy += self.mem.disks_io_h;
                        }
                    } else {
                        let rk = format!("{mp}_read");
                        let wk = format!("{mp}_write");
                        if self.mem.io_graphs.contains_key(&rk) && self.mem.io_graphs.contains_key(&wk) {
                            let r_last = disk.io_read.last();
                            let w_last = disk.io_write.last();
                            let hr = if r_last > 0 {
                                format!("▲{}", floating_humanizer(r_last as u64, true, 0, false, false, cfg))
                            } else {
                                "R".into()
                            };
                            let hw = if w_last > 0 {
                                format!("▼{}", floating_humanizer(w_last as u64, true, 0, false, false, cfg))
                            } else {
                                "W".into()
                            };
                            if self.mem.disks_io_h <= 3 {
                                mv_to(out, y + 1 + dcy, x + 1 + dcx);
                                push_spaces(out, 5);
                                mv_to(out, y + dcy + self.mem.disks_io_h, x + 1 + dcx);
                                push_spaces(out, 5);
                            }
                            mv_to(out, y + 1 + dcy, x + 1 + dcx);
                            self.mem.io_graphs.get_mut(&rk).unwrap().render_into(out, &disk.io_read, no_chg, theme);
                            mv_l(out, dw);
                            mv_d(out, 1);
                            self.mem.io_graphs.get_mut(&wk).unwrap().render_into(out, &disk.io_write, no_chg, theme);
                            mv_to(out, y + 1 + dcy, x + 1 + dcx);
                            out.push_str(&hr);
                            mv_to(out, y + dcy + self.mem.disks_io_h, x + 1 + dcx);
                            out.push_str(&hw);
                            dcy += self.mem.disks_io_h;
                        }
                    }
                }
            } else {
                for mp in &mem.disks_order {
                    let Some(disk) = mem.disks.get(mp) else { continue };
                    if dcy > height - 3 {
                        break;
                    }
                    if disk.name.is_empty() || !self.mem.disk_meters_used.contains_key(mp) {
                        continue;
                    }
                    let comb_val =
                        if !disk.io_read.is_empty() { disk.io_read.last() + disk.io_write.last() } else { 0 };
                    let human_io = if comb_val > 0 {
                        let mut s = String::new();
                        if disk.io_write.last() > 0 && big_disk {
                            s.push('▼');
                        }
                        if disk.io_read.last() > 0 && big_disk {
                            s.push('▲');
                        }
                        s.push_str(&floating_humanizer(comb_val as u64, true, 0, false, false, cfg));
                        s
                    } else {
                        String::new()
                    };
                    let h_tot = floating_humanizer(disk.total.max(0) as u64, !big_disk, 0, false, false, cfg);
                    let h_used = floating_humanizer(disk.used.max(0) as u64, !big_disk, 0, false, false, cfg);
                    let h_free = floating_humanizer(disk.free.max(0) as u64, !big_disk, 0, false, false, cfg);

                    mv_to(out, y + 1 + dcy, x + 1 + dcx);
                    out.push_str(&d_div);
                    out.push_str(&theme.colors.title);
                    out.push_str(fx::B);
                    out.push_str(uresize(&disk.name, (dw - 8).max(1) as usize, false));
                    mv_to(out, y + 1 + dcy, x + dcx + dw - h_tot.len() as i32);
                    push_trans(out, &h_tot);
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.main_fg);

                    if big_disk && !human_io.is_empty() {
                        let io_w = char_count(&human_io) as f64;
                        let mid = x + 1 + dcx + (dw as f64 / 2.0).round() as i32 - (io_w / 2.0).round() as i32 - 1;
                        mv_to(out, y + 1 + dcy, mid);
                        out.push_str(&theme.colors.div_line);
                        out.push_str(symbols::H_LINE);
                        out.push_str(&theme.colors.main_fg);
                        out.push_str(&human_io);
                        out.push_str(&theme.colors.div_line);
                        out.push_str(symbols::H_LINE);
                        out.push_str(&theme.colors.main_fg);
                    }
                    dcy += 1;
                    if dcy > height - 3 {
                        break;
                    }
                    let act_key = format!("{mp}_activity");
                    if cfg.show_io_stat
                        && let Some(act_g) = self.mem.io_graphs.get_mut(&act_key)
                    {
                        mv_to(out, y + 1 + dcy, x + 1 + dcx);
                        if big_disk {
                            out.push_str(" IO% ");
                        } else {
                            out.push_str(" IO   ");
                            mv_l(out, 2);
                        }
                        out.push_str(&theme.colors.inactive_fg);
                        push_repeat(out, graph_bg, (dw - 6).max(0) as usize);
                        let gi = disk.io_activity.last().clamp(50, 100) as usize;
                        out.push_str(&theme.available[gi]);
                        mv_l(out, (dw - 6).max(0));
                        act_g.render_into(out, &disk.io_activity, no_chg, theme);
                        out.push_str(&theme.colors.main_fg);
                        if !big_disk {
                            mv_to(out, y + 1 + dcy, x + dcx + 1);
                            out.push_str(&theme.colors.main_fg);
                            out.push_str(&human_io);
                        }
                        dcy += 1;
                        if dcy > height - 3 {
                            break;
                        }
                    }

                    mv_to(out, y + 1 + dcy, x + 1 + dcx);
                    if big_disk {
                        out.push_str(" Used:");
                        let up_s = format!("{}%", disk.used_percent);
                        push_rjust(out, &up_s, 4, false);
                    } else {
                        out.push('U');
                    }
                    out.push(' ');
                    if let Some(m) = self.mem.disk_meters_used.get_mut(mp) {
                        m.render_into(out, disk.used_percent, theme);
                    }
                    push_rjust(out, &h_used, if big_disk { 9 } else { 5 }, false);
                    dcy += 1;
                    if dcy > height - 3 {
                        break;
                    }

                    let show_free_rows =
                        (mem.disks.len() as i32) * 3 + if cfg.show_io_stat { mem.disk_ios } else { 0 } < height;
                    if show_free_rows && let Some(m) = self.mem.disk_meters_free.get_mut(mp) {
                        mv_to(out, y + 1 + dcy, x + 1 + dcx);
                        if big_disk {
                            out.push_str(" Free:");
                            let fp_s = format!("{}%", disk.free_percent);
                            push_rjust(out, &fp_s, 4, false);
                        } else {
                            out.push('F');
                        }
                        out.push(' ');
                        m.render_into(out, disk.free_percent, theme);
                        push_rjust(out, &h_free, if big_disk { 9 } else { 5 }, false);
                        dcy += 1;
                        if (mem.disks.len() as i32) * 4 + if cfg.show_io_stat { mem.disk_ios } else { 0 } < height {
                            dcy += 1;
                        }
                    }
                }
            }
            if dcy < height - 2 {
                mv_to(out, y + 1 + dcy, x + 1 + dcx);
                out.push_str(&d_div);
            }
        }

        self.mem.redraw = false;
        out.push_str(&theme.colors.reset);
    }

    // -----------------------------------------------------------------------
    // NET Box
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn draw_net(
        &mut self,
        out: &mut String,
        cfg: &Config,
        theme: &Theme,
        net_state: &mut NetState,
        input: &mut InputState,
        force_redraw: bool,
        data_same: bool,
    ) {
        if !self.net.shown {
            return;
        }
        if force_redraw || net_state.needs_redraw {
            self.net.redraw = true;
            net_state.needs_redraw = false;
        }
        let empty = NetIfaceInfo::default();
        let net = net_state.current().unwrap_or(&empty);
        let ip_addr = if !net.ipv4.is_empty() { net.ipv4.as_str() } else { net.ipv6.as_str() };
        if self.net.old_ip != ip_addr {
            self.net.old_ip = ip_addr.to_string();
            self.net.redraw = true;
        }

        let x = self.net.x;
        let y = self.net.y;
        let width = self.net.width;
        let height = self.net.height;
        let b_x = self.net.b_x;
        let b_y = self.net.b_y;
        let b_w = self.net.b_width;
        let b_h = self.net.b_height;
        let sym = symbols::GraphSymbol::resolve(&cfg.graph_symbol_net, &cfg.graph_symbol, cfg.tty_mode);
        let max_ifname = 15usize;
        let i_size = net_state.selected_iface.len().min(max_ifname) as i32;
        let down_max =
            if cfg.net_auto { net_state.graph_max_down as i64 } else { ((cfg.net_download as i64) << 20) / 8 };
        let up_max = if cfg.net_auto { net_state.graph_max_up as i64 } else { ((cfg.net_upload as i64) << 20) / 8 };

        if self.net.redraw {
            out.push_str(&self.net.box_outline);
            if net.download_bw.is_empty() || net.upload_bw.is_empty() {
                out.push_str(&theme.colors.reset);
                return;
            }
            let gw = (width - b_w - 2).max(1);
            self.net.down_graph = Graph::new(
                gw,
                self.net.u_graph_height,
                Some(Gradient::Download),
                sym,
                cfg.swap_upload_download,
                true,
                down_max.max(1),
                0,
            );
            self.net.up_graph = Graph::new(
                gw,
                self.net.d_graph_height,
                Some(Gradient::Upload),
                sym,
                !cfg.swap_upload_download,
                true,
                up_max.max(1),
                0,
            );

            // Interface selector & zero / auto / sync buttons
            mv_to(out, y, x + width - i_size - 9);
            out.push_str(&theme.colors.net_box);
            out.push_str(fx::UB);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(fx::B);
            out.push_str(&theme.colors.hi_fg);
            out.push_str(symbols::LEFT);
            out.push_str("b ");
            out.push_str(&theme.colors.title);
            out.push_str(uresize(&net_state.selected_iface, max_ifname, false));
            out.push_str(&theme.colors.hi_fg);
            out.push_str(" n");
            out.push_str(symbols::RIGHT);
            out.push_str(&theme.colors.net_box);
            out.push_str(fx::UB);
            out.push_str(symbols::TITLE_RIGHT);

            mv_to(out, y, x + width - i_size - 15);
            out.push_str(&theme.colors.net_box);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(&theme.colors.hi_fg);
            if net.download.offset + net.upload.offset > 0 {
                out.push_str(fx::B);
            }
            out.push('z');
            out.push_str(&theme.colors.title);
            out.push_str("ero");
            out.push_str(&theme.colors.net_box);
            out.push_str(fx::UB);
            out.push_str(symbols::TITLE_RIGHT);

            input
                .mouse_mappings
                .insert("b".into(), MouseLoc { line: y, col: x + width - i_size - 8, height: 1, width: 3 });
            input.mouse_mappings.insert("n".into(), MouseLoc { line: y, col: x + width - 6, height: 1, width: 3 });
            input
                .mouse_mappings
                .insert("z".into(), MouseLoc { line: y, col: x + width - i_size - 14, height: 1, width: 4 });

            if width - i_size - 20 > 6 {
                mv_to(out, y, x + width - i_size - 21);
                out.push_str(&theme.colors.net_box);
                out.push_str(symbols::TITLE_LEFT);
                out.push_str(&theme.colors.hi_fg);
                if cfg.net_auto {
                    out.push_str(fx::B);
                }
                out.push('a');
                out.push_str(&theme.colors.title);
                out.push_str("uto");
                out.push_str(&theme.colors.net_box);
                out.push_str(fx::UB);
                out.push_str(symbols::TITLE_RIGHT);
                input
                    .mouse_mappings
                    .insert("a".into(), MouseLoc { line: y, col: x + width - i_size - 20, height: 1, width: 4 });
            }
            if width - i_size - 20 > 13 {
                mv_to(out, y, x + width - i_size - 27);
                out.push_str(&theme.colors.net_box);
                out.push_str(symbols::TITLE_LEFT);
                out.push_str(&theme.colors.title);
                if cfg.net_sync {
                    out.push_str(fx::B);
                }
                out.push('s');
                out.push_str(&theme.colors.hi_fg);
                out.push('y');
                out.push_str(&theme.colors.title);
                out.push_str("nc");
                out.push_str(&theme.colors.net_box);
                out.push_str(fx::UB);
                out.push_str(symbols::TITLE_RIGHT);
                input
                    .mouse_mappings
                    .insert("y".into(), MouseLoc { line: y, col: x + width - i_size - 26, height: 1, width: 4 });
            }
        }

        if !ip_addr.is_empty() && (width - i_size - 36) > ip_addr.len() as i32 {
            mv_to(out, y, x + 8);
            out.push_str(&theme.colors.net_box);
            out.push_str(fx::UB);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            out.push_str(ip_addr);
            out.push_str(&theme.colors.net_box);
            out.push_str(fx::UB);
            out.push_str(symbols::TITLE_RIGHT);
        }

        let no_chg = (data_same || !net.connected) && !self.net.redraw;
        for is_upload in [false, true] {
            let is_top = (!cfg.swap_upload_download && !is_upload) || (cfg.swap_upload_download && is_upload);
            let gy = if is_top {
                y + 1
            } else {
                y + self.net.u_graph_height + 1 + if cfg.swap_upload_download && height % 2 != 0 { 1 } else { 0 }
            };
            mv_to(out, gy, x + 1);
            if is_upload {
                self.net.up_graph.render_into(out, &net.upload_bw, no_chg, theme);
            } else {
                self.net.down_graph.render_into(out, &net.download_bw, no_chg, theme);
            }
            let lbl_y = y + 1 + if is_upload == !cfg.swap_upload_download { height - 3 } else { 0 };
            mv_to(out, lbl_y, x + 1);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.graph_text);
            out.push_str(&floating_humanizer(
                (if is_upload { up_max } else { down_max }).max(0) as u64,
                true,
                0,
                false,
                false,
                cfg,
            ));

            let st = if is_upload { &net.upload } else { &net.download };
            let speed = floating_humanizer(st.speed, false, 0, false, true, cfg);
            let speed_bits =
                if b_w >= 20 { floating_humanizer(st.speed, false, 0, true, true, cfg) } else { String::new() };
            let top = floating_humanizer(st.top, false, 0, true, true, cfg);
            let total = floating_humanizer(st.total, false, 0, false, false, cfg);
            let arrow = if is_upload { "▲" } else { "▼" };

            let base_y = if is_top { b_y + 1 } else { b_y + b_h - (b_h / 2) };
            mv_to(out, base_y, b_x + 1);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.main_fg);
            out.push_str(arrow);
            out.push(' ');
            push_ljust(out, &speed, 10, false);
            if b_w >= 20 {
                let sb = format!("({speed_bits})");
                push_rjust(out, &sb, 13, false);
            }
            if b_h >= 8 {
                mv_to(out, base_y + 1, b_x + 1);
                out.push_str(arrow);
                out.push_str(" Top: ");
                let ts = format!("({top}");
                push_rjust(out, &ts, if b_w >= 20 { 17 } else { 9 }, false);
                out.push(')');
            }
            if b_h >= 6 {
                mv_to(out, base_y + 1 + if b_h >= 8 { 1 } else { 0 }, b_x + 1);
                out.push_str(arrow);
                out.push_str(" Total: ");
                push_rjust(out, &total, if b_w >= 20 { 16 } else { 8 }, false);
            }
        }

        self.net.redraw = false;
        out.push_str(&theme.colors.reset);
    }

    // -----------------------------------------------------------------------
    // PROC Box (+ Detailed View + Tree View + Scrollbar)
    // -----------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn draw_proc(
        &mut self,
        out: &mut String,
        cfg: &mut Config,
        theme: &Theme,
        proc_state: &mut ProcState,
        total_mem: u64,
        input: &mut InputState,
        force_redraw: bool,
        data_same: bool,
    ) {
        if !self.proc.shown {
            return;
        }
        if force_redraw || proc_state.detailed_redraw_req {
            self.proc.redraw = true;
            proc_state.detailed_redraw_req = false;
        }

        let proc_tree = cfg.proc_tree;
        let show_detailed =
            cfg.show_detailed && proc_state.detailed.last_pid as i32 == cfg.detailed_pid && cfg.detailed_pid > 0;
        let proc_gradient = cfg.proc_gradient && !cfg.lowcolor && theme.proc.is_some();
        let proc_colors = cfg.proc_colors;
        let sym = symbols::GraphSymbol::resolve(&cfg.graph_symbol_proc, &cfg.graph_symbol, cfg.tty_mode);
        let graph_bg = sym.bg_char();
        let pause_list = cfg.pause_proc_list;
        let mut follow_process = cfg.follow_process;
        let mut followed_pid = cfg.followed_pid;
        let mut followed = cfg.proc_followed;
        let mut proc_banner_shown = pause_list || follow_process;
        cfg.proc_banner_shown = proc_banner_shown;

        let mut start = cfg.proc_start;
        let mut selected = cfg.proc_selected;
        let y = if show_detailed { self.proc.y + 8 } else { self.proc.y };
        let height = if show_detailed { self.proc.height - 8 } else { self.proc.height };
        let mut select_max = (if show_detailed {
            self.proc.select_max - if proc_banner_shown { 9 } else { 8 }
        } else {
            self.proc.select_max - if proc_banner_shown { 1 } else { 0 }
        })
        .max(1);
        let numpids = proc_state.numpids as i32;
        let total_mem = total_mem.max(1);

        // Follow process / restore detailed view selection
        let restore_pid = cfg.restore_detailed_pid;
        if (follow_process && (!pause_list || cfg.update_following)) || restore_pid > 0 {
            cfg.update_following = false;
            let target = if restore_pid > 0 { restore_pid } else { followed_pid } as u32;
            let mut loc = 1i32;
            let mut can_follow = false;
            for p in &proc_state.procs {
                if p.filtered || (proc_tree && p.tree_index == proc_state.procs.len()) {
                    continue;
                }
                if p.pid == target {
                    can_follow = true;
                    break;
                }
                loc += 1;
            }
            if can_follow {
                let mid = if select_max % 2 == 0 { select_max / 2 } else { select_max / 2 + 1 };
                start = (loc - mid).max(0);
                followed = if loc < mid {
                    loc
                } else if start > numpids - select_max {
                    select_max - numpids + loc
                } else {
                    mid
                };
                if restore_pid == 0 {
                    cfg.proc_followed = followed;
                    cfg.should_selection_return_to_followed = true;
                }
                selected = if followed_pid != cfg.detailed_pid || restore_pid > 0 { followed } else { 0 };
            } else if restore_pid == 0 {
                followed_pid = 0;
                follow_process = false;
                proc_banner_shown = pause_list;
                cfg.followed_pid = 0;
                cfg.follow_process = false;
                cfg.proc_banner_shown = proc_banner_shown;
                cfg.proc_followed = 0;
                if !proc_banner_shown {
                    select_max += 1;
                }
            }
            if restore_pid > 0 {
                cfg.restore_detailed_pid = 0;
            }
        }

        let banner_changed = proc_banner_shown != self.proc.previous_banner_state;
        self.proc.previous_banner_state = proc_banner_shown;
        if banner_changed && !proc_banner_shown && start + select_max - 1 == numpids {
            selected += 1;
        } else if pause_list && selected > select_max {
            start += 1;
        }

        if selected != cfg.proc_last_selected {
            if selected >= select_max && start >= numpids - select_max {
                self.proc.redraw = true;
                self.proc.is_last_process_in_list = true;
            } else if self.proc.is_last_process_in_list {
                self.proc.redraw = true;
                self.proc.is_last_process_in_list = false;
            }
        }

        let x = self.proc.x;
        let width = self.proc.width;

        if self.proc.redraw {
            out.push_str(&self.proc.box_outline);
            for k in ["t", "K", "k", "s", "N", "F", "enter", "info_enter"] {
                input.mouse_mappings.remove(k);
            }

            self.proc.user_size = if width < 75 { 5 } else { 10 };
            self.proc.thread_size = if width < 75 { -1 } else { 4 };
            self.proc.prog_size = if width > 70 {
                16
            } else if width > 55 {
                8
            } else {
                (width - self.proc.user_size - self.proc.thread_size - 33).max(4)
            };
            self.proc.cmd_size = if width > 55 {
                width - self.proc.prog_size - self.proc.user_size - self.proc.thread_size - 33
            } else {
                -1
            };
            self.proc.tree_size = width - self.proc.user_size - self.proc.thread_size - 23;
            if !cfg.proc_cpu_graphs {
                self.proc.cmd_size += 5;
                self.proc.tree_size += 5;
            }

            // Detailed box static chrome
            if show_detailed {
                let det = &proc_state.detailed;
                let alive = det.status != "Dead";
                self.proc.dgraph_x = x;
                self.proc.dgraph_width = (width / 3).max(width - 121);
                self.proc.d_width = width - self.proc.dgraph_width - 1;
                self.proc.d_x = x + self.proc.dgraph_width + 1;
                self.proc.d_y = self.proc.y;

                if alive || pause_list {
                    self.proc.detailed_cpu_graph =
                        Graph::new((self.proc.dgraph_width - 1).max(1), 7, Some(Gradient::Cpu), sym, false, true, 0, 0);
                    self.proc.detailed_mem_graph =
                        Graph::new((self.proc.d_width / 3).max(1), 1, None, sym, false, false, det.first_mem.max(1), 0);
                }

                let pid_str = det.entry.pid.to_string();
                mv_to(out, y, x);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::DIV_LEFT);
                out.push_str(symbols::H_LINE);
                out.push_str(symbols::TITLE_LEFT);
                out.push_str(&theme.colors.hi_fg);
                out.push_str(fx::B);
                out.push_str(if cfg.tty_mode { "4" } else { symbols::SUPERSCRIPT[4] });
                out.push_str(&theme.colors.title);
                out.push_str("proc");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);
                push_repeat(out, symbols::H_LINE, (width - 10).max(0) as usize);
                out.push_str(symbols::DIV_RIGHT);

                mv_to(out, self.proc.d_y, self.proc.dgraph_x + 2);
                out.push_str(symbols::TITLE_LEFT);
                out.push_str(fx::B);
                out.push_str(&theme.colors.title);
                out.push_str(&pid_str);
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);
                out.push_str(symbols::TITLE_LEFT);
                out.push_str(fx::B);
                out.push_str(&theme.colors.title);
                out.push_str(uresize(
                    &det.entry.name,
                    (self.proc.dgraph_width - pid_str.len() as i32 - 7).max(1) as usize,
                    true,
                ));
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);

                mv_to(out, self.proc.d_y, self.proc.d_x - 1);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::DIV_UP);
                mv_to(out, y, self.proc.d_x - 1);
                out.push_str(symbols::DIV_DOWN);
                out.push_str(&theme.colors.div_line);
                for i in 1..8 {
                    mv_to(out, self.proc.d_y + i, self.proc.d_x - 1);
                    out.push_str(symbols::V_LINE);
                }

                let t_c = if !alive || selected > 0 { &theme.colors.inactive_fg } else { &theme.colors.title };
                let hi_c = if !alive || selected > 0 { t_c } else { &theme.colors.hi_fg };
                let mut mx = self.proc.d_x + 2;
                mv_to(out, self.proc.d_y, self.proc.d_x + 1);
                if width > 55 {
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.proc_box);
                    out.push_str(symbols::TITLE_LEFT);
                    out.push_str(hi_c);
                    out.push_str(fx::B);
                    out.push('t');
                    out.push_str(t_c);
                    out.push_str("erminate");
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.proc_box);
                    out.push_str(symbols::TITLE_RIGHT);
                    if alive && selected == 0 {
                        input
                            .mouse_mappings
                            .insert("t".into(), MouseLoc { line: self.proc.d_y, col: mx, height: 1, width: 9 });
                    }
                    mx += 11;
                }
                let kill_k = if cfg.vim_keys { "K" } else { "k" };
                for (btn_k, rest, w_btn) in [(kill_k, "ill", 4), ("s", "ignals", 7), ("N", "ice", 5)] {
                    out.push_str(&theme.colors.proc_box);
                    out.push_str(symbols::TITLE_LEFT);
                    out.push_str(hi_c);
                    out.push_str(fx::B);
                    out.push_str(btn_k);
                    out.push_str(t_c);
                    out.push_str(rest);
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.proc_box);
                    out.push_str(symbols::TITLE_RIGHT);
                    if alive && selected == 0 {
                        input
                            .mouse_mappings
                            .insert(btn_k.into(), MouseLoc { line: self.proc.d_y, col: mx, height: 1, width: w_btn });
                    }
                    mx += w_btn + 2;
                }
                if width > 77 {
                    out.push_str(&theme.colors.proc_box);
                    out.push_str(symbols::TITLE_LEFT);
                    if follow_process {
                        out.push_str(fx::B);
                    }
                    out.push_str(hi_c);
                    out.push('F');
                    out.push_str(t_c);
                    out.push_str("ollow");
                    out.push_str(fx::UB);
                    out.push_str(&theme.colors.proc_box);
                    out.push_str(symbols::TITLE_RIGHT);
                    if selected == 0 {
                        input
                            .mouse_mappings
                            .insert("F".into(), MouseLoc { line: self.proc.d_y, col: mx, height: 1, width: 6 });
                    }
                }

                // Detailed column headers
                let item_fit = ((self.proc.d_width - 2) / 10).max(2);
                let item_w = ((self.proc.d_width - 2) / item_fit.min(8)).max(1) as usize;
                mv_to(out, self.proc.d_y + 1, self.proc.d_x + 1);
                out.push_str(fx::B);
                out.push_str(&theme.colors.title);
                push_cjust(out, "Status:", item_w, false);
                push_cjust(out, "Elapsed:", item_w, false);
                if item_fit >= 3 {
                    push_cjust(out, "IO/R:", item_w, false);
                }
                if item_fit >= 4 {
                    push_cjust(out, "IO/W:", item_w, false);
                }
                if item_fit >= 5 {
                    push_cjust(out, "Parent:", item_w, false);
                }
                if item_fit >= 6 {
                    push_cjust(out, "User:", item_w, false);
                }
                if item_fit >= 7 {
                    push_cjust(out, "Threads:", item_w, false);
                }
                if item_fit >= 8 {
                    push_cjust(out, "Nice:", item_w, false);
                }

                for (i, ch) in ['C', 'M', 'D'].iter().enumerate() {
                    mv_to(out, self.proc.d_y + 5 + i as i32, self.proc.d_x + 1);
                    out.push(*ch);
                }
                out.push_str(&theme.colors.main_fg);
                out.push_str(fx::UB);
                let san_cmd = replace_ascii_control(&det.entry.cmd);
                let cmd_cols = display_width(&san_cmd);
                let line_w = (self.proc.d_width - 5).max(1) as usize;
                let num_lines = ((cmd_cols as f64 / line_w as f64).ceil() as usize).clamp(1, 3);
                for i in 0..num_lines {
                    let row = self.proc.d_y + 5 + if num_lines == 1 { 1 } else { i as i32 };
                    mv_to(out, row, self.proc.d_x + 3);
                    let slice = luresize(&san_cmd, cmd_cols.saturating_sub(line_w * i), true);
                    push_cjust(out, slice, line_w, true);
                }
            }

            // Filter button
            let max_f = (width - 66).max(6) as usize;
            let filter_text = if cfg.proc_filtering {
                input.filter_edit.render(max_f)
            } else {
                uresize(&cfg.proc_filter, max_f, false).to_string()
            };
            mv_to(out, y, x + 9);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_LEFT);
            if !filter_text.is_empty() {
                out.push_str(fx::B);
            }
            out.push_str(&theme.colors.hi_fg);
            out.push('f');
            out.push_str(&theme.colors.title);
            if !filter_text.is_empty() {
                out.push(' ');
                out.push_str(&filter_text);
            } else {
                out.push_str("ilter");
            }
            if !cfg.proc_filtering && !filter_text.is_empty() {
                out.push_str(&theme.colors.hi_fg);
                out.push_str(" del");
            }
            if cfg.proc_filtering {
                out.push_str(&theme.colors.hi_fg);
                out.push(' ');
                out.push_str(symbols::ENTER);
            }
            out.push_str(fx::UB);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_RIGHT);

            if !cfg.proc_filtering {
                let f_len = if filter_text.is_empty() { 6 } else { char_count(&filter_text) as i32 + 2 };
                input.mouse_mappings.insert("f".into(), MouseLoc { line: y, col: x + 10, height: 1, width: f_len });
                if filter_text.is_empty() {
                    input.mouse_mappings.remove("delete");
                } else {
                    input
                        .mouse_mappings
                        .insert("delete".into(), MouseLoc { line: y, col: x + 11 + f_len, height: 1, width: 3 });
                }
            }

            // Header toggles: pause, per-core, reverse, tree, sorting
            let sorting = cfg.proc_sorting.as_str();
            let sort_len = sorting.len() as i32;
            let sort_pos = x + width - sort_len - 8;

            if width > 60 + sort_len {
                mv_to(out, y, sort_pos - 32);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_LEFT);
                if pause_list {
                    out.push_str(fx::B);
                }
                out.push_str(&theme.colors.title);
                out.push_str("pa");
                out.push_str(&theme.colors.hi_fg);
                out.push('u');
                out.push_str(&theme.colors.title);
                out.push_str("se");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);
                input.mouse_mappings.insert("u".into(), MouseLoc { line: y, col: sort_pos - 31, height: 1, width: 5 });
            }
            if width > 55 + sort_len {
                mv_to(out, y, sort_pos - 25);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_LEFT);
                if cfg.proc_per_core {
                    out.push_str(fx::B);
                }
                out.push_str(&theme.colors.title);
                out.push_str("per-");
                out.push_str(&theme.colors.hi_fg);
                out.push('c');
                out.push_str(&theme.colors.title);
                out.push_str("ore");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);
                input.mouse_mappings.insert("c".into(), MouseLoc { line: y, col: sort_pos - 24, height: 1, width: 8 });
            }
            if width > 45 + sort_len {
                mv_to(out, y, sort_pos - 15);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_LEFT);
                if cfg.proc_reversed {
                    out.push_str(fx::B);
                }
                out.push_str(&theme.colors.hi_fg);
                out.push('r');
                out.push_str(&theme.colors.title);
                out.push_str("everse");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);
                input.mouse_mappings.insert("r".into(), MouseLoc { line: y, col: sort_pos - 14, height: 1, width: 7 });
            }
            if width > 35 + sort_len {
                mv_to(out, y, sort_pos - 6);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_LEFT);
                if proc_tree {
                    out.push_str(fx::B);
                }
                out.push_str(&theme.colors.title);
                out.push_str("tre");
                out.push_str(&theme.colors.hi_fg);
                out.push('e');
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT);
                input.mouse_mappings.insert("e".into(), MouseLoc { line: y, col: sort_pos - 5, height: 1, width: 4 });
            }
            mv_to(out, y, sort_pos);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(fx::B);
            out.push_str(&theme.colors.hi_fg);
            out.push_str(symbols::LEFT);
            out.push(' ');
            out.push_str(&theme.colors.title);
            out.push_str(sorting);
            out.push(' ');
            out.push_str(&theme.colors.hi_fg);
            out.push_str(symbols::RIGHT);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_RIGHT);
            input.mouse_mappings.insert("left".into(), MouseLoc { line: y, col: sort_pos + 1, height: 1, width: 2 });
            input
                .mouse_mappings
                .insert("right".into(), MouseLoc { line: y, col: sort_pos + sort_len + 3, height: 1, width: 2 });

            // Bottom action buttons
            let down_c =
                if self.proc.is_last_process_in_list { &theme.colors.inactive_fg } else { &theme.colors.hi_fg };
            let up_hi = selected != 0
                || (follow_process && followed_pid == cfg.detailed_pid && cfg.should_selection_return_to_followed);
            let up_c = if up_hi { &theme.colors.hi_fg } else { &theme.colors.inactive_fg };
            let t_c = if selected == 0 { &theme.colors.inactive_fg } else { &theme.colors.title };
            let hi_c = if selected == 0 { &theme.colors.inactive_fg } else { &theme.colors.hi_fg };
            let by = y + height - 1;
            let mut mx = x + 14;

            mv_to(out, by, x + 1);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_LEFT_DOWN);
            out.push_str(fx::B);
            out.push_str(up_c);
            out.push_str(symbols::UP);
            out.push_str(&theme.colors.title);
            out.push_str(" select ");
            out.push_str(down_c);
            out.push_str(symbols::DOWN);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_RIGHT_DOWN);

            out.push_str(symbols::TITLE_LEFT_DOWN);
            out.push_str(fx::B);
            out.push_str(t_c);
            out.push_str("info ");
            out.push_str(hi_c);
            out.push_str(symbols::ENTER);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_RIGHT_DOWN);
            if selected > 0 {
                input.mouse_mappings.insert("info_enter".into(), MouseLoc { line: by, col: mx, height: 1, width: 6 });
            }
            mx += 8;

            if width > 60 {
                out.push_str(symbols::TITLE_LEFT_DOWN);
                out.push_str(fx::B);
                out.push_str(hi_c);
                out.push('t');
                out.push_str(t_c);
                out.push_str("erminate");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT_DOWN);
                if selected > 0 {
                    input.mouse_mappings.insert("t".into(), MouseLoc { line: by, col: mx, height: 1, width: 9 });
                }
                mx += 11;
            }
            if width > 55 {
                let kk = if cfg.vim_keys { "K" } else { "k" };
                out.push_str(symbols::TITLE_LEFT_DOWN);
                out.push_str(fx::B);
                out.push_str(hi_c);
                out.push_str(kk);
                out.push_str(t_c);
                out.push_str("ill");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT_DOWN);
                if selected > 0 {
                    input.mouse_mappings.insert(kk.into(), MouseLoc { line: by, col: mx, height: 1, width: 4 });
                }
                mx += 6;
            }
            for (btn_k, rest, w_btn, step) in [("s", "ignals", 7, 9), ("N", "ice", 5, 6)] {
                out.push_str(symbols::TITLE_LEFT_DOWN);
                out.push_str(fx::B);
                out.push_str(hi_c);
                out.push_str(btn_k);
                out.push_str(t_c);
                out.push_str(rest);
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT_DOWN);
                if selected > 0 {
                    input.mouse_mappings.insert(btn_k.into(), MouseLoc { line: by, col: mx, height: 1, width: w_btn });
                }
                mx += step;
            }
            if width > 72 {
                out.push_str(symbols::TITLE_LEFT_DOWN);
                if follow_process {
                    out.push_str(fx::B);
                }
                out.push_str(hi_c);
                out.push('F');
                out.push_str(t_c);
                out.push_str("ollow");
                out.push_str(fx::UB);
                out.push_str(&theme.colors.proc_box);
                out.push_str(symbols::TITLE_RIGHT_DOWN);
                if selected > 0 {
                    input.mouse_mappings.insert("F".into(), MouseLoc { line: by, col: mx, height: 1, width: 6 });
                }
            }

            // Table column headers
            mv_to(out, y + 1, x + 1);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            if !proc_tree {
                push_rjust(out, "Pid:", 8, false);
                out.push(' ');
                push_ljust(out, "Program:", self.proc.prog_size.max(1) as usize, false);
                out.push(' ');
                if self.proc.cmd_size > 0 {
                    push_ljust(out, "Command:", self.proc.cmd_size as usize, false);
                }
                out.push(' ');
            } else {
                push_ljust(out, "Tree:", self.proc.tree_size.max(1) as usize, false);
                out.push(' ');
            }
            if self.proc.thread_size > 0 {
                mv_l(out, 4);
                out.push_str("Threads: ");
            }
            push_ljust(out, "User:", self.proc.user_size as usize, false);
            out.push(' ');
            push_rjust(out, if cfg.proc_mem_bytes { "MemB" } else { "Mem%" }, 5, false);
            out.push(' ');
            push_rjust(out, "Cpu%", if cfg.proc_cpu_graphs { 10 } else { 5 }, false);
            out.push_str(fx::UB);
        }

        // Detailed live stats
        if show_detailed {
            let det = &proc_state.detailed;
            let alive = det.status != "Dead";
            let item_fit = ((self.proc.d_width - 2) / 10).max(2);
            let item_w = ((self.proc.d_width - 2) / item_fit.min(8)).max(1) as usize;
            let det_same = (data_same || !alive) && !self.proc.redraw;

            mv_to(out, self.proc.d_y + 1, self.proc.dgraph_x + 1);
            out.push_str(fx::UB);
            self.proc.detailed_cpu_graph.render_into(out, &det.cpu_percent, det_same, theme);
            mv_to(out, self.proc.d_y + 1, self.proc.dgraph_x + 1);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            if alive || pause_list {
                let p = det.entry.cpu_p;
                let prec = if p < 9.995 {
                    2
                } else if p < 99.95 {
                    1
                } else {
                    0
                };
                out.push_str(&format!("{:>4.prec$}%", p));
            } else {
                out.push('%');
            }
            for (i, ch) in ['C', 'P', 'U'].iter().enumerate() {
                mv_to(out, self.proc.d_y + 3 + i as i32, self.proc.dgraph_x + 1);
                out.push(*ch);
            }

            let st_c = if !alive {
                &theme.colors.inactive_fg
            } else if det.status == "Running" {
                &theme.colors.proc_misc
            } else {
                &theme.colors.main_fg
            };
            mv_to(out, self.proc.d_y + 2, self.proc.d_x + 1);
            out.push_str(st_c);
            out.push_str(fx::UB);
            push_cjust(out, &det.status, item_w, false);
            out.push_str(&theme.colors.main_fg);
            push_cjust(out, &det.elapsed, item_w, false);
            if item_fit >= 3 {
                push_cjust(out, &det.io_read, item_w, false);
            }
            if item_fit >= 4 {
                push_cjust(out, &det.io_write, item_w, false);
            }
            if item_fit >= 5 {
                push_cjust(out, &det.parent, item_w, false);
            }
            if item_fit >= 6 {
                push_cjust(out, &det.entry.user, item_w, false);
            }
            if item_fit >= 7 {
                let mut tb = itoa::Buffer::new();
                push_cjust(out, tb.format(det.entry.threads), item_w, false);
            }
            if item_fit >= 8 {
                let mut nb = itoa::Buffer::new();
                push_cjust(out, nb.format(det.entry.p_nice), item_w, false);
            }

            let mem_p = (det.mem_bytes.last() as f64) * 100.0 / (total_mem as f64);
            let mut mem_s = format!("{mem_p:.2}");
            if mem_s.len() > 4 {
                mem_s.truncate(4);
            }
            if mem_s.ends_with('.') {
                mem_s.pop();
            }
            let mem_lbl = format!("{}{:>4}% ", if item_fit > 4 { "Memory: " } else { "M:" }, mem_s);
            let mgw = (self.proc.d_width / 3).max(1);
            mv_to(out, self.proc.d_y + 4, self.proc.d_x + 1);
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            push_rjust(out, &mem_lbl, (mgw - 2).max(1) as usize, false);
            out.push_str(&theme.colors.inactive_fg);
            out.push_str(fx::UB);
            push_repeat(out, graph_bg, mgw as usize);
            mv_l(out, mgw);
            out.push_str(&theme.colors.proc_misc);
            self.proc.detailed_mem_graph.render_into(out, &det.mem_bytes, det_same, theme);
            out.push(' ');
            out.push_str(&theme.colors.title);
            out.push_str(fx::B);
            out.push_str(&det.memory);
        }

        // Bounds check start / selected
        if start > 0 && numpids <= select_max {
            start = 0;
        }
        if start > numpids - select_max {
            start = (numpids - select_max).max(0);
        }
        if selected > select_max {
            selected = select_max;
        }
        if selected > numpids {
            selected = numpids;
        }
        cfg.proc_start = start;
        cfg.proc_selected = selected;

        // Render visible process rows
        let mut lc = 0i32;
        let mut visible_idx = 0i32;
        let max_rows = height - 3 - if proc_banner_shown { 1 } else { 0 };
        let plist_len = proc_state.procs.len();

        for p in &proc_state.procs {
            if p.filtered || (proc_tree && p.tree_index == plist_len) {
                continue;
            }
            if visible_idx < start {
                visible_idx += 1;
                continue;
            }
            visible_idx += 1;
            if lc >= max_rows {
                break;
            }

            let is_selected = lc + 1 == selected;
            let is_followed = followed_pid == p.pid as i32 && followed_pid > 0;
            if is_selected {
                cfg.selected_pid = p.pid as i32;
                cfg.selected_name.clone_from(&p.name);
                cfg.selected_depth = p.depth as i32;
            }

            // Per-process mini CPU graph tracking
            let has_graph = cfg.proc_cpu_graphs && self.proc.p_counters.contains_key(&p.pid);
            if cfg.proc_cpu_graphs && ((p.cpu_p > 0.0 && !has_graph) || (!data_same && has_graph)) {
                if !has_graph {
                    self.proc
                        .p_graphs
                        .insert(p.pid, (Graph::new(5, 1, None, sym, false, false, 0, 0), History::with_capacity(12)));
                    self.proc.p_counters.insert(p.pid, 0);
                } else if p.cpu_p < 0.1 {
                    let cnt = self.proc.p_counters.entry(p.pid).or_insert(0);
                    *cnt += 1;
                    if *cnt >= 10 {
                        self.proc.p_graphs.remove(&p.pid);
                        self.proc.p_counters.remove(&p.pid);
                    }
                } else {
                    self.proc.p_counters.insert(p.pid, 0);
                }
            }
            if !data_same && let Some((_, hist)) = self.proc.p_graphs.get_mut(&p.pid) {
                let v = if p.cpu_p >= 0.1 && p.cpu_p < 5.0 { 5 } else { p.cpu_p.round() as i64 };
                hist.push(v, 12);
            }

            out.push_str(&theme.colors.reset);
            let (c_col, m_col, t_col, g_col, end_c): (&str, &str, &str, &str, &str) = if is_selected || is_followed {
                if is_followed {
                    out.push_str(&theme.colors.followed_bg);
                    out.push_str(&theme.colors.followed_fg);
                } else {
                    out.push_str(&theme.colors.selected_bg);
                    out.push_str(&theme.colors.selected_fg);
                }
                out.push_str(fx::B);
                (fx::B, fx::B, fx::B, fx::B, fx::UB)
            } else {
                let calc = if selected > lc { selected - lc } else { lc - selected };
                let g_c = if proc_gradient {
                    &theme.grad(Gradient::Proc)[((calc * 100 / select_max).clamp(0, 100)) as usize]
                } else {
                    ""
                };
                if proc_colors {
                    let pick = |v: i32| -> &str {
                        if proc_gradient {
                            let val = (v.min(100) + 100) - (calc * 100 / select_max);
                            if val < 100 {
                                &theme.grad(Gradient::ProcColor)[val.max(0) as usize]
                            } else {
                                &theme.process[(val - 100).clamp(0, 100) as usize]
                            }
                        } else {
                            &theme.process[v.clamp(0, 100) as usize]
                        }
                    };
                    let cc = pick(p.cpu_p.round() as i32);
                    let mc = pick(((p.mem as f64) * 100.0 / (total_mem as f64)).round() as i32);
                    let tc = pick((p.threads / 3) as i32);
                    (cc, mc, tc, g_c, theme.colors.main_fg.as_str())
                } else {
                    (fx::B, fx::B, fx::B, g_c, fx::UB)
                }
            };

            let san_cmd = replace_ascii_control(&p.cmd);
            let wide_cmd =
                *self.proc.p_wide_cmd.entry(p.pid).or_insert_with(|| char_count(&san_cmd) != display_width(&san_cmd));

            mv_to(out, y + 2 + lc, x + 1);
            if !proc_tree {
                out.push_str(g_col);
                let mut pb = itoa::Buffer::new();
                push_rjust(out, pb.format(p.pid), 8, false);
                out.push(' ');
                out.push_str(c_col);
                push_ljust(out, &p.name, self.proc.prog_size.max(1) as usize, false);
                out.push(' ');
                out.push_str(end_c);
                if proc_colors && !(is_selected || is_followed) {
                    out.push_str(fx::UB);
                }
                if self.proc.cmd_size > 0 {
                    out.push_str(g_col);
                    push_ljust(out, &san_cmd, self.proc.cmd_size as usize, wide_cmd);
                    mv_to(out, y + 2 + lc, x + 11 + self.proc.prog_size + self.proc.cmd_size);
                    out.push(' ');
                }
            } else {
                let prefix_pid = format!("{}{}", p.prefix, p.pid);
                let mut wl = self.proc.tree_size;
                out.push_str(g_col);
                out.push_str(uresize(&prefix_pid, wl.max(0) as usize, false));
                out.push(' ');
                wl -= char_count(&prefix_pid) as i32;
                if wl > 0 {
                    out.push_str(c_col);
                    out.push_str(uresize(&p.name, (wl - 1).max(0) as usize, false));
                    out.push_str(end_c);
                    if proc_colors && !(is_selected || is_followed) {
                        out.push_str(fx::UB);
                    }
                    out.push(' ');
                    wl -= char_count(&p.name) as i32 + 1;
                }
                if wl > 7 {
                    let cmd_v = if wl > 40 { san_cmd.trim_end() } else { p.short_cmd.as_str() };
                    if !cmd_v.is_empty() && cmd_v != p.name {
                        out.push_str(g_col);
                        out.push('(');
                        let piece = uresize(cmd_v, (wl - 3).max(0) as usize, wide_cmd);
                        out.push_str(piece);
                        out.push_str(") ");
                        wl -= display_width(piece) as i32 + 3;
                    }
                }
                if wl > 0 {
                    push_spaces(out, wl as usize);
                }
                mv_to(out, y + 2 + lc, x + 2 + self.proc.tree_size);
            }

            // Common trailing columns: threads, user, mem, mini-graph, cpu%
            if self.proc.thread_size > 0 {
                out.push_str(t_col);
                if p.threads > 9999 {
                    let s = format!("{}K", p.threads / 1000);
                    push_rjust(out, &s, self.proc.thread_size as usize, false);
                } else {
                    let mut tb = itoa::Buffer::new();
                    push_rjust(out, tb.format(p.threads), self.proc.thread_size as usize, false);
                }
                out.push(' ');
                out.push_str(end_c);
            }

            let usz = self.proc.user_size as usize;
            out.push_str(g_col);
            if p.user.len() > usz {
                out.push_str(uresize(&p.user, usz.saturating_sub(1), false));
                out.push('+');
            } else {
                push_ljust(out, &p.user, usz, false);
            }
            out.push(' ');

            let mem_str = if cfg.proc_mem_bytes {
                floating_humanizer(p.mem, true, 0, false, false, cfg)
            } else {
                let mp = ((p.mem as f64) * 100.0 / (total_mem as f64)).clamp(0.0, 100.0);
                let mut s = if mp < 0.01 { "0".to_string() } else { format!("{mp:.1}") };
                if s.len() > 3 {
                    s.truncate(3);
                }
                if s.ends_with('.') {
                    s.pop();
                }
                s.push('%');
                s
            };
            out.push_str(m_col);
            push_rjust(out, &mem_str, 5, false);
            out.push_str(end_c);
            out.push(' ');

            if cfg.proc_cpu_graphs {
                if !(is_selected || is_followed) {
                    out.push_str(&theme.colors.inactive_fg);
                }
                push_repeat(out, graph_bg, 5);
                if let Some((gr, hist)) = self.proc.p_graphs.get_mut(&p.pid) {
                    mv_l(out, 5);
                    out.push_str(c_col);
                    gr.render_into(out, hist, data_same, theme);
                }
            }
            out.push_str(end_c);
            out.push(' ');

            let cpu_str = if p.cpu_p >= 10_000.0 {
                let mut s = format!("{:.2}", p.cpu_p / 1000.0);
                if s.len() > 3 {
                    s.truncate(3);
                }
                if s.ends_with('.') {
                    s.pop();
                }
                s.push('k');
                s
            } else {
                let mut s = format!("{:.2}", p.cpu_p);
                if p.cpu_p < 10.0 || (p.cpu_p >= 100.0 && p.cpu_p < 1000.0) {
                    s.truncate(3);
                } else {
                    s.truncate(4);
                }
                s
            };
            out.push_str(c_col);
            push_rjust(out, &cpu_str, 4, false);
            out.push_str("  ");
            out.push_str(end_c);

            lc += 1;
        }

        // Clear remaining rows
        out.push_str(&theme.colors.reset);
        let clear_limit = height - 3 - if proc_banner_shown { 1 } else { 0 };
        while lc < clear_limit {
            mv_to(out, y + lc + 2, x + 1);
            push_spaces(out, (width - 2).max(0) as usize);
            lc += 1;
        }

        // Pause / Follow bottom banner
        if proc_banner_shown {
            mv_to(out, y + height - 2, x + 1);
            let bg = if pause_list && follow_process {
                &theme.colors.proc_banner_bg
            } else if pause_list {
                &theme.colors.proc_pause_bg
            } else {
                &theme.colors.proc_follow_bg
            };
            let msg = if pause_list && follow_process {
                "Paused list and Following process"
            } else if pause_list {
                "Process list paused"
            } else {
                "Following process"
            };
            out.push_str(bg);
            out.push_str(&theme.colors.proc_banner_fg);
            out.push_str(fx::B);
            push_cjust(out, msg, (width - 2).max(1) as usize, false);
            out.push_str(&theme.colors.reset);
        }

        // Scrollbar
        if numpids > select_max {
            let denom = (numpids - select_max).max(1) as f64;
            let track_h = (height - 4).max(1);
            self.proc.scroll_pos =
                (((start as f64) * (track_h - 1) as f64 / denom).round() as i32).clamp(0, (height - 5).max(0));
            mv_to(out, y + 1, x + width - 2);
            out.push_str(fx::B);
            out.push_str(&theme.colors.main_fg);
            out.push_str(symbols::UP);
            mv_to(out, y + height - 2, x + width - 2);
            out.push_str(symbols::DOWN);
            for row in (y + 2)..(y + height - 2) {
                mv_to(out, row, x + width - 2);
                out.push_str(if row == y + 2 + self.proc.scroll_pos { "█" } else { " " });
            }
        }

        // Selection / total count badge
        let loc_num = start + if follow_process { followed } else { selected };
        let location = format!("{loc_num}/{numpids}");
        let clear_cnt = 9usize.saturating_sub(location.len());
        mv_to(out, y + height - 1, x + width - 3 - location.len().max(9) as i32);
        out.push_str(fx::UB);
        out.push_str(&theme.colors.proc_box);
        push_repeat(out, symbols::H_LINE, clear_cnt);
        out.push_str(symbols::TITLE_LEFT_DOWN);
        out.push_str(&theme.colors.title);
        out.push_str(fx::B);
        out.push_str(&location);
        out.push_str(fx::UB);
        out.push_str(&theme.colors.proc_box);
        out.push_str(symbols::TITLE_RIGHT_DOWN);

        // Periodic GC of dead per-process mini graphs
        if !data_same {
            self.proc.gc_counter += 1;
            if self.proc.gc_counter >= 100 {
                self.proc.gc_counter = 0;
                let alive: rustc_hash::FxHashSet<u32> = proc_state.procs.iter().map(|p| p.pid).collect();
                self.proc.p_graphs.retain(|pid, _| alive.contains(pid));
                self.proc.p_counters.retain(|pid, _| alive.contains(pid));
                self.proc.p_wide_cmd.retain(|pid, _| alive.contains(pid));
            }
        }

        // Hide button on detailed pane
        if show_detailed {
            let greyed = cfg.selected_pid != cfg.detailed_pid && selected > 0;
            mv_to(out, self.proc.d_y, self.proc.d_x + self.proc.d_width - 10);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_LEFT);
            out.push_str(fx::B);
            out.push_str(if greyed { &theme.colors.inactive_fg } else { &theme.colors.title });
            out.push_str("hide ");
            if !greyed {
                out.push_str(&theme.colors.hi_fg);
            }
            out.push_str(symbols::ENTER);
            out.push_str(fx::UB);
            out.push_str(&theme.colors.proc_box);
            out.push_str(symbols::TITLE_RIGHT);
            if !greyed {
                input.mouse_mappings.insert(
                    "enter".into(),
                    MouseLoc { line: self.proc.d_y, col: self.proc.d_x + self.proc.d_width - 9, height: 1, width: 6 },
                );
            } else {
                input.mouse_mappings.remove("enter");
            }
        }

        if selected == 0 && cfg.selected_pid != 0 {
            cfg.selected_pid = 0;
            cfg.selected_name.clear();
        }
        self.proc.redraw = false;
        out.push_str(&theme.colors.reset);
    }

    // -----------------------------------------------------------------------
    // Empty screen (all boxes disabled), Debug overlay, Too-small screen
    // -----------------------------------------------------------------------
    pub fn draw_empty_screen(
        &mut self,
        out: &mut String,
        term_width: i32,
        term_height: i32,
        cfg: &Config,
        theme: &Theme,
    ) {
        if self.empty_bg.is_empty() {
            let x = (term_width / 2 - 10).max(1);
            let y = (term_height / 2 - 10).max(1);
            let banner = self.banner_gen(y, 0, true, term_width, cfg, theme);
            let mut s = String::with_capacity(512);
            s.push_str(term_seq::CLEAR);
            s.push_str(&banner);
            mv_to(&mut s, y + 6, x);
            s.push_str(&theme.colors.title);
            s.push_str(fx::B);
            s.push_str("No boxes shown!");
            s.push_str(fx::UB);
            for (dy, dx, key, desc) in [
                (8, 0, "1 ", "| Show CPU box"),
                (9, 0, "2 ", "| Show MEM box"),
                (10, 0, "3 ", "| Show NET box"),
                (11, 0, "4 ", "| Show PROC box"),
                (12, -2, "5-0 ", "| Show GPU boxes"),
                (13, -2, "esc ", "| Show menu"),
                (14, 0, "q ", "| Quit"),
            ] {
                mv_to(&mut s, y + dy, (x + dx).max(1));
                s.push_str(&theme.colors.hi_fg);
                s.push_str(key);
                s.push_str(&theme.colors.main_fg);
                s.push_str(desc);
            }
            self.empty_bg = s;
        }
        out.push_str(&self.empty_bg);
    }

    pub fn draw_debug_overlay(&mut self, out: &mut String, cfg: &Config, theme: &Theme, t: &DebugTimings) {
        if self.debug_bg.is_empty() {
            create_box(&mut self.debug_bg, 2, 2, 33, 9, "", true, "μs", "", 0, cfg, theme);
        }
        out.push_str(&self.debug_bg);
        out.push_str(&theme.colors.title);
        out.push_str(fx::B);
        out.push_str("box        collect         draw");
        out.push_str(&theme.colors.main_fg);
        out.push_str(fx::UB);

        for (name, vals) in
            [("cpu", t.cpu), ("mem", t.mem), ("net", t.net), ("proc", t.proc), ("gpu", t.gpu), ("total", t.total)]
        {
            if name == "total" {
                out.push_str(fx::B);
            }
            mv_l(out, 31);
            mv_d(out, 1);
            out.push_str(&format!("{name:<5} {:>12} {:>12}", fmt_thousands(vals[0]), fmt_thousands(vals[1])));
        }
        out.push_str(&theme.colors.reset);
    }

    pub fn draw_too_small(out: &mut String, width: i32, height: i32, min_w: i32, min_h: i32) {
        out.clear();
        out.push_str(term_seq::CLEAR);
        out.push_str(fx::FG_WHITE);
        mv_to(out, (height / 2 - 2).max(1), (width / 2 - 11).max(1));
        out.push_str("Terminal size too small:");
        mv_to(out, (height / 2 - 1).max(1), (width / 2 - 10).max(1));
        out.push_str(" Width = ");
        out.push_str(if width < min_w { fx::FG_RED } else { fx::FG_GREEN });
        push_int(out, width);
        out.push_str(fx::FG_WHITE);
        out.push_str(" Height = ");
        out.push_str(if height < min_h { fx::FG_RED } else { fx::FG_GREEN });
        push_int(out, height);
        mv_to(out, (height / 2 + 1).max(1), (width / 2 - 12).max(1));
        out.push_str(fx::FG_WHITE);
        out.push_str("Needed for current config:");
        mv_to(out, (height / 2 + 2).max(1), (width / 2 - 10).max(1));
        out.push_str("Width = ");
        push_int(out, min_w);
        out.push_str(" Height = ");
        push_int(out, min_h);
    }
}

fn fmt_thousands(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('\'');
        }
        out.push(b as char);
    }
    out
}

pub fn proc_selection_move(cmd_key: &str, cfg: &mut Config, drawer: &mut Drawer, numpids: i32) -> i32 {
    let mut start = cfg.proc_start;
    let mut selected = cfg.proc_selected;
    let last_selected = cfg.proc_last_selected;
    let mut changed = false;
    let mut select_max = (if cfg.show_detailed {
        drawer.proc.select_max - if cfg.proc_banner_shown { 9 } else { 8 }
    } else {
        drawer.proc.select_max - if cfg.proc_banner_shown { 1 } else { 0 }
    })
    .max(1);

    if cfg.follow_process {
        if cfg.show_detailed
            && selected == 0
            && cfg.should_selection_return_to_followed
            && cfg.detailed_pid == cfg.followed_pid
        {
            selected = cfg.proc_followed;
            cfg.should_selection_return_to_followed = false;
            changed = true;
        }
        if !cfg.pause_proc_list {
            cfg.follow_process = false;
            cfg.followed_pid = 0;
            cfg.proc_followed = 0;
            select_max += 1;
        }
        drawer.proc.redraw = true;
    }

    let vim = cfg.vim_keys;
    if (cmd_key == "up" || (vim && cmd_key == "k")) && selected > 0 {
        if start > 0 && selected == 1 {
            start -= 1;
        } else {
            selected -= 1;
        }
        if cfg.proc_last_selected > 0 {
            cfg.proc_last_selected = 0;
        }
    } else if cmd_key == "mouse_scroll_up" && start > 0 {
        start = (start - 3).max(0);
    } else if cmd_key == "mouse_scroll_down" && start < numpids - select_max {
        start = (start + 3).min((numpids - select_max).max(0));
    } else if cmd_key == "down" || (vim && cmd_key == "j") {
        if start < numpids - select_max && selected == select_max {
            start += 1;
        } else if selected == 0 && last_selected > 0 {
            selected = last_selected;
            cfg.proc_last_selected = 0;
        } else {
            selected += 1;
        }
    } else if cmd_key == "page_up" {
        if selected > 0 && start == 0 {
            selected = 0;
        } else {
            start = (start - select_max).max(0);
        }
    } else if cmd_key == "page_down" {
        if selected > 0 && start >= numpids - select_max {
            selected = select_max;
        } else {
            start = (start + select_max).clamp(0, (numpids - select_max).max(0));
        }
    } else if cmd_key == "home" || (vim && cmd_key == "g") {
        start = 0;
        if selected > 0 {
            selected = 1;
        }
    } else if cmd_key == "end" || (vim && cmd_key == "G") {
        start = (numpids - select_max).max(0);
        if selected > 0 {
            selected = select_max;
        }
    } else if let Some(rest) = cmd_key.strip_prefix("mousey")
        && let Ok(mouse_y) = rest.parse::<i32>()
    {
        let denom = (select_max - 2).max(1) as f64;
        start = (((mouse_y as f64) * (numpids - select_max - 2) as f64 / denom).round() as i32)
            .clamp(0, (numpids - select_max).max(0));
    }

    if start != cfg.proc_start {
        cfg.proc_start = start;
        changed = true;
    }
    if selected != cfg.proc_selected {
        cfg.proc_selected = selected;
        changed = true;
    }
    if changed { selected } else { -1 }
}

// Keep unused-import-clean re-export reference
#[allow(dead_code)]
fn _touch_term_helper() {
    let _ = term::capitalize;
}
