//! The computer as a whole: processor, memory, drives, network adapters.
use smooth_platform::{stats, util};
use std::collections::VecDeque;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::GetSystemTimes;

/// A minute, one value per second.
pub const KEEP: usize = 60;
/// Drives and adapters come and go; that often we look, in seconds.
const LOOK: u32 = 10;

/// The newest value is the last one.
#[derive(Default)]
pub struct History(pub VecDeque<f32>);
impl History {
    pub fn push(&mut self, v: f32) {
        if self.0.len() == KEEP {
            self.0.pop_front();
        }
        self.0.push_back(v);
    }
    pub fn last(&self) -> f32 {
        self.0.back().copied().unwrap_or(0.0)
    }
    pub fn peak(&self) -> f32 {
        self.0.iter().copied().fold(0.0, f32::max)
    }
}

#[derive(Default)]
pub struct Drive {
    pub number: u32,
    pub letters: String,
    pub total: u64,
    pub free: u64,
    pub busy: History,
    /// Bytes per second.
    pub read: History,
    pub written: History,
    was: Option<DISK_PERFORMANCE>,
}
#[derive(Default)]
pub struct Adapter {
    /// The number Windows has for it.
    pub index: u32,
    pub name: String,
    pub about: String,
    /// Bits per second.
    pub speed: u64,
    pub down: History,
    pub up: History,
    was: Option<(u64, u64)>,
}
#[derive(Default)]
pub struct Perf {
    pub chip: String,
    pub mhz: u32,
    pub cores: usize,
    pub threads: usize,
    pub cpu: History,
    pub mem: History,
    pub now: PERFORMANCE_INFORMATION,
    pub drives: Vec<Drive>,
    pub adapters: Vec<Adapter>,
    times: Option<(u64, u64)>,
    at: Option<Instant>,
    turn: u32,
}

