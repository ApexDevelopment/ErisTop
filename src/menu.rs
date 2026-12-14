use std::path::Path;

use rustc_hash::FxHashMap;

use crate::config::{
    BASE_10_BITRATE_VALUES, Config, DISABLE_PRESET_OPTIONS, FREQ_MODES, PROC_SORT_OPTIONS, SHOW_GPU_VALUES,
    TEMP_SCALES, VALID_GRAPH_SYMBOLS, VALID_GRAPH_SYMBOLS_DEF, ValueKind,
};
use crate::data::{CpuInfo, GpuCollection, ProcState};
use crate::draw::{BANNER_SRC, Drawer, create_box};
use crate::input::{MouseLoc, TextEdit};
use crate::log::{self, LOG_LEVELS};
use crate::platform;
use crate::term::{
    capitalize, char_count, fx, mv_d, mv_l, mv_r, mv_to, mv_u, push_cjust, push_ljust, push_repeat, push_rjust,
    symbols, term_seq, uresize,
};
use crate::theme::{self, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    SizeError = 0,
    SignalChoose = 1,
    SignalSend = 2,
    SignalReturn = 3,
    Options = 4,
    Help = 5,
    Renice = 6,
    Main = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    None,
    RedrawOverlay,
    RedrawAll,
    RecollectAndRedraw,
    ThemeChanged,
    MouseToggled(bool),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MsgBoxType {
    Ok,
    YesNo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MsgRet {
    Invalid,
    OkYes,
    NoEsc,
    Select,
}

#[derive(Debug, Default)]
struct MsgBox {
    box_contents: String,
    button_left: String,
    button_right: String,
    width: i32,
    height: i32,
    boxtype: Option<MsgBoxType>,
    selected: i32,
    x: i32,
    y: i32,
}

impl MsgBox {
    fn new(
        width: i32,
        boxtype: MsgBoxType,
        content: &[String],
        title: &str,
        term_size: (i32, i32),
        cfg: &Config,
        theme: &Theme,
    ) -> Self {
        let sharp = cfg.tty_mode || !cfg.rounded_corners;
        let lu = if sharp { symbols::LEFT_UP } else { symbols::ROUND_LEFT_UP };
        let ru = if sharp { symbols::RIGHT_UP } else { symbols::ROUND_RIGHT_UP };
        let ld = if sharp { symbols::LEFT_DOWN } else { symbols::ROUND_LEFT_DOWN };
        let rd = if sharp { symbols::RIGHT_DOWN } else { symbols::ROUND_RIGHT_DOWN };

        let height = content.len() as i32 + 7;
        let x = (term_size.0 / 2 - width / 2).max(1);
        let y = (term_size.1 / 2 - height / 2).max(1);

        let mut bl = String::with_capacity(64);
        bl.push_str(lu);
        push_repeat(&mut bl, symbols::H_LINE, 6);
        mv_l(&mut bl, 7);
        mv_d(&mut bl, 2);
        bl.push_str(ld);
        push_repeat(&mut bl, symbols::H_LINE, 6);
        mv_l(&mut bl, 7);
        mv_u(&mut bl, 1);
        bl.push_str(symbols::V_LINE);

        let mut br = String::with_capacity(64);
        br.push_str(symbols::V_LINE);
        mv_l(&mut br, 7);
        mv_u(&mut br, 1);
        push_repeat(&mut br, symbols::H_LINE, 6);
        br.push_str(ru);
        mv_l(&mut br, 7);
        mv_d(&mut br, 2);
        push_repeat(&mut br, symbols::H_LINE, 6);
        br.push_str(rd);
        mv_u(&mut br, 2);

        let mut bc = String::with_capacity(512);
        create_box(&mut bc, x, y, width, height, &theme.colors.hi_fg, true, title, "", 0, cfg, theme);
        mv_d(&mut bc, 1);
        for line in content {
            let vis = fx::uncolored_width(line) as i32;
            bc.push_str(term_seq::SAVE_CURSOR);
            mv_r(&mut bc, ((width / 2) - (vis / 2) - 1).max(0));
            bc.push_str(line);
            bc.push_str(term_seq::RESTORE_CURSOR);
            mv_d(&mut bc, 1);
        }

        Self {
            box_contents: bc,
            button_left: bl,
            button_right: br,
            width,
            height,
            boxtype: Some(boxtype),
            selected: 0,
            x,
            y,
        }
    }

    fn render(&self, theme: &Theme, mouse_map: &mut FxHashMap<String, MouseLoc>) -> String {
        let Some(bt) = self.boxtype else { return String::new() };
        let pos = self.width / 2 - if bt == MsgBoxType::Ok { 6 } else { 14 };
        let mut out = self.box_contents.clone();
        let c1 = if self.selected == 0 { &theme.colors.hi_fg } else { &theme.colors.div_line };
        mv_d(&mut out, 1);
        mv_r(&mut out, pos);
        out.push_str(fx::B);
        out.push_str(c1);
        out.push_str(&self.button_left);
        if self.selected == 0 {
            out.push_str(&theme.colors.title);
        } else {
            out.push_str(&theme.colors.main_fg);
            out.push_str(fx::UB);
        }
        out.push_str(if bt == MsgBoxType::Ok { "    Ok    " } else { "    Yes    " });
        out.push_str(c1);
        out.push_str(&self.button_right);

        mouse_map.insert(
            "button1".into(),
            MouseLoc {
                line: self.y + self.height - 4,
                col: self.x + pos + 1,
                height: 3,
                width: if bt == MsgBoxType::Ok { 12 } else { 13 },
            },
        );

        if bt == MsgBoxType::YesNo {
            let c2 = if self.selected == 1 { &theme.colors.hi_fg } else { &theme.colors.div_line };
            mv_r(&mut out, 2);
            out.push_str(c2);
            out.push_str(&self.button_left);
            if self.selected == 1 {
                out.push_str(&theme.colors.title);
            } else {
                out.push_str(&theme.colors.main_fg);
                out.push_str(fx::UB);
            }
            out.push_str("    No    ");
            out.push_str(c2);
            out.push_str(&self.button_right);
            mouse_map.insert(
                "button2".into(),
                MouseLoc { line: self.y + self.height - 4, col: self.x + pos + 16, height: 3, width: 12 },
            );
        }
        out.push_str(&theme.colors.reset);
        out
    }

    fn handle_input(&mut self, key: &str) -> MsgRet {
        let Some(bt) = self.boxtype else { return MsgRet::Invalid };
        if key.is_empty() {
            return MsgRet::Invalid;
        }
        if matches!(key, "escape" | "backspace" | "q" | "button2") {
            return MsgRet::NoEsc;
        }
        if key == "button1" || (bt == MsgBoxType::Ok && key.eq_ignore_ascii_case("o")) {
            return MsgRet::OkYes;
        }
        if matches!(key, "enter" | "space") {
            return if self.selected == 0 { MsgRet::OkYes } else { MsgRet::NoEsc };
        }
        if bt == MsgBoxType::Ok {
            return MsgRet::Invalid;
        }
        if key.eq_ignore_ascii_case("y") {
            return MsgRet::OkYes;
        }
        if key.eq_ignore_ascii_case("n") {
            return MsgRet::NoEsc;
        }
        if matches!(key, "right" | "tab") {
            self.selected = (self.selected + 1) % 2;
            return MsgRet::Select;
        }
        if matches!(key, "left" | "shift_tab") {
            self.selected = if self.selected == 0 { 1 } else { 0 };
            return MsgRet::Select;
        }
        MsgRet::Invalid
    }
}

// ---------------------------------------------------------------------------
// Signal names table (matching target OS)
// ---------------------------------------------------------------------------
pub fn signal_names() -> &'static [&'static str; 32] {
    #[cfg(target_os = "linux")]
    {
        &[
            "0",
            "SIGHUP",
            "SIGINT",
            "SIGQUIT",
            "SIGILL",
            "SIGTRAP",
            "SIGABRT",
            "SIGBUS",
            "SIGFPE",
            "SIGKILL",
            "SIGUSR1",
            "SIGSEGV",
            "SIGUSR2",
            "SIGPIPE",
            "SIGALRM",
            "SIGTERM",
            "SIGSTKFLT",
            "SIGCHLD",
            "SIGCONT",
            "SIGSTOP",
            "SIGTSTP",
            "SIGTTIN",
            "SIGTTOU",
            "SIGURG",
            "SIGXCPU",
            "SIGXFSZ",
            "SIGVTALRM",
            "SIGPROF",
            "SIGWINCH",
            "SIGIO",
            "SIGPWR",
            "SIGSYS",
        ]
    }
    #[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
    {
        &[
            "0",
            "SIGHUP",
            "SIGINT",
            "SIGQUIT",
            "SIGILL",
            "SIGTRAP",
            "SIGABRT",
            "SIGEMT",
            "SIGFPE",
            "SIGKILL",
            "SIGBUS",
            "SIGSEGV",
            "SIGSYS",
            "SIGPIPE",
            "SIGALRM",
            "SIGTERM",
            "SIGURG",
            "SIGSTOP",
            "SIGTSTP",
            "SIGCONT",
            "SIGCHLD",
            "SIGTTIN",
            "SIGTTOU",
            "SIGIO",
            "SIGXCPU",
            "SIGXFSZ",
            "SIGVTALRM",
            "SIGPROF",
            "SIGWINCH",
            "SIGINFO",
            "SIGUSR1",
            "SIGUSR2",
        ]
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    )))]
    {
        &[
            "0", "SIGHUP", "SIGINT", "SIGQUIT", "SIGILL", "SIGTRAP", "SIGABRT", "7", "SIGFPE", "SIGKILL", "10",
            "SIGSEGV", "12", "SIGPIPE", "SIGALRM", "SIGTERM", "16", "17", "18", "19", "20", "21", "22", "23", "24",
            "25", "26", "27", "28", "29", "30", "31",
        ]
    }
}

