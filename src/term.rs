use std::borrow::Cow;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

// ---------------------------------------------------------------------------
// ANSI escape constants
// ---------------------------------------------------------------------------
#[allow(dead_code)]
pub mod fx {
    pub const E: &str = "\x1b[";
    pub const B: &str = "\x1b[1m";
    pub const UB: &str = "\x1b[22m";
    pub const D: &str = "\x1b[2m";
    pub const UD: &str = "\x1b[22m";
    pub const I: &str = "\x1b[3m";
    pub const UI: &str = "\x1b[23m";
    pub const UL: &str = "\x1b[4m";
    pub const UUL: &str = "\x1b[24m";
    pub const BL: &str = "\x1b[5m";
    pub const UBL: &str = "\x1b[25m";
    pub const S: &str = "\x1b[9m";
    pub const US: &str = "\x1b[29m";
    pub const RESET_BASE: &str = "\x1b[0m";

    pub const FG_WHITE: &str = "\x1b[1;97m";
    pub const FG_GREEN: &str = "\x1b[1;92m";
    pub const FG_RED: &str = "\x1b[1;91m";

    /// Strip ANSI SGR color/style sequences (`\x1b[...m`) without regex.
    pub fn uncolor_into(src: &str, dst: &mut String) {
        let bytes = src.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut copy_start = 0;

        while i < len {
            if bytes[i] == 0x1b && i + 1 < len && bytes[i + 1] == b'[' {
                let mut j = i + 2;
                while j < len && (bytes[j].is_ascii_digit() || bytes[j] == b';') {
                    j += 1;
                }
                if j < len && bytes[j] == b'm' {
                    if i > copy_start {
                        dst.push_str(&src[copy_start..i]);
                    }
                    i = j + 1;
                    copy_start = i;
                    continue;
                }
            }
            i += 1;
        }
        if copy_start < len {
            dst.push_str(&src[copy_start..]);
        }
    }

    pub fn uncolor(src: &str) -> String {
        let mut dst = String::with_capacity(src.len());
        uncolor_into(src, &mut dst);
        dst
    }

    /// Count visible display columns of a string ignoring SGR escape codes.
    pub fn uncolored_width(src: &str) -> usize {
        let stripped = uncolor(src);
        super::display_width(&stripped)
    }
}

pub mod term_seq {
    pub const HIDE_CURSOR: &str = "\x1b[?25l";
    pub const SHOW_CURSOR: &str = "\x1b[?25h";
    pub const ALT_SCREEN: &str = "\x1b[?1049h";
    pub const NORMAL_SCREEN: &str = "\x1b[?1049l";
    pub const CLEAR: &str = "\x1b[2J\x1b[0;0f";
    pub const MOUSE_ON: &str = "\x1b[?1002h\x1b[?1015h\x1b[?1006h";
    pub const MOUSE_OFF: &str = "\x1b[?1002l\x1b[?1015l\x1b[?1006l";
    pub const SYNC_START: &str = "\x1b[?2026h";
    pub const SYNC_END: &str = "\x1b[?2026l";
    pub const SAVE_CURSOR: &str = "\x1b[s";
    pub const RESTORE_CURSOR: &str = "\x1b[u";
}

#[allow(dead_code)]
pub mod symbols {
    pub const H_LINE: &str = "─";
    pub const V_LINE: &str = "│";
    pub const DOTTED_V_LINE: &str = "╎";
    pub const LEFT_UP: &str = "┌";
    pub const RIGHT_UP: &str = "┐";
    pub const LEFT_DOWN: &str = "└";
    pub const RIGHT_DOWN: &str = "┘";
    pub const ROUND_LEFT_UP: &str = "╭";
    pub const ROUND_RIGHT_UP: &str = "╮";
    pub const ROUND_LEFT_DOWN: &str = "╰";
    pub const ROUND_RIGHT_DOWN: &str = "╯";
    pub const TITLE_LEFT_DOWN: &str = "┘";
    pub const TITLE_RIGHT_DOWN: &str = "└";
    pub const TITLE_LEFT: &str = "┐";
    pub const TITLE_RIGHT: &str = "┌";
    pub const DIV_RIGHT: &str = "┤";
    pub const DIV_LEFT: &str = "├";
    pub const DIV_UP: &str = "┬";
    pub const DIV_DOWN: &str = "┴";

