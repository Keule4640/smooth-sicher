//! Processor, memory, disks, network traffic. Read only while something shows them.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
    /// How much of the time the drive it is on was at work, 0–1.
    pub busy: f32,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stats {
    /// 0–1.
    pub cpu: f32,
    /// The busiest part of the graphics card, 0–1, as Task Manager has it.
    pub gpu: f32,
    pub gpu_mem: u64,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub down: f64,
    pub up: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub exe: String,
    pub cpu: f32,
    pub memory: u64,
}

static GPU: AtomicBool = AtomicBool::new(false);
pub fn watch_gpu(on: bool) {
    GPU.store(on, Relaxed);
}
/// The counters Windows keeps for graphics cards. Without them everything stays at zero.
struct Gpu {
    query: PDH_HQUERY,
    load: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    ok: bool,
}
impl Gpu {
    fn new() -> Gpu {
        let mut g = Gpu { query: Default::default(), load: Default::default(), memory: Default::default(), ok: false };
        unsafe {
            // By their English names, which work in every language of Windows.
            g.ok = PdhOpenQueryW(None, 0, &mut g.query) == 0
                && PdhAddEnglishCounterW(g.query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut g.load) == 0
                && PdhAddEnglishCounterW(g.query, w!(r"\GPU Adapter Memory(*)\Dedicated Usage"), 0, &mut g.memory) == 0;
        }
        g
    }
    fn read(&mut self) -> (f32, u64) {
        if !self.ok || unsafe { PdhCollectQueryData(self.query) } != 0 {
            return Default::default();
        }
        (busiest(&values(self.load)), values(self.memory).iter().map(|v| v.1).fold(0.0, f64::max) as u64)
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}
/// Every instance of a counter with its value.
fn values(c: PDH_HCOUNTER) -> Vec<(String, f64)> {
    unsafe {
        let (mut size, mut n) = (0u32, 0u32);
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut n, None) != PDH_MORE_DATA || size == 0 {
            return vec![];
        }
        // The names follow the entries in the same block, which has to be aligned for these.
        type Entry = PDH_FMT_COUNTERVALUE_ITEM_W;
        let mut b: Vec<Entry> = vec![Default::default(); (size as usize).div_ceil(size_of::<Entry>())];
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut n, Some(b.as_mut_ptr())) != 0 {
            return vec![];
        }
        // 0 and 1 are good values, old and new.
        b[..n as usize].iter().filter(|e| e.FmtValue.CStatus <= 1).filter_map(|e| Some((e.szName.to_string().ok()?, e.FmtValue.Anonymous.doubleValue))).collect()
    }
}
/// `pid_4_luid_0x0_0x1_phys_0_eng_3_engtype_3D`: what all programs ask of one engine is added up, and the
/// busiest engine stands for the card.
fn busiest(all: &[(String, f64)]) -> f32 {
    let mut engines = std::collections::HashMap::<&str, f64>::new();
    for (name, v) in all {
        *engines.entry(name.find("luid_").map_or(name.as_str(), |i| &name[i..])).or_default() += v;
    }
    (engines.into_values().fold(0.0, f64::max) / 100.0).clamp(0.0, 1.0) as f32
}

#[derive(Default)]
pub struct Sampler {
    cpu: (u64, u64),
    net: Option<(Carried, Instant)>,
    /// Idle time and clock of each drive, by its number.
    drives: std::collections::HashMap<u32, (i64, i64)>,
    per_process: std::collections::HashMap<u32, u64>,
    process_total: u64,
    gpu: Option<Gpu>,
}

fn ft(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
fn cpu_times() -> (u64, u64) {
    let (mut i, mut k, mut u) = Default::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
    }
    // Kernel time includes idle time.
    (ft(i), ft(k) + ft(u))
}