const MENU_NORMAL: [[&str; 3]; 3] = [
    ["┌─┐┌─┐┌┬┐┬┌─┐┌┐┌┌─┐", "│ │├─┘ │ ││ ││││└─┐", "└─┘┴   ┴ ┴└─┘┘└┘└─┘"],
    ["┬ ┬┌─┐┬  ┌─┐", "├─┤├┤ │  ├─┘", "┴ ┴└─┘┴─┘┴  "],
    ["┌─┐ ┬ ┬ ┬┌┬┐", "│─┼┐│ │ │ │ ", "└─┘└└─┘ ┴ ┴ "],
];

const MENU_SELECTED: [[&str; 3]; 3] = [
    ["╔═╗╔═╗╔╦╗╦╔═╗╔╗╔╔═╗", "║ ║╠═╝ ║ ║║ ║║║║╚═╗", "╚═╝╩   ╩ ╩╚═╝╝╚╝╚═╝"],
    ["╦ ╦╔═╗╦  ╔═╗", "╠═╣╠╣ ║  ╠═╝", "╩ ╩╚═╝╩═╝╩  "],
    ["╔═╗ ╦ ╦ ╦╔╦╗ ", "║═╬╗║ ║ ║ ║  ", "╚═╝╚╚═╝ ╩ ╩  "],
];

const MENU_WIDTH: [i32; 3] = [19, 12, 12];

const HELP_TEXT: &[(&str, &str)] = &[
    ("Mouse 1", "Clicks buttons and selects in process list."),
    ("Mouse scroll", "Scrolls any scrollable list/text under cursor."),
    ("Esc, m", "Toggles main menu."),
    ("p", "Cycle view presets forwards."),
    ("shift + p", "Cycle view presets backwards."),
    ("1", "Toggle CPU box."),
    ("2", "Toggle MEM box."),
    ("3", "Toggle NET box."),
    ("4", "Toggle PROC box."),
    ("5-0", "Toggle GPU boxes (gpu0-gpu5)."),
    ("d", "Toggle disks view in MEM box."),
    ("F2, o", "Shows options."),
    ("F1, ?, h", "Shows this window."),
    ("ctrl + z", "Sleep program and put in background."),
    ("ctrl + r", "Reloads config file from disk."),
    ("q, ctrl + c", "Quits program."),
    ("+, -", "Add/Subtract 100ms to/from update timer."),
    ("Up, Down", "Select in process list."),
    ("Enter", "Show detailed information for selected process."),
    ("Spacebar", "Expand/collapse the selected process in tree view."),
    ("C", "Expand/collapse the selected process' children."),
    ("Pg Up, Pg Down", "Jump 1 page in process list."),
    ("Home, End", "Jump to first or last page in process list."),
    ("Left, Right", "Select previous/next sorting column."),
    ("b, n", "Select previous/next network device."),
    ("i", "Toggle disks io mode with big graphs."),
    ("z", "Toggle totals reset for current network device."),
    ("a", "Toggle auto scaling for the network graphs."),
    ("y", "Toggle synced scaling mode for network graphs."),
    ("f, /", "To enter a process filter. Start with ! for regex."),
    ("F", "Follow selected process."),
    ("u", "Pause process list."),
    ("delete", "Clear any entered filter."),
    ("c", "Toggle per-core cpu usage of processes."),
    ("r", "Reverse sorting order in processes box."),
    ("e", "Toggle processes tree view."),
    ("E", "Collapse/expand all processes in tree view."),
    ("%", "Toggles memory display mode in processes box."),
    ("Selected +, -", "Expand/collapse the selected process in tree view."),
    ("Selected t", "Terminate selected process with SIGTERM - 15."),
    ("Selected k", "Kill selected process with SIGKILL - 9."),
    ("Selected s", "Select or enter signal to send to process."),
    ("Selected N", "Select new nice value for selected process."),
    ("", " "),
    ("", "ErisTop (etop) — Rust rewrite of btop++:"),
    ("", "https://github.com/Eriskii/ErisTop"),
];

