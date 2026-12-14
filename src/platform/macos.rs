#![allow(non_camel_case_types, non_upper_case_globals, non_snake_case)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::{MaybeUninit, size_of};
use std::path::PathBuf;
use std::ptr;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::config::Config;
use crate::data::{
    BatteryInfo, CpuInfo, DiskInfo, GpuCollection, GpuInfo, GpuSupported, History, MemInfo, NetState, ProcInfo,
    ProcState, detect_container, floating_humanizer, now_ms, sec_to_dhms, trim_cpu_name,
};
use crate::platform::{Collector, format_sockaddr_ip};

/// Darwin 64-bit `struct kinfo_proc` (verified identical on arm64 & x86_64: 648 bytes).
#[repr(C, align(8))]
struct DarwinKinfoProc([u8; 648]);

impl DarwinKinfoProc {
    #[inline]
    fn start_us(&self) -> u64 {
        let tv_sec = i64::from_ne_bytes(self.0[0..8].try_into().unwrap());
        let tv_usec = i32::from_ne_bytes(self.0[8..12].try_into().unwrap());
        (tv_sec.max(0) as u64).saturating_mul(1_000_000).saturating_add(tv_usec.max(0) as u64)
    }
    #[inline]
    fn p_stat(&self) -> i8 {
        self.0[36] as i8
    }
    #[inline]
    fn p_pid(&self) -> libc::pid_t {
        i32::from_ne_bytes(self.0[40..44].try_into().unwrap())
    }
    #[inline]
    fn p_nice(&self) -> i8 {
        self.0[242] as i8
    }
    #[inline]
    fn p_comm(&self) -> &str {
        let slice = &self.0[243..260];
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        std::str::from_utf8(&slice[..end]).unwrap_or("")
    }
    #[inline]
    fn cr_uid(&self) -> libc::uid_t {
        u32::from_ne_bytes(self.0[420..424].try_into().unwrap())
    }
    #[inline]
    fn e_ppid(&self) -> libc::pid_t {
        i32::from_ne_bytes(self.0[560..564].try_into().unwrap())
    }
}

// ---------------------------------------------------------------------------
// macOS FFI declarations (Mach, CoreFoundation, IOKit, IOReport, libproc)
// ---------------------------------------------------------------------------
type kern_return_t = c_int;
type mach_port_t = u32;
type natural_t = u32;
type integer_t = c_int;
type mach_msg_type_number_t = natural_t;
type processor_flavor_t = c_int;
type processor_info_array_t = *mut integer_t;
type vm_address_t = usize;
type vm_size_t = usize;
type io_object_t = mach_port_t;
type io_iterator_t = io_object_t;
type io_registry_entry_t = io_object_t;
type io_connect_t = io_object_t;

const KERN_SUCCESS: kern_return_t = 0;
const PROCESSOR_CPU_LOAD_INFO: processor_flavor_t = 2;
const CPU_STATE_USER: usize = 0;
const CPU_STATE_SYSTEM: usize = 1;
const CPU_STATE_IDLE: usize = 2;
const CPU_STATE_NICE: usize = 3;
const CPU_STATE_MAX: usize = 4;
const HOST_VM_INFO64: c_int = 4;
const HOST_VM_INFO64_COUNT: mach_msg_type_number_t = 38;
const PROC_PIDTASKINFO: c_int = 4;
const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;
const RUSAGE_INFO_CURRENT: c_int = 6;
const VM_SWAPUSAGE: c_int = 5;
const NET_RT_IFLIST2: c_int = 6;
const RTM_IFINFO2: u8 = 0x12;