impl Sampler {
    pub fn sample(&mut self) -> Stats {
        let (idle, total) = cpu_times();
        let (di, dt) = (idle.saturating_sub(self.cpu.0), total.saturating_sub(self.cpu.1));
        let first = self.cpu.1 == 0;
        self.cpu = (idle, total);
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut m);
        }
        let (net, now) = (traffic(), Instant::now());
        let (down, up) = rates(self.net.map(|n| n.0), net, self.net.map_or(0.0, |n| (now - n.1).as_secs_f64()));
        self.net = net.map(|n| (n, now));
        let mut disks = disks();
        self.activity(&mut disks);
        let (gpu, gpu_mem) = if GPU.load(Relaxed) { self.gpu.get_or_insert_with(Gpu::new).read() } else { Default::default() };
        Stats { gpu, gpu_mem, cpu: if first || dt == 0 { 0.0 } else { 1.0 - di as f32 / dt as f32 }, mem_used: m.ullTotalPhys - m.ullAvailPhys, mem_total: m.ullTotalPhys, disks, down, up }
    }

    /// Partitions of one drive share its activity, as in Task Manager.
    fn activity(&mut self, disks: &mut [Disk]) {
        let mut seen = std::collections::HashMap::new();
        for d in disks {
            let Some(n) = drive(d.letter) else { continue };
            let Some(now) = seen.get(&n).copied().or_else(|| drive_times(n)) else { continue };
            seen.insert(n, now);
            d.busy = self.drives.get(&n).map_or(0.0, |was| busy(*was, now));
        }
        self.drives = seen;
    }

    /// The hungriest programs, processes of one program added together.
    pub fn top(&mut self, n: usize, by_memory: bool) -> Vec<Process> {
        let mut out: Vec<Process> = vec![];
        let mut seen = std::collections::HashMap::new();
        let (_, total) = cpu_times();
        let dt = total.saturating_sub(self.process_total).max(1);
        unsafe {
            let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(s, &mut e).is_ok();
            while more {
                let pid = e.th32ProcessID;
                if let Some(p) = (pid > 4).then(|| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()).flatten() {
                    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
                    let _ = GetProcessMemoryInfo(p, &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
                    let (mut a, mut b, mut k, mut u) = Default::default();
                    let _ = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u);
                    let (mut buf, mut len) = ([0u16; 1024], 1024u32);
                    let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).map(|_| String::from_utf16_lossy(&buf[..len as usize])).unwrap_or_default();
                    let _ = CloseHandle(p);
                    let used = ft(k) + ft(u);
                    let cpu = self.per_process.get(&pid).map_or(0.0, |old| used.saturating_sub(*old) as f32 / dt as f32);
                    seen.insert(pid, used);
                    if !exe.is_empty() {
                        match out.iter_mut().find(|o| o.exe == exe) {
                            Some(o) => {
                                o.cpu += cpu;
                                o.memory += c.PrivateUsage as u64;
                            }
                            None => out.push(Process { exe, cpu, memory: c.PrivateUsage as u64 }),
                        }
                    }
                }
                more = Process32NextW(s, &mut e).is_ok();
            }
            let _ = CloseHandle(s);
        }
        self.per_process = seen;
        self.process_total = total;
        if by_memory {
            out.sort_by_key(|p| std::cmp::Reverse(p.memory));
        } else {
            out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
        }
        out.truncate(n);
        out
    }
}

/// Which interface, and the bytes it has received and sent so far.
type Carried = (u32, u64, u64);
/// Bytes per second between two readings. Every interface counts for itself, so only two of the same one say anything.
fn rates(was: Option<Carried>, now: Option<Carried>, secs: f64) -> (f64, f64) {
    match (was, now) {
        (Some(was), Some(now)) if was.0 == now.0 => {
            let s = secs.max(0.001);
            (now.1.saturating_sub(was.1) as f64 / s, now.2.saturating_sub(was.2) as f64 / s)
        }
        _ => (0.0, 0.0),
    }
}
fn traffic() -> Option<Carried> {
    unsafe {
        // Only the interface that leads to the internet; virtual ones would count twice.
        let mut i = 0u32;
        if GetBestInterface(u32::from_le_bytes([1, 1, 1, 1]), &mut i) != 0 {
            return None;
        }
        let mut row = MIB_IF_ROW2 { InterfaceIndex: i, ..Default::default() };
        GetIfEntry2(&mut row).is_ok().then_some((i, row.InOctets, row.OutOctets))
    }
}

