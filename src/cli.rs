use std::io::IsTerminal;
use std::path::PathBuf;

use crate::config::Config;

const BOLD: &str = "\x1b[1m";
const BOLD_UNDERLINE: &str = "\x1b[1;4m";
const BOLD_RED: &str = "\x1b[1;31m";
const BOLD_GREEN: &str = "\x1b[1;32m";
const BOLD_YELLOW: &str = "\x1b[1;33m";
const BOLD_BRIGHT_BLACK: &str = "\x1b[1;90m";
const YELLOW: &str = "\x1b[33m";
const RESET: &str = "\x1b[0m";

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Default, Clone)]
pub struct CliArgs {
    pub config_file: Option<PathBuf>,
    pub debug: bool,
    pub filter: Option<String>,
    pub force_tty: Option<bool>,
    pub force_utf: bool,
    pub low_color: bool,
    pub preset: Option<usize>,
    pub themes_dir: Option<PathBuf>,
    pub updates: Option<u32>,
}

fn print_version() {
    let commit = option_env!("ETOP_GIT_COMMIT").unwrap_or("");
    if commit.is_empty() {
        println!("etop (ErisTop) version: {BOLD}{VERSION}{RESET}");
    } else {
        println!("etop (ErisTop) version: {BOLD}{VERSION}+{commit}{RESET}");
    }
}

fn print_build_info() {
    let rustc = option_env!("ETOP_RUSTC_VERSION").unwrap_or("rustc");
    println!("Compiled with: {rustc}");
    println!("Target: {}-{}", std::env::consts::ARCH, std::env::consts::OS);
}

fn print_error(msg: &str) {
    println!("{BOLD_RED}error:{RESET} {msg}\n");
}

pub fn print_usage() {
    println!("{BOLD_UNDERLINE}Usage:{RESET} {BOLD}etop{RESET} [OPTIONS]\n");
}

pub fn print_help() {
    print!(
        "{BOLD_UNDERLINE}Options:{RESET}\n\
         \x20 {BOLD}-c, --config{RESET} <file>     Path to a config file\n\
         \x20 {BOLD}-d, --debug{RESET}             Start in debug mode with additional logs and metrics\n\
         \x20 {BOLD}-f, --filter{RESET} <filter>   Set an initial process filter\n\
         \x20 {BOLD}    --force-utf{RESET}         Override automatic UTF locale detection\n\
         \x20 {BOLD}-l, --low-color{RESET}         Disable true color, 256 colors only\n\
         \x20 {BOLD}-p, --preset{RESET} <id>       Start with a preset (0-9)\n\
         \x20 {BOLD}-t, --tty{RESET}               Force tty mode with ANSI graph symbols and 16 colors only\n\
         \x20 {BOLD}    --themes-dir{RESET} <dir>  Path to a custom themes directory\n\
         \x20 {BOLD}    --no-tty{RESET}            Force disable tty mode\n\
         \x20 {BOLD}-u, --update{RESET} <ms>       Set an initial update rate in milliseconds\n\
         \x20 {BOLD}    --default-config{RESET}    Print default config to standard output\n\
         \x20 {BOLD}-h, --help{RESET}              Show this help message and exit\n\
         \x20 {BOLD}-V, --version{RESET}           Show a version message and exit (more with --version)\n"
    );
}

#[allow(dead_code)]
pub fn print_help_hint() {
    println!("For more information, try '{BOLD}--help{RESET}'");
}

fn print_default_config() -> Result<CliArgs, i32> {
    let cfg = Config::default().serialize();
    if std::io::stdout().is_terminal() {
        let mut buf = String::with_capacity(cfg.len() + 2048);
        for line in cfg.lines() {
            if line.starts_with('#') {
                buf.push_str(BOLD_BRIGHT_BLACK);
                buf.push_str(line);
                buf.push_str(RESET);
                buf.push('\n');
            } else if !line.is_empty() {
                if let Some((name, val)) = line.split_once('=') {
                    buf.push_str(BOLD_YELLOW);
                    buf.push_str(name);
                    buf.push_str(RESET);
                    buf.push('=');
                    buf.push_str(BOLD_GREEN);
                    buf.push_str(val);
                    buf.push_str(RESET);
                    buf.push('\n');
                } else {
                    buf.push_str(line);
                    buf.push('\n');
                }
            } else {
                buf.push('\n');
            }
        }
        print!("{buf}");
    } else {
        print!("{cfg}");
    }
    Err(0)
}

pub fn parse<I, S>(args: I) -> Result<CliArgs, i32>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cli = CliArgs::default();
    let mut iter = args.into_iter();

    while let Some(raw) = iter.next() {
        let arg = raw.as_ref();
        match arg {
            "--default-config" => return print_default_config(),
            "-h" | "--help" => {
                print_usage();
                print_help();
                return Err(0);
            }
            "-v" | "-V" => {
                print_version();
                return Err(0);
            }
            "--version" => {
                print_version();
                print_build_info();
                return Err(0);
            }
            "-d" | "--debug" => cli.debug = true,
            "--force-utf" => cli.force_utf = true,
            "-l" | "--low-color" => cli.low_color = true,
            "-t" | "--tty" => {
                if cli.force_tty.is_some() {
                    print_error("tty mode can't be set twice");
                    return Err(1);
                }
                cli.force_tty = Some(true);
            }
            "--no-tty" => {
                if cli.force_tty.is_some() {
                    print_error("tty mode can't be set twice");
                    return Err(1);
                }
                cli.force_tty = Some(false);
            }
            "-c" | "--config" => {
                let Some(val) = iter.next() else {
                    print_error("Config requires an argument");
                    return Err(1);
                };
                let path = PathBuf::from(val.as_ref());
                if path.is_dir() {
                    print_error("Config file can't be a directory");
                    return Err(1);
                }
                cli.config_file = Some(path);
            }
            "-f" | "--filter" => {
                let Some(val) = iter.next() else {
                    print_error("Filter requires an argument");
                    return Err(1);
                };
                cli.filter = Some(val.as_ref().to_string());
            }
            "-p" | "--preset" => {
                let Some(val) = iter.next() else {
                    print_error("Preset requires an argument");
                    return Err(1);
                };
                match val.as_ref().parse::<i32>() {
                    Ok(n) => cli.preset = Some(n.clamp(0, 9) as usize),
                    Err(_) => {
                        print_error("Preset must be a positive number");
                        return Err(1);
                    }
                }
            }
            "--themes-dir" => {
                let Some(val) = iter.next() else {
                    print_error("Themes directory requires an argument");
                    return Err(1);
                };
                let path = PathBuf::from(val.as_ref());
                if !path.is_dir() {
                    print_error("Themes directory does not exist or is not a directory");
                    return Err(1);
                }
                cli.themes_dir = Some(path);
            }
            "-u" | "--update" => {
                let Some(val) = iter.next() else {
                    print_error("Update requires an argument");
                    return Err(1);
                };
                match val.as_ref().parse::<i32>() {
                    Ok(n) => cli.updates = Some(n.max(100) as u32),
                    Err(_) => {
                        print_error("Update must be a positive number");
                        return Err(1);
                    }
                }
            }
            other => {
                print_error(&format!("Unknown argument '{YELLOW}{other}{RESET}'"));
                return Err(1);
            }
        }
    }

    Ok(cli)
}