// Process states from <sys/proc.h>
const SIDL: i8 = 1;
const SRUN: i8 = 2;
const SSLEEP: i8 = 3;
const SSTOP: i8 = 4;
const SZOMB: i8 = 5;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct mach_timebase_info_data_t {
    numer: u32,
    denom: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct vm_statistics64_data_t {
    free_count: natural_t,
    active_count: natural_t,
    inactive_count: natural_t,
    wire_count: natural_t,
    zero_fill_count: u64,
    reactivations: u64,
    pageins: u64,
    pageouts: u64,
    faults: u64,
    cow_faults: u64,
    lookups: u64,
    hits: u64,
    purges: u64,
    purgeable_count: natural_t,
    speculative_count: natural_t,
    decompressions: u64,
    compressions: u64,
    swapins: u64,
    swapouts: u64,
    compressor_page_count: natural_t,
    throttled_count: natural_t,
    external_page_count: natural_t,
    internal_page_count: natural_t,
    total_uncompressed_pages_in_compressor: u64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct xsw_usage {
    xsu_total: u64,
    xsu_avail: u64,
    xsu_used: u64,
    xsu_pagesize: u32,
    xsu_encrypted: bool,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct proc_taskinfo {
    pti_virtual_size: u64,
    pti_resident_size: u64,
    pti_total_user: u64,
    pti_total_system: u64,
    pti_threads_user: u64,
    pti_threads_system: u64,
    pti_policy: i32,
    pti_faults: i32,
    pti_pageins: i32,
    pti_cow_faults: i32,
    pti_messages_sent: i32,
    pti_messages_received: i32,
    pti_syscalls_mach: i32,
    pti_syscalls_unix: i32,
    pti_csw: i32,
    pti_threadnum: i32,
    pti_numrunning: i32,
    pti_priority: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct rusage_info_v6 {
    ri_uuid: [u8; 16],
    ri_user_time: u64,
    ri_system_time: u64,
    ri_pkg_idle_wkups: u64,
    ri_interrupt_wkups: u64,
    ri_pageins: u64,
    ri_wired_size: u64,
    ri_resident_size: u64,
    ri_phys_footprint: u64,
    ri_proc_start_abstime: u64,
    ri_proc_exit_abstime: u64,
    ri_child_user_time: u64,
    ri_child_system_time: u64,
    ri_child_pkg_idle_wkups: u64,
    ri_child_interrupt_wkups: u64,
    ri_child_pageins: u64,
    ri_child_elapsed_abstime: u64,
    ri_diskio_bytesread: u64,
    ri_diskio_byteswritten: u64,
    ri_cpu_time_qos_default: u64,
    ri_cpu_time_qos_maintenance: u64,
    ri_cpu_time_qos_background: u64,
    ri_cpu_time_qos_utility: u64,
    ri_cpu_time_qos_legacy: u64,
    ri_cpu_time_qos_user_initiated: u64,
    ri_cpu_time_qos_user_interactive: u64,
    ri_billed_system_time: u64,
    ri_serviced_system_time: u64,
    ri_logical_writes: u64,
    ri_lifetime_max_phys_footprint: u64,
    ri_instructions: u64,
    ri_cycles: u64,
    ri_billed_energy: u64,
    ri_serviced_energy: u64,
    ri_interval_max_phys_footprint: u64,
    ri_runnable_time: u64,
    ri_flags: u64,
    ri_user_ptime: u64,
    ri_system_ptime: u64,
    ri_pinstructions: u64,
    ri_pcycles: u64,
    ri_energy_nj: u64,
    ri_penergy_nj: u64,
    ri_secure_time_in_system: u64,
    ri_secure_ptime_in_system: u64,
    ri_neural_footprint: u64,
    ri_lifetime_max_neural_footprint: u64,
    ri_interval_max_neural_footprint: u64,
    ri_reserved: [u64; 9],
}

/// Darwin 64-bit `struct if_msghdr2` (verified 160 bytes; `ifi_ibytes` at 96, `ifi_obytes` at 104).
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct DarwinIfMsghdr2([u8; 160]);

impl DarwinIfMsghdr2 {
    #[inline]
    fn ifi_ibytes(&self) -> u64 {
        u64::from_ne_bytes(self.0[96..104].try_into().unwrap())
    }
    #[inline]
    fn ifi_obytes(&self) -> u64 {
        u64::from_ne_bytes(self.0[104..112].try_into().unwrap())
    }
}

// CoreFoundation opaque pointers
type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFStringRef = *const c_void;
type CFNumberRef = *const c_void;
type CFBooleanRef = *const c_void;
type CFDataRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type CFIndex = isize;
type CFStringEncoding = u32;
type CFNumberType = CFIndex;

const kCFStringEncodingUTF8: CFStringEncoding = 0x0800_0100;
const kCFNumberSInt32Type: CFNumberType = 3;
const kCFNumberSInt64Type: CFNumberType = 4;

type IOHIDEventSystemClientRef = *mut c_void;
type IOHIDServiceClientRef = *mut c_void;
type IOHIDEventRef = *mut c_void;

// AppleSMC structs for Intel Mac fallback
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyData_vers_t {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyData_pLimitData_t {
    version: u16,
    length: u16,
    cpuPLimit: u32,
    gpuPLimit: u32,
    memPLimit: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyData_keyInfo_t {
    dataSize: u32,
    dataType: u32,
    dataAttributes: u8,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyData_t {
    key: u32,
    vers: SMCKeyData_vers_t,
    pLimitData: SMCKeyData_pLimitData_t,
    keyInfo: SMCKeyData_keyInfo_t,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

unsafe extern "C" {
    fn mach_host_self() -> mach_port_t;
    fn mach_task_self() -> mach_port_t;
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut mach_timebase_info_data_t) -> kern_return_t;
    fn host_processor_info(
        host: mach_port_t,
        flavor: processor_flavor_t,
        out_processor_count: *mut natural_t,
        out_processor_info: *mut processor_info_array_t,
        out_processor_infoCnt: *mut mach_msg_type_number_t,
    ) -> kern_return_t;
    fn host_statistics64(
        host: mach_port_t,
        flavor: c_int,
        host_info_out: *mut integer_t,
        host_info_outCnt: *mut mach_msg_type_number_t,
    ) -> kern_return_t;
    fn vm_deallocate(target_task: mach_port_t, address: vm_address_t, size: vm_size_t) -> kern_return_t;

    fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
    fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buffer: *mut c_void, buffersize: c_int) -> c_int;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;

    // CoreFoundation
    static kCFAllocatorDefault: CFAllocatorRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;

    fn CFRelease(cf: CFTypeRef);
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFStringCreateWithCString(alloc: CFAllocatorRef, c_str: *const c_char, enc: CFStringEncoding) -> CFStringRef;
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, buf_size: CFIndex, enc: CFStringEncoding) -> bool;
    fn CFNumberCreate(alloc: CFAllocatorRef, the_type: CFNumberType, val_ptr: *const c_void) -> CFNumberRef;
    fn CFNumberGetValue(num: CFNumberRef, the_type: CFNumberType, val_ptr: *mut c_void) -> bool;
    fn CFBooleanGetValue(b: CFBooleanRef) -> bool;
    fn CFDataGetLength(d: CFDataRef) -> CFIndex;
    fn CFDataGetBytePtr(d: CFDataRef) -> *const u8;
    fn CFArrayGetCount(arr: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: CFIndex) -> *const c_void;
    fn CFDictionaryCreate(
        alloc: CFAllocatorRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: CFIndex,
        key_cb: *const c_void,
        val_cb: *const c_void,
    ) -> CFDictionaryRef;
    fn CFDictionaryCreateMutableCopy(
        alloc: CFAllocatorRef,
        cap: CFIndex,
        dict: CFDictionaryRef,
    ) -> CFMutableDictionaryRef;
    fn CFDictionaryGetCount(dict: CFDictionaryRef) -> CFIndex;
    fn CFDictionaryGetValue(dict: CFDictionaryRef, key: *const c_void) -> *const c_void;

    // IOKit
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFDictionaryRef,
        existing: *mut io_iterator_t,
    ) -> kern_return_t;
    fn IOIteratorNext(iter: io_iterator_t) -> io_object_t;
    fn IOObjectRelease(obj: io_object_t) -> kern_return_t;
    fn IOServiceOpen(
        service: io_object_t,
        owning_task: mach_port_t,
        conn_type: u32,
        connect: *mut io_connect_t,
    ) -> kern_return_t;
    fn IOServiceClose(connect: io_connect_t) -> kern_return_t;
    fn IOConnectCallStructMethod(
        connect: io_connect_t,
        selector: u32,
        in_struct: *const c_void,
        in_size: usize,
        out_struct: *mut c_void,
        out_size: *mut usize,
    ) -> kern_return_t;
    fn IORegistryEntryGetName(entry: io_registry_entry_t, name: *mut c_char) -> kern_return_t;
    fn IORegistryEntryGetParentEntry(
        entry: io_registry_entry_t,
        plane: *const c_char,
        parent: *mut io_registry_entry_t,
    ) -> kern_return_t;
    fn IORegistryEntryCreateCFProperties(
        entry: io_registry_entry_t,
        props: *mut CFMutableDictionaryRef,
        alloc: CFAllocatorRef,
        opts: u32,
    ) -> kern_return_t;
    fn IORegistryEntryCreateCFProperty(
        entry: io_registry_entry_t,
        key: CFStringRef,
        alloc: CFAllocatorRef,
        opts: u32,
    ) -> CFTypeRef;

    // Power Sources
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFArrayRef;
    fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;

    // IOHIDEventSystem (Apple Silicon thermal sensors)
    fn IOHIDEventSystemClientCreate(alloc: CFAllocatorRef) -> IOHIDEventSystemClientRef;
    fn IOHIDEventSystemClientSetMatching(client: IOHIDEventSystemClientRef, match_dict: CFDictionaryRef) -> c_int;
    fn IOHIDEventSystemClientCopyServices(client: IOHIDEventSystemClientRef) -> CFArrayRef;
    fn IOHIDServiceClientCopyEvent(sc: IOHIDServiceClientRef, ev_type: i64, a: i32, b: i64) -> IOHIDEventRef;
    fn IOHIDServiceClientCopyProperty(sc: IOHIDServiceClientRef, prop: CFStringRef) -> CFTypeRef;
    fn IOHIDEventGetFloatValue(ev: IOHIDEventRef, field: i32) -> f64;
}

#[cfg(target_arch = "aarch64")]
type IOReportSubscriptionRef = *mut c_void;

#[cfg(target_arch = "aarch64")]
unsafe extern "C" {
    fn IOReportCopyChannelsInGroup(
        group: CFStringRef,
        subgroup: CFStringRef,
        a: u64,
        b: u64,
        c: u64,
    ) -> CFDictionaryRef;
    fn IOReportMergeChannels(a: CFDictionaryRef, b: CFDictionaryRef, cfnull: CFTypeRef);
    fn IOReportCreateSubscription(
        a: *mut c_void,
        b: CFMutableDictionaryRef,
        c: *mut CFMutableDictionaryRef,
        d: u64,
        cfnull: CFTypeRef,
    ) -> IOReportSubscriptionRef;
    fn IOReportCreateSamples(
        sub: IOReportSubscriptionRef,
        chan: CFMutableDictionaryRef,
        cfnull: CFTypeRef,
    ) -> CFDictionaryRef;
    fn IOReportCreateSamplesDelta(a: CFDictionaryRef, b: CFDictionaryRef, cfnull: CFTypeRef) -> CFDictionaryRef;
    fn IOReportChannelGetGroup(item: CFDictionaryRef) -> CFStringRef;
    fn IOReportChannelGetSubGroup(item: CFDictionaryRef) -> CFStringRef;
    fn IOReportChannelGetChannelName(item: CFDictionaryRef) -> CFStringRef;
    fn IOReportSimpleGetIntegerValue(item: CFDictionaryRef, idx: i32) -> i64;
    fn IOReportChannelGetUnitLabel(item: CFDictionaryRef) -> CFStringRef;
    fn IOReportStateGetCount(item: CFDictionaryRef) -> i32;
    fn IOReportStateGetNameForIndex(item: CFDictionaryRef, idx: i32) -> CFStringRef;
    fn IOReportStateGetResidency(item: CFDictionaryRef, idx: i32) -> i64;
}

// ---------------------------------------------------------------------------
// RAII Guards for CFTypeRef and io_object_t (ZERO leaks!)
// ---------------------------------------------------------------------------
struct CfGuard(CFTypeRef);
impl CfGuard {
    fn new(p: CFTypeRef) -> Option<Self> {
        if p.is_null() { None } else { Some(Self(p)) }
    }
    fn get(&self) -> CFTypeRef {
        self.0
    }
}
impl Drop for CfGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

struct IoGuard(io_object_t);
impl IoGuard {
    fn new(o: io_object_t) -> Option<Self> {
        if o == 0 { None } else { Some(Self(o)) }
    }
}
impl Drop for IoGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

fn cfstr(s: &CStr) -> Option<CfGuard> {
    CfGuard::new(unsafe { CFStringCreateWithCString(kCFAllocatorDefault, s.as_ptr(), kCFStringEncodingUTF8) })
}

fn cfstring_to_rust(s: CFStringRef) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut buf = [0u8; 256];
    let ok =
        unsafe { CFStringGetCString(s, buf.as_mut_ptr() as *mut c_char, buf.len() as CFIndex, kCFStringEncodingUTF8) };
    if ok {
        let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..len]).into_owned()
    } else {
        String::new()
    }
}

fn cfdict_i64(dict: CFDictionaryRef, key: &CStr) -> Option<i64> {
    let k = cfstr(key)?;
    let num = unsafe { CFDictionaryGetValue(dict, k.get()) } as CFNumberRef;
    if num.is_null() {
        return None;
    }
    let mut val: i64 = 0;
    if unsafe { CFNumberGetValue(num, kCFNumberSInt64Type, &mut val as *mut _ as *mut c_void) } {
        Some(val)
    } else {
        None
    }
}

fn cfdict_i32(dict: CFDictionaryRef, key: &CStr) -> Option<i32> {
    let k = cfstr(key)?;
    let num = unsafe { CFDictionaryGetValue(dict, k.get()) } as CFNumberRef;
    if num.is_null() {
        return None;
    }
    let mut val: i32 = 0;
    if unsafe { CFNumberGetValue(num, kCFNumberSInt32Type, &mut val as *mut _ as *mut c_void) } {
        Some(val)
    } else {
        None
    }
}

fn ioreg_cfstring(entry: io_registry_entry_t, key: &CStr) -> String {
    let Some(k) = cfstr(key) else { return String::new() };
    let Some(prop) = CfGuard::new(unsafe { IORegistryEntryCreateCFProperty(entry, k.get(), kCFAllocatorDefault, 0) })
    else {
        return String::new();
    };
    cfstring_to_rust(prop.get())
}

fn ioreg_is_whole(entry: io_registry_entry_t) -> bool {
    let Some(k) = cfstr(c"Whole") else { return false };
    let Some(prop) = CfGuard::new(unsafe { IORegistryEntryCreateCFProperty(entry, k.get(), kCFAllocatorDefault, 0) })
    else {
        return false;
    };
    unsafe { CFBooleanGetValue(prop.get()) }
}

// ---------------------------------------------------------------------------
// Persistent, zero-leak Apple Silicon IOHID Thermal Client
// ---------------------------------------------------------------------------
struct HidThermals {
    client: IOHIDEventSystemClientRef,
    cpu_tdie_groups: Vec<Vec<IOHIDServiceClientRef>>,
    cpu_acc_groups: Vec<Vec<IOHIDServiceClientRef>>,
    cpu_soc_services: Vec<IOHIDServiceClientRef>,
    gpu_services: Vec<IOHIDServiceClientRef>,
}

impl Drop for HidThermals {
    fn drop(&mut self) {
        for g in &self.cpu_tdie_groups {
            for &sc in g {
                unsafe { CFRelease(sc as CFTypeRef) };
            }
        }
        for g in &self.cpu_acc_groups {
            for &sc in g {
                unsafe { CFRelease(sc as CFTypeRef) };
            }
        }
        for &sc in &self.cpu_soc_services {
            unsafe { CFRelease(sc as CFTypeRef) };
        }
        for &sc in &self.gpu_services {
            unsafe { CFRelease(sc as CFTypeRef) };
        }
        if !self.client.is_null() {
            unsafe { CFRelease(self.client as CFTypeRef) };
        }
    }
}

impl HidThermals {
    fn init() -> Option<Self> {
        let client = unsafe { IOHIDEventSystemClientCreate(kCFAllocatorDefault) };
        if client.is_null() {
            return None;
        }
        let k0 = cfstr(c"PrimaryUsagePage")?;
        let k1 = cfstr(c"PrimaryUsage")?;
        let page: i32 = 0xff00;
        let usage: i32 = 5;
        let n0 = CfGuard::new(unsafe {
            CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &page as *const _ as *const c_void)
        })?;
        let n1 = CfGuard::new(unsafe {
            CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &usage as *const _ as *const c_void)
        })?;
        let keys = [k0.get(), k1.get()];
        let vals = [n0.get(), n1.get()];
        let match_dict = CfGuard::new(unsafe {
            CFDictionaryCreate(
                kCFAllocatorDefault,
                keys.as_ptr(),
                vals.as_ptr(),
                2,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            )
        })?;
        unsafe { IOHIDEventSystemClientSetMatching(client, match_dict.get()) };
        let Some(services) = CfGuard::new(unsafe { IOHIDEventSystemClientCopyServices(client) }) else {
            unsafe { CFRelease(client as CFTypeRef) };
            return None;
        };

        let prod_key = cfstr(c"Product")?;
        let count = unsafe { CFArrayGetCount(services.get()) };

        let mut tdie_map: FxHashMap<i32, IOHIDServiceClientRef> = FxHashMap::default();
        let mut acc_map: FxHashMap<String, IOHIDServiceClientRef> = FxHashMap::default();
        let mut soc_vec = Vec::new();
        let mut gpu_vec = Vec::new();
        let mut seen_gpu_names: FxHashSet<String> = FxHashSet::default();

        for i in 0..count {
            let sc = unsafe { CFArrayGetValueAtIndex(services.get(), i) } as IOHIDServiceClientRef;
            if sc.is_null() {
                continue;
            }
            let Some(name_cf) = CfGuard::new(unsafe { IOHIDServiceClientCopyProperty(sc, prod_key.get()) }) else {
                continue;
            };
            let name = cfstring_to_rust(name_cf.get());

            // Deduplicate identical sensor names (Apple M3/M4/M5 expose 3 identical copies of every PMU tdieN!)
            let is_gpu = name.contains("GPU") || (name.starts_with("PMU TP") && name.ends_with('g'));
            let want_tdie = name.strip_prefix("PMU tdie").and_then(|r| {
                let d: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
                d.parse::<i32>().ok()
            });
            let want_acc = (name.starts_with("eACC") || name.starts_with("pACC")) && !acc_map.contains_key(&name);
            let want_soc = name.starts_with("SOC MTR Temp Sensor") && soc_vec.len() < 4;
            let want_gpu = is_gpu && !seen_gpu_names.contains(&name);

            let need_tdie = want_tdie.is_some_and(|idx| !tdie_map.contains_key(&idx));
            if !need_tdie && !want_acc && !want_soc && !want_gpu {
                continue;
            }

            let temp = Self::read_one(sc);
            if !(temp > 0.0 && temp < 150.0) {
                continue;
            }

            if let Some(idx) = want_tdie
                && !tdie_map.contains_key(&idx)
            {
                unsafe { CFRetain(sc as CFTypeRef) };
                tdie_map.insert(idx, sc);
            } else if want_acc {
                unsafe { CFRetain(sc as CFTypeRef) };
                acc_map.insert(name.clone(), sc);
            } else if want_soc {
                unsafe { CFRetain(sc as CFTypeRef) };
                soc_vec.push(sc);
            }

            if want_gpu {
                unsafe { CFRetain(sc as CFTypeRef) };
                seen_gpu_names.insert(name);
                gpu_vec.push(sc);
            }
        }

        let mut tdie_keys: Vec<i32> = tdie_map.keys().copied().collect();
        tdie_keys.sort_unstable();
        let cpu_tdie_groups = tdie_keys.into_iter().filter_map(|k| tdie_map.remove(&k).map(|s| vec![s])).collect();

        let mut acc_keys: Vec<String> = acc_map.keys().cloned().collect();
        acc_keys.sort();
        let cpu_acc_groups = acc_keys.into_iter().filter_map(|k| acc_map.remove(&k).map(|s| vec![s])).collect();

        let ht = Self { client, cpu_tdie_groups, cpu_acc_groups, cpu_soc_services: soc_vec, gpu_services: gpu_vec };
        if ht.has_cpu() || !ht.gpu_services.is_empty() { Some(ht) } else { None }
    }

    fn has_cpu(&self) -> bool {
        !self.cpu_tdie_groups.is_empty() || !self.cpu_acc_groups.is_empty() || !self.cpu_soc_services.is_empty()
    }

    #[inline]
    fn read_one(sc: IOHIDServiceClientRef) -> f64 {
        const EV_TEMP: i64 = 15;
        let Some(ev) = CfGuard::new(unsafe { IOHIDServiceClientCopyEvent(sc, EV_TEMP, 0, 0) } as CFTypeRef) else {
            return 0.0;
        };
        unsafe { IOHIDEventGetFloatValue(ev.get() as IOHIDEventRef, (EV_TEMP as i32) << 16) }
    }

    fn read_cpu(&self, out_cores: &mut Vec<i64>) -> i64 {
        out_cores.clear();
        let mut acc_sum = 0.0f64;
        let mut acc_cnt = 0usize;
        let mut tdie_sum = 0.0f64;
        let mut tdie_cnt = 0usize;

        if !self.cpu_tdie_groups.is_empty() {
            for grp in &self.cpu_tdie_groups {
                let mut s = 0.0;
                let mut c = 0usize;
                for &sc in grp {
                    let t = Self::read_one(sc);
                    if t > 0.0 && t < 150.0 {
                        s += t;
                        c += 1;
                        tdie_sum += t;
                        tdie_cnt += 1;
                    }
                }
                if c > 0 {
                    out_cores.push((s / c as f64).round() as i64);
                }
            }
        } else if !self.cpu_acc_groups.is_empty() {
            for grp in &self.cpu_acc_groups {
                let mut s = 0.0;
                let mut c = 0usize;
                for &sc in grp {
                    let t = Self::read_one(sc);
                    if t > 0.0 && t < 150.0 {
                        s += t;
                        c += 1;
                        acc_sum += t;
                        acc_cnt += 1;
                    }
                }
                if c > 0 {
                    out_cores.push((s / c as f64).round() as i64);
                }
            }
        }

        if acc_cnt > 0 {
            return (acc_sum / acc_cnt as f64).round() as i64;
        }
        if tdie_cnt > 0 {
            return (tdie_sum / tdie_cnt as f64).round() as i64;
        }
        let mut soc_sum = 0.0;
        let mut soc_cnt = 0usize;
        for &sc in &self.cpu_soc_services {
            let t = Self::read_one(sc);
            if t > 0.0 && t < 150.0 {
                soc_sum += t;
                soc_cnt += 1;
            }
        }
        if soc_cnt > 0 { (soc_sum / soc_cnt as f64).round() as i64 } else { 0 }
    }

    fn read_gpu(&self) -> Option<i64> {
        if self.gpu_services.is_empty() {
            return None;
        }
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for &sc in &self.gpu_services {
            let t = Self::read_one(sc);
            if t > 0.0 && t < 150.0 {
                sum += t;
                cnt += 1;
            }
        }
        if cnt > 0 { Some((sum / cnt as f64).round() as i64) } else { None }
    }
}

