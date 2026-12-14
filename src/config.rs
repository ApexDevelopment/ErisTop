use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::log::LOG_LEVELS;

pub const ONE_DAY_MILLIS: i32 = 1000 * 60 * 60 * 24;

pub const VALID_GRAPH_SYMBOLS: &[&str] = &["braille", "block", "tty"];
pub const VALID_GRAPH_SYMBOLS_DEF: &[&str] = &["default", "braille", "block", "tty"];
pub const VALID_BOXES: &[&str] = &["cpu", "mem", "net", "proc", "gpu0", "gpu1", "gpu2", "gpu3", "gpu4", "gpu5"];
pub const TEMP_SCALES: &[&str] = &["celsius", "fahrenheit", "kelvin", "rankine"];
pub const FREQ_MODES: &[&str] = &["first", "range", "lowest", "highest", "average"];
pub const SHOW_GPU_VALUES: &[&str] = &["Auto", "On", "Off"];
pub const BASE_10_BITRATE_VALUES: &[&str] = &["Auto", "True", "False"];
pub const DISABLE_PRESET_OPTIONS: &[&str] = &["Off", "Default", "Custom", "All"];
pub const PROC_SORT_OPTIONS: &[&str] =
    &["pid", "name", "command", "threads", "user", "memory", "cpu direct", "cpu lazy"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Bool,
    Int,
    String,
}

#[derive(Debug, Clone)]
pub struct Config {
    // Persistent string options
    pub color_theme: String,
    pub shown_boxes: String,
    pub graph_symbol: String,
    pub disable_presets: String,
    pub presets: String,
    pub graph_symbol_cpu: String,
    pub graph_symbol_gpu: String,
    pub graph_symbol_mem: String,
    pub graph_symbol_net: String,
    pub graph_symbol_proc: String,
    pub proc_sorting: String,
    pub cpu_graph_upper: String,
    pub cpu_graph_lower: String,
    pub cpu_sensor: String,
    pub selected_battery: String,
    pub cpu_core_map: String,
    pub temp_scale: String,
    pub freq_mode: String,
    pub clock_format: String,
    pub custom_cpu_name: String,
    pub disks_filter: String,
    pub disks_order: String,
    pub io_graph_speeds: String,
    pub net_iface: String,
    pub base_10_bitrate: String,
    pub log_level: String,
    pub show_gpu_info: String,
    pub shown_gpus: String,
    pub custom_gpu_name: [String; 6],

    // Persistent bool options
    pub theme_background: bool,
    pub truecolor: bool,
    pub force_tty: bool,
    pub vim_keys: bool,
    pub disable_mouse: bool,
    pub rounded_corners: bool,
    pub terminal_sync: bool,
    pub proc_reversed: bool,
    pub proc_tree: bool,
    pub proc_colors: bool,
    pub proc_gradient: bool,
    pub proc_per_core: bool,
    pub proc_mem_bytes: bool,
    pub proc_cpu_graphs: bool,
    pub proc_info_smaps: bool,
    pub proc_left: bool,
    pub proc_filter_kernel: bool,
    pub proc_follow_detailed: bool,
    pub proc_aggregate: bool,
    pub keep_dead_proc_usage: bool,
    pub cpu_invert_lower: bool,
    pub cpu_single_graph: bool,
    pub cpu_bottom: bool,
    pub show_uptime: bool,
    pub show_cpu_watts: bool,
    pub check_temp: bool,
    pub show_coretemp: bool,
    pub show_cpu_freq: bool,
    pub base_10_sizes: bool,
    pub background_update: bool,
    pub mem_graphs: bool,
    pub mem_below_net: bool,
    pub zfs_arc_cached: bool,
    pub show_swap: bool,
    pub swap_disk: bool,
    pub show_disks: bool,
    pub only_physical: bool,
    pub use_fstab: bool,
    pub zfs_hide_datasets: bool,
    pub disk_free_priv: bool,
    pub show_io_stat: bool,
    pub io_mode: bool,
    pub io_graph_combined: bool,
    pub swap_upload_download: bool,
    pub net_auto: bool,
    pub net_sync: bool,
    pub show_battery: bool,
    pub show_battery_watts: bool,
    pub save_config_on_exit: bool,
    pub nvml_measure_pcie_speeds: bool,
    pub rsmi_measure_pcie_speeds: bool,
    pub gpu_mirror_graph: bool,

    // Persistent int options
    pub update_ms: i32,
    pub net_download: i32,
    pub net_upload: i32,
    pub proc_tree_auto_collapse: i32,

    // Runtime (ephemeral) state matching btop's runtime keys
    pub tty_mode: bool,
    pub lowcolor: bool,
    pub proc_filter: String,
    pub proc_filtering: bool,
    pub show_detailed: bool,
    pub pause_proc_list: bool,
    pub proc_banner_shown: bool,
    pub follow_process: bool,
    pub update_following: bool,
    pub should_selection_return_to_followed: bool,
    pub detailed_pid: i32,
    pub restore_detailed_pid: i32,
    pub selected_pid: i32,
    pub selected_name: String,
    pub followed_pid: i32,
    pub selected_depth: i32,
    pub proc_start: i32,
    pub proc_selected: i32,
    pub proc_last_selected: i32,
    pub proc_followed: i32,

    // Parsed layout state
    pub current_boxes: Vec<String>,
    pub preset_list: Vec<String>,
    pub current_preset: Option<usize>,
    pub available_batteries: Vec<String>,
    #[allow(dead_code)]
    pub conf_dir: Option<PathBuf>,
    pub conf_file: Option<PathBuf>,
    pub write_new: bool,
}

