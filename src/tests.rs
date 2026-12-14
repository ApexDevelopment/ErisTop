use crate::cli;
use crate::config::{Config, PROC_SORT_OPTIONS};
use crate::data::{
    CompiledFilter, CpuInfo, GpuCollection, GpuInfo, GpuSupported, History, MemInfo, NetState, ProcInfo, ProcState,
    celsius_to, floating_humanizer, sec_to_dhms, sort_procs, trim_cpu_name,
};
use crate::draw::{DebugTimings, Drawer, Graph, Meter, create_box, get_min_size};
use crate::input::{InputState, MouseLoc, TextEdit};
use crate::menu::{MenuAction, MenuKind, MenuState};
use crate::term::{display_width, fx, luresize, push_cjust, push_ljust, push_rjust, symbols, uresize};
use crate::theme::{Gradient, Theme};
use rustc_hash::FxHashMap;

#[test]
fn cli_parses_all_options() {
    let args = cli::parse([
        "-d",
        "-l",
        "-t",
        "-u",
        "250",
        "-p",
        "2",
        "-f",
        "rust",
        "-c",
        "/tmp/custom.conf",
        "--themes-dir",
        "/tmp",
        "--force-utf",
    ])
    .expect("valid cli args");
    assert!(args.debug);
    assert!(args.low_color);
    assert_eq!(args.force_tty, Some(true));
    assert_eq!(args.updates, Some(250));
    assert_eq!(args.preset, Some(2));
    assert_eq!(args.filter.as_deref(), Some("rust"));
    assert!(args.force_utf);
    assert_eq!(args.config_file.unwrap().to_str(), Some("/tmp/custom.conf"));
    assert_eq!(args.themes_dir.unwrap().to_str(), Some("/tmp"));

    let args2 = cli::parse(["--no-tty"]).expect("no-tty");
    assert_eq!(args2.force_tty, Some(false));

    assert!(cli::parse(["--unknown-flag"]).is_err());
    assert_eq!(cli::parse(["-u", "50"]).unwrap().updates, Some(100));
    assert_eq!(cli::parse(["-p", "12"]).unwrap().preset, Some(9));
    assert!(cli::parse(["-u", "abc"]).is_err());
    assert!(cli::parse(["-p", "xyz"]).is_err());
}

#[test]
fn config_roundtrip_presets_and_boxes() {
    let cfg = Config {
        update_ms: 750,
        proc_sorting: "memory".into(),
        vim_keys: true,
        color_theme: "dracula".into(),
        shown_boxes: "cpu mem proc".into(),
        ..Default::default()
    };

    let serialized = cfg.serialize();
    let tmp = std::env::temp_dir().join(format!("etop_cfg_test_{}.conf", std::process::id()));
    std::fs::write(&tmp, &serialized).expect("write temp conf");

    let mut loaded = Config::default();
    let warnings = loaded.load_file(&tmp);
    let _ = std::fs::remove_file(&tmp);

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(loaded.update_ms, 750);
    assert_eq!(loaded.proc_sorting, "memory");
    assert!(loaded.vim_keys);
    assert_eq!(loaded.color_theme, "dracula");
    assert_eq!(loaded.shown_boxes, "cpu mem proc");

    // Preset validation & application
    assert!(loaded.parse_presets("cpu:1:block,proc:0:braille cpu:0:tty,mem:0:default").is_ok());
    assert!(loaded.parse_presets("bogus:0:default").is_err());
    assert!(loaded.apply_preset("cpu:1:block,proc:0:braille", (120, 40), 0, &[]));
    assert!(loaded.cpu_bottom);
    assert_eq!(loaded.graph_symbol_cpu, "block");
    assert_eq!(loaded.graph_symbol_proc, "braille");

    // Box toggle respects min terminal size
    assert!(!loaded.toggle_box("mem", (40, 10), 0, &[]));
    assert!(loaded.toggle_box("mem", (120, 40), 0, &[]));
    assert!(loaded.shown_boxes.contains("mem"));

    // Integer bounds
    assert!(Config::validate_int("update_ms", "99").is_err());
    assert!(Config::validate_int("update_ms", "100").is_ok());
    assert!(Config::validate_int("proc_tree_auto_collapse", "-1").is_err());
}