    pub const UP: &str = "↑";
    pub const DOWN: &str = "↓";
    pub const LEFT: &str = "←";
    pub const RIGHT: &str = "→";
    pub const ENTER: &str = "↵";
    pub const METER: &str = "■";

    pub const SUPERSCRIPT: [&str; 10] = ["⁰", "¹", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸", "⁹"];

    pub const BRAILLE_UP: [&str; 25] = [
        " ", "⢀", "⢠", "⢰", "⢸", "⡀", "⣀", "⣠", "⣰", "⣸", "⡄", "⣄", "⣤", "⣴", "⣼", "⡆", "⣆", "⣦", "⣶", "⣾", "⡇", "⣇",
        "⣧", "⣷", "⣿",
    ];
    pub const BRAILLE_DOWN: [&str; 25] = [
        " ", "⠈", "⠘", "⠸", "⢸", "⠁", "⠉", "⠙", "⠹", "⢹", "⠃", "⠋", "⠛", "⠻", "⢻", "⠇", "⠏", "⠟", "⠿", "⢿", "⡇", "⡏",
        "⡟", "⡿", "⣿",
    ];
    pub const BLOCK_UP: [&str; 25] = [
        " ", "▗", "▗", "▐", "▐", "▖", "▄", "▄", "▟", "▟", "▖", "▄", "▄", "▟", "▟", "▌", "▙", "▙", "█", "█", "▌", "▙",
        "▙", "█", "█",
    ];
    pub const BLOCK_DOWN: [&str; 25] = [
        " ", "▝", "▝", "▐", "▐", "▘", "▀", "▀", "▜", "▜", "▘", "▀", "▀", "▜", "▜", "▌", "▛", "▛", "█", "█", "▌", "▛",
        "▛", "█", "█",
    ];
    pub const TTY_UP: [&str; 25] = [
        " ", "░", "░", "▒", "▒", "░", "░", "▒", "▒", "█", "░", "▒", "▒", "▒", "█", "▒", "▒", "▒", "█", "█", "▒", "█",
        "█", "█", "█",
    ];
    pub const TTY_DOWN: [&str; 25] = TTY_UP;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum GraphSymbol {
        Braille,
        Block,
        Tty,
    }

    impl GraphSymbol {
        pub fn resolve(box_sym: &str, default_sym: &str, tty_mode: bool) -> Self {
            if tty_mode || box_sym == "tty" {
                return Self::Tty;
            }
            let effective = if box_sym == "default" { default_sym } else { box_sym };
            match effective {
                "block" => Self::Block,
                "tty" => Self::Tty,
                _ => Self::Braille,
            }
        }

        pub fn table(self, invert: bool) -> &'static [&'static str; 25] {
            match (self, invert) {
                (Self::Braille, false) => &BRAILLE_UP,
                (Self::Braille, true) => &BRAILLE_DOWN,
                (Self::Block, false) => &BLOCK_UP,
                (Self::Block, true) => &BLOCK_DOWN,
                (Self::Tty, false) => &TTY_UP,
                (Self::Tty, true) => &TTY_DOWN,
            }
        }

        pub fn bg_char(self) -> &'static str {
            self.table(false)[6]
        }
    }
}

// ---------------------------------------------------------------------------
// Zero-allocation cursor movement and repetition builders
// ---------------------------------------------------------------------------
#[inline]
pub fn mv_to(out: &mut String, line: i32, col: i32) {
    let mut b1 = itoa::Buffer::new();
    let mut b2 = itoa::Buffer::new();
    out.push_str("\x1b[");
    out.push_str(b1.format(line.max(1)));
    out.push(';');
    out.push_str(b2.format(col.max(1)));
    out.push('f');
}