impl Default for Config {
    fn default() -> Self {
        let mut cfg = Self {
            color_theme: "Default".into(),
            shown_boxes: "cpu mem net proc".into(),
            graph_symbol: "braille".into(),
            disable_presets: "Off".into(),
            presets: "cpu:1:default,proc:0:default cpu:0:default,mem:0:default,net:0:default cpu:0:block,net:0:tty"
                .into(),
            graph_symbol_cpu: "default".into(),
            graph_symbol_gpu: "default".into(),
            graph_symbol_mem: "default".into(),
            graph_symbol_net: "default".into(),
            graph_symbol_proc: "default".into(),
            proc_sorting: "cpu lazy".into(),
            cpu_graph_upper: "Auto".into(),
            cpu_graph_lower: "Auto".into(),
            cpu_sensor: "Auto".into(),
            selected_battery: "Auto".into(),
            cpu_core_map: String::new(),
            temp_scale: "celsius".into(),
            freq_mode: "first".into(),
            clock_format: "%X".into(),
            custom_cpu_name: String::new(),
            disks_filter: String::new(),
            disks_order: String::new(),
            io_graph_speeds: String::new(),
            net_iface: String::new(),
            base_10_bitrate: "Auto".into(),
            log_level: "WARNING".into(),
            show_gpu_info: "Auto".into(),
            shown_gpus: "nvidia amd intel apple".into(),
            custom_gpu_name: Default::default(),

            theme_background: true,
            truecolor: true,
            force_tty: false,
            vim_keys: false,
            disable_mouse: false,
            rounded_corners: true,
            terminal_sync: true,
            proc_reversed: false,
            proc_tree: false,
            proc_colors: true,
            proc_gradient: true,
            proc_per_core: false,
            proc_mem_bytes: true,
            proc_cpu_graphs: true,
            proc_info_smaps: false,
            proc_left: false,
            proc_filter_kernel: false,
            proc_follow_detailed: true,
            proc_aggregate: false,
            keep_dead_proc_usage: false,
            cpu_invert_lower: true,
            cpu_single_graph: false,
            cpu_bottom: false,
            show_uptime: true,
            show_cpu_watts: true,
            check_temp: true,
            show_coretemp: true,
            show_cpu_freq: true,
            base_10_sizes: false,
            background_update: true,
            mem_graphs: true,
            mem_below_net: false,
            zfs_arc_cached: true,
            show_swap: true,
            swap_disk: true,
            show_disks: true,
            only_physical: true,
            use_fstab: true,
            zfs_hide_datasets: false,
            disk_free_priv: false,
            show_io_stat: true,
            io_mode: false,
            io_graph_combined: false,
            swap_upload_download: false,
            net_auto: true,
            net_sync: true,
            show_battery: true,
            show_battery_watts: true,
            save_config_on_exit: true,
            nvml_measure_pcie_speeds: true,
            rsmi_measure_pcie_speeds: true,
            gpu_mirror_graph: true,

            update_ms: 2000,
            net_download: 100,
            net_upload: 100,
            proc_tree_auto_collapse: 0,

            tty_mode: false,
            lowcolor: false,
            proc_filter: String::new(),
            proc_filtering: false,
            show_detailed: false,
            pause_proc_list: false,
            proc_banner_shown: false,
            follow_process: false,
            update_following: false,
            should_selection_return_to_followed: false,
            detailed_pid: 0,
            restore_detailed_pid: 0,
            selected_pid: 0,
            selected_name: String::new(),
            followed_pid: 0,
            selected_depth: 0,
            proc_start: 0,
            proc_selected: 0,
            proc_last_selected: 0,
            proc_followed: 0,

            current_boxes: vec!["cpu".into(), "mem".into(), "net".into(), "proc".into()],
            preset_list: vec!["cpu:0:default,mem:0:default,net:0:default,proc:0:default".into()],
            current_preset: None,
            available_batteries: vec!["Auto".into()],
            conf_dir: None,
            conf_file: None,
            write_new: false,
        };
        let _ = cfg.parse_presets(&cfg.presets.clone());
        cfg
    }
}