// ---------------------------------------------------------------------------
// Intel Mac AppleSMC persistent handle
// ---------------------------------------------------------------------------
struct SmcHandle {
    conn: io_connect_t,
    core_offset: usize,
}

impl Drop for SmcHandle {
    fn drop(&mut self) {
        if self.conn != 0 {
            unsafe { IOServiceClose(self.conn) };
        }
    }
}

impl SmcHandle {
    fn open() -> Option<Self> {
        let mut iter: io_iterator_t = 0;
        let matching = unsafe { IOServiceMatching(c"AppleSMC".as_ptr()) };
        if unsafe { IOServiceGetMatchingServices(0, matching as CFDictionaryRef, &mut iter) } != KERN_SUCCESS {
            return None;
        }
        let _iter_g = IoGuard::new(iter)?;
        let dev = unsafe { IOIteratorNext(iter) };
        let _dev_g = IoGuard::new(dev)?;
        let mut conn: io_connect_t = 0;
        if unsafe { IOServiceOpen(dev, mach_task_self(), 0, &mut conn) } != KERN_SUCCESS {
            return None;
        }
        let mut h = Self { conn, core_offset: 0 };
        if h.get_temp(-1) < 0 {
            return None;
        }
        if h.get_temp(0) < 0 && h.get_temp(1) >= 0 {
            h.core_offset = 1;
        }
        Some(h)
    }

    fn read_key(&self, key: &[u8; 4]) -> Option<i64> {
        let mut input = SMCKeyData_t::default();
        let mut output = SMCKeyData_t::default();
        input.key = u32::from_be_bytes(*key);
        input.data8 = 9; // SMC_CMD_READ_KEYINFO
        let mut out_sz = size_of::<SMCKeyData_t>();
        let rc = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                2,
                &input as *const _ as *const c_void,
                size_of::<SMCKeyData_t>(),
                &mut output as *mut _ as *mut c_void,
                &mut out_sz,
            )
        };
        if rc != KERN_SUCCESS || output.keyInfo.dataSize == 0 {
            return None;
        }
        let dtype = output.keyInfo.dataType.to_be_bytes();
        if &dtype != b"sp78" {
            return None;
        }
        input.keyInfo.dataSize = output.keyInfo.dataSize;
        input.data8 = 5; // SMC_CMD_READ_BYTES
        let mut out_sz2 = size_of::<SMCKeyData_t>();
        let rc2 = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                2,
                &input as *const _ as *const c_void,
                size_of::<SMCKeyData_t>(),
                &mut output as *mut _ as *mut c_void,
                &mut out_sz2,
            )
        };
        if rc2 != KERN_SUCCESS {
            return None;
        }
        let val = (output.bytes[0] as i8 as i32) * 256 + (output.bytes[1] as i32);
        Some((val as f64 / 256.0) as i64)
    }

    fn get_temp(&self, core: i32) -> i64 {
        const IDX: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        if core < 0 {
            return self.read_key(b"TC0P").unwrap_or(-1);
        }
        let c = core as usize;
        if c >= IDX.len() {
            return -1;
        }
        self.read_key(&[b'T', b'C', IDX[c], b'c']).or_else(|| self.read_key(&[b'T', b'C', IDX[c], b'C'])).unwrap_or(-1)
    }
}

// ---------------------------------------------------------------------------
// Apple Silicon IOReport (GPU util/freq/watts + CPU package watts!)
// ---------------------------------------------------------------------------
#[cfg(target_arch = "aarch64")]
struct AppleSiliconReport {
    sub: IOReportSubscriptionRef,
    chan: CFMutableDictionaryRef,
    sub_dict: CFMutableDictionaryRef,
    prev_sample: CFDictionaryRef,
    prev_time_ms: u64,
    gpu_freqs: Vec<u32>,
    last_cpu_watts: f32,
    got_cpu_watts: bool,
}