#[inline]
pub fn mv_r(out: &mut String, n: i32) {
    if n <= 0 {
        return;
    }
    let mut b = itoa::Buffer::new();
    out.push_str("\x1b[");
    out.push_str(b.format(n));
    out.push('C');
}

#[inline]
pub fn mv_l(out: &mut String, n: i32) {
    if n <= 0 {
        return;
    }
    let mut b = itoa::Buffer::new();
    out.push_str("\x1b[");
    out.push_str(b.format(n));
    out.push('D');
}

#[inline]
pub fn mv_u(out: &mut String, n: i32) {
    if n <= 0 {
        return;
    }
    let mut b = itoa::Buffer::new();
    out.push_str("\x1b[");
    out.push_str(b.format(n));
    out.push('A');
}

#[inline]
pub fn mv_d(out: &mut String, n: i32) {
    if n <= 0 {
        return;
    }
    let mut b = itoa::Buffer::new();
    out.push_str("\x1b[");
    out.push_str(b.format(n));
    out.push('B');
}

#[inline]
pub fn push_repeat(out: &mut String, s: &str, count: usize) {
    if count == 0 || s.is_empty() {
        return;
    }
    out.reserve(s.len() * count);
    for _ in 0..count {
        out.push_str(s);
    }
}

#[inline]
pub fn push_spaces(out: &mut String, count: usize) {
    const SPACES: &str = "                                                                ";
    let mut rem = count;
    while rem > 0 {
        let chunk = rem.min(SPACES.len());
        out.push_str(&SPACES[..chunk]);
        rem -= chunk;
    }
}

#[inline]
pub fn push_int<I: itoa::Integer>(out: &mut String, n: I) {
    let mut b = itoa::Buffer::new();
    out.push_str(b.format(n));
}

// ---------------------------------------------------------------------------
// Fast Unicode / ASCII string sizing & alignment
// ---------------------------------------------------------------------------
#[inline]
pub fn char_count(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.chars().count() }
}

#[inline]
pub fn display_width(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { UnicodeWidthStr::width(s) }
}

/// Truncate string to at most `max_len` characters (or display columns when `wide` is true).
pub fn uresize(s: &str, max_len: usize, wide: bool) -> &str {
    if max_len == 0 || s.is_empty() {
        return "";
    }
    if s.is_ascii() {
        return &s[..s.len().min(max_len)];
    }
    if !wide {
        for (count, (idx, _)) in s.char_indices().enumerate() {
            if count == max_len {
                return &s[..idx];
            }
        }
        s
    } else {
        let mut width = 0;
        for (idx, ch) in s.char_indices() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            if width + cw > max_len {
                return &s[..idx];
            }
            width += cw;
        }
        s
    }
}

/// Keep the trailing `max_len` characters (or display columns when `wide` is true).
pub fn luresize(s: &str, max_len: usize, wide: bool) -> &str {
    if max_len == 0 || s.is_empty() {
        return "";
    }
    if s.is_ascii() {
        if s.len() <= max_len {
            return s;
        }
        return &s[s.len() - max_len..];
    }
    let mut acc = 0usize;
    let mut start = s.len();
    for (idx, ch) in s.char_indices().rev() {
        let cw = if wide { UnicodeWidthChar::width(ch).unwrap_or(0) } else { 1 };
        if acc + cw > max_len {
            break;
        }
        acc += cw;
        start = idx;
    }
    &s[start..]
}

/// Replace ASCII control characters (< 0x20 or 0x7f) with space.
pub fn replace_ascii_control(s: &str) -> Cow<'_, str> {
    if !s.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if (ch as u32) < 0x20 || ch == '\x7f' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