pub const DESCRIPTIONS: &[(&str, &str)] = &[
    (
        "color_theme",
        "#* Name of a btop++/etop formatted \".theme\" file, \"Default\" and \"TTY\" for builtin themes.\n\
         #* Themes can also be placed in \"$HOME/.config/etop/themes\" or \"$HOME/.config/btop/themes\"",
    ),
    (
        "theme_background",
        "#* If the theme set background should be shown, set to False if you want terminal background transparency.",
    ),
    (
        "truecolor",
        "#* Sets if 24-bit truecolor should be used, will convert 24-bit colors to 256 color (6x6x6 color cube) if false.",
    ),
    (
        "force_tty",
        "#* Set to true to force tty mode regardless if a real tty has been detected or not.\n\
         #* Will force 16-color mode and TTY theme, set all graph symbols to \"tty\" and swap out other non tty friendly symbols.",
    ),
    (
        "disable_presets",
        "#* Option to disable presets. Either the default preset, custom presets, or all presets.\n\
         #* \"Off\" | \"Default\" | \"Custom\" | \"All\"",
    ),
    (
        "presets",
        "#* Define presets for the layout of the boxes. Preset 0 is always all boxes shown with default settings. Max 9 presets.\n\
         #* Format: \"box_name:P:G,box_name:P:G\" P=(0 or 1) for alternate positions, G=graph symbol to use for box.",
    ),
    (
        "vim_keys",
        "#* Set to True to enable \"h,j,k,l,g,G\" keys for directional control in lists.\n\
         #* Conflicting keys for h:\"help\" and k:\"kill\" are accessible while holding shift.",
    ),
    ("disable_mouse", "#* Disable all mouse events."),
    ("rounded_corners", "#* Rounded corners on boxes, is ignored if TTY mode is ON."),
    ("terminal_sync", "#* Use terminal synchronized output sequences to reduce flickering on supported terminals."),
    ("graph_symbol", "#* Default symbols to use for graph creation, \"braille\", \"block\" or \"tty\"."),
    (
        "graph_symbol_cpu",
        "# Graph symbol to use for graphs in cpu box, \"default\", \"braille\", \"block\" or \"tty\".",
    ),
    (
        "graph_symbol_gpu",
        "# Graph symbol to use for graphs in gpu box, \"default\", \"braille\", \"block\" or \"tty\".",
    ),
    (
        "graph_symbol_mem",
        "# Graph symbol to use for graphs in mem box, \"default\", \"braille\", \"block\" or \"tty\".",
    ),
    (
        "graph_symbol_net",
        "# Graph symbol to use for graphs in net box, \"default\", \"braille\", \"block\" or \"tty\".",
    ),
    (
        "graph_symbol_proc",
        "# Graph symbol to use for graphs in proc box, \"default\", \"braille\", \"block\" or \"tty\".",
    ),
    (
        "shown_boxes",
        "#* Manually set which boxes to show. Available values are \"cpu mem net proc\" and \"gpu0\" through \"gpu5\", separate values with whitespace.",
    ),
    ("update_ms", "#* Update time in milliseconds, recommended 2000 ms or above for better sample times for graphs."),
    (
        "proc_sorting",
        "#* Processes sorting, \"pid\" \"name\" \"command\" \"threads\" \"user\" \"memory\" \"cpu lazy\" \"cpu direct\".",
    ),
    ("proc_reversed", "#* Reverse sorting order, True or False."),
    ("proc_tree", "#* Show processes as a tree."),
    ("proc_colors", "#* Use the cpu graph colors in the process list."),
    ("proc_gradient", "#* Use a darkening gradient in the process list."),
    (
        "proc_per_core",
        "#* If process cpu usage should be of the core it's running on or usage of the total available cpu power.",
    ),
    ("proc_mem_bytes", "#* Show process memory as bytes instead of percent."),
    ("proc_cpu_graphs", "#* Show cpu graph for each process."),
    (
        "proc_info_smaps",
        "#* Use /proc/[pid]/smaps for memory information in the process info box (very slow but more accurate).",
    ),
    ("proc_left", "#* Show proc box on left side of screen instead of right."),
    ("proc_filter_kernel", "#* (Linux) Filter processes tied to the Linux kernel (similar behavior to htop)."),
    ("proc_follow_detailed", "#* Should the process list follow the selected process when detailed view is open."),
    ("proc_aggregate", "#* In tree-view, always accumulate child process resources in the parent process."),
    (
        "proc_tree_auto_collapse",
        "#* In tree-view, auto-collapse processes with this many or more direct children when entering tree mode. 0 to disable.",
    ),
    ("keep_dead_proc_usage", "#* Should cpu and memory usage display be preserved for dead processes when paused."),
    ("cpu_graph_upper", "#* Sets the CPU stat shown in upper half of the CPU graph, \"total\" is always available."),
    ("cpu_graph_lower", "#* Sets the CPU stat shown in lower half of the CPU graph, \"total\" is always available."),
    (
        "show_gpu_info",
        "#* If gpu info should be shown in the cpu box. Available values = \"Auto\", \"On\" and \"Off\".",
    ),
    ("cpu_invert_lower", "#* Toggles if the lower CPU graph should be inverted."),
    ("cpu_single_graph", "#* Set to True to completely disable the lower CPU graph."),
    ("cpu_bottom", "#* Show cpu box at bottom of screen instead of top."),
    ("show_uptime", "#* Shows the system uptime in the CPU box."),
    ("show_cpu_watts", "#* Shows the CPU package current power consumption in watts."),
    ("check_temp", "#* Show cpu temperature."),
    (
        "cpu_sensor",
        "#* Which sensor to use for cpu temperature, use options menu to select from list of available sensors.",
    ),
    ("show_coretemp", "#* Show temperatures for cpu cores also if check_temp is True and sensors have been found."),
    ("cpu_core_map", "#* Set a custom mapping between core and coretemp. Format \"x:y\" separated by spaces."),
    (
        "temp_scale",
        "#* Which temperature scale to use, available values: \"celsius\", \"fahrenheit\", \"kelvin\" and \"rankine\".",
    ),
    ("base_10_sizes", "#* Use base 10 for bits/bytes sizes, KB = 1000 instead of KiB = 1024."),
    ("show_cpu_freq", "#* Show CPU frequency."),
    #[cfg(target_os = "linux")]
    (
        "freq_mode",
        "#* How to calculate CPU frequency, available values: \"first\", \"range\", \"lowest\", \"highest\" and \"average\".",
    ),
    (
        "clock_format",
        "#* Draw a clock at top of screen, formatting according to strftime, empty string to disable.\n\
         #* Special formatting: /host = hostname | /user = username | /uptime = system uptime",
    ),
    ("background_update", "#* Update main ui in background when menus are showing."),
    ("custom_cpu_name", "#* Custom cpu model name, empty string to disable."),
    (
        "disks_filter",
        "#* Optional filter for shown disks, mountpoints separated by whitespace. Prepend exclude= to invert.",
    ),
    (
        "disks_order",
        "#* Optional custom display order for disks, mountpoints separated by whitespace. Use \"swap\" for swap.",
    ),
    ("mem_graphs", "#* Show graphs instead of meters for memory values."),
    ("mem_below_net", "#* Show mem box below net box instead of above."),
    ("zfs_arc_cached", "#* Count ZFS ARC in cached and available memory."),
    ("show_swap", "#* If swap memory should be shown in memory box."),
    ("swap_disk", "#* Show swap as a disk, ignores show_swap value above, inserts itself after first disk."),
    ("show_disks", "#* If mem box should be split to also show disks info."),
    (
        "only_physical",
        "#* Filter out non physical disks. Set this to False to include network disks, RAM disks and similar.",
    ),
    ("use_fstab", "#* Read disks list from /etc/fstab. This also disables only_physical."),
    ("zfs_hide_datasets", "#* Setting this to True will hide all datasets, and only show ZFS pools."),
    ("disk_free_priv", "#* Set to true to show available disk space for privileged users."),
    ("show_io_stat", "#* Toggles if io activity % (disk busy time) should be shown in regular disk usage view."),
    ("io_mode", "#* Toggles io mode for disks, showing big graphs for disk read/write speeds."),
    ("io_graph_combined", "#* Set to True to show combined read/write io graphs in io mode."),
    (
        "io_graph_speeds",
        "#* Set the top speed for the io graphs in MiB/s (100 by default), format \"mountpoint:speed\".",
    ),
    (
        "swap_upload_download",
        "#* Swap the positions of the upload and download speed graphs. When true, upload will be on top.",
    ),
    (
        "net_download",
        "#* Set fixed values for network graphs in Mebibits. Is only used if net_auto is also set to False.",
    ),
    ("net_upload", ""),
    (
        "net_auto",
        "#* Use network graphs auto rescaling mode, ignores any values set above and rescales down to 10 KiB/s.",
    ),
    ("net_sync", "#* Sync the auto scaling for download and upload to whichever currently has the highest scale."),
    ("net_iface", "#* Starts with the Network Interface specified here."),
    (
        "base_10_bitrate",
        "#* \"True\" shows bitrates in base 10. \"False\" shows binary sizes. \"Auto\" uses base_10_sizes.",
    ),
    ("show_battery", "#* Show battery stats in top right if battery is present."),
    ("selected_battery", "#* Which battery to use if multiple are present. \"Auto\" for auto detection."),
    ("show_battery_watts", "#* Show power stats of battery next to charge indicator."),
    (
        "log_level",
        "#* Set loglevel for \"~/.local/state/etop.log\" levels are: \"DISABLED\" \"ERROR\" \"WARNING\" \"INFO\" \"DEBUG\".",
    ),
    ("save_config_on_exit", "#* Automatically save current settings to config file on exit."),
    (
        "nvml_measure_pcie_speeds",
        "#* Measure PCIe throughput on NVIDIA cards, may impact performance on certain cards.",
    ),
    ("rsmi_measure_pcie_speeds", "#* Measure PCIe throughput on AMD cards, may impact performance on certain cards."),
    ("gpu_mirror_graph", "#* Horizontally mirror the GPU graph."),
    ("shown_gpus", "#* Set which GPU vendors to show. Available values are \"nvidia amd intel apple\""),
    ("custom_gpu_name0", "#* Custom gpu0 model name, empty string to disable."),
    ("custom_gpu_name1", "#* Custom gpu1 model name, empty string to disable."),
    ("custom_gpu_name2", "#* Custom gpu2 model name, empty string to disable."),
    ("custom_gpu_name3", "#* Custom gpu3 model name, empty string to disable."),
    ("custom_gpu_name4", "#* Custom gpu4 model name, empty string to disable."),
    ("custom_gpu_name5", "#* Custom gpu5 model name, empty string to disable."),
];

