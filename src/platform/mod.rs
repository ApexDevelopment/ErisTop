use crate::config::Config;
use crate::data::{CpuInfo, GpuCollection, MemInfo, NetState, ProcState};

#[cfg(not(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "windows"
)))]
mod fallback;
#[cfg(target_os = "freebsd")]
mod freebsd;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "netbsd")]
mod netbsd;
#[cfg(target_os = "openbsd")]
mod openbsd;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "windows"
)))]
pub use fallback::PlatformCollector;
#[cfg(target_os = "freebsd")]
pub use freebsd::PlatformCollector;
#[cfg(target_os = "linux")]
pub use linux::PlatformCollector;
#[cfg(target_os = "macos")]
pub use macos::PlatformCollector;
#[cfg(target_os = "netbsd")]
pub use netbsd::PlatformCollector;
#[cfg(target_os = "openbsd")]
pub use openbsd::PlatformCollector;
#[cfg(target_os = "windows")]
pub use windows::PlatformCollector;

pub trait Collector {
    fn init(cfg: &mut Config, cpu: &mut CpuInfo, gpus: &mut GpuCollection, mem: &mut MemInfo) -> Self;
    fn collect_cpu(&mut self, cfg: &Config, cpu: &mut CpuInfo, max_width: usize);
    fn collect_gpus(&mut self, cfg: &Config, gpus: &mut GpuCollection, max_width: usize);
    fn collect_mem(&mut self, cfg: &Config, mem: &mut MemInfo, max_width: usize);
    fn collect_net(&mut self, cfg: &Config, net: &mut NetState, max_width: usize);
    fn collect_procs(&mut self, cfg: &Config, procs: &mut ProcState, total_mem: u64, max_width: usize);
    fn system_uptime(&self) -> f64;
    fn refresh_core_mapping(&mut self, _cfg: &Config) {}
}

pub fn send_signal(pid: i32, sig: i32) -> Result<(), i32> {
    if pid < 1 {
        #[cfg(unix)]
        return Err(libc::ESRCH);
        #[cfg(not(unix))]
        return Err(3);
    }
    #[cfg(unix)]
    {
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(1)) }
    }
    #[cfg(windows)]
    {
        windows::terminate_pid(pid as u32, sig)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = sig;
        Err(1)
    }
}

pub fn set_priority(pid: i32, priority: i32) -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::setpriority(libc::PRIO_PROCESS as _, pid as _, priority) == 0 }
    }
    #[cfg(windows)]
    {
        windows::set_process_priority(pid as u32, priority)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, priority);
        false
    }
}

#[cfg(unix)]
pub fn format_sockaddr_ip(sa: *const libc::sockaddr) -> Option<(bool, String)> {
    if sa.is_null() {
        return None;
    }
    let family = unsafe { (*sa).sa_family as i32 };
    if family == libc::AF_INET {
        let sin = sa as *const libc::sockaddr_in;
        let ip = std::net::Ipv4Addr::from(u32::from_be(unsafe { (*sin).sin_addr.s_addr }));
        return Some((false, ip.to_string()));
    } else if family == libc::AF_INET6 {
        let sin6 = sa as *const libc::sockaddr_in6;
        let ip = std::net::Ipv6Addr::from(unsafe { (*sin6).sin6_addr.s6_addr });
        return Some((true, ip.to_string()));
    }
    None
}