#[inline]
pub fn push_ljust(out: &mut String, s: &str, width: usize, wide: bool) {
    let trimmed = uresize(s, width, wide);
    let w = if wide { display_width(trimmed) } else { char_count(trimmed) };
    out.push_str(trimmed);
    if width > w {
        push_spaces(out, width - w);
    }
}

#[inline]
pub fn push_rjust(out: &mut String, s: &str, width: usize, wide: bool) {
    let trimmed = uresize(s, width, wide);
    let w = if wide { display_width(trimmed) } else { char_count(trimmed) };
    if width > w {
        push_spaces(out, width - w);
    }
    out.push_str(trimmed);
}

#[inline]
pub fn push_cjust(out: &mut String, s: &str, width: usize, wide: bool) {
    let trimmed = uresize(s, width, wide);
    let w = if wide { display_width(trimmed) } else { char_count(trimmed) };
    if width > w {
        let diff = width - w;
        let left = diff.div_ceil(2);
        let right = diff / 2;
        push_spaces(out, left);
        out.push_str(trimmed);
        push_spaces(out, right);
    } else {
        out.push_str(trimmed);
    }
}

/// Replace runs of spaces with ANSI cursor-right moves so transparent overlays don't overwrite background.
pub fn push_trans(out: &mut String, s: &str) {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b' ' {
            let start = i;
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            mv_r(out, (i - start) as i32);
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            out.push_str(&s[start..i]);
        }
    }
}

pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out = String::with_capacity(s.len());
            for c in first.to_uppercase() {
                out.push(c);
            }
            out.push_str(chars.as_str());
            out
        }
    }
}

// ---------------------------------------------------------------------------
// Raw terminal management (Unix termios + Windows console VT)
// ---------------------------------------------------------------------------
static TERM_INITIALIZED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
mod unix_term {
    use super::*;
    use std::ffi::CStr;
    use std::mem::MaybeUninit;
    use std::sync::Mutex;

    static INITIAL_TERMIOS: Mutex<Option<libc::termios>> = Mutex::new(None);
    static USES_DEV_TTY: AtomicBool = AtomicBool::new(false);

    pub struct Terminal {
        pub width: i32,
        pub height: i32,
        pub current_tty: String,
    }

    impl Terminal {
        pub fn init(mouse_enabled: bool) -> Result<Self, String> {
            let is_tty = unsafe { libc::isatty(libc::STDIN_FILENO) != 0 };
            if !is_tty {
                return Err("No tty detected!\netop needs an interactive shell to run.".into());
            }

            let mut orig = MaybeUninit::<libc::termios>::uninit();
            if unsafe { libc::tcgetattr(libc::STDIN_FILENO, orig.as_mut_ptr()) } != 0 {
                return Err("Failed to read terminal attributes (tcgetattr)".into());
            }
            let orig = unsafe { orig.assume_init() };
            if let Ok(mut guard) = INITIAL_TERMIOS.lock() {
                *guard = Some(orig);
            }

            let mut raw = orig;
            raw.c_lflag &= !(libc::ECHO | libc::ICANON);
            raw.c_cc[libc::VMIN] = 0;
            raw.c_cc[libc::VTIME] = 0;
            if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
                return Err("Failed to set raw terminal mode (tcsetattr)".into());
            }

            let tty_ptr = unsafe { libc::ttyname(libc::STDIN_FILENO) };
            let current_tty = if tty_ptr.is_null() {
                "unknown".to_string()
            } else {
                unsafe { CStr::from_ptr(tty_ptr) }.to_string_lossy().into_owned()
            };

            TERM_INITIALIZED.store(true, Ordering::SeqCst);

            let mut term = Self { width: 0, height: 0, current_tty };
            term.refresh();

            let mut init_buf = String::with_capacity(64);
            init_buf.push_str(term_seq::ALT_SCREEN);
            init_buf.push_str(term_seq::HIDE_CURSOR);
            init_buf.push_str(if mouse_enabled { term_seq::MOUSE_ON } else { term_seq::MOUSE_OFF });
            write_stdout(&init_buf);