pub fn get_config_dir() -> Option<PathBuf> {
    let dir = if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
        && Path::new(&xdg).exists()
    {
        PathBuf::from(xdg).join("etop")
    } else if let Ok(home) = env::var("HOME")
        && !home.is_empty()
        && Path::new(&home).exists()
    {
        PathBuf::from(home).join(".config").join("etop")
    } else if let Ok(appdata) = env::var("APPDATA")
        && !appdata.is_empty()
        && Path::new(&appdata).exists()
    {
        PathBuf::from(appdata).join("etop")
    } else {
        return None;
    };

    if dir.is_dir() {
        return Some(dir);
    }
    if !dir.exists() && fs::create_dir_all(&dir).is_ok() {
        return Some(dir);
    }
    None
}

pub fn get_log_file() -> Option<PathBuf> {
    let state_dir = if let Ok(xdg) = env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        PathBuf::from(xdg)
    } else if let Ok(home) = env::var("HOME")
        && !home.is_empty()
    {
        PathBuf::from(home).join(".local").join("state")
    } else if let Ok(local) = env::var("LOCALAPPDATA")
        && !local.is_empty()
    {
        PathBuf::from(local).join("etop")
    } else {
        return None;
    };
    fs::create_dir_all(&state_dir).ok()?;
    Some(state_dir.join("etop.log"))
}

pub fn default_theme_search_dirs(custom: Option<&Path>, conf_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(c) = custom {
        dirs.push(c.to_path_buf());
    }
    if let Some(cd) = conf_dir {
        let user_themes = cd.join("themes");
        let _ = fs::create_dir_all(&user_themes);
        dirs.push(user_themes);
    }
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        let p = PathBuf::from(xdg).join("btop").join("themes");
        if p.is_dir() {
            dirs.push(p);
        }
    } else if let Ok(home) = env::var("HOME")
        && !home.is_empty()
    {
        let p = PathBuf::from(home).join(".config").join("btop").join("themes");
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if let Ok(exe) = env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for rel in ["../share/etop/themes", "../share/btop/themes", "themes"] {
            let p = exe_dir.join(rel);
            if p.is_dir() {
                dirs.push(p);
            }
        }
    }
    for sys_dir in [
        "/opt/homebrew/share/etop/themes",
        "/opt/homebrew/share/btop/themes",
        "/usr/local/share/etop/themes",
        "/usr/local/share/btop/themes",
        "/usr/share/etop/themes",
        "/usr/share/btop/themes",
    ] {
        let p = PathBuf::from(sys_dir);
        if p.is_dir() {
            dirs.push(p);
        }
    }
    dirs
}

