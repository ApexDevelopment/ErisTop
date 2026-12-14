use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const ONE_MEGABYTE: u64 = 1024 * 1024;

pub const LOG_LEVELS: &[&str] = &["DISABLED", "ERROR", "WARNING", "INFO", "DEBUG"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    Disabled = 0,
    Error = 1,
    Warning = 2,
    Info = 3,
    Debug = 4,
}

impl Level {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "DISABLED" => Some(Self::Disabled),
            "ERROR" => Some(Self::Error),
            "WARNING" => Some(Self::Warning),
            "INFO" => Some(Self::Info),
            "DEBUG" => Some(Self::Debug),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        LOG_LEVELS[self as usize]
    }
}

struct LoggerState {
    path: Option<PathBuf>,
    header_printed: bool,
}

static CURRENT_LEVEL: AtomicU8 = AtomicU8::new(Level::Error as u8);
static STATE: OnceLock<Mutex<LoggerState>> = OnceLock::new();

fn state() -> &'static Mutex<LoggerState> {
    STATE.get_or_init(|| Mutex::new(LoggerState { path: None, header_printed: false }))
}

pub fn init(path: PathBuf) {
    if let Ok(mut guard) = state().lock() {
        guard.path = Some(path);
    }
}

pub fn set_level(level: Level) {
    CURRENT_LEVEL.store(level as u8, Ordering::Relaxed);
}

pub fn set_level_str(name: &str) {
    if let Some(level) = Level::from_name(name) {
        set_level(level);
    }
}

#[inline]
pub fn is_enabled(level: Level) -> bool {
    let cur = CURRENT_LEVEL.load(Ordering::Relaxed);
    cur != 0 && cur >= level as u8
}

fn rotate_if_needed(path: &Path) {
    if let Ok(meta) = fs::metadata(path)
        && meta.len() > ONE_MEGABYTE
    {
        let mut old = path.as_os_str().to_os_string();
        old.push(".1");
        let old_path = PathBuf::from(old);
        let _ = fs::remove_file(&old_path);
        let _ = fs::rename(path, &old_path);
    }
}

fn format_utc_timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // Civil date from Unix days (Howard Hinnant's algorithm)
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

pub fn write_log(level: Level, msg: std::fmt::Arguments<'_>) {
    if !is_enabled(level) {
        return;
    }
    let Ok(mut guard) = state().lock() else { return };
    let Some(path) = guard.path.clone() else { return };

    rotate_if_needed(&path);

    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };

    if !guard.header_printed {
        guard.header_printed = true;
        let _ = writeln!(file, "\n===> etop (ErisTop) v{}", env!("CARGO_PKG_VERSION"));
    }

    let ts = format_utc_timestamp();
    let _ = writeln!(file, "{ts} | {}: {msg}", level.as_str());
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        if $crate::log::is_enabled($crate::log::Level::Error) {
            $crate::log::write_log($crate::log::Level::Error, format_args!($($arg)*));
        }
    };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => {
        if $crate::log::is_enabled($crate::log::Level::Warning) {
            $crate::log::write_log($crate::log::Level::Warning, format_args!($($arg)*));
        }
    };
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        if $crate::log::is_enabled($crate::log::Level::Info) {
            $crate::log::write_log($crate::log::Level::Info, format_args!($($arg)*));
        }
    };
}

#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        if $crate::log::is_enabled($crate::log::Level::Debug) {
            $crate::log::write_log($crate::log::Level::Debug, format_args!($($arg)*));
        }
    };
}
