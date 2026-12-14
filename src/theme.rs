use std::fs;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;

use crate::config::Config;
use crate::term::fx;

include!(concat!(env!("OUT_DIR"), "/bundled_themes.rs"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Gradient {
    Temp,
    Cpu,
    Free,
    Cached,
    Available,
    Used,
    Download,
    Upload,
    Process,
    Proc,
    ProcColor,
}

#[derive(Debug, Clone, Default)]
pub struct ThemeColors {
    pub main_bg: String,
    pub main_fg: String,
    pub title: String,
    pub hi_fg: String,
    pub selected_bg: String,
    pub selected_fg: String,
    pub inactive_fg: String,
    pub graph_text: String,
    pub meter_bg: String,
    pub proc_misc: String,
    pub cpu_box: String,
    pub mem_box: String,
    pub net_box: String,
    pub proc_box: String,
    pub div_line: String,
    pub proc_pause_bg: String,
    pub proc_follow_bg: String,
    pub proc_banner_bg: String,
    pub proc_banner_fg: String,
    pub followed_bg: String,
    pub followed_fg: String,
    pub reset: String,
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub colors: ThemeColors,
    pub temp: Box<[String; 101]>,
    pub cpu: Box<[String; 101]>,
    pub free: Box<[String; 101]>,
    pub cached: Box<[String; 101]>,
    pub available: Box<[String; 101]>,
    pub used: Box<[String; 101]>,
    pub download: Box<[String; 101]>,
    pub upload: Box<[String; 101]>,
    pub process: Box<[String; 101]>,
    pub proc: Option<Box<[String; 101]>>,
    pub proc_color: Option<Box<[String; 101]>>,
    pub available_themes: Vec<String>,
    pub search_dirs: Vec<PathBuf>,
}

const DEFAULT_THEME: &[(&str, &str)] = &[
    ("main_bg", "#00"),
    ("main_fg", "#cc"),
    ("title", "#ee"),
    ("hi_fg", "#b54040"),
    ("selected_bg", "#6a2f2f"),
    ("selected_fg", "#ee"),
    ("inactive_fg", "#40"),
    ("graph_text", "#60"),
    ("meter_bg", "#40"),
    ("proc_misc", "#0de756"),
    ("cpu_box", "#556d59"),
    ("mem_box", "#6c6c4b"),
    ("net_box", "#5c588d"),
    ("proc_box", "#805252"),
    ("div_line", "#30"),
    ("temp_start", "#4897d4"),
    ("temp_mid", "#5474e8"),
    ("temp_end", "#ff40b6"),
    ("cpu_start", "#77ca9b"),
    ("cpu_mid", "#cbc06c"),
    ("cpu_end", "#dc4c4c"),
    ("free_start", "#384f21"),
    ("free_mid", "#b5e685"),
    ("free_end", "#dcff85"),
    ("cached_start", "#163350"),
    ("cached_mid", "#74e6fc"),
    ("cached_end", "#26c5ff"),
    ("available_start", "#4e3f0e"),
    ("available_mid", "#ffd77a"),
    ("available_end", "#ffb814"),
    ("used_start", "#592b26"),
    ("used_mid", "#d9626d"),
    ("used_end", "#ff4769"),
    ("download_start", "#291f75"),
    ("download_mid", "#4f43a3"),
    ("download_end", "#b0a9de"),
    ("upload_start", "#620665"),
    ("upload_mid", "#7d4180"),
    ("upload_end", "#dcafde"),
    ("process_start", "#80d0a3"),
    ("process_mid", "#dcd179"),
    ("process_end", "#d45454"),
    ("proc_pause_bg", "#b54040"),
    ("proc_follow_bg", "#4040b5"),
    ("proc_banner_bg", "#7b407b"),
    ("proc_banner_fg", "#ee"),
    ("followed_bg", "#4040b5"),
    ("followed_fg", "#ee"),
];

const TTY_THEME: &[(&str, &str)] = &[
    ("main_bg", "\x1b[0;40m"),
    ("main_fg", "\x1b[37m"),
    ("title", "\x1b[97m"),
    ("hi_fg", "\x1b[91m"),
    ("selected_bg", "\x1b[41m"),
    ("selected_fg", "\x1b[97m"),
    ("inactive_fg", "\x1b[90m"),
    ("graph_text", "\x1b[90m"),
    ("meter_bg", "\x1b[90m"),
    ("proc_misc", "\x1b[92m"),
    ("cpu_box", "\x1b[32m"),
    ("mem_box", "\x1b[33m"),
    ("net_box", "\x1b[35m"),
    ("proc_box", "\x1b[31m"),
    ("div_line", "\x1b[90m"),
    ("temp_start", "\x1b[94m"),
    ("temp_mid", "\x1b[96m"),
    ("temp_end", "\x1b[95m"),
    ("cpu_start", "\x1b[92m"),
    ("cpu_mid", "\x1b[93m"),
    ("cpu_end", "\x1b[91m"),
    ("free_start", "\x1b[32m"),
    ("free_mid", ""),
    ("free_end", "\x1b[92m"),
    ("cached_start", "\x1b[36m"),
    ("cached_mid", ""),
    ("cached_end", "\x1b[96m"),
    ("available_start", "\x1b[33m"),
    ("available_mid", ""),
    ("available_end", "\x1b[93m"),
    ("used_start", "\x1b[31m"),
    ("used_mid", ""),
    ("used_end", "\x1b[91m"),
    ("download_start", "\x1b[34m"),
    ("download_mid", ""),
    ("download_end", "\x1b[94m"),
    ("upload_start", "\x1b[35m"),
    ("upload_mid", ""),
    ("upload_end", "\x1b[95m"),
    ("process_start", "\x1b[32m"),
    ("process_mid", "\x1b[33m"),
    ("process_end", "\x1b[31m"),
    ("proc_pause_bg", "\x1b[41m"),
    ("proc_follow_bg", "\x1b[44m"),
    ("proc_banner_bg", "\x1b[45m"),
    ("proc_banner_fg", "\x1b[97m"),
    ("followed_bg", "\x1b[44m"),
    ("followed_fg", "\x1b[97m"),
];

#[inline]
pub fn truecolor_to_256(r: i32, g: i32, b: i32) -> i32 {
    let red = ((r as f64) / 11.0).round() as i32;
    if red == ((g as f64) / 11.0).round() as i32 && red == ((b as f64) / 11.0).round() as i32 {
        (232 + red).clamp(232, 255)
    } else {
        (((r as f64) / 51.0).round() as i32) * 36
            + (((g as f64) / 51.0).round() as i32) * 6
            + (((b as f64) / 51.0).round() as i32)
            + 16
    }
}

pub fn dec_to_color(r: i32, g: i32, b: i32, to_256: bool, bg: bool) -> String {
    let r = r.clamp(0, 255);
    let g = g.clamp(0, 255);
    let b = b.clamp(0, 255);
    let layer = if bg { "48" } else { "38" };
    if to_256 {
        let code = truecolor_to_256(r, g, b);
        format!("\x1b[{layer};5;{code}m")
    } else {
        format!("\x1b[{layer};2;{r};{g};{b}m")
    }
}

pub fn hex_to_dec(hexa: &str) -> [i32; 3] {
    let Some(hex) = hexa.strip_prefix('#') else {
        return [-1, -1, -1];
    };
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return [-1, -1, -1];
    }
    if hex.len() == 2 {
        if let Ok(v) = i32::from_str_radix(hex, 16) {
            return [v, v, v];
        }
    } else if hex.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            i32::from_str_radix(&hex[0..2], 16),
            i32::from_str_radix(&hex[2..4], 16),
            i32::from_str_radix(&hex[4..6], 16),
        )
    {
        return [r, g, b];
    }
    [-1, -1, -1]
}