impl Config {
    pub fn value_kind(key: &str) -> Option<ValueKind> {
        match key {
            "update_ms" | "net_download" | "net_upload" | "proc_tree_auto_collapse" => Some(ValueKind::Int),
            "theme_background"
            | "truecolor"
            | "force_tty"
            | "vim_keys"
            | "disable_mouse"
            | "rounded_corners"
            | "terminal_sync"
            | "proc_reversed"
            | "proc_tree"
            | "proc_colors"
            | "proc_gradient"
            | "proc_per_core"
            | "proc_mem_bytes"
            | "proc_cpu_graphs"
            | "proc_info_smaps"
            | "proc_left"
            | "proc_filter_kernel"
            | "proc_follow_detailed"
            | "proc_aggregate"
            | "keep_dead_proc_usage"
            | "cpu_invert_lower"
            | "cpu_single_graph"
            | "cpu_bottom"
            | "show_uptime"
            | "show_cpu_watts"
            | "check_temp"
            | "show_coretemp"
            | "show_cpu_freq"
            | "base_10_sizes"
            | "background_update"
            | "mem_graphs"
            | "mem_below_net"
            | "zfs_arc_cached"
            | "show_swap"
            | "swap_disk"
            | "show_disks"
            | "only_physical"
            | "use_fstab"
            | "zfs_hide_datasets"
            | "disk_free_priv"
            | "show_io_stat"
            | "io_mode"
            | "io_graph_combined"
            | "swap_upload_download"
            | "net_auto"
            | "net_sync"
            | "show_battery"
            | "show_battery_watts"
            | "save_config_on_exit"
            | "nvml_measure_pcie_speeds"
            | "rsmi_measure_pcie_speeds"
            | "gpu_mirror_graph" => Some(ValueKind::Bool),
            "color_theme" | "shown_boxes" | "graph_symbol" | "disable_presets" | "presets" | "graph_symbol_cpu"
            | "graph_symbol_gpu" | "graph_symbol_mem" | "graph_symbol_net" | "graph_symbol_proc" | "proc_sorting"
            | "cpu_graph_upper" | "cpu_graph_lower" | "cpu_sensor" | "selected_battery" | "cpu_core_map"
            | "temp_scale" | "freq_mode" | "clock_format" | "custom_cpu_name" | "disks_filter" | "disks_order"
            | "io_graph_speeds" | "net_iface" | "base_10_bitrate" | "log_level" | "show_gpu_info" | "shown_gpus"
            | "custom_gpu_name0" | "custom_gpu_name1" | "custom_gpu_name2" | "custom_gpu_name3"
            | "custom_gpu_name4" | "custom_gpu_name5" => Some(ValueKind::String),
            _ => None,
        }
    }

    pub fn get_as_string(&self, key: &str) -> String {
        match key {
            "color_theme" => self.color_theme.clone(),
            "shown_boxes" => self.shown_boxes.clone(),
            "graph_symbol" => self.graph_symbol.clone(),
            "disable_presets" => self.disable_presets.clone(),
            "presets" => self.presets.clone(),
            "graph_symbol_cpu" => self.graph_symbol_cpu.clone(),
            "graph_symbol_gpu" => self.graph_symbol_gpu.clone(),
            "graph_symbol_mem" => self.graph_symbol_mem.clone(),
            "graph_symbol_net" => self.graph_symbol_net.clone(),
            "graph_symbol_proc" => self.graph_symbol_proc.clone(),
            "proc_sorting" => self.proc_sorting.clone(),
            "cpu_graph_upper" => self.cpu_graph_upper.clone(),
            "cpu_graph_lower" => self.cpu_graph_lower.clone(),
            "cpu_sensor" => self.cpu_sensor.clone(),
            "selected_battery" => self.selected_battery.clone(),
            "cpu_core_map" => self.cpu_core_map.clone(),
            "temp_scale" => self.temp_scale.clone(),
            "freq_mode" => self.freq_mode.clone(),
            "clock_format" => self.clock_format.clone(),
            "custom_cpu_name" => self.custom_cpu_name.clone(),
            "disks_filter" => self.disks_filter.clone(),
            "disks_order" => self.disks_order.clone(),
            "io_graph_speeds" => self.io_graph_speeds.clone(),
            "net_iface" => self.net_iface.clone(),
            "base_10_bitrate" => self.base_10_bitrate.clone(),
            "log_level" => self.log_level.clone(),
            "show_gpu_info" => self.show_gpu_info.clone(),
            "shown_gpus" => self.shown_gpus.clone(),
            "custom_gpu_name0" => self.custom_gpu_name[0].clone(),
            "custom_gpu_name1" => self.custom_gpu_name[1].clone(),
            "custom_gpu_name2" => self.custom_gpu_name[2].clone(),
            "custom_gpu_name3" => self.custom_gpu_name[3].clone(),
            "custom_gpu_name4" => self.custom_gpu_name[4].clone(),
            "custom_gpu_name5" => self.custom_gpu_name[5].clone(),

            "update_ms" => self.update_ms.to_string(),
            "net_download" => self.net_download.to_string(),
            "net_upload" => self.net_upload.to_string(),
            "proc_tree_auto_collapse" => self.proc_tree_auto_collapse.to_string(),

            k => self.get_bool(k).map(|b| if b { "True" } else { "False" }.into()).unwrap_or_default(),
        }
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        Some(match key {
            "theme_background" => self.theme_background,
            "truecolor" => self.truecolor,
            "force_tty" => self.force_tty,
            "vim_keys" => self.vim_keys,
            "disable_mouse" => self.disable_mouse,
            "rounded_corners" => self.rounded_corners,
            "terminal_sync" => self.terminal_sync,
            "proc_reversed" => self.proc_reversed,
            "proc_tree" => self.proc_tree,
            "proc_colors" => self.proc_colors,
            "proc_gradient" => self.proc_gradient,
            "proc_per_core" => self.proc_per_core,
            "proc_mem_bytes" => self.proc_mem_bytes,
            "proc_cpu_graphs" => self.proc_cpu_graphs,
            "proc_info_smaps" => self.proc_info_smaps,
            "proc_left" => self.proc_left,
            "proc_filter_kernel" => self.proc_filter_kernel,
            "proc_follow_detailed" => self.proc_follow_detailed,
            "proc_aggregate" => self.proc_aggregate,
            "keep_dead_proc_usage" => self.keep_dead_proc_usage,
            "cpu_invert_lower" => self.cpu_invert_lower,
            "cpu_single_graph" => self.cpu_single_graph,
            "cpu_bottom" => self.cpu_bottom,
            "show_uptime" => self.show_uptime,
            "show_cpu_watts" => self.show_cpu_watts,
            "check_temp" => self.check_temp,
            "show_coretemp" => self.show_coretemp,
            "show_cpu_freq" => self.show_cpu_freq,
            "base_10_sizes" => self.base_10_sizes,
            "background_update" => self.background_update,
            "mem_graphs" => self.mem_graphs,
            "mem_below_net" => self.mem_below_net,
            "zfs_arc_cached" => self.zfs_arc_cached,
            "show_swap" => self.show_swap,
            "swap_disk" => self.swap_disk,
            "show_disks" => self.show_disks,
            "only_physical" => self.only_physical,
            "use_fstab" => self.use_fstab,
            "zfs_hide_datasets" => self.zfs_hide_datasets,
            "disk_free_priv" => self.disk_free_priv,
            "show_io_stat" => self.show_io_stat,
            "io_mode" => self.io_mode,
            "io_graph_combined" => self.io_graph_combined,
            "swap_upload_download" => self.swap_upload_download,
            "net_auto" => self.net_auto,
            "net_sync" => self.net_sync,
            "show_battery" => self.show_battery,
            "show_battery_watts" => self.show_battery_watts,
            "save_config_on_exit" => self.save_config_on_exit,
            "nvml_measure_pcie_speeds" => self.nvml_measure_pcie_speeds,
            "rsmi_measure_pcie_speeds" => self.rsmi_measure_pcie_speeds,
            "gpu_mirror_graph" => self.gpu_mirror_graph,
            _ => return None,
        })
    }