#[test]
fn all_bundled_themes_load_cleanly() {
    let mut theme = Theme::new(vec![]);
    // Default + TTY + 49 bundled themes = 51 total
    assert!(theme.available_themes.len() >= 51, "found {}", theme.available_themes.len());

    let mut cfg = Config::default();
    let names = theme.available_themes.clone();
    for name in &names {
        cfg.color_theme = name.clone();
        cfg.lowcolor = false;
        cfg.tty_mode = name == "TTY";
        theme.apply(&cfg);
        assert!(!theme.colors.main_fg.is_empty(), "empty main_fg for {name}");
        assert!(!theme.colors.reset.is_empty(), "empty reset for {name}");
        assert_eq!(theme.cpu.len(), 101);
        assert!(!theme.cpu[0].is_empty() && !theme.cpu[100].is_empty());

        // Also test 256-color lowcolor conversion
        cfg.lowcolor = true;
        theme.apply(&cfg);
        assert!(!theme.colors.hi_fg.is_empty());
    }
}

#[test]
fn term_ansi_stripping_and_unicode_width() {
    let colored = "\x1b[1;38;2;255;0;0mHello\x1b[0m \x1b[48;5;236mWorld\x1b[0m!";
    assert_eq!(fx::uncolor(colored), "Hello World!");
    assert_eq!(fx::uncolored_width(colored), 12);

    assert_eq!(display_width("abcdef"), 6);
    assert_eq!(display_width("日本語"), 6);
    assert_eq!(uresize("Hello World", 5, false), "Hello");
    assert_eq!(uresize("日本語テスト", 4, false), "日本語テ");
    assert_eq!(uresize("日本語テスト", 4, true), "日本");
    assert_eq!(luresize("Hello World", 5, false), "World");

    let mut s = String::new();
    push_ljust(&mut s, "abc", 6, false);
    assert_eq!(s, "abc   ");
    s.clear();
    push_rjust(&mut s, "abc", 6, false);
    assert_eq!(s, "   abc");
    s.clear();
    push_cjust(&mut s, "ab", 6, false);
    assert_eq!(s, "  ab  ");
}

#[test]
fn data_formatting_and_humanizer() {
    let mut cfg = Config::default();
    assert_eq!(floating_humanizer(0, false, 0, false, true, &cfg), "0 B/s");
    assert_eq!(floating_humanizer(0, false, 0, true, true, &cfg), "0 bps");
    assert_eq!(floating_humanizer(1024, false, 0, false, false, &cfg), "1.00 KiB");
    assert_eq!(floating_humanizer(1024 * 1024 * 1024, false, 0, false, false, &cfg), "1.00 GiB");
    assert_eq!(floating_humanizer(5 * 1024 * 1024, true, 0, false, false, &cfg), "5.0M");

    cfg.base_10_sizes = true;
    assert_eq!(floating_humanizer(1000, false, 0, false, false, &cfg), "1.00 kB");

    assert_eq!(sec_to_dhms(0, false, false), "00:00:00");
    assert_eq!(sec_to_dhms(90061, false, false), "1d 01:01:01");
    assert_eq!(sec_to_dhms(3661, true, true), "01:01");

    assert_eq!(celsius_to(0, "celsius"), (0, "°C"));
    assert_eq!(celsius_to(100, "fahrenheit"), (212, "°F"));
    assert_eq!(celsius_to(0, "kelvin"), (273, "K "));
    assert_eq!(celsius_to(0, "rankine"), (492, "°R"));

    assert_eq!(trim_cpu_name("Apple M5 Pro"), "M5 Pro");
    assert_eq!(trim_cpu_name("AMD Ryzen 9 7950X 16-Core Processor"), "Ryzen 9 7950X");
    assert!(trim_cpu_name("Intel(R) Core(TM) i9-14900K CPU @ 3.20GHz").contains("i9-14900K"));
}

