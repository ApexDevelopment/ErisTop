# ErisTop (`etop`)

A fast, low-overhead, wholesale Rust rewrite of [`btop++`](https://github.com/aristocratos/btop) with full feature, visual, theme, and cross-platform parity.

```
███████╗████████╗ ██████╗ ██████╗
██╔════╝╚══██╔══╝██╔═══██╗██╔══██╗
█████╗     ██║   ██║   ██║██████╔╝
██╔══╝     ██║   ██║   ██║██╔═══╝
███████╗   ██║   ╚██████╔╝██║
╚══════╝   ╚═╝    ╚═════╝ ╚═╝
```

## Features

- **Full `btop++` Visual & Interactive Parity**
  - High-resolution braille, block, and TTY graphs (single or split upper/lower mirrored graphs)
  - Rounded or sharp borders, 24-bit TrueColor, 256-color (`-l`), and 16-color TTY (`-t`) modes
  - Full mouse support (clicks, scroll wheel, scrollbar drag, double-click for detailed view, tree expand/collapse)
  - Vim navigation (`vim_keys`), presets (`p`/`P`, `-p 0..9`), individual box toggles (`1`-`5`/`0`), and interactive `Main`, `Options`, `Help`, `Signal`, and `Renice` menus with dimmed backdrops
  - Process filtering (plain case-insensitive substring or `!regex`), process tree view with auto-collapse and resource aggregation, detailed process inspector (`Enter`), follow (`F`), pause (`u`), per-core CPU (`c`), and signal/nice controls (`t`, `k`, `s`, `N`)
  - All **49 `btop` themes bundled directly into the binary** plus live loading from `~/.config/etop/themes`, `~/.config/btop/themes`, system theme directories, or `--themes-dir`
  - Drop-in `btop.conf`-compatible configuration (`~/.config/etop/etop.conf` or `-c <path>`) with live `Ctrl+R` / `SIGUSR2` reload and `Ctrl+Z` suspend/resume
- **Cross-Platform Hardware Collectors**
  - **macOS (Apple Silicon & Intel)**: `host_processor_info`, `host_statistics64`, persistent zero-leak `IOHIDEventSystemClient` thermals (deduplicated per-die sensors), Intel `AppleSMC` fallback, Apple Silicon `IOReport` GPU utilization/frequency/watts + CPU package watts, `IOPSCopyPowerSourcesInfo` + `AppleSmartBattery` wattage, `getmntinfo`/`statvfs`/`IOMediaBSDClient` disk I/O, `getifaddrs`/`NET_RT_IFLIST2`, `KERN_PROC_ALL`/`proc_pidinfo`/`KERN_PROCARGS2`/`proc_pid_rusage`
  - **Linux**: `/proc/stat`, cgroup v2 `cpuset.cpus.effective`, `/proc/cpuinfo`, `cpufreq` (`freq_mode`), hwmon/thermal_zone, Intel RAPL `powercap`, `power_supply` battery/UPS, dynamic `dlopen` NVIDIA NVML + AMD/Intel DRM sysfs GPUs, `/proc/meminfo` + ZFS ARC, mounts/`fstab`/`statvfs`/`/sys/block/*/stat`, `getifaddrs` + `/sys/class/net/*/statistics`, `/proc/[pid]` + `smaps` + `io`
  - **FreeBSD, NetBSD, OpenBSD**: Pure `libc` `sysctl`, `getifaddrs`, `getmntinfo`, and `statvfs` collectors (no external `libkvm`/`libdevstat` dependencies)
  - **Windows**: Native Win32 Console VT + Win32 system/memory/disk/network/process APIs

## Performance & Resource Efficiency

Designed from the ground up to minimize CPU wakeups, syscalls, and memory allocations:

- **Single-threaded `poll()` event loop** with async-signal-safe self-pipe wakeup — 0% CPU between ticks and sub-millisecond input latency
- **Strongly-typed config & theme structs** — zero runtime string-map lookups in draw or collection hot paths
- **Zero-allocation ANSI rendering** into a reused frame buffer using `itoa`, `FxHashMap`, and a regex-free ANSI SGR stripper
- **O(N) PID tracking & tree construction** (eliminating `O(N^2)` process scans) with reused syscall scratch buffers
- **Deduplicated persistent sensor handles** (fixing repeated `IOHIDEventSystemClient` creation, `IOObjectRelease` / `CFNumber` leaks, and redundant duplicate `PMU tdie` polling on Apple Silicon)
- **Measured on macOS (Apple M5 Pro, 18 cores, 48 GiB RAM, ~680 processes, 120x40 PTY)**:
  - Release binary: **1.76 MiB** (including all 49 bundled themes)
  - Steady RSS: **~10.8 MiB** (vs ~19 MiB for C++ `btop`)
  - Total frame draw time: **~150 μs** (0.15 ms)
  - Average CPU usage at default 2000 ms refresh: **0.47%** (28.5 ms total CPU over 6 s: 7.8 ms user, 20.7 ms sys)
  - Average CPU usage at fast 500 ms refresh: **0.98%**

## Build & Install

Requires Rust (2024 edition).

```sh
# Build optimized release binary (LTO + stripped)
make release

# Install `etop` and themes to /usr/local (or e.g. PREFIX=~/.local)
make install PREFIX=~/.local

# Run tests, clippy, and format checks
make test
make clippy
```

## Usage

```sh
etop [OPTIONS]
```

| Flag | Description |
| --- | --- |
| `-c, --config <file>` | Path to a config file (compatible with `btop.conf`) |
| `-d, --debug` | Start in debug mode with μs collection/draw overlay and debug logging |
| `-f, --filter <filter>` | Set an initial process filter (prefix with `!` for regex) |
| `--force-utf` | Override automatic UTF locale detection |
| `-l, --low-color` | Disable true color, use 256 colors |
| `-p, --preset <id>` | Start with a preset (`0`–`9`) |
| `-t, --tty` | Force 16-color TTY mode with ASCII graph symbols |
| `--no-tty` | Force disable TTY mode |
| `--themes-dir <dir>` | Path to a custom `.theme` directory |
| `-u, --update <ms>` | Initial update interval in milliseconds (`>= 100`) |
| `--default-config` | Print default config to stdout and exit |
| `-h, --help` | Show help message and exit |
| `-V, --version` | Show version (`--version` includes compiler & target details) |

## Keybindings

- `q`, `Ctrl+C`: Quit
- `Esc`, `m`: Main menu | `F2`, `o`: Options | `F1`, `?`, `h`: Help
- `1`–`4`: Toggle CPU, MEM, NET, PROC boxes | `5`–`0`: Toggle GPU0–GPU5 boxes
- `p` / `P`: Cycle view presets forward / backward
- `+` / `-`: Increase / decrease update interval (or expand / collapse tree node when focused)
- `f` / `/`: Filter processes (`!regex` supported) | `Del`: Clear filter
- `Left` / `Right`: Cycle sort column | `r`: Reverse sort | `e`: Tree view | `E`: Collapse/expand all | `Space`: Toggle selected subtree | `C`: Toggle children
- `Enter`: Detailed process view | `F`: Follow process | `u`: Pause list | `c`: Per-core CPU% | `%`: Mem bytes/percent
- `t`: Terminate (`SIGTERM`) | `k` (or `K` in vim mode): Kill (`SIGKILL`) | `s`: Signal picker | `N`: Renice
- `d`: Toggle disks in MEM | `i`: Toggle disk I/O graph mode
- `b` / `n`: Previous / next network interface | `a`: Auto-scale | `y`: Sync scale | `z`: Zero totals
- `Ctrl+R`: Reload config & themes | `Ctrl+Z`: Suspend to background

## License & Attribution

Licensed under **GPL-3.0-or-later** — see [LICENSE](LICENSE).

UI design, configuration schema, and bundled `.theme` color palettes are derived from [aristocratos/btop](https://github.com/aristocratos/btop) (Apache-2.0) — see [NOTICE](NOTICE).