type OptionCategory = (&'static str, &'static [(&'static str, &'static [&'static str])]);

const OPTION_CATEGORIES: &[OptionCategory] = &[
    (
        "general",
        &[
            (
                "color_theme",
                &[
                    "Set color theme.",
                    "",
                    "Choose from all bundled themes or",
                    ".theme files in ~/.config/etop/themes",
                    "and ~/.config/btop/themes.",
                    "",
                    "\"Default\" for builtin default theme.",
                    "\"TTY\" for builtin 16-color theme.",
                ],
            ),
            (
                "theme_background",
                &[
                    "If the theme set background should be shown.",
                    "",
                    "Set to False if you want terminal background",
                    "transparency.",
                ],
            ),
            (
                "truecolor",
                &[
                    "Sets if 24-bit truecolor should be used.",
                    "",
                    "Will convert 24-bit colors to 256 color",
                    "(6x6x6 color cube) if False.",
                ],
            ),
            (
                "force_tty",
                &[
                    "TTY mode.",
                    "",
                    "Set to true to force tty mode regardless",
                    "if a real tty has been detected or not.",
                    "",
                    "Forces 16-color mode and TTY theme.",
                ],
            ),
            (
                "vim_keys",
                &[
                    "Enable vim keys.",
                    "Set to True to enable \"h,j,k,l,g,G\" keys",
                    "for directional control in lists.",
                    "",
                    "Conflicting keys h (help) and k (kill)",
                    "are accessible while holding shift.",
                ],
            ),
            ("disable_mouse", &["Disable all mouse events."]),
            (
                "disable_presets",
                &[
                    "Disable the presets.",
                    "",
                    "\"Off\" All presets are enabled.",
                    "\"Default\" Default preset disabled.",
                    "\"Custom\" Custom presets disabled.",
                    "\"All\" All presets disabled.",
                ],
            ),
            (
                "presets",
                &[
                    "Define presets for the layout of the boxes.",
                    "",
                    "Preset 0 is always all boxes shown.",
                    "Max 9 presets.",
                    "Format: \"box_name:P:G,box_name:P:G\"",
                ],
            ),
            (
                "shown_boxes",
                &[
                    "Manually set which boxes to show.",
                    "",
                    "Available values: \"cpu mem net proc\"",
                    "and \"gpu0\" through \"gpu5\".",
                    "Separate values with whitespace.",
                ],
            ),
            (
                "update_ms",
                &["Update time in milliseconds.", "", "Min value: 100 ms", "Max value: 86400000 ms = 24 hours."],
            ),
            (
                "rounded_corners",
                &["Rounded corners on boxes.", "", "True or False.", "Always False if TTY mode is ON."],
            ),
            (
                "terminal_sync",
                &[
                    "Output synchronization.",
                    "",
                    "Use terminal synchronized output sequences",
                    "to reduce flickering on supported terminals.",
                ],
            ),
            ("graph_symbol", &["Default symbols to use for graph creation.", "", "\"braille\", \"block\" or \"tty\"."]),
            (
                "clock_format",
                &[
                    "Draw a clock at top of screen.",
                    "(Only visible if cpu box is enabled!)",
                    "",
                    "Formatting according to strftime.",
                    "Special: /host, /user, /uptime",
                ],
            ),
            ("base_10_sizes", &["Use base 10 for bits and bytes sizes.", "", "Uses KB = 1000 instead of KiB = 1024."]),
            ("background_update", &["Update main ui when menus are showing.", "", "Set false if menus flicker."]),
            ("show_battery", &["Show battery stats.", "(Only visible if cpu box is enabled!)"]),
            ("selected_battery", &["Select battery.", "", "\"Auto\" for auto detection."]),
            ("show_battery_watts", &["Show battery power.", "", "Show charge/discharge power in watts."]),
            (
                "log_level",
                &["Set loglevel for etop.log.", "", "\"DISABLED\", \"ERROR\", \"WARNING\",", "\"INFO\" and \"DEBUG\"."],
            ),
            (
                "save_config_on_exit",
                &["Save config on exit.", "", "Automatically save current settings to", "config file on exit."],
            ),
        ],
    ),
    (
        "cpu",
        &[
            ("cpu_bottom", &["Cpu box location.", "", "Show cpu box at bottom of screen instead", "of top."]),
            ("graph_symbol_cpu", &["Graph symbol for cpu box.", "", "\"default\", \"braille\", \"block\" or \"tty\"."]),
            ("cpu_graph_upper", &["Cpu upper graph.", "", "Sets CPU/GPU stat in upper half of graph."]),
            ("cpu_graph_lower", &["Cpu lower graph.", "", "Sets CPU/GPU stat in lower half of graph."]),
            ("cpu_invert_lower", &["Toggles orientation of lower CPU graph."]),
            ("cpu_single_graph", &["Completely disable the lower CPU graph."]),
            ("show_gpu_info", &["Show gpu info in cpu box.", "", "\"Auto\", \"On\" or \"Off\"."]),
            ("check_temp", &["Enable cpu temperature reporting."]),
            ("cpu_sensor", &["Cpu temperature sensor.", "", "\"Auto\" for auto detection."]),
            ("show_coretemp", &["Show temperatures for individual cpu cores."]),
            (
                "cpu_core_map",
                &["Custom mapping between core and coretemp.", "", "Format: \"X:Y\" separated by spaces."],
            ),
            ("temp_scale", &["Which temperature scale to use.", "", "celsius, fahrenheit, kelvin or rankine."]),
            ("show_cpu_freq", &["Show CPU frequency."]),
            #[cfg(target_os = "linux")]
            ("freq_mode", &["How CPU frequency is calculated.", "", "first, range, lowest, highest or average."]),
            ("custom_cpu_name", &["Custom cpu model name.", "", "Empty string to disable."]),
            ("show_uptime", &["Shows the system uptime in the CPU box."]),
            ("show_cpu_watts", &["Shows CPU package power consumption in watts."]),
        ],
    ),
    (
        "gpu",
        &[
            ("nvml_measure_pcie_speeds", &["Measure PCIe throughput on NVIDIA cards."]),
            ("rsmi_measure_pcie_speeds", &["Measure PCIe throughput on AMD cards."]),
            ("graph_symbol_gpu", &["Graph symbol for gpu box.", "", "\"default\", \"braille\", \"block\" or \"tty\"."]),
            ("gpu_mirror_graph", &["Horizontally mirror the GPU graph."]),
            ("shown_gpus", &["GPU vendors to show.", "", "\"nvidia\", \"amd\", \"intel\", \"apple\"."]),
            ("custom_gpu_name0", &["Custom gpu0 model name."]),
            ("custom_gpu_name1", &["Custom gpu1 model name."]),
            ("custom_gpu_name2", &["Custom gpu2 model name."]),
            ("custom_gpu_name3", &["Custom gpu3 model name."]),
            ("custom_gpu_name4", &["Custom gpu4 model name."]),
            ("custom_gpu_name5", &["Custom gpu5 model name."]),
        ],
    ),
    (
        "mem",
        &[
            ("mem_below_net", &["Show mem box below net box instead of above."]),
            ("graph_symbol_mem", &["Graph symbol for mem box."]),
            ("mem_graphs", &["Show graphs instead of meters for memory."]),
            ("show_disks", &["Split memory box to also show disks."]),
            ("show_io_stat", &["Show small IO activity graphs for disks."]),
            ("io_mode", &["Toggles big read/write IO graphs for disks."]),
            ("io_graph_combined", &["Combine read and write IO graphs."]),
            ("io_graph_speeds", &["Top speeds for IO graphs in MiB/s.", "", "Format: \"mountpoint:speed\"."]),
            ("show_swap", &["Show swap memory in memory box."]),
            ("swap_disk", &["Show swap as a disk entry."]),
            ("only_physical", &["Filter out non-physical disks."]),
            ("use_fstab", &["(Linux) Read disks list from /etc/fstab."]),
            ("zfs_hide_datasets", &["Hide ZFS datasets and show pools only."]),
            ("disk_free_priv", &["Show disk space available to root."]),
            ("disks_filter", &["Optional mountpoint filter.", "", "Prepend exclude= to exclude listed mounts."]),
            ("disks_order", &["Optional custom display order for disks.", "", "Use \"swap\" to position swap."]),
            ("zfs_arc_cached", &["Count ZFS ARC as cached/available memory."]),
        ],
    ),
    (
        "net",
        &[
            ("graph_symbol_net", &["Graph symbol for net box."]),
            ("swap_upload_download", &["Swap upload and download graph positions."]),
            ("net_download", &["Fixed download graph scale in Mebibits."]),
            ("net_upload", &["Fixed upload graph scale in Mebibits."]),
            ("net_auto", &["Enable auto-rescaling for network graphs."]),
            ("net_sync", &["Sync download and upload auto-scaling."]),
            ("net_iface", &["Manually set starting network interface."]),
            ("base_10_bitrate", &["Base 10 bitrate (True, False, Auto)."]),
        ],
    ),
    (
        "proc",
        &[
            ("proc_left", &["Show proc box on left side of screen."]),
            ("graph_symbol_proc", &["Graph symbol for proc box."]),
            ("proc_sorting", &["Processes sorting column."]),
            ("proc_reversed", &["Reverse processes sorting order."]),
            ("proc_tree", &["Show processes as a tree."]),
            ("proc_aggregate", &["Aggregate child resources in parent."]),
            ("proc_tree_auto_collapse", &["Auto-collapse parents with >= N children.", "", "0 to disable."]),
            ("proc_colors", &["Enable colors in process view."]),
            ("proc_gradient", &["Enable darkening fade gradient in process list."]),
            ("proc_per_core", &["Process CPU% relative to single core vs total."]),
            ("proc_mem_bytes", &["Show process memory as bytes vs percent."]),
            ("keep_dead_proc_usage", &["Preserve CPU/Mem of dead procs when paused."]),
            ("proc_cpu_graphs", &["Show mini CPU sparkline per process."]),
            ("proc_filter_kernel", &["(Linux) Filter kernel threads."]),
            ("proc_follow_detailed", &["Follow selected process in detailed view."]),
        ],
    ),
];

#[derive(Debug, Default)]
pub struct MenuState {
    pub active: bool,
    pub current: Option<MenuKind>,
    pub overlay: String,
    pub mouse_mappings: FxHashMap<String, MouseLoc>,
    pub redraw: bool,

    // Shared menu state
    bg: String,
    msg_box: MsgBox,
    signal_to_send: i32,
    signal_err: i32,
    target_pid: i32,
    target_name: String,

    // Main menu
    main_selected: i32,
    // Help menu
    help_page: usize,
    help_pages: usize,
    // Signal choose
    sig_selected: i32,
    // Renice
    renice_val: i32,
    renice_edit: String,
    // Options menu
    opt_cat: usize,
    opt_page: usize,
    opt_sel: usize,
    opt_editing: bool,
    opt_editor: TextEdit,
    opt_warning: String,
    opt_x: i32,
    opt_y: i32,
    opt_h: i32,
}

impl MenuState {
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        kind: MenuKind,
        signal: i32,
        term_size: (i32, i32),
        cfg: &mut Config,
        theme: &mut Theme,
        drawer: &mut Drawer,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        procs: &ProcState,
    ) -> MenuAction {
        self.signal_to_send = signal;
        let need_big = matches!(kind, MenuKind::Main | MenuKind::Options | MenuKind::Help | MenuKind::SignalChoose);
        let chosen = if (need_big && (term_size.0 < 80 || term_size.1 < 24)) || term_size.0 < 50 || term_size.1 < 20 {
            MenuKind::SizeError
        } else {
            kind
        };

        self.active = true;
        self.current = Some(chosen);
        self.redraw = true;
        self.bg.clear();
        self.mouse_mappings.clear();

        if matches!(chosen, MenuKind::SignalChoose | MenuKind::SignalSend | MenuKind::Renice) {
            let pid = if cfg.show_detailed && cfg.selected_pid == 0 { cfg.detailed_pid } else { cfg.selected_pid };
            self.target_pid = pid;
            self.target_name = if pid == cfg.detailed_pid && cfg.show_detailed {
                procs.detailed.entry.name.clone()
            } else {
                cfg.selected_name.clone()
            };
            self.sig_selected = -1;
            self.renice_val = 0;
            self.renice_edit.clear();
        }
        if chosen == MenuKind::Main {
            self.main_selected = 0;
        } else if chosen == MenuKind::Help {
            self.help_page = 0;
        } else if chosen == MenuKind::Options {
            self.opt_cat = 0;
            self.opt_page = 0;
            self.opt_sel = 0;
            self.opt_editing = false;
            self.opt_warning.clear();
            theme.update_themes();
        }

        self.process("", term_size, cfg, theme, drawer, cpu, gpus, procs)
    }

    pub fn close(&mut self) {
        self.active = false;
        self.current = None;
        self.overlay.clear();
        self.bg.clear();
        self.mouse_mappings.clear();
        self.opt_editing = false;
        self.opt_warning.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        key: &str,
        term_size: (i32, i32),
        cfg: &mut Config,
        theme: &mut Theme,
        drawer: &mut Drawer,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        procs: &ProcState,
    ) -> MenuAction {
        let Some(kind) = self.current else {
            self.close();
            return MenuAction::RedrawAll;
        };

        match kind {
            MenuKind::Main => self.handle_main(key, term_size, cfg, theme, drawer, cpu, gpus, procs),
            MenuKind::Help => self.handle_help(key, term_size, cfg, theme, drawer),
            MenuKind::Options => self.handle_options(key, term_size, cfg, theme, drawer, cpu, gpus),
            MenuKind::SizeError => self.handle_size_error(key, term_size, cfg, theme),
            MenuKind::SignalSend => self.handle_signal_send(key, term_size, cfg, theme),
            MenuKind::SignalReturn => self.handle_signal_return(key, term_size, cfg, theme),
            MenuKind::SignalChoose => self.handle_signal_choose(key, term_size, cfg, theme),
            MenuKind::Renice => self.handle_renice(key, term_size, cfg, theme),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_main(
        &mut self,
        key: &str,
        term_size: (i32, i32),
        cfg: &mut Config,
        theme: &mut Theme,
        drawer: &mut Drawer,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        procs: &ProcState,
    ) -> MenuAction {
        let mut changed = self.redraw;
        let y = (term_size.1 / 2 - 10).max(1);

        if self.redraw {
            self.bg = drawer.banner_gen(y, 0, true, term_size.0, cfg, theme);
        } else if matches!(key, "escape" | "q" | "m" | "mouse_click") {
            self.close();
            return MenuAction::RedrawAll;
        } else if let Some(rest) = key.strip_prefix("button_")
            && let Ok(idx) = rest.parse::<i32>()
        {
            if idx == self.main_selected {
                return self.activate_main_item(term_size, cfg, theme, drawer, cpu, gpus, procs);
            }
            self.main_selected = idx;
            changed = true;
        } else if matches!(key, "enter" | "space") {
            return self.activate_main_item(term_size, cfg, theme, drawer, cpu, gpus, procs);
        } else if matches!(key, "down" | "tab" | "mouse_scroll_down" | "j") {
            self.main_selected = (self.main_selected + 1) % 3;
            changed = true;
        } else if matches!(key, "up" | "shift_tab" | "mouse_scroll_up" | "k") {
            self.main_selected = if self.main_selected <= 0 { 2 } else { self.main_selected - 1 };
            changed = true;
        }

        if changed {
            let sel_colors = [
                theme::hex_to_color(BANNER_SRC[0].0, cfg.lowcolor, false),
                theme::hex_to_color(BANNER_SRC[2].0, cfg.lowcolor, false),
                theme::hex_to_color(BANNER_SRC[4].0, cfg.lowcolor, false),
            ];
            let norm_colors = [
                theme::hex_to_color("#CC", cfg.lowcolor, false),
                theme::hex_to_color("#AA", cfg.lowcolor, false),
                theme::hex_to_color("#80", cfg.lowcolor, false),
            ];

            self.overlay.clear();
            self.overlay.push_str(&self.bg);
            self.overlay.push_str(&theme.colors.reset);
            self.overlay.push_str(fx::B);
            let mut cy = y + 7;
            for i in 0..3usize {
                let is_sel = i as i32 == self.main_selected;
                if cfg.tty_mode {
                    self.overlay.push_str(if is_sel { &theme.colors.hi_fg } else { &theme.colors.main_fg });
                }
                let art = if !cfg.tty_mode && is_sel { &MENU_SELECTED[i] } else { &MENU_NORMAL[i] };
                let cols = if is_sel { &sel_colors } else { &norm_colors };
                let bx = (term_size.0 / 2 - MENU_WIDTH[i] / 2).max(1);
                if self.redraw {
                    self.mouse_mappings
                        .insert(format!("button_{i}"), MouseLoc { line: cy, col: bx, height: 3, width: MENU_WIDTH[i] });
                }
                for (ic, line) in art.iter().enumerate() {
                    mv_to(&mut self.overlay, cy, bx);
                    if !cfg.tty_mode {
                        self.overlay.push_str(&cols[ic]);
                    }
                    self.overlay.push_str(line);
                    cy += 1;
                }
            }
            self.overlay.push_str(&theme.colors.reset);
            let was_redraw = self.redraw;
            self.redraw = false;
            return if was_redraw { MenuAction::RedrawAll } else { MenuAction::RedrawOverlay };
        }
        MenuAction::None
    }

    #[allow(clippy::too_many_arguments)]
    fn activate_main_item(
        &mut self,
        term_size: (i32, i32),
        cfg: &mut Config,
        theme: &mut Theme,
        drawer: &mut Drawer,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
        procs: &ProcState,
    ) -> MenuAction {
        match self.main_selected {
            0 => self.show(MenuKind::Options, -1, term_size, cfg, theme, drawer, cpu, gpus, procs),
            1 => self.show(MenuKind::Help, -1, term_size, cfg, theme, drawer, cpu, gpus, procs),
            _ => MenuAction::Quit,
        }
    }

    fn handle_help(
        &mut self,
        key: &str,
        term_size: (i32, i32),
        cfg: &Config,
        theme: &Theme,
        drawer: &mut Drawer,
    ) -> MenuAction {
        let mut changed = self.redraw;
        let height = (term_size.1 - 6).min(HELP_TEXT.len() as i32 + 3).max(6);
        let y = (term_size.1 / 2 - 4 - (HELP_TEXT.len() as i32 / 2)).max(1);
        let x = (term_size.0 / 2 - 39).max(1);
        let per_page = (height - 3).max(1) as usize;
        self.help_pages = HELP_TEXT.len().div_ceil(per_page);

        if self.redraw {
            self.bg = drawer.banner_gen(y, 0, true, term_size.0, cfg, theme);
            create_box(&mut self.bg, x, y + 6, 78, height, &theme.colors.hi_fg, true, "help", "", 0, cfg, theme);
        } else if matches!(key, "escape" | "q" | "h" | "H" | "backspace" | "space" | "enter" | "mouse_click") {
            self.close();
            return MenuAction::RedrawAll;
        } else if self.help_pages > 1 && matches!(key, "down" | "j" | "page_down" | "tab" | "mouse_scroll_down") {
            self.help_page = (self.help_page + 1) % self.help_pages;
            changed = true;
        } else if self.help_pages > 1 && matches!(key, "up" | "k" | "page_up" | "shift_tab" | "mouse_scroll_up") {
            self.help_page = if self.help_page == 0 { self.help_pages - 1 } else { self.help_page - 1 };
            changed = true;
        }

        if changed {
            self.overlay.clear();
            self.overlay.push_str(&self.bg);
            if self.help_pages > 1 {
                mv_to(&mut self.overlay, y + height + 5, x + 2);
                self.overlay.push_str(&theme.colors.hi_fg);
                self.overlay.push_str(symbols::TITLE_LEFT_DOWN);
                self.overlay.push_str(fx::B);
                self.overlay.push_str(symbols::UP);
                self.overlay.push_str(&theme.colors.title);
                self.overlay.push_str(&format!(" page {}/{} ", self.help_page + 1, self.help_pages));
                self.overlay.push_str(&theme.colors.hi_fg);
                self.overlay.push_str(symbols::DOWN);
                self.overlay.push_str(fx::UB);
                self.overlay.push_str(symbols::TITLE_RIGHT_DOWN);
            }
            let mut cy = y + 7;
            mv_to(&mut self.overlay, cy, x + 1);
            cy += 1;
            self.overlay.push_str(&theme.colors.title);
            self.overlay.push_str(fx::B);
            push_cjust(&mut self.overlay, "Key:", 20, false);
            self.overlay.push_str("Description:");
            let start = self.help_page * per_page;
            for (k, desc) in HELP_TEXT.iter().skip(start).take(per_page) {
                mv_to(&mut self.overlay, cy, x + 1);
                cy += 1;
                self.overlay.push_str(&theme.colors.hi_fg);
                self.overlay.push_str(fx::B);
                push_cjust(&mut self.overlay, k, 20, false);
                self.overlay.push_str(&theme.colors.main_fg);
                self.overlay.push_str(fx::UB);
                self.overlay.push_str(desc);
            }
            self.overlay.push_str(&theme.colors.reset);
            let was_redraw = self.redraw;
            self.redraw = false;
            return if was_redraw { MenuAction::RedrawAll } else { MenuAction::RedrawOverlay };
        }
        MenuAction::None
    }

    fn handle_size_error(&mut self, key: &str, term_size: (i32, i32), cfg: &Config, theme: &Theme) -> MenuAction {
        if self.redraw {
            let content = vec![
                format!("{}{}Error:{}{}", fx::B, theme.used[100], theme.colors.main_fg, fx::UB),
                format!("Terminal size too small to{}", theme.colors.reset),
                format!("display menu or box!{}", theme.colors.reset),
            ];
            self.msg_box = MsgBox::new(45, MsgBoxType::Ok, &content, "error", term_size, cfg, theme);
            self.overlay = self.msg_box.render(theme, &mut self.mouse_mappings);
            self.redraw = false;
            return MenuAction::RedrawAll;
        }
        match self.msg_box.handle_input(key) {
            MsgRet::OkYes | MsgRet::NoEsc => {
                self.close();
                MenuAction::RedrawAll
            }
            _ => MenuAction::None,
        }
    }

    fn handle_signal_send(&mut self, key: &str, term_size: (i32, i32), cfg: &Config, theme: &Theme) -> MenuAction {
        let sigs = signal_names();
        if self.redraw {
            let sig = self.signal_to_send;
            let sig_name = if sig > 0 && (sig as usize) < sigs.len() { sigs[sig as usize] } else { "signal" };
            let content = vec![
                format!(
                    "{}{}Send signal: {}{}{}{} ({})",
                    fx::B,
                    theme.colors.main_fg,
                    fx::UB,
                    theme.colors.hi_fg,
                    sig,
                    theme.colors.main_fg,
                    sig_name
                ),
                format!(
                    "{}{}To PID: {}{}{}{} ({}){}",
                    fx::B,
                    theme.colors.main_fg,
                    fx::UB,
                    theme.colors.hi_fg,
                    self.target_pid,
                    theme.colors.main_fg,
                    uresize(&self.target_name, 16, false),
                    theme.colors.reset
                ),
            ];
            self.msg_box = MsgBox::new(50, MsgBoxType::YesNo, &content, sig_name, term_size, cfg, theme);
            self.overlay = self.msg_box.render(theme, &mut self.mouse_mappings);
            self.redraw = false;
            return MenuAction::RedrawAll;
        }
        match self.msg_box.handle_input(key) {
            MsgRet::OkYes => {
                if let Err(errno) = platform::send_signal(self.target_pid, self.signal_to_send) {
                    self.signal_err = errno;
                    self.current = Some(MenuKind::SignalReturn);
                    self.redraw = true;
                    self.mouse_mappings.clear();
                    return self.handle_signal_return("", term_size, cfg, theme);
                }
                self.close();
                MenuAction::RecollectAndRedraw
            }
            MsgRet::NoEsc => {
                self.close();
                MenuAction::RedrawAll
            }
            MsgRet::Select => {
                self.overlay = self.msg_box.render(theme, &mut self.mouse_mappings);
                MenuAction::RedrawOverlay
            }
            MsgRet::Invalid => MenuAction::None,
        }
    }

    fn handle_signal_return(&mut self, key: &str, term_size: (i32, i32), cfg: &Config, theme: &Theme) -> MenuAction {
        if self.redraw {
            #[cfg(unix)]
            let reason = match self.signal_err {
                libc::EINVAL => "Unsupported signal!".to_string(),
                libc::EPERM => "Insufficient permissions to send signal!".to_string(),
                libc::ESRCH => "Process not found!".to_string(),
                e => format!("Unknown error! (errno: {e})"),
            };
            #[cfg(not(unix))]
            let reason = format!("Signal failed (code: {})", self.signal_err);

            let content = vec![
                format!("{}{}Failure:{}{}", fx::B, theme.used[100], theme.colors.main_fg, fx::UB),
                format!("{reason}{}", theme.colors.reset),
            ];
            self.msg_box = MsgBox::new(50, MsgBoxType::Ok, &content, "error", term_size, cfg, theme);
            self.overlay = self.msg_box.render(theme, &mut self.mouse_mappings);
            self.redraw = false;
            return MenuAction::RedrawAll;
        }
        match self.msg_box.handle_input(key) {
            MsgRet::OkYes | MsgRet::NoEsc => {
                self.close();
                MenuAction::RedrawAll
            }
            _ => MenuAction::None,
        }
    }

    fn handle_signal_choose(&mut self, key: &str, term_size: (i32, i32), cfg: &Config, theme: &Theme) -> MenuAction {
        let x = (term_size.0 / 2 - 40).max(1);
        let y = (term_size.1 / 2 - 9).max(1);
        let mut changed = self.redraw;

        if self.redraw {
            self.bg.clear();
            create_box(&mut self.bg, x + 2, y, 78, 19, &theme.colors.hi_fg, true, "signals", "", 0, cfg, theme);
            mv_to(&mut self.bg, y + 2, x + 3);
            self.bg.push_str(&theme.colors.title);
            self.bg.push_str(fx::B);
            let hdr = format!("Send signal to PID {} ({})", self.target_pid, uresize(&self.target_name, 30, false));
            push_cjust(&mut self.bg, &hdr, 76, false);
        } else if matches!(key, "escape" | "q") {
            self.close();
            return MenuAction::RedrawAll;
        } else if let Some(rest) = key.strip_prefix("button_")
            && let Ok(sig) = rest.parse::<i32>()
        {
            if sig == self.sig_selected {
                return self.dispatch_chosen_signal(term_size, cfg, theme);
            }
            self.sig_selected = sig;
            changed = true;
        } else if matches!(key, "enter" | "space") && self.sig_selected >= 0 {
            return self.dispatch_chosen_signal(term_size, cfg, theme);
        } else if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() && self.sig_selected < 10 {
            let d = (key.as_bytes()[0] - b'0') as i32;
            self.sig_selected = (if self.sig_selected < 1 { d } else { self.sig_selected * 10 + d }).min(64);
            changed = true;
        } else if key == "backspace" && self.sig_selected != -1 {
            self.sig_selected = if self.sig_selected < 10 { -1 } else { self.sig_selected / 10 };
            changed = true;
        } else if matches!(key, "up" | "k") && self.sig_selected != 16 {
            if self.sig_selected <= 1 {
                self.sig_selected = 31;
            } else if self.sig_selected < 6 {
                self.sig_selected += 25;
            } else {
                let over = self.sig_selected > 16;
                self.sig_selected -= 5;
                if self.sig_selected <= 16 && over {
                    self.sig_selected -= 1;
                }
            }
            changed = true;
        } else if matches!(key, "down" | "j") {
            if self.sig_selected == 31 || self.sig_selected < 1 || self.sig_selected == 16 {
                self.sig_selected = 1;
            } else if self.sig_selected > 26 {
                self.sig_selected -= 25;
            } else {
                let under = self.sig_selected < 16;
                self.sig_selected += 5;
                if self.sig_selected >= 16 && under {
                    self.sig_selected += 1;
                }
                self.sig_selected = self.sig_selected.min(31);
            }
            changed = true;
        } else if matches!(key, "left" | "h") && self.sig_selected > 0 && self.sig_selected != 16 {
            self.sig_selected -= 1;
            if self.sig_selected < 1 {
                self.sig_selected = 31;
            } else if self.sig_selected == 16 {
                self.sig_selected = 15;
            }
            changed = true;
        } else if matches!(key, "right" | "l") && self.sig_selected <= 31 && self.sig_selected != 16 {
            self.sig_selected += 1;
            if self.sig_selected > 31 {
                self.sig_selected = 1;
            } else if self.sig_selected == 16 {
                self.sig_selected = 17;
            }
            changed = true;
        }

        if changed {
            let sigs = signal_names();
            self.overlay.clear();
            self.overlay.push_str(&self.bg);
            let mut cy = y + 4;
            mv_to(&mut self.overlay, cy, x + 3);
            cy += 1;
            self.overlay.push_str(&theme.colors.main_fg);
            self.overlay.push_str(fx::UB);
            push_rjust(&mut self.overlay, "Enter signal number: ", 48, false);
            self.overlay.push_str(&theme.colors.hi_fg);
            if self.sig_selected >= 0 {
                self.overlay.push_str(&self.sig_selected.to_string());
            }
            self.overlay.push_str(&theme.colors.main_fg);
            self.overlay.push_str(fx::BL);
            self.overlay.push('█');
            self.overlay.push_str(fx::UBL);

            let mut cx = x + 4;
            let mut col_i = 0;
            for (count, &sig) in sigs.iter().enumerate() {
                if count == 0 || count == 16 {
                    continue;
                }
                if col_i % 5 == 0 {
                    cy += 1;
                    cx = x + 4;
                }
                col_i += 1;
                mv_to(&mut self.overlay, cy, cx);
                let num_s = count.to_string();
                let lbl = format!("({sig})");
                if count as i32 == self.sig_selected {
                    self.overlay.push_str(&theme.colors.selected_bg);
                    self.overlay.push_str(&theme.colors.selected_fg);
                    self.overlay.push_str(fx::B);
                    push_ljust(&mut self.overlay, &num_s, 3, false);
                    push_ljust(&mut self.overlay, &lbl, 12, false);
                    self.overlay.push_str(&theme.colors.reset);
                } else {
                    self.overlay.push_str(&theme.colors.hi_fg);
                    push_ljust(&mut self.overlay, &num_s, 3, false);
                    self.overlay.push_str(&theme.colors.main_fg);
                    push_ljust(&mut self.overlay, &lbl, 12, false);
                }
                if self.redraw {
                    self.mouse_mappings
                        .insert(format!("button_{count}"), MouseLoc { line: cy, col: cx, height: 1, width: 15 });
                }
                cx += 15;
            }
            cy += 1;
            for (k_lbl, desc, map_key) in [
                ("↑ ↓ ← →", " | To choose signal.", None),
                ("0-9", " | Enter manually.", None),
                ("ENTER", " | To send signal.", Some("enter")),
                ("ESC or \"q\"", " | To abort.", Some("escape")),
            ] {
                cy += 1;
                mv_to(&mut self.overlay, cy, x + 3);
                self.overlay.push_str(fx::B);
                self.overlay.push_str(&theme.colors.hi_fg);
                push_rjust(&mut self.overlay, k_lbl, 33, false);
                self.overlay.push_str(&theme.colors.main_fg);
                self.overlay.push_str(fx::UB);
                self.overlay.push_str(desc);
                if let Some(mk) = map_key {
                    self.mouse_mappings.insert(mk.into(), MouseLoc { line: cy, col: x, height: 1, width: 73 });
                }
            }
            self.overlay.push_str(&theme.colors.reset);
            let was_redraw = self.redraw;
            self.redraw = false;
            return if was_redraw { MenuAction::RedrawAll } else { MenuAction::RedrawOverlay };
        }
        MenuAction::None
    }

    fn dispatch_chosen_signal(&mut self, term_size: (i32, i32), cfg: &Config, theme: &Theme) -> MenuAction {
        if let Err(errno) = platform::send_signal(self.target_pid, self.sig_selected) {
            self.signal_err = errno;
            self.current = Some(MenuKind::SignalReturn);
            self.redraw = true;
            self.mouse_mappings.clear();
            return self.handle_signal_return("", term_size, cfg, theme);
        }
        self.close();
        MenuAction::RecollectAndRedraw
    }

    fn handle_renice(&mut self, key: &str, term_size: (i32, i32), cfg: &Config, theme: &Theme) -> MenuAction {
        let x = (term_size.0 / 2 - 25).max(1);
        let y = (term_size.1 / 2 - 6).max(1);
        let mut changed = self.redraw;

        if self.redraw {
            self.bg.clear();
            create_box(&mut self.bg, x + 2, y, 50, 13, &theme.colors.hi_fg, true, "renice", "", 0, cfg, theme);
            mv_to(&mut self.bg, y + 2, x + 3);
            self.bg.push_str(&theme.colors.title);
            self.bg.push_str(fx::B);
            let hdr = format!("Renice PID {} ({})", self.target_pid, uresize(&self.target_name, 15, false));
            push_cjust(&mut self.bg, &hdr, 48, false);
        } else if matches!(key, "escape" | "q") {
            self.close();
            return MenuAction::RedrawAll;
        } else if matches!(key, "enter" | "space") {
            if self.target_pid > 0 {
                if !self.renice_edit.is_empty() {
                    self.renice_val = self.renice_edit.parse().unwrap_or(0);
                }
                let _ = platform::set_priority(self.target_pid, self.renice_val.clamp(-20, 19));
            }
            self.close();
            return MenuAction::RecollectAndRedraw;
        } else if key.len() == 1 && (key.as_bytes()[0].is_ascii_digit() || (key == "-" && self.renice_edit.is_empty()))
        {
            self.renice_edit.push_str(key);
            changed = true;
        } else if key == "backspace" && !self.renice_edit.is_empty() {
            self.renice_edit.pop();
            changed = true;
        } else if matches!(key, "up" | "k") {
            self.renice_val += 1;
            if self.renice_val > 19 {
                self.renice_val = -20;
            }
            self.renice_edit.clear();
            changed = true;
        } else if matches!(key, "down" | "j") {
            self.renice_val -= 1;
            if self.renice_val < -20 {
                self.renice_val = 19;
            }
            self.renice_edit.clear();
            changed = true;
        } else if matches!(key, "left" | "h") {
            self.renice_val -= 5;
            if self.renice_val < -20 {
                self.renice_val += 40;
            }
            self.renice_edit.clear();
            changed = true;
        } else if matches!(key, "right" | "l") {
            self.renice_val += 5;
            if self.renice_val > 19 {
                self.renice_val -= 40;
            }
            self.renice_edit.clear();
            changed = true;
        }

        if changed {
            if !self.renice_edit.is_empty()
                && let Ok(v) = self.renice_edit.parse::<i32>()
            {
                self.renice_val = v;
            }
            self.overlay.clear();
            self.overlay.push_str(&self.bg);
            let mut cy = y + 4;
            mv_to(&mut self.overlay, cy, x + 3);
            cy += 2;
            self.overlay.push_str(&theme.colors.main_fg);
            self.overlay.push_str(fx::UB);
            push_rjust(&mut self.overlay, "Enter nice value: ", 30, false);
            self.overlay.push_str(&theme.colors.hi_fg);
            if self.renice_edit.is_empty() {
                self.overlay.push_str(&self.renice_val.to_string());
            } else {
                self.overlay.push_str(&self.renice_edit);
            }
            self.overlay.push_str(&theme.colors.main_fg);
            self.overlay.push_str(fx::BL);
            self.overlay.push('█');
            self.overlay.push_str(fx::UBL);

            for (k_lbl, desc) in [
                ("↑ ↓", " | To change value."),
                ("← →", " | To change value by 5."),
                ("0-9", " | Enter manually."),
                ("ENTER", " | To set nice value."),
                ("ESC or 'q'", " | To abort."),
            ] {
                cy += 1;
                mv_to(&mut self.overlay, cy, x + 3);
                self.overlay.push_str(fx::B);
                self.overlay.push_str(&theme.colors.hi_fg);
                push_rjust(&mut self.overlay, k_lbl, 20, false);
                self.overlay.push_str(&theme.colors.main_fg);
                self.overlay.push_str(fx::UB);
                self.overlay.push_str(desc);
            }
            self.overlay.push_str(&theme.colors.reset);
            let was_redraw = self.redraw;
            self.redraw = false;
            return if was_redraw { MenuAction::RedrawAll } else { MenuAction::RedrawOverlay };
        }
        MenuAction::None
    }

    fn browsable_options(option: &str, theme: &Theme, cfg: &Config, cpu: &CpuInfo) -> Option<Vec<String>> {
        let to_vec = |s: &[&str]| s.iter().map(|&x| x.to_string()).collect();
        match option {
            "color_theme" => Some(theme.available_themes.clone()),
            "log_level" => Some(to_vec(LOG_LEVELS)),
            "temp_scale" => Some(to_vec(TEMP_SCALES)),
            "freq_mode" => Some(to_vec(FREQ_MODES)),
            "proc_sorting" => Some(to_vec(PROC_SORT_OPTIONS)),
            "graph_symbol" => Some(to_vec(VALID_GRAPH_SYMBOLS)),
            "graph_symbol_cpu" | "graph_symbol_gpu" | "graph_symbol_mem" | "graph_symbol_net" | "graph_symbol_proc" => {
                Some(to_vec(VALID_GRAPH_SYMBOLS_DEF))
            }
            "cpu_graph_upper" | "cpu_graph_lower" => Some(cpu.available_fields.clone()),
            "cpu_sensor" => Some(cpu.available_sensors.clone()),
            "selected_battery" => Some(cfg.available_batteries.clone()),
            "base_10_bitrate" => Some(to_vec(BASE_10_BITRATE_VALUES)),
            "disable_presets" => Some(to_vec(DISABLE_PRESET_OPTIONS)),
            "show_gpu_info" => Some(to_vec(SHOW_GPU_VALUES)),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_options(
        &mut self,
        key: &str,
        term_size: (i32, i32),
        cfg: &mut Config,
        theme: &mut Theme,
        drawer: &mut Drawer,
        cpu: &CpuInfo,
        gpus: &GpuCollection,
    ) -> MenuAction {
        let max_items = OPTION_CATEGORIES.iter().map(|(_, items)| items.len()).max().unwrap_or(10) as i32;
        let mut h = (term_size.1 - 7).min(max_items * 2 + 4).max(8);
        if h % 2 != 0 {
            h -= 1;
        }
        let y = (term_size.1 / 2 - 3 - max_items).max(1);
        let x = (term_size.0 / 2 - 39).max(1);
        self.opt_x = x;
        self.opt_y = y;
        self.opt_h = h;

        let items = OPTION_CATEGORIES[self.opt_cat].1;
        let item_height = items.len().min(((h - 4) / 2).max(1) as usize);
        let pages = items.len().div_ceil(item_height);
        if self.opt_page >= pages {
            self.opt_page = pages.saturating_sub(1);
        }
        let select_max = (item_height - 1).min(items.len().saturating_sub(1 + item_height * self.opt_page));
        if self.opt_sel > select_max {
            self.opt_sel = select_max;
        }
        let cur_idx = (item_height * self.opt_page + self.opt_sel).min(items.len() - 1);
        let cur_opt = items[cur_idx].0;
        let kind = Config::value_kind(cur_opt).unwrap_or(ValueKind::String);
        let browsable = Self::browsable_options(cur_opt, theme, cfg, cpu);
        let editable = browsable.is_none() && matches!(kind, ValueKind::String | ValueKind::Int);

        let mut changed = self.redraw;
        let mut action = MenuAction::None;

        if self.redraw {
            self.mouse_mappings.clear();
            self.bg = drawer.banner_gen(y, 0, true, term_size.0, cfg, theme);
            let tab_title = format!("{}tab{}{}", theme.colors.hi_fg, theme.colors.main_fg, symbols::RIGHT);
            create_box(&mut self.bg, x, y + 6, 78, h, &theme.colors.hi_fg, true, &tab_title, "", 0, cfg, theme);
            mv_to(&mut self.bg, y + 8, x);
            self.bg.push_str(&theme.colors.hi_fg);
            self.bg.push_str(symbols::DIV_LEFT);
            self.bg.push_str(&theme.colors.div_line);
            push_repeat(&mut self.bg, symbols::H_LINE, 29);
            self.bg.push_str(symbols::DIV_UP);
            push_repeat(&mut self.bg, symbols::H_LINE, 78 - 32);
            self.bg.push_str(&theme.colors.hi_fg);
            self.bg.push_str(symbols::DIV_RIGHT);
            mv_to(&mut self.bg, y + 6 + h - 1, x + 30);
            self.bg.push_str(symbols::DIV_DOWN);
            self.bg.push_str(&theme.colors.div_line);
            for i in 0..(h - 4) {
                mv_to(&mut self.bg, y + 9 + i, x + 30);
                self.bg.push_str(symbols::V_LINE);
            }
        } else if !self.opt_warning.is_empty() && !key.is_empty() {
            if matches!(self.msg_box.handle_input(key), MsgRet::OkYes | MsgRet::NoEsc) {
                self.opt_warning.clear();
                changed = true;
            }
        } else if self.opt_editing && !key.is_empty() {
            if matches!(key, "escape" | "mouse_click") {
                self.opt_editor.clear();
                self.opt_editing = false;
                changed = true;
            } else if key == "enter" {
                let text = self.opt_editor.text.clone();
                match kind {
                    ValueKind::String => {
                        match cfg.validate_string(
                            cur_opt,
                            &text,
                            false,
                            term_size,
                            gpus.gpus.len(),
                            &gpus.height_offsets,
                        ) {
                            Ok(()) => {
                                cfg.set_string(cur_opt, text);
                                if cur_opt == "shown_boxes" || cur_opt == "presets" {
                                    cfg.current_preset = None;
                                }
                                action = MenuAction::RecollectAndRedraw;
                            }
                            Err(e) => self.opt_warning = e,
                        }
                    }
                    ValueKind::Int => match Config::validate_int(cur_opt, &text) {
                        Ok(v) => {
                            cfg.set_int(cur_opt, v);
                            action = MenuAction::RecollectAndRedraw;
                        }
                        Err(e) => self.opt_warning = e,
                    },
                    ValueKind::Bool => {}
                }
                self.opt_editor.clear();
                self.opt_editing = false;
                changed = true;
            } else if self.opt_editor.command(key) {
                changed = true;
            }
        } else if matches!(key, "enter" | "e" | "E") && editable {
            self.opt_editor = TextEdit::new(cfg.get_as_string(cur_opt), kind == ValueKind::Int);
            self.opt_editing = true;
            self.mouse_mappings.clear();
            changed = true;
        } else if matches!(key, "escape" | "q" | "o" | "backspace") {
            self.close();
            return MenuAction::RedrawAll;
        } else if matches!(key, "down" | "mouse_scroll_down") || (cfg.vim_keys && key == "j") {
            if self.opt_sel >= select_max || self.opt_sel + 1 >= item_height {
                self.opt_page = if self.opt_page + 1 < pages { self.opt_page + 1 } else { 0 };
                self.opt_sel = 0;
            } else {
                self.opt_sel += 1;
            }
            changed = true;
        } else if matches!(key, "up" | "mouse_scroll_up") || (cfg.vim_keys && key == "k") {
            if self.opt_sel == 0 {
                self.opt_page = if self.opt_page > 0 { self.opt_page - 1 } else { pages.saturating_sub(1) };
                self.opt_sel = item_height.saturating_sub(1);
            } else {
                self.opt_sel -= 1;
            }
            changed = true;
        } else if pages > 1 && key == "page_down" {
            self.opt_page = (self.opt_page + 1) % pages;
            self.opt_sel = 0;
            changed = true;
        } else if pages > 1 && key == "page_up" {
            self.opt_page = if self.opt_page == 0 { pages - 1 } else { self.opt_page - 1 };
            self.opt_sel = 0;
            changed = true;
        } else if key == "tab" {
            self.opt_cat = (self.opt_cat + 1) % OPTION_CATEGORIES.len();
            self.opt_page = 0;
            self.opt_sel = 0;
            changed = true;
        } else if key == "shift_tab" {
            self.opt_cat = if self.opt_cat == 0 { OPTION_CATEGORIES.len() - 1 } else { self.opt_cat - 1 };
            self.opt_page = 0;
            self.opt_sel = 0;
            changed = true;
        } else if matches!(key, "1" | "2" | "3" | "4" | "5" | "6") || key.starts_with("select_cat_") {
            if let Some(last_b) = key.bytes().last() {
                let idx = (last_b - b'1') as usize;
                if idx < OPTION_CATEGORIES.len() {
                    self.opt_cat = idx;
                    self.opt_page = 0;
                    self.opt_sel = 0;
                    changed = true;
                }
            }
        } else if matches!(key, "left" | "right") || (cfg.vim_keys && matches!(key, "h" | "l")) {
            let right = key == "right" || (cfg.vim_keys && key == "l");
            match kind {
                ValueKind::Int => {
                    let step = if cur_opt == "update_ms" { 100 } else { 1 };
                    let cur = cfg.get_int(cur_opt).unwrap_or(0);
                    let next = if right { cur + step } else { cur - step };
                    match Config::validate_int(cur_opt, &next.to_string()) {
                        Ok(v) => {
                            cfg.set_int(cur_opt, v);
                            action = MenuAction::RecollectAndRedraw;
                        }
                        Err(e) => self.opt_warning = e,
                    }
                    changed = true;
                }
                ValueKind::Bool => {
                    cfg.flip_bool(cur_opt);
                    changed = true;
                    action = MenuAction::RecollectAndRedraw;
                    match cur_opt {
                        "truecolor" => {
                            cfg.lowcolor = !cfg.truecolor;
                            action = MenuAction::ThemeChanged;
                        }
                        "force_tty" => {
                            cfg.tty_mode = cfg.force_tty;
                            action = MenuAction::ThemeChanged;
                        }
                        "rounded_corners" | "theme_background" => {
                            action = MenuAction::ThemeChanged;
                        }
                        "save_config_on_exit" if !cfg.save_config_on_exit => {
                            let prev = cfg.write_new;
                            cfg.write_new = true;
                            cfg.save_file();
                            cfg.write_new = prev;
                        }
                        "disable_mouse" => {
                            action = MenuAction::MouseToggled(!cfg.disable_mouse);
                        }
                        _ => {}
                    }
                }
                ValueKind::String => {
                    if let Some(list) = browsable
                        && !list.is_empty()
                    {
                        let cur_val = cfg.get_as_string(cur_opt);
                        let cur_pos = if cur_opt == "color_theme" {
                            list.iter()
                                .position(|p| {
                                    p == &cur_val
                                        || Path::new(p).file_name().and_then(|n| n.to_str()) == Some(cur_val.as_str())
                                        || Path::new(p).file_stem().and_then(|n| n.to_str()) == Some(cur_val.as_str())
                                })
                                .unwrap_or(0)
                        } else {
                            list.iter().position(|x| x == &cur_val).unwrap_or(0)
                        };
                        let next_pos = if right {
                            (cur_pos + 1) % list.len()
                        } else if cur_pos == 0 {
                            list.len() - 1
                        } else {
                            cur_pos - 1
                        };
                        let chosen = list[next_pos].clone();
                        if cur_opt == "color_theme" {
                            let fname =
                                Path::new(&chosen).file_name().and_then(|n| n.to_str()).unwrap_or(&chosen).to_string();
                            cfg.set_string("color_theme", fname);
                            action = MenuAction::ThemeChanged;
                        } else {
                            cfg.set_string(cur_opt, chosen.clone());
                            if cur_opt == "log_level" {
                                log::set_level_str(&chosen);
                            } else if cur_opt == "disable_presets" && chosen != "Off" {
                                cfg.current_preset = None;
                            }
                            action = MenuAction::RecollectAndRedraw;
                        }
                        changed = true;
                    }
                }
            }
        }

        if action == MenuAction::ThemeChanged {
            theme.apply(cfg);
            drawer.invalidate_banner();
            self.redraw = true;
            self.bg.clear();
            // Rebuild bg immediately with new theme colors
            let _ = self.handle_options("", term_size, cfg, theme, drawer, cpu, gpus);
            return MenuAction::ThemeChanged;
        }

        if changed {
            // Recompute for current tab/page
            let items = OPTION_CATEGORIES[self.opt_cat].1;
            let item_height = items.len().min(((h - 4) / 2).max(1) as usize);
            let pages = items.len().div_ceil(item_height);
            if self.opt_page >= pages {
                self.opt_page = pages.saturating_sub(1);
            }
            let select_max = (item_height - 1).min(items.len().saturating_sub(1 + item_height * self.opt_page));
            if self.opt_sel > select_max {
                self.opt_sel = select_max;
            }

            self.overlay.clear();
            self.overlay.push_str(&self.bg);

            // Category bar
            mv_to(&mut self.overlay, y + 7, x + 4);
            for (i, (cat_name, _)) in OPTION_CATEGORIES.iter().enumerate() {
                self.overlay.push_str(fx::B);
                if i == self.opt_cat {
                    self.overlay.push_str(&theme.colors.hi_fg);
                    self.overlay.push('[');
                    self.overlay.push_str(&theme.colors.title);
                    self.overlay.push_str(cat_name);
                    self.overlay.push_str(&theme.colors.hi_fg);
                    self.overlay.push(']');
                } else {
                    self.overlay.push_str(&theme.colors.hi_fg);
                    self.overlay.push_str(&(i + 1).to_string());
                    self.overlay.push_str(&theme.colors.title);
                    self.overlay.push_str(cat_name);
                    self.overlay.push(' ');
                }
                mv_r(&mut self.overlay, 7);
                if !self.opt_editing {
                    self.mouse_mappings.insert(
                        format!("select_cat_{}", i + 1),
                        MouseLoc { line: y + 6, col: x + 2 + 12 * i as i32, height: 3, width: 12 },
                    );
                }
            }

            if pages > 1 {
                mv_to(&mut self.overlay, y + 6 + h - 1, x + 2);
                self.overlay.push_str(&theme.colors.hi_fg);
                self.overlay.push_str(symbols::TITLE_LEFT_DOWN);
                self.overlay.push_str(fx::B);
                self.overlay.push_str(symbols::UP);
                self.overlay.push_str(&theme.colors.title);
                self.overlay.push_str(&format!(" page {}/{} ", self.opt_page + 1, pages));
                self.overlay.push_str(&theme.colors.hi_fg);
                self.overlay.push_str(symbols::DOWN);
                self.overlay.push_str(fx::UB);
                self.overlay.push_str(symbols::TITLE_RIGHT_DOWN);
            }

            let mut cy = y + 9;
            let start = item_height * self.opt_page;
            for c in 0..item_height {
                let idx = start + c;
                if idx >= items.len() {
                    break;
                }
                let (opt_name, desc_lines) = items[idx];
                let is_sel = c == self.opt_sel;
                let opt_kind = Config::value_kind(opt_name).unwrap_or(ValueKind::String);
                let opt_browsable = Self::browsable_options(opt_name, theme, cfg, cpu);
                let opt_editable = opt_browsable.is_none() && matches!(opt_kind, ValueKind::String | ValueKind::Int);

                let raw_val = cfg.get_as_string(opt_name);
                let display_val = if opt_name == "color_theme" {
                    Path::new(&raw_val).file_stem().and_then(|s| s.to_str()).unwrap_or(&raw_val).to_string()
                } else {
                    raw_val.clone()
                };

                let idx_str = if is_sel && let Some(ref list) = opt_browsable {
                    let pos = if opt_name == "color_theme" {
                        list.iter()
                            .position(|p| {
                                p == &raw_val
                                    || Path::new(p).file_name().and_then(|n| n.to_str()) == Some(raw_val.as_str())
                                    || Path::new(p).file_stem().and_then(|n| n.to_str()) == Some(raw_val.as_str())
                            })
                            .unwrap_or(0)
                    } else {
                        list.iter().position(|v| v == &display_val).unwrap_or(0)
                    };
                    format!(" {}/{}", pos + 1, list.len())
                } else {
                    String::new()
                };

                let pretty_name = format!("{}{}", capitalize(&opt_name.replace('_', " ")), idx_str);
                mv_to(&mut self.overlay, cy, x + 1);
                cy += 1;
                if is_sel {
                    self.overlay.push_str(&theme.colors.selected_bg);
                    self.overlay.push_str(&theme.colors.selected_fg);
                } else {
                    self.overlay.push_str(&theme.colors.title);
                }
                self.overlay.push_str(fx::B);
                push_cjust(&mut self.overlay, &pretty_name, 29, false);

                mv_to(&mut self.overlay, cy, x + 1);
                cy += 1;
                if !is_sel {
                    self.overlay.push_str(&theme.colors.main_fg);
                }
                self.overlay.push_str(fx::UB);
                self.overlay.push_str("  ");
                if is_sel && self.opt_editing {
                    let ed = self.opt_editor.render(24);
                    // Pad manually around underline sequences
                    let vis = fx::uncolored_width(&ed);
                    let pad = 25usize.saturating_sub(vis);
                    for _ in 0..pad.div_ceil(2) {
                        self.overlay.push(' ');
                    }
                    self.overlay.push_str(&ed);
                    for _ in 0..(pad / 2) {
                        self.overlay.push(' ');
                    }
                } else {
                    push_cjust(&mut self.overlay, &display_val, 25, true);
                }
                self.overlay.push_str("  ");

                if is_sel {
                    if !self.opt_editing && (opt_kind != ValueKind::String || opt_browsable.is_some()) {
                        self.overlay.push_str(fx::B);
                        mv_to(&mut self.overlay, cy - 1, x + 2);
                        self.overlay.push_str(symbols::LEFT);
                        mv_to(&mut self.overlay, cy - 1, x + 28);
                        self.overlay.push_str(symbols::RIGHT);
                        self.mouse_mappings
                            .insert("left".into(), MouseLoc { line: cy - 2, col: x, height: 2, width: 5 });
                        self.mouse_mappings
                            .insert("right".into(), MouseLoc { line: cy - 2, col: x + 25, height: 2, width: 5 });
                    }
                    if opt_editable {
                        let ex = x + 28 - if !self.opt_editing && opt_kind == ValueKind::Int { 2 } else { 0 };
                        self.overlay.push_str(fx::B);
                        mv_to(&mut self.overlay, cy - 1, ex);
                        self.overlay.push_str(if cfg.tty_mode { "E" } else { symbols::ENTER });
                    }
                    // Description pane
                    self.overlay.push_str(&theme.colors.reset);
                    self.overlay.push_str(&theme.colors.title);
                    self.overlay.push_str(fx::B);
                    for (di, &line) in desc_lines.iter().enumerate() {
                        let dy = y + 9 + di as i32;
                        if dy > y + h + 4 {
                            break;
                        }
                        if di == 1 {
                            self.overlay.push_str(&theme.colors.main_fg);
                            self.overlay.push_str(fx::UB);
                        }
                        mv_to(&mut self.overlay, dy, x + 32);
                        self.overlay.push_str(uresize(line, 44, false));
                    }
                }
            }

            if !self.opt_warning.is_empty() {
                let w = ((char_count(&self.opt_warning) as i32) + 10).min(78);
                let msg = vec![uresize(&self.opt_warning, 74, false).to_string()];
                self.msg_box = MsgBox::new(w, MsgBoxType::Ok, &msg, "warning", term_size, cfg, theme);
                self.overlay.push_str(&self.msg_box.render(theme, &mut self.mouse_mappings));
            }
            self.overlay.push_str(&theme.colors.reset);

            let was_redraw = self.redraw;
            self.redraw = false;
            if action != MenuAction::None {
                return action;
            }
            return if was_redraw { MenuAction::RedrawAll } else { MenuAction::RedrawOverlay };
        }
        action
    }
}