#[test]
fn history_ring_buffer_and_net_state() {
    let mut h = History::with_capacity(8);
    for i in 1..=10 {
        h.push(i * 10, 5);
    }
    assert_eq!(h.len(), 5);
    assert_eq!(h.last(), 100);
    assert_eq!(h.get(0), 60);
    assert_eq!(h.avg_last(5), 80);

    let cfg = Config::default();
    let mut net = NetState::default();
    let rows1 = vec![
        ("lo0".into(), true, "127.0.0.1".into(), "::1".into(), 5_000_000, 5_000_000),
        ("en0".into(), true, "192.168.1.10".into(), String::new(), 1_000_000, 500_000),
    ];
    net.update_counters(&rows1, 1000, &cfg, 40);
    // Must prefer non-loopback connected interface en0 over lo0!
    assert_eq!(net.selected_iface, "en0");

    let rows2 = vec![
        ("lo0".into(), true, "127.0.0.1".into(), "::1".into(), 5_000_000, 5_000_000),
        ("en0".into(), true, "192.168.1.10".into(), String::new(), 2_000_000, 1_500_000),
    ];
    net.update_counters(&rows2, 2000, &cfg, 40);
    let cur = net.current().unwrap();
    assert_eq!(cur.download.speed, 1_000_000);
    assert_eq!(cur.upload.speed, 1_000_000);

    net.toggle_zero();
    assert_eq!(net.current().unwrap().download.total, 0);
    net.toggle_zero();
    assert_eq!(net.current().unwrap().download.total, 2_000_000);
}

#[test]
fn proc_filter_sort_and_tree_builder() {
    let mut f = CompiledFilter::default();
    let p_rust = ProcInfo {
        pid: 42,
        ppid: 1,
        name: "rustc".into(),
        cmd: "rustc --release".into(),
        user: "eris".into(),
        cpu_p: 55.0,
        cpu_c: 10.0,
        mem: 500,
        ..Default::default()
    };
    let p_zsh = ProcInfo {
        pid: 10,
        ppid: 1,
        name: "zsh".into(),
        cmd: "/bin/zsh".into(),
        user: "eris".into(),
        cpu_p: 0.5,
        cpu_c: 20.0,
        mem: 100,
        ..Default::default()
    };
    let p_init = ProcInfo {
        pid: 1,
        ppid: 0,
        name: "launchd".into(),
        cmd: "/sbin/launchd".into(),
        user: "root".into(),
        cpu_p: 0.1,
        cpu_c: 1.0,
        mem: 50,
        ..Default::default()
    };

    f.update("RUST");
    assert!(f.matches(&p_rust));
    assert!(!f.matches(&p_zsh));

    f.update("!^42$");
    assert!(f.matches(&p_rust));
    assert!(!f.matches(&p_zsh));

    // Invalid regex never panics
    f.update("![unclosed");
    assert!(!f.matches(&p_rust));

    // All sort orders work cleanly
    let mut list = vec![p_init.clone(), p_zsh.clone(), p_rust.clone()];
    for &mode in PROC_SORT_OPTIONS {
        sort_procs(&mut list, mode, false, false);
        sort_procs(&mut list, mode, true, false);
    }

    // Tree builder produces valid prefixes & collapse behavior
    let mut ps = ProcState { procs: vec![p_init, p_zsh, p_rust], ..Default::default() };
    let mut cfg = Config { proc_tree: true, ..Default::default() };
    ps.post_process(&mut cfg, false, 20);
    assert_eq!(ps.numpids, 3);
    assert_eq!(ps.procs[0].pid, 1);

    // Collapse root hides children
    ps.collapse_pid = Some(1);
    ps.post_process(&mut cfg, true, 20);
    assert_eq!(ps.numpids, 1);
    assert!(ps.procs[0].collapsed);
}