pub fn hex_to_color(hexa: &str, to_256: bool, bg: bool) -> String {
    let [r, g, b] = hex_to_dec(hexa);
    if r < 0 {
        log_error!("Invalid hex value: {hexa}");
        return String::new();
    }
    dec_to_color(r, g, b, to_256, bg)
}

fn parse_theme_str(contents: &str) -> FxHashMap<String, String> {
    let mut map = FxHashMap::default();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(open) = line.find('[') else { continue };
        let Some(close_rel) = line[open + 1..].find(']') else { continue };
        let name = &line[open + 1..open + 1 + close_rel];
        let rest = &line[open + 2 + close_rel..];
        let Some(eq) = rest.find('=') else { continue };
        let val_part = rest[eq + 1..].trim();
        let value =
            if let Some(inner) = val_part.strip_prefix('"') { inner.split('"').next().unwrap_or("") } else { val_part };
        map.insert(name.to_string(), value.to_string());
    }
    map
}

fn empty_grad() -> Box<[String; 101]> {
    Box::new(std::array::from_fn(|_| String::new()))
}

fn build_gradient(
    start_rgb: [i32; 3],
    mid_rgb: [i32; 3],
    end_rgb: [i32; 3],
    start_ansi: &str,
    to_256: bool,
) -> Box<[String; 101]> {
    if end_rgb[0] < 0 {
        return Box::new(std::array::from_fn(|_| start_ansi.to_string()));
    }
    let has_mid = mid_rgb[0] >= 0;
    let range = if has_mid { 50 } else { 100 };
    let inputs = [start_rgb, mid_rgb, end_rgb];
    let mut rgb_out = [[0i32; 3]; 101];
    for ch in 0..3 {
        let mut s_idx = 0usize;
        let mut e_idx = if has_mid { 1usize } else { 2usize };
        let mut offset = 0i32;
        for (i, slot) in rgb_out.iter_mut().enumerate() {
            let ii = i as i32;
            slot[ch] = inputs[s_idx][ch] + (ii - offset) * (inputs[e_idx][ch] - inputs[s_idx][ch]) / range;
            if ii == range {
                s_idx += 1;
                e_idx = (e_idx + 1).min(2);
                offset = 50;
            }
        }
    }
    Box::new(std::array::from_fn(|i| dec_to_color(rgb_out[i][0], rgb_out[i][1], rgb_out[i][2], to_256, false)))
}