/// The part of the time between two readings of (idle time, clock) that was not idle.
pub fn busy(was: (i64, i64), now: (i64, i64)) -> f32 {
    let (idle, time) = (now.0 - was.0, now.1 - was.1);
    if time <= 0 {
        return 0.0;
    }
    (1.0 - idle as f64 / time as f64).clamp(0.0, 1.0) as f32
}
/// Ask a drive something that needs no rights and does not wake it up.
pub fn ask<T: Default>(path: &str, code: u32) -> Option<T> {
    unsafe {
        let h = CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let (mut out, mut n) = (T::default(), 0u32);
        let done = DeviceIoControl(h, code, None, 0, Some(&mut out as *mut T as _), size_of::<T>() as u32, Some(&mut n), None);
        let _ = CloseHandle(h);
        done.ok().map(|_| out)
    }
}
/// The number of the drive a letter is on. A volume over several drives has none.
pub fn drive(letter: char) -> Option<u32> {
    ask::<STORAGE_DEVICE_NUMBER>(&format!(r"\\.\{letter}:"), IOCTL_STORAGE_GET_DEVICE_NUMBER).map(|d| d.DeviceNumber)
}
fn drive_times(n: u32) -> Option<(i64, i64)> {
    ask::<DISK_PERFORMANCE>(&format!(r"\\.\PhysicalDrive{n}"), IOCTL_DISK_PERFORMANCE).map(|p| (p.IdleTime, p.QueryTime))
}

/// The letters of the disks that are built in, or behave like it.
pub(crate) fn fixed() -> Vec<char> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let letters = (0..26u32).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i as u8) as char);
    letters.filter(|l| unsafe { GetDriveTypeW(&HSTRING::from(format!("{l}:\\"))) == FIXED }).collect()
}
pub fn disks() -> Vec<Disk> {
    fixed()
        .into_iter()
        .filter_map(|letter| unsafe {
            let root = HSTRING::from(format!("{letter}:\\"));
            let (mut free, mut total) = (0u64, 0u64);
            GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
            let mut b = [0u16; 64];
            let _ = GetVolumeInformationW(&root, Some(&mut b), None, None, None, None);
            (total > 0).then(|| Disk { letter, label: crate::util::text(&b), free, total, busy: 0.0 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programs_on_one_engine_add_up() {
        let v = |n: &str, x| (n.to_string(), x);
        let all = [v("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 30.0), v("pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 25.0), v("pid_2_luid_0x0_0x1_phys_0_eng_5_engtype_VideoDecode", 40.0)];
        assert_eq!((busiest(&all), busiest(&[])), (0.55, 0.0));
    }
    #[test]
    fn activity_is_the_time_not_idle() {
        assert_eq!(busy((0, 0), (75, 100)), 0.25);
        assert_eq!(busy((50, 100), (50, 200)), 1.0);
        // The two clocks are not read at the very same moment.
        assert_eq!(busy((0, 0), (101, 100)), 0.0);
        assert_eq!(busy((10, 100), (10, 100)), 0.0);
        // After a drive was taken out and another has its number.
        assert_eq!(busy((500, 900), (1, 2)), 0.0);
    }
    #[test]
    fn each_interface_counts_for_itself() {
        assert_eq!(rates(Some((7, 1000, 100)), Some((7, 3000, 200)), 2.0), (1000.0, 50.0));
        // All it has carried since Windows started did not come in this second.
        assert_eq!(rates(None, Some((7, 40_000_000_000, 9)), 1.0), (0.0, 0.0), "the network is back");
        assert_eq!(rates(Some((7, 1000, 100)), Some((9, 40_000_000_000, 9)), 1.0), (0.0, 0.0), "another one");
        assert_eq!(rates(Some((7, 1000, 100)), None, 1.0), (0.0, 0.0));
        assert_eq!(rates(Some((7, 1000, 100)), Some((7, 0, 0)), 0.0), (0.0, 0.0), "it began again");
    }
}