    pub fn set_bool(&mut self, key: &str, val: bool) -> bool {
        let slot = match key {
            "theme_background" => &mut self.theme_background,
            "truecolor" => &mut self.truecolor,
            "force_tty" => &mut self.force_tty,
            "vim_keys" => &mut self.vim_keys,
            "disable_mouse" => &mut self.disable_mouse,
            "rounded_corners" => &mut self.rounded_corners,
            "terminal_sync" => &mut self.terminal_sync,
            "proc_reversed" => &mut self.proc_reversed,
            "proc_tree" => &mut self.proc_tree,
            "proc_colors" => &mut self.proc_colors,
            "proc_gradient" => &mut self.proc_gradient,
            "proc_per_core" => &mut self.proc_per_core,
            "proc_mem_bytes" => &mut self.proc_mem_bytes,
            "proc_cpu_graphs" => &mut self.proc_cpu_graphs,
            "proc_info_smaps" => &mut self.proc_info_smaps,
            "proc_left" => &mut self.proc_left,
            "proc_filter_kernel" => &mut self.proc_filter_kernel,
            "proc_follow_detailed" => &mut self.proc_follow_detailed,
            "proc_aggregate" => &mut self.proc_aggregate,
            "keep_dead_proc_usage" => &mut self.keep_dead_proc_usage,
            "cpu_invert_lower" => &mut self.cpu_invert_lower,
            "cpu_single_graph" => &mut self.cpu_single_graph,
            "cpu_bottom" => &mut self.cpu_bottom,
            "show_uptime" => &mut self.show_uptime,
            "show_cpu_watts" => &mut self.show_cpu_watts,
            "check_temp" => &mut self.check_temp,
            "show_coretemp" => &mut self.show_coretemp,
            "show_cpu_freq" => &mut self.show_cpu_freq,
            "base_10_sizes" => &mut self.base_10_sizes,
            "background_update" => &mut self.background_update,
            "mem_graphs" => &mut self.mem_graphs,
            "mem_below_net" => &mut self.mem_below_net,
            "zfs_arc_cached" => &mut self.zfs_arc_cached,
            "show_swap" => &mut self.show_swap,
            "swap_disk" => &mut self.swap_disk,
            "show_disks" => &mut self.show_disks,
            "only_physical" => &mut self.only_physical,
            "use_fstab" => &mut self.use_fstab,
            "zfs_hide_datasets" => &mut self.zfs_hide_datasets,
            "disk_free_priv" => &mut self.disk_free_priv,
            "show_io_stat" => &mut self.show_io_stat,
            "io_mode" => &mut self.io_mode,
            "io_graph_combined" => &mut self.io_graph_combined,
            "swap_upload_download" => &mut self.swap_upload_download,
            "net_auto" => &mut self.net_auto,
            "net_sync" => &mut self.net_sync,
            "show_battery" => &mut self.show_battery,
            "show_battery_watts" => &mut self.show_battery_watts,
            "save_config_on_exit" => &mut self.save_config_on_exit,
            "nvml_measure_pcie_speeds" => &mut self.nvml_measure_pcie_speeds,
            "rsmi_measure_pcie_speeds" => &mut self.rsmi_measure_pcie_speeds,
            "gpu_mirror_graph" => &mut self.gpu_mirror_graph,
            _ => return false,
        };
        *slot = val;
        self.write_new = true;
        true
    }

    pub fn flip_bool(&mut self, key: &str) -> bool {
        if let Some(cur) = self.get_bool(key) { self.set_bool(key, !cur) } else { false }
    }

    pub fn get_int(&self, key: &str) -> Option<i32> {
        Some(match key {
            "update_ms" => self.update_ms,
            "net_download" => self.net_download,
            "net_upload" => self.net_upload,
            "proc_tree_auto_collapse" => self.proc_tree_auto_collapse,
            _ => return None,
        })
    }

    pub fn set_int(&mut self, key: &str, val: i32) -> bool {
        let slot = match key {
            "update_ms" => &mut self.update_ms,
            "net_download" => &mut self.net_download,
            "net_upload" => &mut self.net_upload,
            "proc_tree_auto_collapse" => &mut self.proc_tree_auto_collapse,
            _ => return false,
        };
        *slot = val;
        self.write_new = true;
        true
    }