            Ok(term)
        }

        pub fn query_size() -> Option<(i32, i32)> {
            let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
            let mut ok = false;
            if !USES_DEV_TTY.load(Ordering::Relaxed) {
                let rc = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) };
                if rc == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                    ok = true;
                }
            }
            if !ok {
                let fd = unsafe { libc::open(c"/dev/tty".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
                if fd >= 0 {
                    let rc = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) };
                    unsafe { libc::close(fd) };
                    if rc == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                        USES_DEV_TTY.store(true, Ordering::Relaxed);
                        ok = true;
                    }
                }
            }
            if ok { Some((ws.ws_col as i32, ws.ws_row as i32)) } else { None }
        }

        pub fn refresh(&mut self) -> bool {
            if let Some((w, h)) = Self::query_size()
                && (w != self.width || h != self.height)
            {
                self.width = w;
                self.height = h;
                return true;
            }
            false
        }

        pub fn set_mouse(&self, enabled: bool) {
            write_stdout(if enabled { term_seq::MOUSE_ON } else { term_seq::MOUSE_OFF });
        }

        pub fn suspend(&self) {
            if let Ok(guard) = INITIAL_TERMIOS.lock()
                && let Some(orig) = *guard
            {
                unsafe {
                    libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &orig);
                }
            }
            let mut seq = String::with_capacity(64);
            seq.push_str(term_seq::MOUSE_OFF);
            seq.push_str(term_seq::CLEAR);
            seq.push_str(fx::RESET_BASE);
            seq.push_str(term_seq::NORMAL_SCREEN);
            seq.push_str(term_seq::SHOW_CURSOR);
            write_stdout(&seq);
        }

        pub fn resume(&mut self, mouse_enabled: bool) {
            if let Ok(guard) = INITIAL_TERMIOS.lock()
                && let Some(orig) = *guard
            {
                let mut raw = orig;
                raw.c_lflag &= !(libc::ECHO | libc::ICANON);
                raw.c_cc[libc::VMIN] = 0;
                raw.c_cc[libc::VTIME] = 0;
                unsafe {
                    libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw);
                }
            }
            let mut init_buf = String::with_capacity(64);
            init_buf.push_str(term_seq::ALT_SCREEN);
            init_buf.push_str(term_seq::HIDE_CURSOR);
            init_buf.push_str(if mouse_enabled { term_seq::MOUSE_ON } else { term_seq::MOUSE_OFF });
            write_stdout(&init_buf);
            self.refresh();
        }

        pub fn restore_global() {
            if TERM_INITIALIZED.swap(false, Ordering::SeqCst) {
                if let Ok(guard) = INITIAL_TERMIOS.lock()
                    && let Some(orig) = *guard
                {
                    unsafe {
                        libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &orig);
                    }
                }
                let mut seq = String::with_capacity(64);
                seq.push_str(term_seq::MOUSE_OFF);
                seq.push_str(term_seq::CLEAR);
                seq.push_str(fx::RESET_BASE);
                seq.push_str(term_seq::NORMAL_SCREEN);
                seq.push_str(term_seq::SHOW_CURSOR);
                write_stdout(&seq);
            }
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            Self::restore_global();
        }
    }
}

#[cfg(windows)]
mod win_term {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Console::*;

    static ORIG_MODES: Mutex<Option<(u32, u32)>> = Mutex::new(None);

    pub struct Terminal {
        pub width: i32,
        pub height: i32,
        pub current_tty: String,
    }