fn build_tty_gradient(start: &str, mid: &str, end: &str) -> Box<[String; 101]> {
    let mut split = if mid.is_empty() { 50 } else { 33 };
    let mut cur = start;
    Box::new(std::array::from_fn(|i| {
        let val = cur.to_string();
        if i == split {
            cur = if split == 33 { mid } else { end };
            split *= 2;
        }
        val
    }))
}

impl Theme {
    pub fn new(search_dirs: Vec<PathBuf>) -> Self {
        let mut t = Self {
            colors: ThemeColors::default(),
            temp: empty_grad(),
            cpu: empty_grad(),
            free: empty_grad(),
            cached: empty_grad(),
            available: empty_grad(),
            used: empty_grad(),
            download: empty_grad(),
            upload: empty_grad(),
            process: empty_grad(),
            proc: None,
            proc_color: None,
            available_themes: Vec::new(),
            search_dirs,
        };
        t.update_themes();
        t
    }

    #[inline]
    pub fn grad(&self, kind: Gradient) -> &[String; 101] {
        match kind {
            Gradient::Temp => &self.temp,
            Gradient::Cpu => &self.cpu,
            Gradient::Free => &self.free,
            Gradient::Cached => &self.cached,
            Gradient::Available => &self.available,
            Gradient::Used => &self.used,
            Gradient::Download => &self.download,
            Gradient::Upload => &self.upload,
            Gradient::Process => &self.process,
            Gradient::Proc => self.proc.as_deref().unwrap_or(&self.cpu),
            Gradient::ProcColor => self.proc_color.as_deref().unwrap_or(&self.process),
        }
    }