    pub fn set_string(&mut self, key: &str, val: String) -> bool {
        let slot = match key {
            "color_theme" => &mut self.color_theme,
            "shown_boxes" => &mut self.shown_boxes,
            "graph_symbol" => &mut self.graph_symbol,
            "disable_presets" => &mut self.disable_presets,
            "presets" => &mut self.presets,
            "graph_symbol_cpu" => &mut self.graph_symbol_cpu,
            "graph_symbol_gpu" => &mut self.graph_symbol_gpu,
            "graph_symbol_mem" => &mut self.graph_symbol_mem,
            "graph_symbol_net" => &mut self.graph_symbol_net,
            "graph_symbol_proc" => &mut self.graph_symbol_proc,
            "proc_sorting" => &mut self.proc_sorting,
            "cpu_graph_upper" => &mut self.cpu_graph_upper,
            "cpu_graph_lower" => &mut self.cpu_graph_lower,
            "cpu_sensor" => &mut self.cpu_sensor,
            "selected_battery" => &mut self.selected_battery,
            "cpu_core_map" => &mut self.cpu_core_map,
            "temp_scale" => &mut self.temp_scale,
            "freq_mode" => &mut self.freq_mode,
            "clock_format" => &mut self.clock_format,
            "custom_cpu_name" => &mut self.custom_cpu_name,
            "disks_filter" => &mut self.disks_filter,
            "disks_order" => &mut self.disks_order,
            "io_graph_speeds" => &mut self.io_graph_speeds,
            "net_iface" => &mut self.net_iface,
            "base_10_bitrate" => &mut self.base_10_bitrate,
            "log_level" => &mut self.log_level,
            "show_gpu_info" => &mut self.show_gpu_info,
            "shown_gpus" => &mut self.shown_gpus,
            "custom_gpu_name0" => &mut self.custom_gpu_name[0],
            "custom_gpu_name1" => &mut self.custom_gpu_name[1],
            "custom_gpu_name2" => &mut self.custom_gpu_name[2],
            "custom_gpu_name3" => &mut self.custom_gpu_name[3],
            "custom_gpu_name4" => &mut self.custom_gpu_name[4],
            "custom_gpu_name5" => &mut self.custom_gpu_name[5],
            _ => return false,
        };
        *slot = val;
        self.write_new = true;
        true
    }

    pub fn validate_int(name: &str, value: &str) -> Result<i32, String> {
        let i_value: i32 = value.trim().parse().map_err(|_| "Invalid numerical value!".to_string())?;
        if name == "update_ms" && i_value < 100 {
            return Err("Config value update_ms set too low (<100).".into());
        }
        if name == "update_ms" && i_value > ONE_DAY_MILLIS {
            return Err(format!("Config value update_ms set too high (>{ONE_DAY_MILLIS})."));
        }
        if name == "proc_tree_auto_collapse" && i_value < 0 {
            return Err("Config value proc_tree_auto_collapse must be >= 0.".into());
        }
        if name == "proc_tree_auto_collapse" && i_value > 10000 {
            return Err("Config value proc_tree_auto_collapse set too high (>10000).".into());
        }
        Ok(i_value)
    }

    pub fn parse_presets(&mut self, presets: &str) -> Result<(), String> {
        let mut new_presets = vec![self.preset_list[0].clone()];
        for (idx, preset) in presets.split_whitespace().enumerate() {
            if idx >= 9 {
                return Err("Too many presets entered!".into());
            }
            let boxes: Vec<&str> = preset.split(',').filter(|s| !s.is_empty()).collect();
            if boxes.len() > 4 {
                return Err("Too many boxes entered for preset!".into());
            }
            for b in boxes {
                let vals: Vec<&str> = b.split(':').collect();
                if vals.len() != 3 {
                    return Err("Malformatted preset in config value presets!".into());
                }
                if !VALID_BOXES.contains(&vals[0]) {
                    return Err("Invalid box name in config value presets!".into());
                }
                if vals[1] != "0" && vals[1] != "1" {
                    return Err("Invalid position value in config value presets!".into());
                }
                if !VALID_GRAPH_SYMBOLS_DEF.contains(&vals[2]) {
                    return Err("Invalid graph name in config value presets!".into());
                }
            }
            new_presets.push(preset.to_string());
        }
        self.preset_list = new_presets;
        Ok(())
    }

    pub fn validate_string(
        &mut self,
        name: &str,
        value: &str,
        init_conf: bool,
        term_size: (i32, i32),
        gpu_count: usize,
        gpu_height_offsets: &[i32],
    ) -> Result<(), String> {
        if name == "log_level" && !LOG_LEVELS.contains(&value) {
            return Err(format!("Invalid log_level: {value}"));
        }
        if name == "graph_symbol" && !VALID_GRAPH_SYMBOLS.contains(&value) {
            return Err(format!("Invalid graph symbol identifier: {value}"));
        }
        if name.starts_with("graph_symbol_") && value != "default" && !VALID_GRAPH_SYMBOLS.contains(&value) {
            return Err(format!("Invalid graph symbol identifier for {name}: {value}"));
        }
        if name == "shown_boxes" && !init_conf {
            if value.trim().is_empty() {
                return Err("No boxes selected!".into());
            }
            let min_sz = crate::draw::get_min_size(value, gpu_count, gpu_height_offsets);
            if term_size.0 < min_sz.0 || term_size.1 < min_sz.1 {
                return Err("Terminal too small to display entered boxes!".into());
            }
            if !self.set_boxes(value, gpu_count) {
                return Err("Invalid box name(s) in shown_boxes!".into());
            }
            return Ok(());
        }
        if name == "show_gpu_info" && !SHOW_GPU_VALUES.contains(&value) {
            return Err(format!("Invalid value for show_gpu_info: {value}"));
        }
        if name == "presets" {
            self.parse_presets(value)?;
            return Ok(());
        }
        if name == "cpu_core_map" {
            for map in value.split_whitespace() {
                let parts: Vec<&str> = map.split(':').collect();
                if parts.len() != 2 || parts[0].parse::<u32>().is_err() || parts[1].parse::<u32>().is_err() {
                    return Err("Invalid formatting of cpu_core_map!".into());
                }
            }
        } else if name == "io_graph_speeds" {
            for map in value.split_whitespace() {
                let parts: Vec<&str> = map.split(':').collect();
                if parts.len() != 2 || parts[0].is_empty() || parts[1].parse::<u32>().is_err() {
                    return Err("Invalid formatting of io_graph_speeds!".into());
                }
            }
        }
        Ok(())
    }

    pub fn set_boxes(&mut self, boxes: &str, gpu_count: usize) -> bool {
        let new_boxes: Vec<String> = boxes.split_whitespace().map(|s| s.to_string()).collect();
        for b in &new_boxes {
            if !VALID_BOXES.contains(&b.as_str()) {
                return false;
            }
            if let Some(rest) = b.strip_prefix("gpu") {
                let Ok(idx) = rest.parse::<usize>() else { return false };
                if idx + 1 > gpu_count {
                    return false;
                }
            }
        }
        self.current_boxes = new_boxes;
        true
    }