#[test]
fn input_decoder_and_text_edit() {
    let mut ed = TextEdit::new("abc".into(), false);
    assert!(ed.command("left"));
    assert!(ed.command("X"));
    assert_eq!(ed.text, "abXc");
    assert!(ed.command("backspace"));
    assert_eq!(ed.text, "abc");
    assert!(ed.command("home"));
    assert!(ed.command("delete"));
    assert_eq!(ed.text, "bc");
    assert!(!ed.render(10).is_empty());

    let mut num = TextEdit::new(String::new(), true);
    assert!(num.command("5"));
    assert!(!num.command("a"));
    assert_eq!(num.text, "5");

    let mut inp = InputState::new();
    let mut mmap = FxHashMap::default();
    mmap.insert("test_btn".into(), MouseLoc { line: 5, col: 10, height: 1, width: 6 });

    assert_eq!(inp.decode_raw(b"\x1b[A", false, false, &mmap), Some(("up".into(), 3)));
    assert_eq!(inp.decode_raw(b"\x1bOP", false, false, &mmap), Some(("f1".into(), 3)));
    assert_eq!(inp.decode_raw(b"\x12", false, false, &mmap), Some(("ctrl_r".into(), 1)));
    assert_eq!(inp.decode_raw(b"\x1b[<0;12;5M", false, true, &mmap), Some(("test_btn".into(), 10)));
    assert_eq!(inp.decode_raw(b"\x1b[<64;12;5M", false, false, &mmap), Some(("mouse_scroll_up".into(), 11)));
    assert_eq!(inp.decode_raw(b"\x1b[<0;12;5m", false, false, &mmap), Some(("mouse_release".into(), 10)));
}

#[test]
fn draw_graphs_meters_boxes_and_menus() {
    let mut cfg = Config::default();
    let mut theme = Theme::new(vec![]);
    theme.apply(&cfg);

    let mut h = History::with_capacity(64);
    for v in [0, 25, 50, 75, 100, 60, 40, 20, 80, 90] {
        h.push(v, 64);
    }

    for sym in [symbols::GraphSymbol::Braille, symbols::GraphSymbol::Block, symbols::GraphSymbol::Tty] {
        for inv in [false, true] {
            let mut g = Graph::new(10, 4, Some(Gradient::Cpu), sym, inv, true, 0, 0);
            let mut out = String::new();
            g.render_into(&mut out, &h, false, &theme);
            assert!(!out.is_empty());
        }
    }

    let mut m = Meter::new(20, Gradient::Cpu, false);
    let mut out = String::new();
    m.render_into(&mut out, 65, &theme);
    assert!(!out.is_empty());

    out.clear();
    create_box(&mut out, 1, 1, 30, 10, "", true, "test", "t2", 1, &cfg, &theme);
    assert!(out.contains("test"));

    assert_eq!(get_min_size("cpu mem net proc", 0, &[]), (80, 24));

    // Full synthetic frame draw including GPU panel + menus
    let mut cpu = CpuInfo {
        cpu_name: "Test CPU".into(),
        core_count: 4,
        core_percent: (0..4).map(|_| h.clone()).collect(),
        temp: (0..=4)
            .map(|_| {
                let mut t = History::with_capacity(10);
                t.push(55, 10);
                t
            })
            .collect(),
        temp_max: 95,
        got_sensors: true,
        total: h.clone(),
        user: h.clone(),
        system: h.clone(),
        available_fields: vec!["Auto".into(), "total".into(), "user".into(), "system".into()],
        ..Default::default()
    };
    let mut gpus = GpuCollection::default();
    let mut gpu = GpuInfo {
        name: "Test GPU".into(),
        gpu_totals: h.clone(),
        gpu_vram_totals: h.clone(),
        gpu_pwr_totals: h.clone(),
        mem_utilization_percent: h.clone(),
        mem_total: 16 * (1 << 30),
        mem_used: 4 * (1 << 30),
        pwr_usage: 12_500,
        pwr_max_usage: 30_000,
        gpu_clock_speed: 1400,
        supported: GpuSupported {
            gpu_utilization: true,
            mem_utilization: true,
            gpu_clock: true,
            pwr_usage: true,
            temp_info: true,
            mem_total: true,
            mem_used: true,
            ..Default::default()
        },
        ..Default::default()
    };
    gpu.temp.push(52, 20);
    gpus.gpus.push(gpu);
    gpus.recompute_offsets();
    gpus.update_aggregates(80);

    let mem = MemInfo {
        total_mem: 32 * (1 << 30),
        used: 12 * (1 << 30),
        available: 20 * (1 << 30),
        cached: 4 * (1 << 30),
        free: 16 * (1 << 30),
        used_pct: h.clone(),
        available_pct: h.clone(),
        cached_pct: h.clone(),
        free_pct: h.clone(),
        ..Default::default()
    };
    let mut net = NetState::default();
    let mut procs = ProcState::default();
    procs.procs.push(ProcInfo {
        pid: 100,
        ppid: 1,
        name: "etop".into(),
        cmd: "etop".into(),
        user: "eris".into(),
        mem: 10 << 20,
        cpu_p: 0.2,
        cpu_c: 0.2,
        threads: 1,
        ..Default::default()
    });
    procs.post_process(&mut cfg, false, 20);

    cfg.shown_boxes = "cpu gpu0 mem net proc".into();
    let mut drawer = Drawer::default();
    let mut input = InputState::new();
    drawer.calc_sizes(120, 45, &cfg, &theme, &cpu, &gpus, &mem, &mut input);

    let mut frame = String::new();
    drawer.draw_cpu(&mut frame, 120, &cfg, &theme, &cpu, &gpus, &mut input, true, false);
    drawer.draw_gpu(&mut frame, &gpus.gpus[0], 0, &cfg, &theme, true, false);
    drawer.draw_mem(&mut frame, &cfg, &theme, &mem, &mut input, true, false);
    drawer.draw_net(&mut frame, &cfg, &theme, &mut net, &mut input, true, false);
    drawer.draw_proc(&mut frame, &mut cfg, &theme, &mut procs, mem.total_mem, &mut input, true, false);
    drawer.draw_debug_overlay(&mut frame, &cfg, &theme, &DebugTimings::default());
    assert!(frame.contains("Test CPU"));
    assert!(frame.contains("Test GPU"));
    assert!(frame.contains("etop"));

    // Menu workflow
    let mut menu = MenuState::default();
    let act = menu.show(MenuKind::Main, 0, (120, 45), &mut cfg, &mut theme, &mut drawer, &cpu, &gpus, &procs);
    assert!(matches!(act, MenuAction::RedrawAll | MenuAction::RedrawOverlay));
    assert!(menu.active);
    let _ = menu.process("enter", (120, 45), &mut cfg, &mut theme, &mut drawer, &cpu, &gpus, &procs);
    assert_eq!(menu.current, Some(MenuKind::Options));
    let _ = menu.process("tab", (120, 45), &mut cfg, &mut theme, &mut drawer, &cpu, &gpus, &procs);
    let close_act = menu.process("escape", (120, 45), &mut cfg, &mut theme, &mut drawer, &cpu, &gpus, &procs);
    assert_eq!(close_act, MenuAction::RedrawAll);
    assert!(!menu.active);

    // Silence unused mut
    cpu.uptime_secs = 42.0;
    assert!(drawer.update_clock(true, 120, &cfg, &theme, &cpu));
}

