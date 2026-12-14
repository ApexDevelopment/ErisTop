#[macro_use]
mod log;
mod cli;
mod config;
mod data;
mod draw;
mod input;
mod menu;
mod platform;
mod term;
#[cfg(test)]
mod tests;
mod theme;

use std::env;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use config::{Config, PROC_SORT_OPTIONS};
use data::{CpuInfo, GpuCollection, MemInfo, NetState, ProcInfo, ProcState};
use draw::{DebugTimings, Drawer, get_min_size, proc_selection_move};
use input::{InputState, TextEdit};
use menu::{MenuAction, MenuKind, MenuState};
use platform::{Collector, PlatformCollector};
use term::{Terminal, fx, term_seq, write_frame};
use theme::Theme;

// ---------------------------------------------------------------------------
// Unix async-signal-safe self-pipe signal handler
// ---------------------------------------------------------------------------
#[cfg(unix)]
mod signals {
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static PIPE_WR: AtomicI32 = AtomicI32::new(-1);
    pub static QUIT_REQ: AtomicBool = AtomicBool::new(false);
    pub static RESIZE_REQ: AtomicBool = AtomicBool::new(false);
    pub static SUSPEND_REQ: AtomicBool = AtomicBool::new(false);
    pub static CONT_REQ: AtomicBool = AtomicBool::new(false);
    pub static RELOAD_REQ: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_signal(sig: libc::c_int) {
        let byte: u8 = match sig {
            libc::SIGINT | libc::SIGTERM => {
                QUIT_REQ.store(true, Ordering::SeqCst);
                b'Q'
            }
            libc::SIGWINCH => {
                RESIZE_REQ.store(true, Ordering::SeqCst);
                b'W'
            }
            libc::SIGTSTP => {
                SUSPEND_REQ.store(true, Ordering::SeqCst);
                b'Z'
            }
            libc::SIGCONT => {
                CONT_REQ.store(true, Ordering::SeqCst);
                b'C'
            }
            libc::SIGUSR2 => {
                RELOAD_REQ.store(true, Ordering::SeqCst);
                b'R'
            }
            _ => return,
        };
        let fd = PIPE_WR.load(Ordering::Relaxed);
        if fd >= 0 {
            let _ = unsafe { libc::write(fd, &byte as *const u8 as *const libc::c_void, 1) };
        }
    }

    pub struct SignalPipe {
        pub read_fd: i32,
        write_fd: i32,
    }