#[cfg(target_arch = "aarch64")]
impl Drop for AppleSiliconReport {
    fn drop(&mut self) {
        unsafe {
            if !self.prev_sample.is_null() {
                CFRelease(self.prev_sample as CFTypeRef);
            }
            if !self.sub_dict.is_null() {
                CFRelease(self.sub_dict as CFTypeRef);
            }
            if !self.chan.is_null() {
                CFRelease(self.chan as CFTypeRef);
            }
            if !self.sub.is_null() {
                CFRelease(self.sub as CFTypeRef);
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
impl AppleSiliconReport {
    fn get_gpu_freqs() -> Vec<u32> {
        let mut freqs = Vec::new();
        let mut iter: io_iterator_t = 0;
        let matching = unsafe { IOServiceMatching(c"AppleARMIODevice".as_ptr()) };
        if unsafe { IOServiceGetMatchingServices(0, matching as CFDictionaryRef, &mut iter) } != KERN_SUCCESS {
            return freqs;
        }
        let Some(_iter_g) = IoGuard::new(iter) else { return freqs };
        let Some(vs_key) = cfstr(c"voltage-states9") else { return freqs };

        loop {
            let entry = unsafe { IOIteratorNext(iter) };
            if entry == 0 {
                break;
            }
            let _eg = IoGuard::new(entry);
            let mut name_buf = [0u8; 128];
            if unsafe { IORegistryEntryGetName(entry, name_buf.as_mut_ptr() as *mut c_char) } == KERN_SUCCESS {
                let len = name_buf.iter().position(|&b| b == 0).unwrap_or(0);
                if &name_buf[..len] == b"pmgr" {
                    let mut props_raw: CFMutableDictionaryRef = ptr::null_mut();
                    if unsafe { IORegistryEntryCreateCFProperties(entry, &mut props_raw, kCFAllocatorDefault, 0) }
                        == KERN_SUCCESS
                        && !props_raw.is_null()
                    {
                        let _pg = CfGuard::new(props_raw as CFTypeRef);
                        let data =
                            unsafe { CFDictionaryGetValue(props_raw as CFDictionaryRef, vs_key.get()) } as CFDataRef;
                        if !data.is_null() {
                            let dlen = unsafe { CFDataGetLength(data) } as usize;
                            let ptr = unsafe { CFDataGetBytePtr(data) };
                            if !ptr.is_null() {
                                let slice = unsafe { std::slice::from_raw_parts(ptr, dlen) };
                                for chunk in slice.as_chunks::<8>().0 {
                                    let hz = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                                    if hz > 0 {
                                        freqs.push(hz / 1_000_000);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        freqs
    }

    fn init(timebase: mach_timebase_info_data_t) -> Option<Self> {
        let gpu_freqs = Self::get_gpu_freqs();
        let g_stats = cfstr(c"GPU Stats")?;
        let g_sub = cfstr(c"GPU Performance States")?;
        let e_group = cfstr(c"Energy Model")?;

        let gpu_chan = CfGuard::new(unsafe { IOReportCopyChannelsInGroup(g_stats.get(), g_sub.get(), 0, 0, 0) });
        let energy_chan = CfGuard::new(unsafe { IOReportCopyChannelsInGroup(e_group.get(), ptr::null(), 0, 0, 0) });
        if gpu_chan.is_none() && energy_chan.is_none() {
            return None;
        }
        if let (Some(gc), Some(ec)) = (&gpu_chan, &energy_chan) {
            unsafe { IOReportMergeChannels(gc.get(), ec.get(), ptr::null()) };
        }
        let base = gpu_chan.as_ref().or(energy_chan.as_ref())?.get();
        let count = unsafe { CFDictionaryGetCount(base) };
        let chan = unsafe { CFDictionaryCreateMutableCopy(kCFAllocatorDefault, count, base) };
        if chan.is_null() {
            return None;
        }
        let mut sub_dict: CFMutableDictionaryRef = ptr::null_mut();
        let sub = unsafe { IOReportCreateSubscription(ptr::null_mut(), chan, &mut sub_dict, 0, ptr::null()) };
        if sub.is_null() {
            if !sub_dict.is_null() {
                unsafe { CFRelease(sub_dict as CFTypeRef) };
            }
            unsafe { CFRelease(chan as CFTypeRef) };
            return None;
        }
        let sample_chan = if !sub_dict.is_null() { sub_dict } else { chan };
        let prev_sample = unsafe { IOReportCreateSamples(sub, sample_chan, ptr::null()) };
        let prev_time_ms = mach_time_ms(timebase);

        Some(Self {
            sub,
            chan,
            sub_dict,
            prev_sample,
            prev_time_ms,
            gpu_freqs,
            last_cpu_watts: 0.0,
            got_cpu_watts: false,
        })
    }

    fn sample(&mut self, timebase: mach_timebase_info_data_t, gpu: &mut GpuInfo, max_width: usize) {
        let hist_cap = (max_width * 2).max(256);
        let sample_chan = if !self.sub_dict.is_null() { self.sub_dict } else { self.chan };
        let cur_sample = unsafe { IOReportCreateSamples(self.sub, sample_chan, ptr::null()) };
        if cur_sample.is_null() {
            return;
        }
        let cur_ms = mach_time_ms(timebase);
        let dt_ms = cur_ms.saturating_sub(self.prev_time_ms).max(1);

        let delta = if !self.prev_sample.is_null() {
            let d = unsafe { IOReportCreateSamplesDelta(self.prev_sample, cur_sample, ptr::null()) };
            unsafe { CFRelease(self.prev_sample as CFTypeRef) };
            CfGuard::new(d as CFTypeRef)
        } else {
            None
        };
        self.prev_sample = cur_sample;
        self.prev_time_ms = cur_ms;

        let Some(delta) = delta else { return };
        let Some(ch_key) = cfstr(c"IOReportChannels") else { return };
        let channels = unsafe { CFDictionaryGetValue(delta.get(), ch_key.get()) } as CFArrayRef;
        if channels.is_null() {
            return;
        }

        let count = unsafe { CFArrayGetCount(channels) };
        let mut gpu_util: Option<i64> = None;
        let mut gpu_watts: Option<f64> = None;
        let mut cpu_watts: Option<f64> = None;

        for i in 0..count {
            let item = unsafe { CFArrayGetValueAtIndex(channels, i) } as CFDictionaryRef;
            if item.is_null() {
                continue;
            }
            let group = cfstring_to_rust(unsafe { IOReportChannelGetGroup(item) });
            let subgroup = cfstring_to_rust(unsafe { IOReportChannelGetSubGroup(item) });
            let channel = cfstring_to_rust(unsafe { IOReportChannelGetChannelName(item) });

            if group == "GPU Stats" && subgroup == "GPU Performance States" && channel == "GPUPH" {
                let sc = unsafe { IOReportStateGetCount(item) };
                if sc > 0 {
                    let mut total_res = 0i64;
                    let mut active_res = 0i64;
                    let mut weighted_freq = 0.0f64;
                    let mut offset = 0i32;
                    for s in 0..sc {
                        let sname = cfstring_to_rust(unsafe { IOReportStateGetNameForIndex(item, s) });
                        if matches!(sname.as_str(), "IDLE" | "OFF" | "DOWN") {
                            offset = s + 1;
                        }
                        total_res += unsafe { IOReportStateGetResidency(item, s) };
                    }
                    for s in offset..sc {
                        let res = unsafe { IOReportStateGetResidency(item, s) };
                        active_res += res;
                        let fi = (s - offset) as usize;
                        if fi < self.gpu_freqs.len() {
                            weighted_freq += (res as f64) * (self.gpu_freqs[fi] as f64);
                        }
                    }
                    if total_res > 0 {
                        let pct = ((active_res as f64 / total_res as f64) * 100.0).round() as i64;
                        gpu_util = Some(pct.clamp(0, 100));
                        if active_res > 0 && !self.gpu_freqs.is_empty() {
                            gpu.gpu_clock_speed = (weighted_freq / active_res as f64).round() as u32;
                        }
                    }
                }
            } else if group == "Energy Model" && (channel == "GPU Energy" || channel == "CPU Energy") {
                let unit = cfstring_to_rust(unsafe { IOReportChannelGetUnitLabel(item) });
                let raw = unsafe { IOReportSimpleGetIntegerValue(item, 0) } as f64;
                let joules = if unit.contains("nJ") {
                    raw / 1e9
                } else if unit.contains("uJ") || unit.contains("µJ") {
                    raw / 1e6
                } else if unit.contains("mJ") {
                    raw / 1e3
                } else {
                    raw
                };
                let watts = joules / (dt_ms as f64 / 1000.0);
                if channel == "GPU Energy" {
                    gpu_watts = Some(watts.max(0.0));
                } else {
                    cpu_watts = Some(watts.max(0.0));
                }
            }
        }

        if let Some(u) = gpu_util {
            gpu.gpu_totals.push(u, hist_cap);
            gpu.mem_utilization_percent.push(u, hist_cap);
        }
        if let Some(w) = gpu_watts {
            gpu.pwr_usage = (w * 1000.0).round() as i64;
            if gpu.pwr_usage > gpu.pwr_max_usage {
                gpu.pwr_max_usage = gpu.pwr_usage;
            }
            let pct = ((gpu.pwr_usage as f64 * 100.0) / gpu.pwr_max_usage.max(1) as f64).round() as i64;
            gpu.gpu_pwr_totals.push(pct.clamp(0, 100), hist_cap);
        }
        if let Some(cw) = cpu_watts {
            self.last_cpu_watts = cw as f32;
            self.got_cpu_watts = true;
        }
    }
}

fn mach_time_ms(tb: mach_timebase_info_data_t) -> u64 {
    let denom = tb.denom.max(1) as u128;
    let ns = (unsafe { mach_absolute_time() } as u128 * tb.numer as u128) / denom;
    (ns / 1_000_000) as u64
}

fn sysctl_string(name: &CStr) -> Option<String> {
    let mut size: usize = 0;
    if unsafe { libc::sysctlbyname(name.as_ptr(), ptr::null_mut(), &mut size, ptr::null_mut(), 0) } != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    if unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut size, ptr::null_mut(), 0) } != 0
    {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(size);
    Some(String::from_utf8_lossy(&buf[..len]).into_owned())
}

// ---------------------------------------------------------------------------
// macOS PlatformCollector (Zero-leak, O(N) PIDs, Shared Mach syscalls!)
// ---------------------------------------------------------------------------
pub struct PlatformCollector {
    core_count: usize,
    physical_core_count: usize,
    page_size: u64,
    clk_tck: u64,
    mach_tck: f64,
    timebase: mach_timebase_info_data_t,
    total_mem: u64,
    last_temp_ms: u64,
    last_pkg_temp: i64,

    // Cached CPU ticks (shared with Proc::collect!)
    core_old_totals: Vec<u64>,
    core_old_idles: Vec<u64>,
    cpu_old_totals: u64,
    cpu_old_idles: u64,
    cpu_old_states: [u64; 4],
    last_total_cputimes: u64,
    old_proc_cputimes: u64,

    // Cached VM memory used (shared with Apple Silicon GPU unified VRAM!)
    last_mem_used_unified: u64,

    // Persistent thermal/GPU handles
    hid_thermals: Option<HidThermals>,
    smc: Option<SmcHandle>,
    #[cfg(target_arch = "aarch64")]
    apple_report: Option<AppleSiliconReport>,
    has_battery: bool,

    // Disks tracking
    last_found_disks: Vec<String>,

    // Reusable scratch buffers (ZERO per-tick giant allocations!)
    uid_cache: FxHashMap<u32, String>,
    kinfo_buf: Vec<u8>,
    procargs_buf: Vec<u8>,
    iflist_buf: Vec<u8>,
    temp_core_scratch: Vec<i64>,
    seen_pids: FxHashSet<u32>,
}

impl PlatformCollector {
    fn query_battery(&mut self) -> BatteryInfo {
        if !self.has_battery {
            return BatteryInfo::default();
        }
        let Some(ps_info) = CfGuard::new(unsafe { IOPSCopyPowerSourcesInfo() }) else {
            self.has_battery = false;
            return BatteryInfo::default();
        };
        let Some(ps_list) = CfGuard::new(unsafe { IOPSCopyPowerSourcesList(ps_info.get()) }) else {
            self.has_battery = false;
            return BatteryInfo::default();
        };
        if unsafe { CFArrayGetCount(ps_list.get()) } == 0 {
            self.has_battery = false;
            return BatteryInfo::default();
        }
        let item = unsafe { CFArrayGetValueAtIndex(ps_list.get(), 0) };
        let desc = unsafe { IOPSGetPowerSourceDescription(ps_info.get(), item) };
        if desc.is_null() {
            return BatteryInfo::default();
        }

        let percent = cfdict_i32(desc, c"Current Capacity").unwrap_or(0);
        let seconds = cfdict_i32(desc, c"Time to Empty").map(|m| (m as i64) * 60).unwrap_or(-1);
        let mut status = "discharging".to_string();
        if let Some(k) = cfstr(c"Is Charging") {
            let b = unsafe { CFDictionaryGetValue(desc, k.get()) } as CFBooleanRef;
            if !b.is_null() && unsafe { CFBooleanGetValue(b) } {
                status = "charging".into();
            }
        }
        if percent == 100 {
            status = "full".into();
        }

        // Read battery wattage from AppleSmartBattery IOKit node (instantaneous V * A)
        let watts = Self::query_battery_watts().unwrap_or(-1.0);

        BatteryInfo { present: true, percent, watts, seconds, status }
    }

    fn query_battery_watts() -> Option<f32> {
        let mut iter: io_iterator_t = 0;
        let matching = unsafe { IOServiceMatching(c"AppleSmartBattery".as_ptr()) };
        if unsafe { IOServiceGetMatchingServices(0, matching as CFDictionaryRef, &mut iter) } != KERN_SUCCESS {
            return None;
        }
        let _ig = IoGuard::new(iter)?;
        let entry = unsafe { IOIteratorNext(iter) };
        let _eg = IoGuard::new(entry)?;
        let mut props: CFMutableDictionaryRef = ptr::null_mut();
        if unsafe { IORegistryEntryCreateCFProperties(entry, &mut props, kCFAllocatorDefault, 0) } != KERN_SUCCESS
            || props.is_null()
        {
            return None;
        }
        let _pg = CfGuard::new(props as CFTypeRef)?;
        let mv = cfdict_i64(props as CFDictionaryRef, c"Voltage")?;
        let ma = cfdict_i64(props as CFDictionaryRef, c"InstantAmperage")
            .or_else(|| cfdict_i64(props as CFDictionaryRef, c"Amperage"))?;
        let watts = ((mv as f64) * (ma.abs() as f64)) / 1_000_000.0;
        if watts > 0.0 && watts < 300.0 { Some(watts as f32) } else { None }
    }

    fn query_cpu_hz() -> String {
        let mut freq: u32 = 0;
        let mut sz = size_of::<u32>();
        let mut mib = [libc::CTL_HW, libc::HW_CPU_FREQ];
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 2, &mut freq as *mut _ as *mut c_void, &mut sz, ptr::null_mut(), 0) }
            == 0
            && freq > 0
        {
            let ghz = (freq as f64) / 1e9;
            return format!("{ghz:.1} GHz");
        }
        String::new()
    }

    fn resolve_uid(&mut self, uid: u32) -> String {
        if let Some(u) = self.uid_cache.get(&uid) {
            return u.clone();
        }
        let pwd = unsafe { libc::getpwuid(uid) };
        let name = if !pwd.is_null() && !unsafe { (*pwd).pw_name }.is_null() {
            unsafe { CStr::from_ptr((*pwd).pw_name) }.to_string_lossy().into_owned()
        } else {
            uid.to_string()
        };
        self.uid_cache.insert(uid, name.clone());
        name
    }

    fn collect_disk_io(
        &self,
        disks: &mut FxHashMap<String, DiskInfo>,
        mapping: &FxHashMap<String, String>,
        max_width: usize,
    ) -> i32 {
        let mut disk_ios = 0i32;
        let mut iter: io_iterator_t = 0;
        let matching = unsafe { IOServiceMatching(c"IOMediaBSDClient".as_ptr()) };
        if unsafe { IOServiceGetMatchingServices(0, matching as CFDictionaryRef, &mut iter) } != KERN_SUCCESS {
            return 0;
        }
        let Some(_ig) = IoGuard::new(iter) else { return 0 };
        let Some(stats_key) = cfstr(c"Statistics") else { return 0 };
        let hist_cap = (max_width * 2).max(64);

        loop {
            let drive = unsafe { IOIteratorNext(iter) };
            if drive == 0 {
                break;
            }
            let _dg = IoGuard::new(drive);
            let mut vol_ref: io_registry_entry_t = 0;
            unsafe { IORegistryEntryGetParentEntry(drive, c"IOService".as_ptr(), &mut vol_ref) };
            let Some(_vg) = IoGuard::new(vol_ref) else { continue };
            if ioreg_is_whole(vol_ref) {
                continue;
            }

            let mut dev = ioreg_cfstring(vol_ref, c"VolGroupMntFromName");
            if !mapping.contains_key(&dev) {
                let bsd = ioreg_cfstring(vol_ref, c"BSD Name");
                if !bsd.is_empty() {
                    dev = format!("/dev/{bsd}");
                }
            }
            let Some(mp) = mapping.get(&dev) else { continue };
            let Some(disk) = disks.get_mut(mp) else { continue };

            let mut props: CFMutableDictionaryRef = ptr::null_mut();
            if unsafe { IORegistryEntryCreateCFProperties(vol_ref, &mut props, kCFAllocatorDefault, 0) } != KERN_SUCCESS
                || props.is_null()
            {
                continue;
            }
            let _pg = CfGuard::new(props as CFTypeRef);
            let stats = unsafe { CFDictionaryGetValue(props as CFDictionaryRef, stats_key.get()) } as CFDictionaryRef;
            if stats.is_null() {
                continue;
            }
            disk_ios += 1;
            let read_bytes = cfdict_i64(stats, c"Bytes read from block device").unwrap_or(0);
            let write_bytes = cfdict_i64(stats, c"Bytes written to block device").unwrap_or(0);

            if disk.io_read.is_empty() {
                disk.io_read.push(0, hist_cap);
            } else {
                disk.io_read.push((read_bytes - disk.old_io[0]).max(0), hist_cap);
            }
            disk.old_io[0] = read_bytes;

            if disk.io_write.is_empty() {
                disk.io_write.push(0, hist_cap);
            } else {
                disk.io_write.push((write_bytes - disk.old_io[1]).max(0), hist_cap);
            }
            disk.old_io[1] = write_bytes;

            if disk.io_activity.is_empty() {
                disk.io_activity.push(0, hist_cap);
            } else {
                let comb = disk.io_read.last() + disk.io_write.last();
                let act = ((comb as f64) / ((1u64 << 20) as f64)).round() as i64;
                disk.io_activity.push(act.clamp(0, 100), hist_cap);
            }
        }
        disk_ios
    }

    fn collect_detailed(&self, pid: u32, procs: &mut ProcState, total_mem: u64, cfg: &Config, max_width: usize) {
        if pid != procs.detailed.last_pid {
            procs.detailed = Default::default();
            procs.detailed.last_pid = pid;
            procs.detailed.skip_smaps = !cfg.proc_info_smaps;
        }
        let Some(p_info) = procs.procs.iter().find(|p| p.pid == pid).cloned() else {
            return;
        };
        procs.detailed.entry = p_info;
        if !cfg.proc_per_core {
            procs.detailed.entry.cpu_p *= self.core_count as f64;
        }
        let cap = max_width.max(32);
        procs.detailed.cpu_percent.push((procs.detailed.entry.cpu_p.round() as i64).clamp(0, 100), cap);

        let now_s =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let elapsed_s = if procs.detailed.entry.state != 'X' {
            now_s.saturating_sub(procs.detailed.entry.cpu_s / 1_000_000)
        } else {
            procs.detailed.entry.death_time
        };
        let mut el = sec_to_dhms(elapsed_s, false, false);
        if el.len() > 8 {
            el.truncate(el.len() - 3);
        }
        procs.detailed.elapsed = el;

        if procs.detailed.parent.is_empty()
            && let Some(par) = procs.procs.iter().find(|p| p.pid == procs.detailed.entry.ppid)
        {
            procs.detailed.parent = par.name.clone();
        }

        procs.detailed.status = crate::data::proc_state_str(procs.detailed.entry.state).to_string();
        let mem_b = procs.detailed.entry.mem as i64;
        procs.detailed.mem_bytes.push(mem_b, cap);
        procs.detailed.memory = floating_humanizer(procs.detailed.entry.mem, false, 0, false, false, cfg);
        if procs.detailed.first_mem == -1
            || procs.detailed.first_mem < mem_b / 2
            || procs.detailed.first_mem > mem_b * 4
        {
            procs.detailed.first_mem = ((mem_b as u64).saturating_mul(2)).min(total_mem) as i64;
            procs.detailed_redraw_req = true;
        }

        let mut rusage = MaybeUninit::<rusage_info_v6>::zeroed();
        if unsafe { proc_pid_rusage(pid as c_int, RUSAGE_INFO_CURRENT, rusage.as_mut_ptr() as *mut c_void) } == 0 {
            let ru = unsafe { rusage.assume_init() };
            procs.detailed.io_read = floating_humanizer(ru.ri_diskio_bytesread, false, 0, false, false, cfg);
            procs.detailed.io_write = floating_humanizer(ru.ri_diskio_byteswritten, false, 0, false, false, cfg);
        }
    }
}

impl Collector for PlatformCollector {
    fn init(cfg: &mut Config, cpu: &mut CpuInfo, gpus: &mut GpuCollection, mem: &mut MemInfo) -> Self {
        let core_count = (unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }).max(1) as usize;
        let mut phys_cores: i64 = core_count as i64;
        let mut sz = size_of::<i64>();
        unsafe {
            libc::sysctlbyname(
                c"hw.physicalcpu".as_ptr(),
                &mut phys_cores as *mut _ as *mut c_void,
                &mut sz,
                ptr::null_mut(),
                0,
            );
        }
        let page_size = (unsafe { libc::sysconf(libc::_SC_PAGE_SIZE) }).max(4096) as u64;
        let clk_tck = (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(100) as u64;
        let arg_max = (unsafe { libc::sysconf(libc::_SC_ARG_MAX) }).clamp(4096, 1_048_576) as usize;

        let mut tb = mach_timebase_info_data_t { numer: 1, denom: 1 };
        unsafe { mach_timebase_info(&mut tb) };
        let mach_tck = (tb.numer as f64) / (tb.denom.max(1) as f64);

        let mut memsize: u64 = 0;
        let mut msz = size_of::<u64>();
        unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                &mut memsize as *mut _ as *mut c_void,
                &mut msz,
                ptr::null_mut(),
                0,
            );
        }

        let hid_thermals = HidThermals::init();
        let smc = if hid_thermals.as_ref().is_some_and(|h| h.has_cpu()) { None } else { SmcHandle::open() };
        let got_sensors = hid_thermals.as_ref().is_some_and(|h| h.has_cpu()) || smc.is_some();

        #[cfg(target_arch = "aarch64")]
        let apple_report = if cfg.shown_gpus.contains("apple") { AppleSiliconReport::init(tb) } else { None };

        let raw_brand = sysctl_string(c"machdep.cpu.brand_string").unwrap_or_else(|| "Apple Silicon".into());
        cpu.cpu_name = trim_cpu_name(&raw_brand);
        cpu.core_count = core_count;
        cpu.core_percent = (0..core_count).map(|_| History::with_capacity(48)).collect();
        cpu.temp = (0..=core_count).map(|_| History::with_capacity(24)).collect();
        cpu.temp_max = 95;
        cpu.got_sensors = got_sensors;
        cpu.available_fields =
            vec!["Auto".into(), "total".into(), "user".into(), "nice".into(), "system".into(), "idle".into()];
        cpu.available_sensors = vec!["Auto".into()];
        cpu.container_engine = detect_container();
        cpu.cpu_hz = Self::query_cpu_hz();
        mem.total_mem = memsize;

        #[cfg(target_arch = "aarch64")]
        if let Some(ref rep) = apple_report {
            let g = GpuInfo {
                name: format!("{raw_brand} GPU"),
                pwr_max_usage: 20_000,
                temp_max: 110,
                mem_total: memsize as i64,
                supported: GpuSupported {
                    gpu_utilization: true,
                    mem_utilization: true,
                    gpu_clock: !rep.gpu_freqs.is_empty(),
                    mem_clock: false,
                    pwr_usage: true,
                    pwr_state: false,
                    temp_info: hid_thermals.as_ref().is_some_and(|h| !h.gpu_services.is_empty()),
                    mem_total: true,
                    mem_used: true,
                    pcie_txrx: false,
                    encoder_utilization: false,
                    decoder_utilization: false,
                },
                ..Default::default()
            };
            gpus.pwr_total_max += g.pwr_max_usage;
            gpus.gpus.push(g);
            gpus.recompute_offsets();
            for f in
                ["gpu-totals", "gpu-vram-totals", "gpu-pwr-totals", "gpu-average", "gpu-vram-total", "gpu-pwr-total"]
            {
                cpu.available_fields.push(f.into());
            }
            log_debug!("Apple Silicon GPU initialized via IOReport ({} DVFS states)", rep.gpu_freqs.len());
        }

        let mut collector = Self {
            core_count,
            physical_core_count: phys_cores.max(1) as usize,
            page_size,
            clk_tck,
            mach_tck,
            timebase: tb,
            total_mem: memsize,
            last_temp_ms: 0,
            last_pkg_temp: 0,
            core_old_totals: vec![0; core_count],
            core_old_idles: vec![0; core_count],
            cpu_old_totals: 0,
            cpu_old_idles: 0,
            cpu_old_states: [0; 4],
            last_total_cputimes: 0,
            old_proc_cputimes: 0,
            last_mem_used_unified: 0,
            hid_thermals,
            smc,
            #[cfg(target_arch = "aarch64")]
            apple_report,
            has_battery: true,
            last_found_disks: Vec::new(),
            uid_cache: FxHashMap::default(),
            kinfo_buf: Vec::with_capacity(256 * 1024),
            procargs_buf: vec![0u8; arg_max.min(65536)],
            iflist_buf: Vec::with_capacity(32 * 1024),
            temp_core_scratch: Vec::with_capacity(core_count),
            seen_pids: FxHashSet::default(),
        };

        // Initial baseline collection
        collector.collect_cpu(cfg, cpu, 120);
        collector.collect_mem(cfg, mem, 120);
        collector.collect_gpus(cfg, gpus, 120);
        collector
    }

    fn system_uptime(&self) -> f64 {
        let mut boottime = libc::timeval { tv_sec: 0, tv_usec: 0 };
        let mut sz = size_of::<libc::timeval>();
        let mut mib = [libc::CTL_KERN, libc::KERN_BOOTTIME];
        if unsafe {
            libc::sysctl(mib.as_mut_ptr(), 2, &mut boottime as *mut _ as *mut c_void, &mut sz, ptr::null_mut(), 0)
        } == 0
        {
            let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
            unsafe { libc::gettimeofday(&mut now, ptr::null_mut()) };
            return (now.tv_sec - boottime.tv_sec).max(0) as f64;
        }
        0.0
    }

    fn collect_cpu(&mut self, cfg: &Config, cpu: &mut CpuInfo, max_width: usize) {
        cpu.uptime_secs = self.system_uptime();
        unsafe { libc::getloadavg(cpu.load_avg.as_mut_ptr(), 3) };

        let mut cpu_count: natural_t = 0;
        let mut info_array: processor_info_array_t = ptr::null_mut();
        let mut info_count: mach_msg_type_number_t = 0;
        let rc = unsafe {
            host_processor_info(
                mach_host_self(),
                PROCESSOR_CPU_LOAD_INFO,
                &mut cpu_count,
                &mut info_array,
                &mut info_count,
            )
        };
        if rc != KERN_SUCCESS || info_array.is_null() {
            log_error!("host_processor_info failed: {rc}");
            return;
        }

        let hist_cap = (max_width * 2).max(64);
        let mut glob_totals = 0u64;
        let mut glob_idles = 0u64;
        let mut summed = [0u64; 4]; // [user, nice, system, idle]
        let slice = unsafe { std::slice::from_raw_parts(info_array as *const u32, info_count as usize) };

        for i in 0..(cpu_count as usize).min(self.core_count) {
            let base = i * CPU_STATE_MAX;
            if base + CPU_STATE_MAX > slice.len() {
                break;
            }
            let u = slice[base + CPU_STATE_USER] as u64;
            let n = slice[base + CPU_STATE_NICE] as u64;
            let s = slice[base + CPU_STATE_SYSTEM] as u64;
            let id = slice[base + CPU_STATE_IDLE] as u64;
            summed[0] += u;
            summed[1] += n;
            summed[2] += s;
            summed[3] += id;
            let tot = u + n + s + id;
            glob_totals += tot;
            glob_idles += id;

            let dt = tot.saturating_sub(self.core_old_totals[i]);
            let di = id.saturating_sub(self.core_old_idles[i]);
            self.core_old_totals[i] = tot;
            self.core_old_idles[i] = id;
            let pct = if dt == 0 { 0 } else { (((dt.saturating_sub(di)) as f64 * 100.0) / dt as f64).round() as i64 };
            cpu.core_percent[i].push(pct.clamp(0, 100), 64);
        }

        // Correctly deallocate using size_of::<integer_t>() (fixing upstream btop 2x over-dealloc bug!)
        unsafe {
            vm_deallocate(mach_task_self(), info_array as vm_address_t, (info_count as usize) * size_of::<integer_t>());
        }

        self.last_total_cputimes = glob_totals;
        let calc_tot = glob_totals.saturating_sub(self.cpu_old_totals).max(1);
        let calc_idle = glob_idles.saturating_sub(self.cpu_old_idles);
        self.cpu_old_totals = glob_totals;
        self.cpu_old_idles = glob_idles;

        let to_pct = |cur: u64, old: &mut u64| -> i64 {
            let d = cur.saturating_sub(*old);
            *old = cur;
            ((d as f64 * 100.0) / calc_tot as f64).round().clamp(0.0, 100.0) as i64
        };
        cpu.user.push(to_pct(summed[0], &mut self.cpu_old_states[0]), hist_cap);
        cpu.nice.push(to_pct(summed[1], &mut self.cpu_old_states[1]), hist_cap);
        cpu.system.push(to_pct(summed[2], &mut self.cpu_old_states[2]), hist_cap);
        cpu.idle.push(to_pct(summed[3], &mut self.cpu_old_states[3]), hist_cap);
        let total_pct =
            (((calc_tot.saturating_sub(calc_idle)) as f64 * 100.0) / calc_tot as f64).round().clamp(0.0, 100.0) as i64;
        cpu.total.push(total_pct, hist_cap);

        // CPU watts from Apple Silicon IOReport Energy Model!
        #[cfg(target_arch = "aarch64")]
        if let Some(ref rep) = self.apple_report
            && rep.got_cpu_watts
        {
            cpu.supports_watts = true;
            cpu.usage_watts = rep.last_cpu_watts;
        }

        if cfg.show_cpu_freq {
            let hz = Self::query_cpu_hz();
            if !hz.is_empty() {
                cpu.cpu_hz = hz;
            }
        }

        // Persistent zero-leak temperature read (cached up to 1s so sub-second ticks don't hammer hidd)
        if cfg.check_temp && cpu.got_sensors {
            cpu.temp_max = 95;
            let now = now_ms();
            let refresh_temp = self.last_temp_ms == 0 || now.saturating_sub(self.last_temp_ms) >= 1000;
            if let Some(ref ht) = self.hid_thermals
                && ht.has_cpu()
            {
                if refresh_temp {
                    let pkg = ht.read_cpu(&mut self.temp_core_scratch);
                    if pkg > 0 {
                        self.last_pkg_temp = pkg;
                    }
                    self.last_temp_ms = now;
                }
                if self.last_pkg_temp > 0 {
                    cpu.temp[0].push(self.last_pkg_temp, 20);
                }
                cpu.cpu_temp_only = self.temp_core_scratch.is_empty();
                if cfg.show_coretemp && !self.temp_core_scratch.is_empty() {
                    let n_sens = self.temp_core_scratch.len();
                    for c in 0..self.core_count {
                        let idx = (c * n_sens) / self.core_count;
                        if c + 1 < cpu.temp.len() {
                            cpu.temp[c + 1].push(self.temp_core_scratch[idx], 20);
                        }
                    }
                }
            } else if let Some(ref smc) = self.smc {
                let pkg = smc.get_temp(-1);
                if pkg > 0 {
                    cpu.temp[0].push(pkg, 20);
                }
                let tpc = (self.core_count / self.physical_core_count.max(1)).max(1);
                for c in 0..self.core_count {
                    let t = smc.get_temp((c / tpc + smc.core_offset) as i32);
                    if t > 0 && c + 1 < cpu.temp.len() {
                        cpu.temp[c + 1].push(t, 20);
                    }
                }
            }
        }

        if cfg.show_battery && self.has_battery {
            cpu.battery = self.query_battery();
        }
    }

    fn collect_gpus(&mut self, cfg: &Config, gpus: &mut GpuCollection, max_width: usize) {
        #[cfg(target_arch = "aarch64")]
        if let (Some(rep), Some(gpu)) = (self.apple_report.as_mut(), gpus.gpus.first_mut()) {
            let hist_cap = (max_width * 2).max(256);
            rep.sample(self.timebase, gpu, max_width);
            if gpu.supported.temp_info
                && cfg.check_temp
                && let Some(ref ht) = self.hid_thermals
                && let Some(t) = ht.read_gpu()
            {
                gpu.temp.push(t, 20);
            }
            if gpu.supported.mem_total && self.total_mem > 0 {
                gpu.mem_used = self.last_mem_used_unified as i64;
                let pct = ((gpu.mem_used as f64 * 100.0) / gpu.mem_total as f64).round() as i64;
                gpu.gpu_vram_totals.push(pct.clamp(0, 100), hist_cap);
            }
            gpus.update_aggregates(max_width);
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = (cfg, gpus, max_width);
        }
    }

    fn collect_mem(&mut self, cfg: &Config, mem: &mut MemInfo, max_width: usize) {
        let hist_cap = (max_width * 2).max(64);
        mem.total_mem = self.total_mem;
        mem.disks_changed = false;

        let mut vm = vm_statistics64_data_t::default();
        let mut count = HOST_VM_INFO64_COUNT;
        if unsafe {
            host_statistics64(mach_host_self(), HOST_VM_INFO64, &mut vm as *mut _ as *mut integer_t, &mut count)
        } == KERN_SUCCESS
        {
            let ps = self.page_size;
            mem.free = (vm.free_count as u64) * ps;
            mem.cached = (vm.external_page_count as u64) * ps;
            mem.used = ((vm.active_count as u64) + (vm.wire_count as u64)) * ps;
            mem.available = self.total_mem.saturating_sub(mem.used);

            // Unified memory formula for Apple Silicon GPU panel (avoiding a redundant host_statistics64 call!)
            let unified_pages = (vm.active_count as i64)
                + (vm.inactive_count as i64)
                + (vm.wire_count as i64)
                + (vm.speculative_count as i64)
                + (vm.compressor_page_count as i64)
                - (vm.purgeable_count as i64)
                - (vm.external_page_count as i64);
            self.last_mem_used_unified = (unified_pages.max(0) as u64) * ps;
        }

        let mut swap = xsw_usage::default();
        let mut slen = size_of::<xsw_usage>();
        let mut mib = [libc::CTL_VM, VM_SWAPUSAGE];
        if unsafe {
            libc::sysctl(mib.as_mut_ptr(), 2, &mut swap as *mut _ as *mut c_void, &mut slen, ptr::null_mut(), 0)
        } == 0
        {
            mem.swap_total = swap.xsu_total;
            mem.swap_free = swap.xsu_avail;
            mem.swap_used = swap.xsu_used;
        }

        if cfg.show_swap && mem.swap_total > 0 {
            let su = ((mem.swap_used as f64 * 100.0) / mem.swap_total as f64).round() as i64;
            let sf = ((mem.swap_free as f64 * 100.0) / mem.swap_total as f64).round() as i64;
            mem.swap_used_pct.push(su.clamp(0, 100), hist_cap);
            mem.swap_free_pct.push(sf.clamp(0, 100), hist_cap);
            mem.has_swap = true;
        } else {
            mem.has_swap = false;
        }

        let tm = self.total_mem.max(1) as f64;
        mem.used_pct.push(((mem.used as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.available_pct.push(((mem.available as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.cached_pct.push(((mem.cached as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);
        mem.free_pct.push(((mem.free as f64 * 100.0) / tm).round().clamp(0.0, 100.0) as i64, hist_cap);

        if cfg.show_disks {
            let mut filter_exclude = false;
            let mut filter: Vec<&str> = Vec::new();
            if !cfg.disks_filter.is_empty() {
                for (i, tok) in cfg.disks_filter.split_whitespace().enumerate() {
                    if i == 0
                        && let Some(rest) = tok.strip_prefix("exclude=")
                    {
                        filter_exclude = true;
                        if !rest.is_empty() {
                            filter.push(rest);
                        }
                    } else {
                        filter.push(tok);
                    }
                }
            }

            let mut mapping: FxHashMap<String, String> = FxHashMap::default();
            let mut found = Vec::with_capacity(self.last_found_disks.len() + 4);
            let mut stfs: *mut libc::statfs = ptr::null_mut();
            let count = unsafe { libc::getmntinfo(&mut stfs, libc::MNT_NOWAIT) };
            if count > 0 && !stfs.is_null() {
                let entries = unsafe { std::slice::from_raw_parts(stfs, count as usize) };
                for entry in entries {
                    let fstype = unsafe { CStr::from_ptr(entry.f_fstypename.as_ptr()) }.to_string_lossy();
                    let mp = unsafe { CStr::from_ptr(entry.f_mntonname.as_ptr()) }.to_string_lossy().into_owned();
                    let dev = unsafe { CStr::from_ptr(entry.f_mntfromname.as_ptr()) }.to_string_lossy().into_owned();
                    mapping.insert(dev.clone(), mp.clone());

                    if fstype == "autofs" || fstype == "devfs" {
                        continue;
                    }
                    if cfg.only_physical && (entry.f_flags & libc::MNT_LOCAL as u32) == 0 {
                        continue;
                    }
                    if !filter.is_empty() {
                        let matched = filter.iter().any(|&f| f == mp);
                        if (filter_exclude && matched) || (!filter_exclude && !matched) {
                            continue;
                        }
                    }
                    found.push(mp.clone());
                    if !mem.disks.contains_key(&mp) {
                        let name = PathBuf::from(&mp)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| if mp == "/" { "root".into() } else { mp.clone() });
                        mem.disks.insert(
                            mp.clone(),
                            DiskInfo {
                                dev: PathBuf::from(&dev),
                                name,
                                fstype: fstype.into_owned(),
                                ..Default::default()
                            },
                        );
                        mem.disks_changed = true;
                    }
                    if let Ok(c_mp) = CString::new(mp.as_str()) {
                        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
                        if unsafe { libc::statvfs(c_mp.as_ptr(), &mut vfs) } == 0 {
                            let d = mem.disks.get_mut(&mp).unwrap();
                            let fr = vfs.f_frsize as i64;
                            d.total = (vfs.f_blocks as i64) * fr;
                            d.free = ((if cfg.disk_free_priv { vfs.f_bfree } else { vfs.f_bavail }) as i64) * fr;
                            d.used = (d.total - d.free).max(0);
                            if d.total > 0 {
                                d.used_percent =
                                    ((d.used as f64 * 100.0) / d.total as f64).round().clamp(0.0, 100.0) as i32;
                                d.free_percent = 100 - d.used_percent;
                            }
                        }
                    }
                }
            }

            if cfg.swap_disk && mem.has_swap {
                found.push("swap".into());
            }
            let found_set: FxHashSet<&str> = found.iter().map(|s| s.as_str()).collect();
            mem.disks.retain(|k, _| found_set.contains(k.as_str()));
            if found.len() != self.last_found_disks.len() {
                mem.disks_changed = true;
            }
            self.last_found_disks = found;

            mem.disks_order.clear();
            if mem.disks.contains_key("/") {
                mem.disks_order.push("/".into());
            }
            if cfg.swap_disk && mem.has_swap {
                mem.disks_order.push("swap".into());
                let sw = mem
                    .disks
                    .entry("swap".into())
                    .or_insert_with(|| DiskInfo { name: "swap".into(), ..Default::default() });
                sw.total = mem.swap_total as i64;
                sw.used = mem.swap_used as i64;
                sw.free = mem.swap_free as i64;
                sw.used_percent = mem.swap_used_pct.last() as i32;
                sw.free_percent = mem.swap_free_pct.last() as i32;
            }
            for mp in &self.last_found_disks {
                if mp != "/" && mp != "swap" && mp != "/dev" {
                    mem.disks_order.push(mp.clone());
                }
            }
            mem.apply_disks_order(&cfg.disks_order);

            mem.disk_ios = self.collect_disk_io(&mut mem.disks, &mapping, max_width);
        }
    }

    fn collect_net(&mut self, cfg: &Config, net: &mut NetState, max_width: usize) {
        let mut ifaddrs: *mut libc::ifaddrs = ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut ifaddrs) } != 0 || ifaddrs.is_null() {
            return;
        }

        let mut order: Vec<String> = Vec::new();
        let mut meta: FxHashMap<String, (bool, String, String)> = FxHashMap::default();
        let mut cur = ifaddrs;
        while !cur.is_null() {
            let ifa = unsafe { &*cur };
            if !ifa.ifa_addr.is_null() && !ifa.ifa_name.is_null() {
                let name = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_string_lossy().into_owned();
                let entry = meta.entry(name.clone()).or_insert_with(|| {
                    order.push(name);
                    ((ifa.ifa_flags & libc::IFF_RUNNING as u32) != 0, String::new(), String::new())
                });
                if let Some((is_v6, ip)) = format_sockaddr_ip(ifa.ifa_addr) {
                    if is_v6 && entry.2.is_empty() {
                        entry.2 = ip;
                    } else if !is_v6 && entry.1.is_empty() {
                        entry.1 = ip;
                    }
                }
            }
            cur = ifa.ifa_next;
        }
        unsafe { libc::freeifaddrs(ifaddrs) };

        // Fetch 64-bit byte counters via NET_RT_IFLIST2 reusing self.iflist_buf!
        let mut stats_map: FxHashMap<String, (u64, u64)> = FxHashMap::default();
        let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0];
        let mut len: usize = 0;
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 6, ptr::null_mut(), &mut len, ptr::null_mut(), 0) } == 0 && len > 0 {
            if self.iflist_buf.len() < len {
                self.iflist_buf.resize(len + 4096, 0);
            }
            let mut got = self.iflist_buf.len();
            if unsafe {
                libc::sysctl(
                    mib.as_mut_ptr(),
                    6,
                    self.iflist_buf.as_mut_ptr() as *mut c_void,
                    &mut got,
                    ptr::null_mut(),
                    0,
                )
            } == 0
            {
                let mut off = 0usize;
                while off + size_of::<libc::if_msghdr>() <= got {
                    let ifm = unsafe { &*(self.iflist_buf.as_ptr().add(off) as *const libc::if_msghdr) };
                    let msglen = ifm.ifm_msglen as usize;
                    if msglen == 0 || off + msglen > got {
                        break;
                    }
                    if ifm.ifm_type == RTM_IFINFO2
                        && msglen >= size_of::<DarwinIfMsghdr2>() + size_of::<libc::sockaddr_dl>()
                    {
                        let if2m = unsafe { &*(self.iflist_buf.as_ptr().add(off) as *const DarwinIfMsghdr2) };
                        let sdl = unsafe {
                            &*(self.iflist_buf.as_ptr().add(off + size_of::<DarwinIfMsghdr2>())
                                as *const libc::sockaddr_dl)
                        };
                        let nlen = (sdl.sdl_nlen as usize).min(sdl.sdl_data.len());
                        let name_bytes =
                            unsafe { std::slice::from_raw_parts(sdl.sdl_data.as_ptr() as *const u8, nlen) };
                        let name = String::from_utf8_lossy(name_bytes).into_owned();
                        stats_map.insert(name, (if2m.ifi_ibytes(), if2m.ifi_obytes()));
                    }
                    off += msglen;
                }
            }
        }

        let rows: Vec<_> = order
            .into_iter()
            .map(|name| {
                let (conn, v4, v6) = meta.remove(&name).unwrap_or_default();
                let (rx, tx) = stats_map.get(&name).copied().unwrap_or((0, 0));
                (name, conn, v4, v6, rx, tx)
            })
            .collect();

        net.update_counters(&rows, now_ms(), cfg, max_width);
    }

    fn collect_procs(&mut self, cfg: &Config, procs: &mut ProcState, total_mem: u64, max_width: usize) {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
        let mut sz: usize = 0;
        if unsafe { libc::sysctl(mib.as_mut_ptr(), 4, ptr::null_mut(), &mut sz, ptr::null_mut(), 0) } != 0 || sz == 0 {
            return;
        }
        let need = sz + sz / 8 + 4096;
        if self.kinfo_buf.len() < need {
            self.kinfo_buf.resize(need, 0);
        }
        let mut got = self.kinfo_buf.len();
        if unsafe {
            libc::sysctl(mib.as_mut_ptr(), 4, self.kinfo_buf.as_mut_ptr() as *mut c_void, &mut got, ptr::null_mut(), 0)
        } != 0
        {
            return;
        }

        let count = got / size_of::<DarwinKinfoProc>();
        let cputimes = self.last_total_cputimes;
        let dt_cpu = cputimes.saturating_sub(self.old_proc_cputimes).max(1) as f64;
        let cmult = if cfg.proc_per_core { self.core_count as f64 } else { 1.0 };
        let time_now_us = now_ms() * 1000;

        // O(1) index map into existing procs.procs (replaces btop's O(N^2) linear search!)
        let mut pid_idx: FxHashMap<u32, usize> =
            FxHashMap::with_capacity_and_hasher(procs.procs.len() + 32, Default::default());
        for (i, p) in procs.procs.iter().enumerate() {
            pid_idx.insert(p.pid, i);
        }
        self.seen_pids.clear();

        let detailed_pid = cfg.detailed_pid as u32;
        let mut got_detailed = false;
        let kprocs = unsafe { std::slice::from_raw_parts(self.kinfo_buf.as_ptr() as *const DarwinKinfoProc, count) };

        for kp in kprocs {
            let pid = kp.p_pid();
            if pid < 1 {
                continue;
            }
            let pid_u = pid as u32;
            self.seen_pids.insert(pid_u);

            let (idx, no_cache) = match pid_idx.get(&pid_u).copied() {
                Some(i) => {
                    if procs.dead_procs.contains(&pid_u) {
                        continue;
                    }
                    (i, false)
                }
                None => {
                    if cfg.pause_proc_list {
                        continue;
                    }
                    let i = procs.procs.len();
                    procs.procs.push(ProcInfo { pid: pid_u, ..Default::default() });
                    pid_idx.insert(pid_u, i);
                    (i, true)
                }
            };

            if no_cache {
                let mut path_buf = [0u8; PROC_PIDPATHINFO_MAXSIZE];
                let rc = unsafe { proc_pidpath(pid, path_buf.as_mut_ptr() as *mut c_void, path_buf.len() as u32) };
                let f_name = if rc > 0 {
                    let s = String::from_utf8_lossy(&path_buf[..rc as usize]);
                    s.rsplit('/').next().unwrap_or(&s).to_string()
                } else {
                    let comm = kp.p_comm();
                    if comm.is_empty() { "<defunct>".into() } else { comm.to_string() }
                };

                // Reused scratch buffer for KERN_PROCARGS2 (zero 1 MiB allocs!)
                let mut cmd = String::new();
                let mut amib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
                let mut alen = self.procargs_buf.len();
                if unsafe {
                    libc::sysctl(
                        amib.as_mut_ptr(),
                        3,
                        self.procargs_buf.as_mut_ptr() as *mut c_void,
                        &mut alen,
                        ptr::null_mut(),
                        0,
                    )
                } == 0
                    && alen > 4
                {
                    let mut argc = i32::from_ne_bytes([
                        self.procargs_buf[0],
                        self.procargs_buf[1],
                        self.procargs_buf[2],
                        self.procargs_buf[3],
                    ]);
                    let slice = &self.procargs_buf[..alen];
                    if let Some(rel_null) = slice[4..].iter().position(|&b| b == 0) {
                        let after_exec = 4 + rel_null;
                        if let Some(rel_start) = slice[after_exec..].iter().position(|&b| b != 0) {
                            let mut pos = after_exec + rel_start;
                            while argc > 0 && pos < alen && cmd.len() < 1000 {
                                let end = slice[pos..].iter().position(|&b| b == 0).map(|r| pos + r).unwrap_or(alen);
                                if !cmd.is_empty() {
                                    cmd.push(' ');
                                }
                                cmd.push_str(&String::from_utf8_lossy(&slice[pos..end]));
                                pos = end + 1;
                                argc -= 1;
                            }
                        }
                    }
                }
                if cmd.is_empty() {
                    cmd = f_name.clone();
                }
                if cmd.len() > 1000 {
                    cmd.truncate(1000);
                }
                let user = self.resolve_uid(kp.cr_uid());
                let start_us = kp.start_us();

                let p = &mut procs.procs[idx];
                p.name = f_name;
                p.cmd = cmd;
                p.ppid = kp.e_ppid().max(0) as u32;
                p.cpu_s = start_us;
                p.user = user;
            }

            let state_ch = match kp.p_stat() {
                SRUN => 'R',
                SSLEEP => 'S',
                SIDL => 'I',
                SSTOP => 'T',
                SZOMB => 'Z',
                _ => 'W',
            };

            let mut pti = proc_taskinfo::default();
            let got_pti = unsafe {
                proc_pidinfo(
                    pid,
                    PROC_PIDTASKINFO,
                    0,
                    &mut pti as *mut _ as *mut c_void,
                    size_of::<proc_taskinfo>() as c_int,
                )
            } == size_of::<proc_taskinfo>() as c_int;

            let p = &mut procs.procs[idx];
            p.p_nice = kp.p_nice() as i64;
            p.state = state_ch;
            let cpu_t = if got_pti {
                p.threads = pti.pti_threadnum.max(0) as usize;
                p.mem = pti.pti_resident_size;
                let t = pti.pti_total_user.saturating_add(pti.pti_total_system);
                if p.cpu_t == 0 {
                    p.cpu_t = t;
                }
                t
            } else {
                p.threads = 0;
                p.mem = 0;
                p.cpu_t
            };

            let dc = cpu_t.saturating_sub(p.cpu_t) as f64;
            let raw_p = ((dc * self.mach_tck) / (dt_cpu * self.clk_tck as f64)).round() * cmult / 1000.0;
            p.cpu_p = raw_p.clamp(0.0, 100.0 * self.core_count as f64);
            let age = time_now_us.saturating_sub(p.cpu_s).max(1) as f64;
            p.cpu_c = (cpu_t as f64 * self.mach_tck) / age;
            p.cpu_t = cpu_t;

            if cfg.show_detailed && pid_u == detailed_pid {
                got_detailed = true;
            }
        }

        if !cfg.pause_proc_list {
            let seen = &self.seen_pids;
            procs.procs.retain(|p| seen.contains(&p.pid));
            procs.dead_procs.clear();
        } else {
            let now_s = now_ms() / 1000;
            for p in &mut procs.procs {
                if !self.seen_pids.contains(&p.pid) {
                    if p.state != 'X' {
                        p.death_time = now_s.saturating_sub(p.cpu_s / 1_000_000);
                        p.state = 'X';
                    }
                    procs.dead_procs.insert(p.pid);
                    if !cfg.keep_dead_proc_usage {
                        p.cpu_p = 0.0;
                        p.mem = 0;
                    }
                }
            }
        }

        if cfg.show_detailed && detailed_pid > 0 {
            if got_detailed {
                self.collect_detailed(detailed_pid, procs, total_mem, cfg, max_width);
            } else if procs.detailed.status != "Dead" {
                procs.detailed.status = "Dead".into();
                procs.detailed_redraw_req = true;
            }
        }

        self.old_proc_cputimes = cputimes;
    }
}