    pub fn toggle_box(
        &mut self,
        box_name: &str,
        term_size: (i32, i32),
        gpu_count: usize,
        gpu_height_offsets: &[i32],
    ) -> bool {
        let old = self.current_boxes.clone();
        if let Some(pos) = self.current_boxes.iter().position(|b| b == box_name) {
            self.current_boxes.remove(pos);
        } else {
            self.current_boxes.push(box_name.to_string());
        }
        let new_str = self.current_boxes.join(" ");
        let min_sz = crate::draw::get_min_size(&new_str, gpu_count, gpu_height_offsets);
        if term_size.0 < min_sz.0 || term_size.1 < min_sz.1 {
            self.current_boxes = old;
            return false;
        }
        self.shown_boxes = new_str;
        self.write_new = true;
        true
    }

    pub fn apply_preset(
        &mut self,
        preset: &str,
        term_size: (i32, i32),
        gpu_count: usize,
        gpu_height_offsets: &[i32],
    ) -> bool {
        let mut boxes = Vec::new();
        for entry in preset.split(',').filter(|s| !s.is_empty()) {
            let vals: Vec<&str> = entry.split(':').collect();
            if vals.len() != 3 {
                return false;
            }
            boxes.push(vals[0]);
        }
        let boxes_str = boxes.join(" ");
        let min_sz = crate::draw::get_min_size(&boxes_str, gpu_count, gpu_height_offsets);
        if term_size.0 < min_sz.0 || term_size.1 < min_sz.1 {
            return false;
        }
        if !self.set_boxes(&boxes_str, gpu_count) {
            return false;
        }
        for entry in preset.split(',').filter(|s| !s.is_empty()) {
            let vals: Vec<&str> = entry.split(':').collect();
            match vals[0] {
                "cpu" => self.cpu_bottom = vals[1] != "0",
                "mem" => self.mem_below_net = vals[1] != "0",
                "proc" => self.proc_left = vals[1] != "0",
                _ => {}
            }
            if vals[0].starts_with("gpu") {
                self.graph_symbol_gpu = vals[2].to_string();
            } else {
                match vals[0] {
                    "cpu" => self.graph_symbol_cpu = vals[2].to_string(),
                    "mem" => self.graph_symbol_mem = vals[2].to_string(),
                    "net" => self.graph_symbol_net = vals[2].to_string(),
                    "proc" => self.graph_symbol_proc = vals[2].to_string(),
                    _ => {}
                }
            }
        }
        self.shown_boxes = boxes_str;
        self.write_new = true;
        true
    }

    pub fn load_file(&mut self, path: &Path) -> Vec<String> {
        let mut warnings = Vec::new();
        if !path.exists() {
            self.write_new = true;
            return warnings;
        }
        let Ok(content) = fs::read_to_string(path) else {
            return warnings;
        };

        let mut lines = content.lines();
        if let Some(first) = lines.next()
            && (!first.starts_with('#') || !first.contains(crate::cli::VERSION))
        {
            self.write_new = true;
        }

        for raw in content.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((raw_name, raw_val)) = line.split_once('=') else {
                continue;
            };
            let name = raw_name.trim();
            let Some(kind) = Self::value_kind(name) else {
                continue;
            };
            let val_trimmed = raw_val.trim();
            match kind {
                ValueKind::Bool => {
                    let token = val_trimmed.split_whitespace().next().unwrap_or("");
                    match token {
                        "true" | "True" => {
                            self.set_bool(name, true);
                        }
                        "false" | "False" => {
                            self.set_bool(name, false);
                        }
                        _ => warnings.push(format!("Got an invalid bool value for config name: {name}")),
                    }
                }
                ValueKind::Int => {
                    let token = val_trimmed.split_whitespace().next().unwrap_or("");
                    match Self::validate_int(name, token) {
                        Ok(v) => {
                            self.set_int(name, v);
                        }
                        Err(e) => warnings.push(e),
                    }
                }
                ValueKind::String => {
                    let val = if let Some(rest) = val_trimmed.strip_prefix('"') {
                        rest.split('"').next().unwrap_or("")
                    } else {
                        val_trimmed.split_whitespace().next().unwrap_or("")
                    };
                    // Map legacy "program"/"arguments" sort aliases cleanly
                    let normalized = if name == "proc_sorting" {
                        match val {
                            "program" => "name",
                            "arguments" => "command",
                            other => other,
                        }
                    } else {
                        val
                    };
                    if let Err(e) = self.validate_string(name, normalized, true, (1000, 1000), 6, &[]) {
                        warnings.push(e);
                    } else {
                        self.set_string(name, normalized.to_string());
                    }
                }
            }
        }
        self.write_new = !warnings.is_empty();
        warnings
    }

    pub fn serialize(&self) -> String {
        let mut out = String::with_capacity(8192);
        out.push_str(&format!("#? Config file for etop (ErisTop) v.{}\n", crate::cli::VERSION));
        for &(name, desc) in DESCRIPTIONS {
            out.push('\n');
            if !desc.is_empty() {
                out.push_str(desc);
                out.push('\n');
            }
            out.push_str(name);
            out.push_str(" = ");
            match Self::value_kind(name) {
                Some(ValueKind::String) => {
                    out.push('"');
                    out.push_str(&self.get_as_string(name));
                    out.push('"');
                }
                Some(ValueKind::Int) => {
                    out.push_str(&self.get_as_string(name));
                }
                Some(ValueKind::Bool) => {
                    out.push_str(if self.get_bool(name).unwrap_or(false) { "true" } else { "false" });
                }
                None => {}
            }
            out.push('\n');
        }
        out
    }

    pub fn save_file(&self) {
        if !self.write_new {
            return;
        }
        let Some(path) = self.conf_file.as_ref() else { return };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, self.serialize());
    }
}