    pub fn update_themes(&mut self) {
        self.available_themes.clear();
        self.available_themes.push("Default".into());
        self.available_themes.push("TTY".into());

        let mut seen_names = FxHashMap::<String, ()>::default();
        let mut disk_entries = Vec::<String>::new();

        for dir in &self.search_dirs {
            if let Ok(rd) = fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("theme")
                        && let Some(fname) = path.file_name().and_then(|n| n.to_str())
                        && fs::metadata(&path).is_ok()
                        && !seen_names.contains_key(fname)
                    {
                        seen_names.insert(fname.to_string(), ());
                        disk_entries.push(path.to_string_lossy().into_owned());
                    }
                }
            }
        }

        // Also include all compile-time bundled themes not overridden on disk.
        for &(fname, _) in BUNDLED_THEMES {
            if !seen_names.contains_key(fname) {
                seen_names.insert(fname.to_string(), ());
                disk_entries.push(fname.to_string());
            }
        }

        disk_entries.sort_by(|a, b| {
            let fa = Path::new(a).file_name().and_then(|n| n.to_str()).unwrap_or(a);
            let fb = Path::new(b).file_name().and_then(|n| n.to_str()).unwrap_or(b);
            fa.cmp(fb)
        });

        self.available_themes.extend(disk_entries);
    }

    pub fn apply(&mut self, cfg: &Config) {
        let requested = cfg.color_theme.as_str();
        if requested == "TTY" || cfg.tty_mode {
            self.apply_tty(cfg.theme_background);
            return;
        }

        let source_map = if requested == "Default" || requested.is_empty() {
            FxHashMap::default()
        } else {
            self.load_theme_source(requested)
        };

        self.generate_from_map(&source_map, cfg.lowcolor, cfg.theme_background);
    }

    fn load_theme_source(&self, requested: &str) -> FxHashMap<String, String> {
        let req_path = Path::new(requested);
        // 1. Direct path if readable
        if req_path.is_file()
            && let Ok(text) = fs::read_to_string(req_path)
        {
            log_debug!("Loading theme file: {}", req_path.display());
            return parse_theme_str(&text);
        }

        // 2. Match against discovered disk/bundled entries
        let req_fname = req_path.file_name().and_then(|n| n.to_str());
        for entry in &self.available_themes[2..] {
            let p = Path::new(entry);
            let matches = entry == requested
                || p.file_name().and_then(|n| n.to_str()) == Some(requested)
                || p.file_stem().and_then(|n| n.to_str()) == Some(requested)
                || (req_path.is_absolute() && p.file_name().and_then(|n| n.to_str()) == req_fname);
            if matches {
                if p.is_file()
                    && let Ok(text) = fs::read_to_string(p)
                {
                    log_debug!("Loading theme file: {}", p.display());
                    return parse_theme_str(&text);
                }
                // Check bundled table
                let target_fname = p.file_name().and_then(|n| n.to_str()).unwrap_or(entry);
                if let Some(&(_, data)) = BUNDLED_THEMES.iter().find(|&&(f, _)| f == target_fname) {
                    log_debug!("Loading bundled theme: {target_fname}");
                    return parse_theme_str(data);
                }
            }
        }

        // 3. Fallback: stem match in bundled table
        for &(fname, data) in BUNDLED_THEMES {
            let stem = fname.strip_suffix(".theme").unwrap_or(fname);
            if fname == requested || stem == requested {
                log_debug!("Loading bundled theme: {fname}");
                return parse_theme_str(data);
            }
        }

        FxHashMap::default()
    }

    fn apply_tty(&mut self, theme_bg: bool) {
        let m: FxHashMap<&str, &str> = TTY_THEME.iter().copied().collect();
        let get = |k: &str| m.get(k).copied().unwrap_or("").to_string();

        self.colors = ThemeColors {
            main_bg: if theme_bg { get("main_bg") } else { "\x1b[49m".into() },
            main_fg: get("main_fg"),
            title: get("title"),
            hi_fg: get("hi_fg"),
            selected_bg: get("selected_bg"),
            selected_fg: get("selected_fg"),
            inactive_fg: get("inactive_fg"),
            graph_text: get("graph_text"),
            meter_bg: get("meter_bg"),
            proc_misc: get("proc_misc"),
            cpu_box: get("cpu_box"),
            mem_box: get("mem_box"),
            net_box: get("net_box"),
            proc_box: get("proc_box"),
            div_line: get("div_line"),
            proc_pause_bg: get("proc_pause_bg"),
            proc_follow_bg: get("proc_follow_bg"),
            proc_banner_bg: get("proc_banner_bg"),
            proc_banner_fg: get("proc_banner_fg"),
            followed_bg: get("followed_bg"),
            followed_fg: get("followed_fg"),
            reset: String::new(),
        };
        self.colors.reset = format!("{}{}{}", fx::RESET_BASE, self.colors.main_fg, self.colors.main_bg);

        self.temp = build_tty_gradient(m["temp_start"], m["temp_mid"], m["temp_end"]);
        self.cpu = build_tty_gradient(m["cpu_start"], m["cpu_mid"], m["cpu_end"]);
        self.free = build_tty_gradient(m["free_start"], m["free_mid"], m["free_end"]);
        self.cached = build_tty_gradient(m["cached_start"], m["cached_mid"], m["cached_end"]);
        self.available = build_tty_gradient(m["available_start"], m["available_mid"], m["available_end"]);
        self.used = build_tty_gradient(m["used_start"], m["used_mid"], m["used_end"]);
        self.download = build_tty_gradient(m["download_start"], m["download_mid"], m["download_end"]);
        self.upload = build_tty_gradient(m["upload_start"], m["upload_mid"], m["upload_end"]);
        self.process = build_tty_gradient(m["process_start"], m["process_mid"], m["process_end"]);
        self.proc = None;
        self.proc_color = None;
    }

    fn generate_from_map(&mut self, source: &FxHashMap<String, String>, to_256: bool, theme_bg: bool) {
        let mut colors = FxHashMap::<&'static str, String>::default();
        let mut rgbs = FxHashMap::<&'static str, [i32; 3]>::default();

        for &(name, default_hex) in DEFAULT_THEME {
            if name == "main_bg" && !theme_bg {
                colors.insert(name, "\x1b[49m".into());
                rgbs.insert(name, [-1, -1, -1]);
                continue;
            }
            let is_bg = name.ends_with("bg") && name != "meter_bg";
            if let Some(val) = source.get(name) {
                if name == "main_bg" && val.is_empty() {
                    colors.insert(name, "\x1b[49m".into());
                    rgbs.insert(name, [-1, -1, -1]);
                    continue;
                } else if val.is_empty() && (name.ends_with("_mid") || name.ends_with("_end")) {
                    colors.insert(name, String::new());
                    rgbs.insert(name, [-1, -1, -1]);
                    continue;
                } else if val.starts_with('#') {
                    colors.insert(name, hex_to_color(val, to_256, is_bg));
                    rgbs.insert(name, hex_to_dec(val));
                } else if !val.is_empty() {
                    let parts: Vec<i32> = val.split_whitespace().filter_map(|p| p.parse().ok()).collect();
                    if parts.len() == 3 {
                        colors.insert(name, dec_to_color(parts[0], parts[1], parts[2], to_256, is_bg));
                        rgbs.insert(name, [parts[0], parts[1], parts[2]]);
                    }
                }
            }
            if !colors.contains_key(name)
                && !matches!(name, "meter_bg" | "process_start" | "process_mid" | "process_end" | "graph_text")
            {
                colors.insert(name, hex_to_color(default_hex, to_256, is_bg));
                rgbs.insert(name, hex_to_dec(default_hex));
            }
        }

        if !colors.contains_key("meter_bg") {
            colors.insert("meter_bg", colors["inactive_fg"].clone());
            rgbs.insert("meter_bg", rgbs["inactive_fg"]);
        }
        if !colors.contains_key("process_start") {
            colors.insert("process_start", colors["cpu_start"].clone());
            colors.insert("process_mid", colors["cpu_mid"].clone());
            colors.insert("process_end", colors["cpu_end"].clone());
            rgbs.insert("process_start", rgbs["cpu_start"]);
            rgbs.insert("process_mid", rgbs["cpu_mid"]);
            rgbs.insert("process_end", rgbs["cpu_end"]);
        }
        if !colors.contains_key("graph_text") {
            colors.insert("graph_text", colors["inactive_fg"].clone());
            rgbs.insert("graph_text", rgbs["inactive_fg"]);
        }

        let get = |k: &str| colors.get(k).cloned().unwrap_or_default();
        self.colors = ThemeColors {
            main_bg: get("main_bg"),
            main_fg: get("main_fg"),
            title: get("title"),
            hi_fg: get("hi_fg"),
            selected_bg: get("selected_bg"),
            selected_fg: get("selected_fg"),
            inactive_fg: get("inactive_fg"),
            graph_text: get("graph_text"),
            meter_bg: get("meter_bg"),
            proc_misc: get("proc_misc"),
            cpu_box: get("cpu_box"),
            mem_box: get("mem_box"),
            net_box: get("net_box"),
            proc_box: get("proc_box"),
            div_line: get("div_line"),
            proc_pause_bg: get("proc_pause_bg"),
            proc_follow_bg: get("proc_follow_bg"),
            proc_banner_bg: get("proc_banner_bg"),
            proc_banner_fg: get("proc_banner_fg"),
            followed_bg: get("followed_bg"),
            followed_fg: get("followed_fg"),
            reset: String::new(),
        };
        self.colors.reset = format!("{}{}{}", fx::RESET_BASE, self.colors.main_fg, self.colors.main_bg);

        let mk = |s: &str, m: &str, e: &str| {
            build_gradient(
                *rgbs.get(s).unwrap_or(&[-1, -1, -1]),
                *rgbs.get(m).unwrap_or(&[-1, -1, -1]),
                *rgbs.get(e).unwrap_or(&[-1, -1, -1]),
                colors.get(s).map(|x| x.as_str()).unwrap_or(""),
                to_256,
            )
        };

        self.temp = mk("temp_start", "temp_mid", "temp_end");
        self.cpu = mk("cpu_start", "cpu_mid", "cpu_end");
        self.free = mk("free_start", "free_mid", "free_end");
        self.cached = mk("cached_start", "cached_mid", "cached_end");
        self.available = mk("available_start", "available_mid", "available_end");
        self.used = mk("used_start", "used_mid", "used_end");
        self.download = mk("download_start", "download_mid", "download_end");
        self.upload = mk("upload_start", "upload_mid", "upload_end");
        self.process = mk("process_start", "process_mid", "process_end");

        let main_fg_rgb = *rgbs.get("main_fg").unwrap_or(&[204, 204, 204]);
        let inactive_rgb = *rgbs.get("inactive_fg").unwrap_or(&[64, 64, 64]);
        let proc_start_rgb = *rgbs.get("process_start").unwrap_or(&[128, 208, 163]);
        self.proc = Some(build_gradient(main_fg_rgb, [-1, -1, -1], inactive_rgb, &self.colors.main_fg, to_256));
        self.proc_color =
            Some(build_gradient(inactive_rgb, [-1, -1, -1], proc_start_rgb, &self.colors.inactive_fg, to_256));
    }
}