#[test]
fn wide_graph_fills_full_width_and_smooth_odd_edge() {
    let cfg = Config::default();
    let mut theme = Theme::new(vec![]);
    theme.apply(&cfg);

    // Odd sample count (1 sample): leftmost braille cell must have empty left dot ("⢀" up / "⠈" down)
    let mut h1 = History::with_capacity(8);
    h1.push(0, 16);
    let mut g_up = Graph::new(10, 4, None, symbols::GraphSymbol::Braille, false, true, 0, 0);
    let mut out_up = String::new();
    g_up.render_into(&mut out_up, &h1, false, &theme);
    assert!(out_up.ends_with("⢀"), "expected single right dot on odd sample, got {out_up:?}");

    let mut g_dn = Graph::new(10, 4, None, symbols::GraphSymbol::Braille, true, true, 0, 0);
    let mut out_dn = String::new();
    g_dn.render_into(&mut out_dn, &h1, false, &theme);
    assert!(out_dn.contains("⠈"), "expected single top-right dot on inverted odd sample, got {out_dn:?}");

    // Wide terminal graph (> 128 cols, e.g. 160 cols = 320 samples) must have zero leading spaces
    let mut h_wide = History::with_capacity(400);
    for _ in 0..320 {
        h_wide.push(10, 400);
    }
    let mut g_wide = Graph::new(160, 4, None, symbols::GraphSymbol::Braille, true, true, 0, 0);
    let mut out_wide = String::new();
    g_wide.render_into(&mut out_wide, &h_wide, false, &theme);
    // First row of inverted graph (no_zero = true) must start immediately with braille dots, not spaces
    assert!(!out_wide.starts_with(' '), "wide graph unexpectedly cut off on the left");
}