fn ft(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
impl Perf {
    pub fn new() -> Perf {
        const CHIP: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        let (cores, threads) = cores();
        Perf {
            chip: util::reg_text(HKEY_LOCAL_MACHINE, CHIP, "ProcessorNameString").unwrap_or_default().trim().into(),
            mhz: util::reg_u32(HKEY_LOCAL_MACHINE, CHIP, "~MHz").unwrap_or(0),
            cores,
            threads,
            ..Default::default()
        }
    }
    /// In bytes: in use, there at all.
    pub fn memory(&self) -> (u64, u64) {
        let page = self.now.PageSize as u64;
        (self.now.PhysicalTotal.saturating_sub(self.now.PhysicalAvailable) as u64 * page, self.now.PhysicalTotal as u64 * page)
    }
    /// All drives together, by the busiest, and all adapters, in bytes per second.
    pub fn disk(&self) -> f32 {
        self.drives.iter().map(|d| d.busy.last()).fold(0.0, f32::max)
    }
    pub fn net(&self) -> f64 {
        self.adapters.iter().map(|a| (a.down.last() + a.up.last()) as f64).sum()
    }
    pub fn sample(&mut self) {
        let now = Instant::now();
        let secs = self.at.replace(now).map_or(0.0, |t| (now - t).as_secs_f64());
        if self.turn.is_multiple_of(LOOK) {
            self.look();
        }
        self.turn = self.turn.wrapping_add(1);
        unsafe {
            let (mut i, mut k, mut u) = Default::default();
            let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
            // The time of the kernel includes the one in which nothing runs.
            let t = (ft(i), ft(k) + ft(u));
            if let Some(was) = self.times.replace(t) {
                let all = t.1.saturating_sub(was.1);
                if all > 0 {
                    self.cpu.push((1.0 - t.0.saturating_sub(was.0) as f32 / all as f32).clamp(0.0, 1.0));
                }
            }
            let n = size_of::<PERFORMANCE_INFORMATION>() as u32;
            let _ = GetPerformanceInfo(&mut self.now, n);
        }
        let (used, total) = self.memory();
        self.mem.push(used as f32 / total.max(1) as f32);
        let speed = |now: i64, was: i64| if secs > 0.05 { ((now - was).max(0) as f64 / secs) as f32 } else { 0.0 };
        for d in &mut self.drives {
            let Some(p) = stats::ask::<DISK_PERFORMANCE>(&format!(r"\\.\PhysicalDrive{}", d.number), IOCTL_DISK_PERFORMANCE) else { continue };
            if let Some(w) = d.was.replace(p) {
                d.busy.push(stats::busy((w.IdleTime, w.QueryTime), (p.IdleTime, p.QueryTime)));
                d.read.push(speed(p.BytesRead, w.BytesRead));
                d.written.push(speed(p.BytesWritten, w.BytesWritten));
            }
        }
        for a in &mut self.adapters {
            let mut row = MIB_IF_ROW2 { InterfaceIndex: a.index, ..Default::default() };
            if unsafe { GetIfEntry2(&mut row) }.is_err() {
                continue;
            }
            if let Some(w) = a.was.replace((row.InOctets, row.OutOctets)) {
                a.down.push(speed(row.InOctets as i64, w.0 as i64));
                a.up.push(speed(row.OutOctets as i64, w.1 as i64));
            }
        }
    }
    /// Which drives and adapters there are. What is known already keeps its history.
    fn look(&mut self) {
        let mut drives: Vec<Drive> = vec![];
        for v in stats::disks() {
            let Some(number) = stats::drive(v.letter) else { continue };
            if let Some(d) = drives.iter_mut().find(|d| d.number == number) {
                d.letters += &format!(" {}:", v.letter);
                d.total += v.total;
                d.free += v.free;
                continue;
            }
            let old = self.drives.iter().position(|d| d.number == number).map(|i| self.drives.swap_remove(i));
            let (busy, read, written, was) = old.map(|d| (d.busy, d.read, d.written, d.was)).unwrap_or_default();
            drives.push(Drive { number, letters: format!("{}:", v.letter), total: v.total, free: v.free, busy, read, written, was });
        }
        drives.sort_by_key(|d| d.number);
        self.drives = drives;
        let mut found = vec![];
        unsafe {
            let mut t = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_ok() {
                let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
                // Real ones that are connected: what is virtual would count twice.
                for r in rows.iter().filter(|r| r.OperStatus == IfOperStatusUp && r.InterfaceAndOperStatusFlags._bitfield & 0b11 == 0b01) {
                    let old = self.adapters.iter().position(|a| a.index == r.InterfaceIndex).map(|i| self.adapters.swap_remove(i));
                    let (down, up, was) = old.map(|a| (a.down, a.up, a.was)).unwrap_or_default();
                    found.push(Adapter { index: r.InterfaceIndex, name: util::text(&r.Alias), about: util::text(&r.Description), speed: r.ReceiveLinkSpeed, down, up, was });
                }
                FreeMibTable(t as _);
            }
        }
        found.sort_by_key(|a| a.index);
        self.adapters = found;
    }
}

/// Cores, and what Windows counts as processors.
fn cores() -> (usize, usize) {
    unsafe {
        let mut n = 0;
        let _ = GetLogicalProcessorInformation(None, &mut n);
        let mut v = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>()];
        if v.is_empty() || GetLogicalProcessorInformation(Some(v.as_mut_ptr()), &mut n).is_err() {
            return (0, 0);
        }
        let cores = v.iter().filter(|i| i.Relationship == RelationProcessorCore);
        cores.fold((0, 0), |(c, t), i| (c + 1, t + i.ProcessorMask.count_ones() as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_computer_can_be_measured() {
        let mut p = Perf::new();
        p.sample();
        std::thread::sleep(std::time::Duration::from_millis(200));
        p.sample();
        let (used, total) = p.memory();
        assert!(used > 1 << 28 && used < total, "{used} {total}");
        assert!(p.cores > 0 && p.threads >= p.cores && p.now.ProcessCount > 10 && !p.drives.is_empty());
        assert_eq!((p.cpu.0.len(), p.mem.0.len(), p.drives[0].busy.0.len()), (1, 2, 1));
    }
    #[test]
    fn a_history_forgets() {
        let mut h = History::default();
        (0..100).for_each(|i| h.push(i as f32));
        assert_eq!((h.0.len(), h.last(), h.peak(), h.0[0]), (KEEP, 99.0, 99.0, 40.0));
    }
}