    impl SignalPipe {
        pub fn install() -> Result<Self, String> {
            let mut fds = [0i32; 2];
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                return Err("Failed to create signal pipe".into());
            }
            for &fd in &fds {
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFL);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                    }
                    let fdflags = libc::fcntl(fd, libc::F_GETFD);
                    if fdflags >= 0 {
                        libc::fcntl(fd, libc::F_SETFD, fdflags | libc::FD_CLOEXEC);
                    }
                }
            }
            PIPE_WR.store(fds[1], Ordering::SeqCst);

            unsafe {
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = handle_signal as *const () as usize;
                libc::sigemptyset(&mut sa.sa_mask);
                sa.sa_flags = 0;

                for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGWINCH, libc::SIGTSTP, libc::SIGCONT, libc::SIGUSR2] {
                    libc::sigaction(sig, &sa, std::ptr::null_mut());
                }
                libc::signal(libc::SIGPIPE, libc::SIG_IGN);
            }

            Ok(Self { read_fd: fds[0], write_fd: fds[1] })
        }

        pub fn drain(&self) {
            let mut buf = [0u8; 64];
            loop {
                let n = unsafe { libc::read(self.read_fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
                if n <= 0 {
                    break;
                }
            }
        }
    }

    impl Drop for SignalPipe {
        fn drop(&mut self) {
            PIPE_WR.store(-1, Ordering::SeqCst);
            unsafe {
                libc::close(self.read_fd);
                libc::close(self.write_fd);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------
struct App {
    cfg: Config,
    theme: Theme,
    term: Terminal,
    collector: PlatformCollector,
    cpu: CpuInfo,
    gpus: GpuCollection,
    mem: MemInfo,
    net: NetState,
    procs: ProcState,
    drawer: Drawer,
    input: InputState,
    menu: MenuState,
    debug: bool,
    timings: DebugTimings,
    conf_dir: Option<PathBuf>,
    custom_themes_dir: Option<PathBuf>,

    // Rendering & scheduling state
    frame_buf: String,
    last_base_frame: String,
    dimmed_bg: String,
    too_small: bool,
    force_redraw: bool,
    clear_next: bool,
    recollect_now: bool,
    quit: bool,
    last_click_time: Instant,
    last_click_row: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputResult {
    None,
    RedrawProc,
    RedrawCpu,
    RedrawMem,
    RedrawNet,
    ResizeAndRedraw,
    RecollectProcAndRedraw,
    OpenMenu(MenuKind, i32),
    ReloadConfig,
    Quit,
}

impl App {
    fn term_size(&self) -> (i32, i32) {
        (self.term.width, self.term.height)
    }

    fn check_min_size(&mut self) -> bool {
        let (min_w, min_h) = get_min_size(&self.cfg.shown_boxes, self.gpus.gpus.len(), &self.gpus.height_offsets);
        if self.term.width < min_w || self.term.height < min_h {
            self.too_small = true;
            Drawer::draw_too_small(&mut self.frame_buf, self.term.width, self.term.height, min_w, min_h);
            write_frame(&self.frame_buf, self.cfg.terminal_sync);
            true
        } else {
            let was = self.too_small;
            self.too_small = false;
            if was {
                self.clear_next = true;
                self.force_redraw = true;
            }
            false
        }
    }

    fn recalc_layout(&mut self) {
        self.drawer.calc_sizes(
            self.term.width,
            self.term.height,
            &self.cfg,
            &self.theme,
            &self.cpu,
            &self.gpus,
            &self.mem,
            &mut self.input,
        );
        self.force_redraw = true;
    }

    fn collect_all(&mut self) {
        let t_total = if self.debug { Some(Instant::now()) } else { None };
        let boxes = &self.cfg.shown_boxes;
        let show_cpu = boxes.contains("cpu");
        let show_mem = boxes.contains("mem");
        let show_net = boxes.contains("net");
        let show_proc = boxes.contains("proc");
        let show_any_gpu =
            !self.gpus.gpus.is_empty() && (boxes.contains("gpu") || (show_cpu && self.cfg.show_gpu_info != "Off"));

        // CPU
        if show_cpu {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            let max_w = self.drawer.cpu.width.max(self.term.width).max(60) as usize;
            self.collector.collect_cpu(&self.cfg, &mut self.cpu, max_w);
            if let Some(s) = t0 {
                self.timings.cpu[0] = s.elapsed().as_micros() as u64;
            }
        }

        // GPUs
        if show_any_gpu {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            let max_w = self.drawer.gpu.width.max(self.drawer.cpu.width).max(self.term.width).max(60) as usize;
            self.collector.collect_gpus(&self.cfg, &mut self.gpus, max_w);
            if let Some(s) = t0 {
                self.timings.gpu[0] = s.elapsed().as_micros() as u64;
            }
        }

        // Memory & Disks (also needed for total_mem in proc box)
        if show_mem || show_proc {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            let max_w = self.drawer.mem.width.max(40) as usize;
            self.collector.collect_mem(&self.cfg, &mut self.mem, max_w);
            if let Some(s) = t0 {
                self.timings.mem[0] = s.elapsed().as_micros() as u64;
            }
        }

        // Network
        if show_net {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            let max_w = self.drawer.net.width.max(40) as usize;
            self.collector.collect_net(&self.cfg, &mut self.net, max_w);
            if let Some(s) = t0 {
                self.timings.net[0] = s.elapsed().as_micros() as u64;
            }
        }

        // Processes
        if show_proc {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            let max_w = self.drawer.proc.width.max(44) as usize;
            self.collector.collect_procs(&self.cfg, &mut self.procs, self.mem.total_mem, max_w);
            self.procs.post_process(&mut self.cfg, false, self.drawer.proc.select_max);
            if let Some(s) = t0 {
                self.timings.proc[0] = s.elapsed().as_micros() as u64;
            }
        }

        if let Some(s) = t_total {
            self.timings.total[0] = s.elapsed().as_micros() as u64;
        }
    }

    fn render_base_boxes(&mut self, force_redraw: bool, data_same: bool, clear_first: bool) {
        let t_total = if self.debug { Some(Instant::now()) } else { None };
        self.frame_buf.clear();
        if clear_first {
            self.frame_buf.push_str(&self.theme.colors.main_bg);
            self.frame_buf.push_str(term_seq::CLEAR);
        }

        if self.cfg.shown_boxes.trim().is_empty() {
            self.drawer.draw_empty_screen(
                &mut self.frame_buf,
                self.term.width,
                self.term.height,
                &self.cfg,
                &self.theme,
            );
            if let Some(s) = t_total {
                self.timings.total[1] = s.elapsed().as_micros() as u64;
            }
            return;
        }

        // CPU
        if self.drawer.cpu.shown {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            self.drawer.draw_cpu(
                &mut self.frame_buf,
                self.term.width,
                &self.cfg,
                &self.theme,
                &self.cpu,
                &self.gpus,
                &mut self.input,
                force_redraw,
                data_same,
            );
            if let Some(s) = t0 {
                self.timings.cpu[1] = s.elapsed().as_micros() as u64;
            }
        }

        // Dedicated GPU panels
        if self.drawer.gpu.shown > 0 {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            let panels: Vec<usize> = self.drawer.gpu.shown_panels.clone();
            for (slot, gpu_idx) in panels.into_iter().enumerate() {
                if let Some(gpu) = self.gpus.gpus.get(gpu_idx) {
                    self.drawer.draw_gpu(
                        &mut self.frame_buf,
                        gpu,
                        slot,
                        &self.cfg,
                        &self.theme,
                        force_redraw,
                        data_same,
                    );
                }
            }
            if let Some(s) = t0 {
                self.timings.gpu[1] = s.elapsed().as_micros() as u64;
            }
        }

        // MEM
        if self.drawer.mem.shown {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            self.drawer.draw_mem(
                &mut self.frame_buf,
                &self.cfg,
                &self.theme,
                &self.mem,
                &mut self.input,
                force_redraw,
                data_same,
            );
            if let Some(s) = t0 {
                self.timings.mem[1] = s.elapsed().as_micros() as u64;
            }
        }

        // NET
        if self.drawer.net.shown {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            self.drawer.draw_net(
                &mut self.frame_buf,
                &self.cfg,
                &self.theme,
                &mut self.net,
                &mut self.input,
                force_redraw,
                data_same,
            );
            if let Some(s) = t0 {
                self.timings.net[1] = s.elapsed().as_micros() as u64;
            }
        }

        // PROC
        if self.drawer.proc.shown {
            let t0 = if self.debug { Some(Instant::now()) } else { None };
            self.drawer.draw_proc(
                &mut self.frame_buf,
                &mut self.cfg,
                &self.theme,
                &mut self.procs,
                self.mem.total_mem,
                &mut self.input,
                force_redraw,
                data_same,
            );
            if let Some(s) = t0 {
                self.timings.proc[1] = s.elapsed().as_micros() as u64;
            }
        }

        // Clock
        if self.drawer.cpu.shown {
            self.drawer.update_clock(force_redraw, self.term.width, &self.cfg, &self.theme, &self.cpu);
            if !self.drawer.clock_cache.is_empty() {
                self.frame_buf.push_str(&self.drawer.clock_cache);
            }
        }

        if let Some(s) = t_total {
            self.timings.total[1] = s.elapsed().as_micros() as u64;
        }

        if self.debug {
            self.drawer.draw_debug_overlay(&mut self.frame_buf, &self.cfg, &self.theme, &self.timings);
        }
    }

    fn rebuild_dimmed_bg(&mut self) {
        self.dimmed_bg.clear();
        self.dimmed_bg.push_str(&self.theme.colors.main_bg);
        self.dimmed_bg.push_str(term_seq::CLEAR);
        self.dimmed_bg.push_str(&self.theme.colors.inactive_fg);
        fx::uncolor_into(&self.last_base_frame, &mut self.dimmed_bg);
        self.dimmed_bg.push_str(&self.theme.colors.reset);
    }

    fn flush_full_frame(&mut self, force_redraw: bool, data_same: bool, clear_first: bool) {
        if self.check_min_size() {
            return;
        }
        if self.menu.active {
            // Render complete base frame so dimmed backdrop never drops box outlines
            self.render_base_boxes(true, data_same, true);
            self.last_base_frame.clone_from(&self.frame_buf);
            self.rebuild_dimmed_bg();
            self.frame_buf.clear();
            self.frame_buf.push_str(&self.dimmed_bg);
            self.frame_buf.push_str(&self.menu.overlay);
        } else {
            self.render_base_boxes(force_redraw, data_same, clear_first);
            if clear_first || force_redraw {
                self.last_base_frame.clone_from(&self.frame_buf);
            }
        }
        write_frame(&self.frame_buf, self.cfg.terminal_sync);
    }

    fn flush_menu_overlay(&mut self) {
        if self.dimmed_bg.is_empty() {
            // Capture full base screen so dimmed backdrop is always complete
            self.render_base_boxes(true, true, true);
            self.last_base_frame.clone_from(&self.frame_buf);
            self.rebuild_dimmed_bg();
        }
        self.frame_buf.clear();
        self.frame_buf.push_str(&self.dimmed_bg);
        self.frame_buf.push_str(&self.menu.overlay);
        write_frame(&self.frame_buf, self.cfg.terminal_sync);
    }

    fn open_menu(&mut self, kind: MenuKind, signal: i32) {
        // Ensure full base screen is captured cleanly for the dimmed background
        self.render_base_boxes(true, true, true);
        self.last_base_frame.clone_from(&self.frame_buf);
        self.rebuild_dimmed_bg();

        let ts = self.term_size();
        let action = self.menu.show(
            kind,
            signal,
            ts,
            &mut self.cfg,
            &mut self.theme,
            &mut self.drawer,
            &self.cpu,
            &self.gpus,
            &self.procs,
        );
        self.apply_menu_action(action);
    }

    fn apply_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::None => {}
            MenuAction::Quit => {
                self.quit = true;
            }
            MenuAction::RedrawOverlay => {
                self.flush_menu_overlay();
            }
            MenuAction::MouseToggled(enabled) => {
                self.term.set_mouse(enabled);
                self.flush_menu_overlay();
            }
            MenuAction::ThemeChanged => {
                self.theme.apply(&self.cfg);
                self.drawer.invalidate_banner();
                self.recalc_layout();
                self.render_base_boxes(true, true, true);
                self.last_base_frame.clone_from(&self.frame_buf);
                self.rebuild_dimmed_bg();
                if self.menu.active {
                    self.menu.redraw = true;
                    let ts = self.term_size();
                    let _ = self.menu.process(
                        "",
                        ts,
                        &mut self.cfg,
                        &mut self.theme,
                        &mut self.drawer,
                        &self.cpu,
                        &self.gpus,
                        &self.procs,
                    );
                    self.flush_menu_overlay();
                } else {
                    write_frame(&self.frame_buf, self.cfg.terminal_sync);
                }
            }
            MenuAction::RecollectAndRedraw => {
                self.collector.refresh_core_mapping(&self.cfg);
                self.recalc_layout();
                self.collect_all();
                self.render_base_boxes(true, false, true);
                self.last_base_frame.clone_from(&self.frame_buf);
                self.rebuild_dimmed_bg();
                if self.menu.active {
                    self.flush_menu_overlay();
                } else {
                    write_frame(&self.frame_buf, self.cfg.terminal_sync);
                }
            }
            MenuAction::RedrawAll => {
                if !self.menu.active {
                    self.dimmed_bg.clear();
                    self.recalc_layout();
                    self.flush_full_frame(true, true, true);
                } else {
                    self.flush_menu_overlay();
                }
            }
        }
    }

    fn reload_config(&mut self) {
        if let Some(path) = self.cfg.conf_file.clone() {
            let warnings = self.cfg.load_file(&path);
            for w in warnings {
                log_warn!("Config reload: {w}");
            }
        }
        if !self.debug {
            log::set_level_str(&self.cfg.log_level);
        }
        self.cfg.lowcolor = !self.cfg.truecolor;
        self.theme =
            Theme::new(config::default_theme_search_dirs(self.custom_themes_dir.as_deref(), self.conf_dir.as_deref()));
        self.theme.apply(&self.cfg);
        self.term.set_mouse(!self.cfg.disable_mouse);
        self.collector.refresh_core_mapping(&self.cfg);
        self.drawer.invalidate_banner();
        self.recalc_layout();
        self.collect_all();
        self.flush_full_frame(true, false, true);
    }

    fn nth_visible_proc(&self, zero_based: usize) -> Option<&ProcInfo> {
        let tree = self.cfg.proc_tree;
        let len = self.procs.procs.len();
        self.procs.procs.iter().filter(|p| !p.filtered && !(tree && p.tree_index == len)).nth(zero_based)
    }

    fn current_target_pid(&self) -> i32 {
        if self.cfg.selected_pid > 0 {
            self.cfg.selected_pid
        } else if self.cfg.show_detailed && self.cfg.detailed_pid > 0 {
            self.cfg.detailed_pid
        } else {
            0
        }
    }

    fn handle_too_small_key(&mut self, key: &str) {
        if matches!(key, "q" | "escape") {
            self.quit = true;
            return;
        }
        let box_name = match key {
            "1" => Some("cpu"),
            "2" => Some("mem"),
            "3" => Some("net"),
            "4" => Some("proc"),
            "5" => Some("gpu0"),
            "6" => Some("gpu1"),
            "7" => Some("gpu2"),
            "8" => Some("gpu3"),
            "9" => Some("gpu4"),
            "0" => Some("gpu5"),
            _ => None,
        };
        if let Some(bname) = box_name
            && let Some(pos) = self.cfg.current_boxes.iter().position(|b| b == bname)
        {
            self.cfg.current_boxes.remove(pos);
            self.cfg.shown_boxes = self.cfg.current_boxes.join(" ");
            self.cfg.write_new = true;
            if !self.check_min_size() {
                self.recalc_layout();
                self.collect_all();
                self.flush_full_frame(true, false, true);
            }
        }
    }

    fn handle_key(&mut self, key: &str) -> InputResult {
        if key.is_empty() {
            return InputResult::None;
        }
        self.input.record_key(key);

        if key == "mouse_release" {
            self.input.dragging_scroll = false;
            return InputResult::None;
        }

        // Active process filter input mode captures all keys
        if self.cfg.proc_filtering {
            return match key {
                "escape" => {
                    self.cfg.proc_filter = self.input.old_filter.clone();
                    self.cfg.proc_filtering = false;
                    self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                    self.drawer.proc.redraw = true;
                    InputResult::RedrawProc
                }
                "enter" | "down" | "mouse_click" => {
                    self.cfg.proc_filtering = false;
                    self.drawer.proc.redraw = true;
                    InputResult::RedrawProc
                }
                _ => {
                    if self.input.filter_edit.command(key) {
                        self.cfg.proc_filter = self.input.filter_edit.text.clone();
                        self.cfg.proc_start = 0;
                        self.cfg.proc_selected = 0;
                        self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                        self.drawer.proc.redraw = true;
                        InputResult::RedrawProc
                    } else {
                        InputResult::None
                    }
                }
            };
        }

        let vim = self.cfg.vim_keys;

        // Global shortcuts
        match key {
            "q" => return InputResult::Quit,
            "escape" | "m" => return InputResult::OpenMenu(MenuKind::Main, 0),
            "f1" | "?" => return InputResult::OpenMenu(MenuKind::Help, 0),
            "h" if !vim => return InputResult::OpenMenu(MenuKind::Help, 0),
            "H" if vim => return InputResult::OpenMenu(MenuKind::Help, 0),
            "f2" | "o" => return InputResult::OpenMenu(MenuKind::Options, 0),
            "ctrl_r" => return InputResult::ReloadConfig,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "0" => {
                let bname = match key {
                    "1" => "cpu",
                    "2" => "mem",
                    "3" => "net",
                    "4" => "proc",
                    "5" => "gpu0",
                    "6" => "gpu1",
                    "7" => "gpu2",
                    "8" => "gpu3",
                    "9" => "gpu4",
                    "0" => "gpu5",
                    _ => unreachable!(),
                };
                if let Some(rest) = bname.strip_prefix("gpu") {
                    let idx: usize = rest.parse().unwrap_or(99);
                    if idx >= self.gpus.gpus.len() {
                        return InputResult::None;
                    }
                }
                if self.cfg.toggle_box(bname, self.term_size(), self.gpus.gpus.len(), &self.gpus.height_offsets) {
                    self.cfg.current_preset = None;
                    return InputResult::ResizeAndRedraw;
                }
                return InputResult::None;
            }
            "p" | "P" if self.cfg.disable_presets == "Off" && self.cfg.preset_list.len() > 1 => {
                let len = self.cfg.preset_list.len();
                let start_idx = self.cfg.current_preset.unwrap_or(0);
                for step in 1..=len {
                    let next = if key == "p" { (start_idx + step) % len } else { (start_idx + len - step) % len };
                    let preset_str = self.cfg.preset_list[next].clone();
                    if self.cfg.apply_preset(
                        &preset_str,
                        self.term_size(),
                        self.gpus.gpus.len(),
                        &self.gpus.height_offsets,
                    ) {
                        self.cfg.current_preset = Some(next);
                        return InputResult::ResizeAndRedraw;
                    }
                }
                return InputResult::None;
            }
            _ => {}
        }

        // Scrollbar drag continuation
        if self.input.dragging_scroll && key == "mouse_drag" && self.drawer.proc.shown {
            let show_det = self.cfg.show_detailed
                && self.procs.detailed.last_pid as i32 == self.cfg.detailed_pid
                && self.cfg.detailed_pid > 0;
            let py = if show_det { self.drawer.proc.y + 8 } else { self.drawer.proc.y };
            let rel_y = (self.input.mouse_pos[1] - (py + 2)).max(0);
            let cmd = format!("mousey{rel_y}");
            if proc_selection_move(&cmd, &mut self.cfg, &mut self.drawer, self.procs.numpids as i32) >= 0 {
                return InputResult::RedrawProc;
            }
            return InputResult::None;
        }

        // Mouse clicks inside PROC box (list rows, double-click, tree prefix, scrollbar)
        if key == "mouse_click" && self.drawer.proc.shown {
            let [mx, my] = self.input.mouse_pos;
            let show_det = self.cfg.show_detailed
                && self.procs.detailed.last_pid as i32 == self.cfg.detailed_pid
                && self.cfg.detailed_pid > 0;
            let px = self.drawer.proc.x;
            let py = if show_det { self.drawer.proc.y + 8 } else { self.drawer.proc.y };
            let pw = self.drawer.proc.width;
            let ph = if show_det { self.drawer.proc.height - 8 } else { self.drawer.proc.height };

            if mx > px && mx < px + pw - 1 && my > py && my < py + ph - 1 {
                // Scrollbar column
                if mx == px + pw - 2 && self.procs.numpids as i32 > self.drawer.proc.select_max {
                    if my == py + 1 {
                        if proc_selection_move(
                            "mouse_scroll_up",
                            &mut self.cfg,
                            &mut self.drawer,
                            self.procs.numpids as i32,
                        ) >= 0
                        {
                            return InputResult::RedrawProc;
                        }
                    } else if my == py + ph - 2 {
                        if proc_selection_move(
                            "mouse_scroll_down",
                            &mut self.cfg,
                            &mut self.drawer,
                            self.procs.numpids as i32,
                        ) >= 0
                        {
                            return InputResult::RedrawProc;
                        }
                    } else if my >= py + 2 && my < py + ph - 2 {
                        self.input.dragging_scroll = true;
                        let cmd = format!("mousey{}", my - (py + 2));
                        if proc_selection_move(&cmd, &mut self.cfg, &mut self.drawer, self.procs.numpids as i32) >= 0 {
                            return InputResult::RedrawProc;
                        }
                    }
                    return InputResult::None;
                }

                // Process list rows
                let row = my - (py + 1); // 1-based row index
                let max_rows = (if show_det {
                    self.drawer.proc.select_max - if self.cfg.proc_banner_shown { 9 } else { 8 }
                } else {
                    self.drawer.proc.select_max - if self.cfg.proc_banner_shown { 1 } else { 0 }
                })
                .max(1);
                if row >= 1 && row <= max_rows {
                    let abs_idx = (self.cfg.proc_start + row - 1) as usize;
                    if let Some(p) = self.nth_visible_proc(abs_idx) {
                        let pid = p.pid;
                        let name = p.name.clone();
                        let prefix_len = term::char_count(&p.prefix) as i32;
                        let now = Instant::now();
                        let is_double = row == self.last_click_row
                            && now.duration_since(self.last_click_time) < Duration::from_millis(500);
                        self.last_click_time = now;
                        self.last_click_row = row;

                        // Tree prefix click toggles collapse/expand
                        if self.cfg.proc_tree && prefix_len > 0 && mx >= px + 2 && mx <= px + 2 + prefix_len + 3 {
                            self.procs.collapse_pid = Some(pid);
                            self.procs.expand_pid = Some(pid);
                            self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                            self.drawer.proc.redraw = true;
                            return InputResult::RedrawProc;
                        }

                        if is_double && self.cfg.proc_selected == row {
                            self.cfg.selected_pid = pid as i32;
                            self.cfg.selected_name = name;
                            return self.toggle_detailed_view();
                        }

                        if self.cfg.follow_process && !self.cfg.pause_proc_list {
                            self.cfg.follow_process = false;
                            self.cfg.followed_pid = 0;
                            self.cfg.proc_followed = 0;
                        }
                        self.cfg.proc_selected = row;
                        self.cfg.selected_pid = pid as i32;
                        self.cfg.selected_name = name;
                        self.drawer.proc.redraw = true;
                        return InputResult::RedrawProc;
                    }
                }
            }
        }

        // Tree node collapse/expand when a process is selected/focused in tree mode
        let proc_tree_focused = self.drawer.proc.shown
            && self.cfg.proc_tree
            && (self.cfg.proc_selected > 0
                || (self.cfg.follow_process && self.cfg.followed_pid == self.cfg.detailed_pid));

        if proc_tree_focused && matches!(key, "+" | "=" | "-" | "space" | "C") {
            let pid = self.current_target_pid();
            if pid > 0 {
                let u_pid = pid as u32;
                match key {
                    "+" | "=" => {
                        self.procs.expand_pid = Some(u_pid);
                        self.procs.collapse_pid = None;
                    }
                    "-" => {
                        self.procs.collapse_pid = Some(u_pid);
                        self.procs.expand_pid = None;
                    }
                    "space" => {
                        self.procs.collapse_pid = Some(u_pid);
                        self.procs.expand_pid = Some(u_pid);
                    }
                    "C" => {
                        self.procs.toggle_children_pid = Some(u_pid);
                    }
                    _ => {}
                }
                self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                self.drawer.proc.redraw = true;
                return InputResult::RedrawProc;
            }
        }

        // CPU update_ms timer adjustments (+/-)
        if self.drawer.cpu.shown && matches!(key, "+" | "=" | "-") {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let step = if now_ms.saturating_sub(self.input.last_timer_press_ms) < 150 && self.input.all_history_eq(key)
            {
                1000
            } else {
                100
            };
            self.input.last_timer_press_ms = now_ms;
            let delta = if key == "-" { -step } else { step };
            let next = (self.cfg.update_ms + delta).clamp(100, 86_400_000);
            if next != self.cfg.update_ms {
                self.cfg.update_ms = next;
                self.cfg.write_new = true;
                self.drawer.cpu.redraw = true;
                return InputResult::RedrawCpu;
            }
            return InputResult::None;
        }

        // MEM box shortcuts
        if self.drawer.mem.shown {
            match key {
                "i" => {
                    self.cfg.io_mode = !self.cfg.io_mode;
                    self.cfg.write_new = true;
                    self.drawer.mem.redraw = true;
                    return InputResult::RedrawMem;
                }
                "d" => {
                    self.cfg.show_disks = !self.cfg.show_disks;
                    self.cfg.write_new = true;
                    return InputResult::ResizeAndRedraw;
                }
                _ => {}
            }
        }

        // NET box shortcuts
        if self.drawer.net.shown {
            match key {
                "b" | "n" if self.net.interfaces.len() > 1 => {
                    let cur = self.net.interfaces.iter().position(|i| i == &self.net.selected_iface).unwrap_or(0);
                    let len = self.net.interfaces.len();
                    let next = if key == "n" { (cur + 1) % len } else { (cur + len - 1) % len };
                    self.net.selected_iface = self.net.interfaces[next].clone();
                    self.net.max_count_down = [0, 0];
                    self.net.max_count_up = [0, 0];
                    if self.cfg.net_auto {
                        self.net.rescale = true;
                        self.net.ensure_selected_and_scale(&self.cfg);
                    }
                    self.drawer.net.redraw = true;
                    return InputResult::RedrawNet;
                }
                "y" => {
                    self.cfg.net_sync = !self.cfg.net_sync;
                    self.cfg.write_new = true;
                    if self.cfg.net_auto {
                        self.net.rescale = true;
                        self.net.ensure_selected_and_scale(&self.cfg);
                    }
                    self.drawer.net.redraw = true;
                    return InputResult::RedrawNet;
                }
                "a" => {
                    self.cfg.net_auto = !self.cfg.net_auto;
                    self.cfg.write_new = true;
                    if self.cfg.net_auto {
                        self.net.rescale = true;
                        self.net.ensure_selected_and_scale(&self.cfg);
                    }
                    self.drawer.net.redraw = true;
                    return InputResult::RedrawNet;
                }
                "z" => {
                    self.net.toggle_zero();
                    self.drawer.net.redraw = true;
                    return InputResult::RedrawNet;
                }
                _ => {}
            }
        }

        // PROC box shortcuts
        if self.drawer.proc.shown {
            match key {
                "f" | "/" => {
                    self.input.old_filter = self.cfg.proc_filter.clone();
                    self.input.filter_edit = TextEdit::new(self.cfg.proc_filter.clone(), false);
                    self.cfg.proc_filtering = true;
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "delete" if !self.cfg.proc_filter.is_empty() => {
                    self.cfg.proc_filter.clear();
                    self.cfg.proc_start = 0;
                    self.cfg.proc_selected = 0;
                    self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "left" | "right" => {
                    return self.cycle_proc_sort(key == "right");
                }
                "h" | "l" if vim => {
                    return self.cycle_proc_sort(key == "l");
                }
                "r" => {
                    self.cfg.proc_reversed = !self.cfg.proc_reversed;
                    self.cfg.write_new = true;
                    self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "e" => {
                    self.cfg.proc_tree = !self.cfg.proc_tree;
                    self.cfg.write_new = true;
                    self.cfg.proc_start = 0;
                    self.cfg.proc_selected = 0;
                    self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "E" if self.cfg.proc_tree => {
                    self.procs.collapse_all_req = true;
                    self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "u" => {
                    self.cfg.pause_proc_list = !self.cfg.pause_proc_list;
                    if !self.cfg.pause_proc_list {
                        self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
                    }
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "c" => {
                    self.cfg.proc_per_core = !self.cfg.proc_per_core;
                    self.cfg.write_new = true;
                    return InputResult::RecollectProcAndRedraw;
                }
                "%" => {
                    self.cfg.proc_mem_bytes = !self.cfg.proc_mem_bytes;
                    self.cfg.write_new = true;
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "F" => {
                    let pid = self.current_target_pid();
                    if self.cfg.follow_process && (pid == 0 || pid == self.cfg.followed_pid) {
                        self.cfg.follow_process = false;
                        self.cfg.followed_pid = 0;
                        self.cfg.proc_followed = 0;
                    } else if pid > 0 {
                        self.cfg.follow_process = true;
                        self.cfg.followed_pid = pid;
                        self.cfg.update_following = true;
                    }
                    self.drawer.proc.redraw = true;
                    return InputResult::RedrawProc;
                }
                "enter" | "info_enter" => {
                    return self.toggle_detailed_view();
                }
                "t" if self.current_target_pid() > 0 => {
                    #[cfg(unix)]
                    let sig = libc::SIGTERM;
                    #[cfg(not(unix))]
                    let sig = 15;
                    return InputResult::OpenMenu(MenuKind::SignalSend, sig);
                }
                "k" if !vim && self.current_target_pid() > 0 => {
                    #[cfg(unix)]
                    let sig = libc::SIGKILL;
                    #[cfg(not(unix))]
                    let sig = 9;
                    return InputResult::OpenMenu(MenuKind::SignalSend, sig);
                }
                "K" if vim && self.current_target_pid() > 0 => {
                    #[cfg(unix)]
                    let sig = libc::SIGKILL;
                    #[cfg(not(unix))]
                    let sig = 9;
                    return InputResult::OpenMenu(MenuKind::SignalSend, sig);
                }
                "s" if self.current_target_pid() > 0 => {
                    return InputResult::OpenMenu(MenuKind::SignalChoose, 0);
                }
                "N" if self.current_target_pid() > 0 => {
                    return InputResult::OpenMenu(MenuKind::Renice, 0);
                }
                "up" | "down" | "page_up" | "page_down" | "home" | "end" | "mouse_scroll_up" | "mouse_scroll_down" => {
                    if proc_selection_move(key, &mut self.cfg, &mut self.drawer, self.procs.numpids as i32) >= 0 {
                        return InputResult::RedrawProc;
                    }
                }
                "j" | "k" | "g" | "G"
                    if vim
                        && proc_selection_move(key, &mut self.cfg, &mut self.drawer, self.procs.numpids as i32)
                            >= 0 =>
                {
                    return InputResult::RedrawProc;
                }
                _ => {}
            }
        }

        InputResult::None
    }

    fn cycle_proc_sort(&mut self, forward: bool) -> InputResult {
        let cur = PROC_SORT_OPTIONS.iter().position(|&s| s == self.cfg.proc_sorting).unwrap_or(0);
        let len = PROC_SORT_OPTIONS.len();
        let next = if forward { (cur + 1) % len } else { (cur + len - 1) % len };
        self.cfg.proc_sorting = PROC_SORT_OPTIONS[next].to_string();
        self.cfg.write_new = true;
        self.procs.post_process(&mut self.cfg, true, self.drawer.proc.select_max);
        self.drawer.proc.redraw = true;
        InputResult::RedrawProc
    }

    fn toggle_detailed_view(&mut self) -> InputResult {
        if self.cfg.show_detailed && (self.cfg.selected_pid == 0 || self.cfg.selected_pid == self.cfg.detailed_pid) {
            self.cfg.show_detailed = false;
            self.cfg.restore_detailed_pid = self.cfg.detailed_pid;
            self.cfg.detailed_pid = 0;
            if self.cfg.proc_follow_detailed && self.cfg.follow_process {
                self.cfg.follow_process = false;
                self.cfg.followed_pid = 0;
                self.cfg.proc_followed = 0;
            }
            self.drawer.proc.redraw = true;
            return InputResult::RedrawProc;
        }
        if self.cfg.selected_pid > 0 {
            self.cfg.detailed_pid = self.cfg.selected_pid;
            self.cfg.show_detailed = true;
            self.cfg.proc_last_selected = self.cfg.proc_selected;
            self.cfg.proc_selected = 0;
            if self.cfg.proc_follow_detailed {
                self.cfg.follow_process = true;
                self.cfg.followed_pid = self.cfg.detailed_pid;
                self.cfg.update_following = true;
            }
            self.drawer.proc.redraw = true;
            return InputResult::RecollectProcAndRedraw;
        }
        InputResult::None
    }

    fn apply_input_result(&mut self, res: InputResult) {
        match res {
            InputResult::None => {}
            InputResult::Quit => {
                self.quit = true;
            }
            InputResult::OpenMenu(kind, sig) => {
                self.open_menu(kind, sig);
            }
            InputResult::ReloadConfig => {
                self.reload_config();
            }
            InputResult::ResizeAndRedraw => {
                if !self.check_min_size() {
                    self.recalc_layout();
                    self.collect_all();
                    self.flush_full_frame(true, false, true);
                }
            }
            InputResult::RecollectProcAndRedraw => {
                let max_w = self.drawer.proc.width.max(44) as usize;
                self.collector.collect_procs(&self.cfg, &mut self.procs, self.mem.total_mem, max_w);
                self.procs.post_process(&mut self.cfg, false, self.drawer.proc.select_max);
                self.frame_buf.clear();
                self.drawer.draw_proc(
                    &mut self.frame_buf,
                    &mut self.cfg,
                    &self.theme,
                    &mut self.procs,
                    self.mem.total_mem,
                    &mut self.input,
                    true,
                    false,
                );
                write_frame(&self.frame_buf, self.cfg.terminal_sync);
            }
            InputResult::RedrawProc => {
                self.frame_buf.clear();
                self.drawer.draw_proc(
                    &mut self.frame_buf,
                    &mut self.cfg,
                    &self.theme,
                    &mut self.procs,
                    self.mem.total_mem,
                    &mut self.input,
                    self.drawer.proc.redraw,
                    true,
                );
                write_frame(&self.frame_buf, self.cfg.terminal_sync);
            }
            InputResult::RedrawCpu => {
                self.frame_buf.clear();
                self.drawer.draw_cpu(
                    &mut self.frame_buf,
                    self.term.width,
                    &self.cfg,
                    &self.theme,
                    &self.cpu,
                    &self.gpus,
                    &mut self.input,
                    true,
                    true,
                );
                if self.drawer.cpu.shown {
                    self.drawer.update_clock(true, self.term.width, &self.cfg, &self.theme, &self.cpu);
                    self.frame_buf.push_str(&self.drawer.clock_cache);
                }
                write_frame(&self.frame_buf, self.cfg.terminal_sync);
            }
            InputResult::RedrawMem => {
                self.frame_buf.clear();
                self.drawer.draw_mem(
                    &mut self.frame_buf,
                    &self.cfg,
                    &self.theme,
                    &self.mem,
                    &mut self.input,
                    true,
                    true,
                );
                write_frame(&self.frame_buf, self.cfg.terminal_sync);
            }
            InputResult::RedrawNet => {
                self.frame_buf.clear();
                self.drawer.draw_net(
                    &mut self.frame_buf,
                    &self.cfg,
                    &self.theme,
                    &mut self.net,
                    &mut self.input,
                    true,
                    true,
                );
                write_frame(&self.frame_buf, self.cfg.terminal_sync);
            }
        }
    }

    fn process_raw_input(&mut self, bytes: &[u8]) {
        let mut offset = 0;
        while offset < bytes.len() && !self.quit {
            let decoded = self.input.decode_raw(
                &bytes[offset..],
                self.cfg.proc_filtering,
                self.menu.active,
                &self.menu.mouse_mappings,
            );
            let Some((key, consumed)) = decoded else {
                break;
            };
            offset += consumed.max(1);
            if key.is_empty() {
                continue;
            }
            if self.too_small {
                self.handle_too_small_key(&key);
            } else if self.menu.active {
                let ts = self.term_size();
                let action = self.menu.process(
                    &key,
                    ts,
                    &mut self.cfg,
                    &mut self.theme,
                    &mut self.drawer,
                    &self.cpu,
                    &self.gpus,
                    &self.procs,
                );
                self.apply_menu_action(action);
            } else {
                let res = self.handle_key(&key);
                self.apply_input_result(res);
            }
        }
    }
}

fn detect_tty_mode(cli: &cli::CliArgs, cfg: &Config, tty_name: &str) -> bool {
    if let Some(forced) = cli.force_tty {
        return forced;
    }
    if cfg.force_tty {
        return true;
    }
    if tty_name.starts_with("/dev/tty") && tty_name.as_bytes().get(8).is_some_and(|b| b.is_ascii_digit()) {
        return true;
    }
    env::var("TERM").is_ok_and(|t| t == "linux")
}

#[cfg(unix)]
fn run_event_loop(app: &mut App, sig_pipe: &signals::SignalPipe) {
    use std::sync::atomic::Ordering;

    let mut read_buf = [0u8; 256];
    let mut next_collect = Instant::now() + Duration::from_millis(app.cfg.update_ms.max(100) as u64);
    let mut last_clock_check = Instant::now();

    while !app.quit {
        if signals::QUIT_REQ.load(Ordering::SeqCst) {
            app.quit = true;
            break;
        }

        // Handle suspend (Ctrl+Z / SIGTSTP) safely outside signal handler
        if signals::SUSPEND_REQ.swap(false, Ordering::SeqCst) {
            app.term.suspend();
            unsafe {
                libc::kill(libc::getpid(), libc::SIGSTOP);
            }
            // Execution resumes here on SIGCONT
            signals::CONT_REQ.store(false, Ordering::SeqCst);
            app.term.resume(!app.cfg.disable_mouse);
            if !app.check_min_size() {
                app.recalc_layout();
                app.collect_all();
                app.flush_full_frame(true, false, true);
            }
            next_collect = Instant::now() + Duration::from_millis(app.cfg.update_ms.max(100) as u64);
            continue;
        }

        if signals::CONT_REQ.swap(false, Ordering::SeqCst) {
            app.term.resume(!app.cfg.disable_mouse);
            if !app.check_min_size() {
                app.recalc_layout();
                app.flush_full_frame(true, true, true);
            }
        }

        if signals::RELOAD_REQ.swap(false, Ordering::SeqCst) {
            app.reload_config();
            next_collect = Instant::now() + Duration::from_millis(app.cfg.update_ms.max(100) as u64);
        }

        if signals::RESIZE_REQ.swap(false, Ordering::SeqCst) && app.term.refresh() && !app.check_min_size() {
            app.recalc_layout();
            if app.menu.active {
                app.menu.redraw = true;
                let ts = app.term_size();
                let action = app.menu.process(
                    "",
                    ts,
                    &mut app.cfg,
                    &mut app.theme,
                    &mut app.drawer,
                    &app.cpu,
                    &app.gpus,
                    &app.procs,
                );
                app.render_base_boxes(true, true, true);
                app.last_base_frame.clone_from(&app.frame_buf);
                app.rebuild_dimmed_bg();
                app.apply_menu_action(action);
            } else {
                app.flush_full_frame(true, true, true);
            }
        }

        // Compute optimal sleep timeout until next collection or 1-second clock tick
        let now = Instant::now();
        let until_collect = next_collect.saturating_duration_since(now);
        let clock_active =
            !app.too_small && !app.menu.active && app.drawer.cpu.shown && !app.cfg.clock_format.is_empty();
        let wait_dur = if clock_active {
            let until_clock = Duration::from_secs(1).saturating_sub(now.saturating_duration_since(last_clock_check));
            until_collect.min(until_clock)
        } else {
            until_collect
        };
        let timeout_ms = wait_dur.as_millis().min(i32::MAX as u128) as i32;

        let mut pfds = [
            libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: sig_pipe.read_fd, events: libc::POLLIN, revents: 0 },
        ];
        let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms) };

        if rc > 0 {
            if (pfds[1].revents & libc::POLLIN) != 0 {
                sig_pipe.drain();
                continue;
            }
            if (pfds[0].revents & libc::POLLIN) != 0 {
                let n = unsafe {
                    libc::read(libc::STDIN_FILENO, read_buf.as_mut_ptr() as *mut libc::c_void, read_buf.len())
                };
                if n > 0 {
                    app.process_raw_input(&read_buf[..n as usize]);
                    if app.quit {
                        break;
                    }
                } else if n == 0 {
                    // EOF on stdin (e.g. closed PTY)
                    app.quit = true;
                    break;
                }
            }
            if (pfds[0].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                app.quit = true;
                break;
            }
        }

        // Data collection & full render on schedule
        let now = Instant::now();
        if now >= next_collect || app.recollect_now {
            app.recollect_now = false;
            let interval = Duration::from_millis(app.cfg.update_ms.max(100) as u64);
            next_collect = now + interval;

            if !app.too_small && (!app.menu.active || app.cfg.background_update) {
                app.collect_all();
                let force = app.force_redraw;
                let clear = app.clear_next;
                app.force_redraw = false;
                app.clear_next = false;
                app.flush_full_frame(force, false, clear);
                last_clock_check = now;
            }
        } else if clock_active && now.saturating_duration_since(last_clock_check) >= Duration::from_secs(1) {
            last_clock_check = now;
            app.cpu.uptime_secs = app.collector.system_uptime();
            if app.drawer.update_clock(false, app.term.width, &app.cfg, &app.theme, &app.cpu) {
                write_frame(&app.drawer.clock_cache, app.cfg.terminal_sync);
            }
        }
    }
}

#[cfg(windows)]
fn run_event_loop(app: &mut App) {
    use windows_sys::Win32::System::Console::*;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    let h_in = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mut next_collect = Instant::now() + Duration::from_millis(app.cfg.update_ms.max(100) as u64);
    let mut last_clock_check = Instant::now();
    let mut raw_buf = [0u8; 256];

    while !app.quit {
        let now = Instant::now();
        let wait_ms = next_collect.saturating_duration_since(now).as_millis().min(200) as u32;
        let _ = unsafe { WaitForSingleObject(h_in, wait_ms) };

        if app.term.refresh() && !app.check_min_size() {
            app.recalc_layout();
            app.flush_full_frame(true, true, true);
        }

        let mut avail: u32 = 0;
        if unsafe { GetNumberOfConsoleInputEvents(h_in, &mut avail) } != 0 && avail > 0 {
            let mut read_count: u32 = 0;
            let mut recs = [unsafe { std::mem::zeroed::<INPUT_RECORD>() }; 32];
            let to_read = (avail as usize).min(recs.len()) as u32;
            if unsafe { ReadConsoleInputW(h_in, recs.as_mut_ptr(), to_read, &mut read_count) } != 0 {
                let mut len = 0usize;
                for rec in &recs[..read_count as usize] {
                    if rec.EventType as u32 == KEY_EVENT {
                        let ke = unsafe { rec.Event.KeyEvent };
                        if ke.bKeyDown != 0 {
                            let ch = unsafe { ke.uChar.UnicodeChar };
                            if ch > 0 {
                                let mut tmp = [0u8; 4];
                                if let Some(c) = char::from_u32(ch as u32) {
                                    let s = c.encode_utf8(&mut tmp);
                                    if len + s.len() <= raw_buf.len() {
                                        raw_buf[len..len + s.len()].copy_from_slice(s.as_bytes());
                                        len += s.len();
                                    }
                                }
                            }
                        }
                    } else if rec.EventType as u32 == WINDOW_BUFFER_SIZE_EVENT {
                        if app.term.refresh() && !app.check_min_size() {
                            app.recalc_layout();
                            app.flush_full_frame(true, true, true);
                        }
                    }
                }
                if len > 0 {
                    app.process_raw_input(&raw_buf[..len]);
                }
            }
        }

        let now = Instant::now();
        if now >= next_collect || app.recollect_now {
            app.recollect_now = false;
            next_collect = now + Duration::from_millis(app.cfg.update_ms.max(100) as u64);
            if !app.too_small && (!app.menu.active || app.cfg.background_update) {
                app.collect_all();
                let force = app.force_redraw;
                let clear = app.clear_next;
                app.force_redraw = false;
                app.clear_next = false;
                app.flush_full_frame(force, false, clear);
                last_clock_check = now;
            }
        } else if !app.too_small
            && !app.menu.active
            && app.drawer.cpu.shown
            && !app.cfg.clock_format.is_empty()
            && now.saturating_duration_since(last_clock_check) >= Duration::from_secs(1)
        {
            last_clock_check = now;
            app.cpu.uptime_secs = app.collector.system_uptime();
            if app.drawer.update_clock(false, app.term.width, &app.cfg, &app.theme, &app.cpu) {
                write_frame(&app.drawer.clock_cache, app.cfg.terminal_sync);
            }
        }
    }
}

fn main() {
    // Always restore terminal even on panic
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        term::restore_terminal_emergency();
        prev_hook(info);
    }));

    let cli_args = match cli::parse(env::args().skip(1)) {
        Ok(args) => args,
        Err(code) => std::process::exit(code),
    };

    // Logging initialization
    if let Some(log_path) = config::get_log_file() {
        log::init(log_path);
    }
    if cli_args.debug {
        log::set_level(log::Level::Debug);
    }

    // Config discovery & load
    let conf_dir = config::get_config_dir();
    let conf_file = cli_args.config_file.clone().or_else(|| conf_dir.as_ref().map(|d| d.join("etop.conf")));

    let mut cfg = Config { conf_file: conf_file.clone(), ..Default::default() };
    if let Some(ref path) = conf_file {
        let warnings = cfg.load_file(path);
        for w in warnings {
            log_warn!("{w}");
        }
    }
    if !cli_args.debug {
        log::set_level_str(&cfg.log_level);
    }

    // Apply CLI overrides
    cfg.lowcolor = !cfg.truecolor || cli_args.low_color;
    if let Some(u) = cli_args.updates {
        cfg.update_ms = (u as i32).clamp(100, 86_400_000);
    }
    if let Some(ref f) = cli_args.filter {
        cfg.proc_filter = f.clone();
    }

    log_info!("Starting etop (ErisTop) v{}", cli::VERSION);

    // Initialize raw terminal
    let term = match Terminal::init(!cfg.disable_mouse) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("ERROR: {e}");
            std::process::exit(1);
        }
    };

    cfg.tty_mode = detect_tty_mode(&cli_args, &cfg, &term.current_tty);

    // Install Unix signal pipe before entering main loop
    #[cfg(unix)]
    let sig_pipe = match signals::SignalPipe::install() {
        Ok(p) => p,
        Err(e) => {
            drop(term);
            eprintln!("ERROR: {e}");
            std::process::exit(1);
        }
    };

    // Theme discovery & application
    let theme_dirs = config::default_theme_search_dirs(cli_args.themes_dir.as_deref(), conf_dir.as_deref());
    let mut theme = Theme::new(theme_dirs);
    theme.apply(&cfg);

    // Initialize platform collector & data containers
    let mut cpu = CpuInfo::default();
    let mut gpus = GpuCollection::default();
    let mut mem = MemInfo::default();
    let net = NetState::default();
    let procs = ProcState::default();
    let collector = PlatformCollector::init(&mut cfg, &mut cpu, &mut gpus, &mut mem);

    // Validate preset or configured shown_boxes against discovered GPUs
    if let Some(preset_idx) = cli_args.preset
        && preset_idx < cfg.preset_list.len()
    {
        let p_str = cfg.preset_list[preset_idx].clone();
        if cfg.apply_preset(&p_str, (term.width, term.height), gpus.gpus.len(), &gpus.height_offsets) {
            cfg.current_preset = Some(preset_idx);
        }
    } else if !cfg.set_boxes(&cfg.shown_boxes.clone(), gpus.gpus.len()) {
        // Strip unavailable GPU boxes gracefully
        let filtered: Vec<String> = cfg
            .shown_boxes
            .split_whitespace()
            .filter(|b| {
                if let Some(rest) = b.strip_prefix("gpu") {
                    rest.parse::<usize>().is_ok_and(|idx| idx < gpus.gpus.len())
                } else {
                    true
                }
            })
            .map(String::from)
            .collect();
        cfg.shown_boxes = if filtered.is_empty() { "cpu mem net proc".into() } else { filtered.join(" ") };
        cfg.set_boxes(&cfg.shown_boxes.clone(), gpus.gpus.len());
    }

    let mut app = App {
        cfg,
        theme,
        term,
        collector,
        cpu,
        gpus,
        mem,
        net,
        procs,
        drawer: Drawer::default(),
        input: InputState::new(),
        menu: MenuState::default(),
        debug: cli_args.debug,
        timings: DebugTimings::default(),
        conf_dir,
        custom_themes_dir: cli_args.themes_dir,
        frame_buf: String::with_capacity(65_536),
        last_base_frame: String::with_capacity(65_536),
        dimmed_bg: String::with_capacity(32_768),
        too_small: false,
        force_redraw: true,
        clear_next: true,
        recollect_now: false,
        quit: false,
        last_click_time: Instant::now() - Duration::from_secs(10),
        last_click_row: -1,
    };

    // Initial layout, collect, and draw
    if !app.check_min_size() {
        app.recalc_layout();
        app.collect_all();
        app.flush_full_frame(true, false, true);
        app.force_redraw = false;
        app.clear_next = false;
    }

    #[cfg(unix)]
    run_event_loop(&mut app, &sig_pipe);
    #[cfg(windows)]
    run_event_loop(&mut app);

    // Save config on exit if enabled
    if app.cfg.save_config_on_exit {
        app.cfg.save_file();
    }
    log_info!("Exiting etop cleanly");
}