    impl Terminal {
        pub fn init(mouse_enabled: bool) -> Result<Self, String> {
            unsafe {
                let h_in: HANDLE = GetStdHandle(STD_INPUT_HANDLE);
                let h_out: HANDLE = GetStdHandle(STD_OUTPUT_HANDLE);
                let mut in_mode: u32 = 0;
                let mut out_mode: u32 = 0;
                if GetConsoleMode(h_in, &mut in_mode) == 0 || GetConsoleMode(h_out, &mut out_mode) == 0 {
                    return Err("No interactive console detected!\netop needs an interactive terminal to run.".into());
                }
                if let Ok(mut g) = ORIG_MODES.lock() {
                    *g = Some((in_mode, out_mode));
                }
                let new_in = (in_mode & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT))
                    | ENABLE_VIRTUAL_TERMINAL_INPUT
                    | ENABLE_WINDOW_INPUT
                    | ENABLE_MOUSE_INPUT;
                let new_out = out_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN;
                SetConsoleMode(h_in, new_in);
                SetConsoleMode(h_out, new_out);
                SetConsoleOutputCP(65001);
            }

            TERM_INITIALIZED.store(true, Ordering::SeqCst);
            let mut term = Self { width: 80, height: 24, current_tty: "conhost".into() };
            term.refresh();

            let mut init_buf = String::with_capacity(64);
            init_buf.push_str(term_seq::ALT_SCREEN);
            init_buf.push_str(term_seq::HIDE_CURSOR);
            init_buf.push_str(if mouse_enabled { term_seq::MOUSE_ON } else { term_seq::MOUSE_OFF });
            write_stdout(&init_buf);
            Ok(term)
        }

        pub fn query_size() -> Option<(i32, i32)> {
            unsafe {
                let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
                let mut csbi: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
                if GetConsoleScreenBufferInfo(h_out, &mut csbi) != 0 {
                    let w = (csbi.srWindow.Right - csbi.srWindow.Left + 1) as i32;
                    let h = (csbi.srWindow.Bottom - csbi.srWindow.Top + 1) as i32;
                    if w > 0 && h > 0 {
                        return Some((w, h));
                    }
                }
            }
            None
        }

        pub fn refresh(&mut self) -> bool {
            if let Some((w, h)) = Self::query_size()
                && (w != self.width || h != self.height)
            {
                self.width = w;
                self.height = h;
                return true;
            }
            false
        }

        pub fn set_mouse(&self, enabled: bool) {
            write_stdout(if enabled { term_seq::MOUSE_ON } else { term_seq::MOUSE_OFF });
        }

        pub fn suspend(&self) {}

        pub fn resume(&mut self, mouse_enabled: bool) {
            self.set_mouse(mouse_enabled);
            self.refresh();
        }

        pub fn restore_global() {
            if TERM_INITIALIZED.swap(false, Ordering::SeqCst) {
                let mut seq = String::with_capacity(64);
                seq.push_str(term_seq::MOUSE_OFF);
                seq.push_str(term_seq::CLEAR);
                seq.push_str(fx::RESET_BASE);
                seq.push_str(term_seq::NORMAL_SCREEN);
                seq.push_str(term_seq::SHOW_CURSOR);
                write_stdout(&seq);
                if let Ok(g) = ORIG_MODES.lock()
                    && let Some((in_m, out_m)) = *g
                {
                    unsafe {
                        SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), in_m);
                        SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), out_m);
                    }
                }
            }
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            Self::restore_global();
        }
    }
}

#[cfg(unix)]
pub use unix_term::Terminal;
#[cfg(windows)]
pub use win_term::Terminal;

#[inline]
pub fn write_stdout(s: &str) {
    if s.is_empty() {
        return;
    }
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    let _ = handle.write_all(s.as_bytes());
    let _ = handle.flush();
}

#[inline]
pub fn write_frame(s: &str, terminal_sync: bool) {
    if s.is_empty() {
        return;
    }
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    if terminal_sync {
        let _ = handle.write_all(term_seq::SYNC_START.as_bytes());
    }
    let _ = handle.write_all(s.as_bytes());
    if terminal_sync {
        let _ = handle.write_all(term_seq::SYNC_END.as_bytes());
    }
    let _ = handle.flush();
}

pub fn restore_terminal_emergency() {
    Terminal::restore_global();
}
