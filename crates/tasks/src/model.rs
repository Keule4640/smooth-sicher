//! What can be decided without Windows: numbers as text, order, families of processes, and what
//! the entries for starting with Windows mean.
use std::cmp::Ordering;
use std::rc::Rc;

/// `1234567` as `1.234.567`.
pub fn whole(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::with_capacity(d.len() + d.len() / 3);
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}
/// With one digit after the comma.
pub fn tenth(v: f64) -> String {
    let t = (v.max(0.0) * 10.0).round() as u64;
    format!("{},{}", whole(t / 10), t % 10)
}
/// `v` is 0–1. Nothing at all is `0 %`, so that what works stands out.
pub fn percent(v: f32) -> String {
    if v < 0.0005 {
        "0 %".into()
    } else {
        format!("{} %", tenth(v as f64 * 100.0))
    }
}
const MB: f64 = 1024.0 * 1024.0;
pub fn mb(bytes: u64) -> String {
    format!("{} MB", tenth(bytes as f64 / MB))
}
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * MB {
        format!("{} GB", tenth(b / MB / 1024.0))
    } else {
        format!("{} MB", whole((b / MB).round() as u64))
    }
}
/// Bytes per second, as disks are measured.
pub fn rate(v: f64) -> String {
    if v < 0.05 * MB {
        "0 MB/s".into()
    } else {
        format!("{} MB/s", tenth(v / MB))
    }
}
/// Bytes per second, in bits, as networks are measured.
pub fn bits(v: f64) -> String {
    let m = v * 8.0 / 1e6;
    if m < 0.05 {
        "0 MBit/s".into()
    } else {
        format!("{} MBit/s", tenth(m))
    }
}
/// Finer, for a single adapter.
pub fn traffic(v: f64) -> String {
    let k = v * 8.0 / 1e3;
    if k < 1000.0 {
        format!("{} KBit/s", whole(k.round() as u64))
    } else {
        format!("{} MBit/s", tenth(k / 1000.0))
    }
}
/// Days, hours, minutes, seconds.
pub fn uptime(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}:{:02}", s / 86400, s / 3600 % 24, s / 60 % 60, s % 60)
}
/// The end of a scale that holds `peak`: 1, 2 or 5 times a power of ten.
pub fn scale(peak: f64, least: f64) -> f64 {
    let p = peak.max(least);
    let ten = 10f64.powf(p.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * ten).find(|v| *v >= p * 0.999).unwrap_or(p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    App,
    Background,
    Windows,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Use {
    pub cpu: f32,
    pub mem: u64,
    /// Bytes per second.
    pub disk: f64,
    pub net: f64,
    pub gpu: f32,
}
impl std::ops::AddAssign for Use {
    fn add_assign(&mut self, o: Use) {
        self.cpu += o.cpu;
        self.mem += o.mem;
        self.disk += o.disk;
        self.net += o.net;
        self.gpu = (self.gpu + o.gpu).min(1.0);
    }
}
/// All processes of one program.
#[derive(Clone, Debug)]
pub struct Group {
    pub program: u32,
    pub title: Rc<str>,
    /// The title in small letters, to sort by.
    pub low: Rc<str>,
    pub kind: Kind,
    pub sum: Use,
    pub pids: Vec<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Cpu,
    Memory,
    Disk,
    Net,
    Gpu,
    Pid,
    Status,
    User,
    Threads,
    Handles,
    Time,
    Total,
    Received,
    Sent,
}
pub fn compare(a: &Use, b: &Use, by: Column) -> Ordering {
    match by {
        Column::Cpu => a.cpu.total_cmp(&b.cpu),
        Column::Memory => a.mem.cmp(&b.mem),
        Column::Disk => a.disk.total_cmp(&b.disk),
        Column::Net => a.net.total_cmp(&b.net),
        Column::Gpu => a.gpu.total_cmp(&b.gpu),
        // Not something that is measured.
        _ => Ordering::Equal,
    }
}
/// By name in three parts, apps first; by a number all together. `down`: the largest first.
pub fn sort(groups: &mut [Group], by: Column, down: bool) {
    groups.sort_unstable_by(|a, b| {
        let name = || a.low.cmp(&b.low).then(a.program.cmp(&b.program));
        let turn = |o: Ordering| if down { o.reverse() } else { o };
        match by {
            Column::Name => a.kind.cmp(&b.kind).then(turn(name())),
            _ => turn(compare(&a.sum, &b.sum, by)).then_with(name),
        }
    });
}

/// A process, its parent, and when it began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kin {
    pub pid: u32,
    pub parent: u32,
    pub born: i64,
}
/// The process and all that descend from it, the oldest first. Numbers are used again, so a child that is
/// older than its parent belongs to somebody else.
pub fn family(root: u32, all: &[Kin]) -> Vec<u32> {
    let Some(first) = all.iter().find(|k| k.pid == root) else { return vec![] };
    let mut out = vec![*first];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        let more: Vec<Kin> = all.iter().filter(|k| k.parent == p.pid && k.born >= p.born && !out.iter().any(|o| o.pid == k.pid)).copied().collect();
        out.extend(more);
        i += 1;
    }
    out.iter().map(|k| k.pid).collect()
}

/// The program in a command line, with or without quotes.
pub fn program_of(command: &str) -> &str {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or(rest);
    }
    // Paths with spaces are written without quotes too often. Only letters of one byte are changed, so places stay the same.
    let low = c.to_ascii_lowercase();
    let end = low.match_indices(".exe").map(|(i, _)| i + 4).find(|e| low[*e..].chars().next().is_none_or(char::is_whitespace));
    end.map_or_else(|| c.split_whitespace().next().unwrap_or(c), |e| &c[..e])
}
/// What Windows notes about an entry: an odd first byte means switched off. No note means on.
pub fn approved(note: Option<&[u8]>) -> bool {
    note.and_then(|b| b.first()).is_none_or(|b| b & 1 == 0)
}
/// Such a note. `now` is the time as Windows counts it.
pub fn note(on: bool, now: u64) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        b[4..].copy_from_slice(&now.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_read_well() {
        assert_eq!([whole(0), whole(999), whole(1000), whole(1234567)], ["0", "999", "1.000", "1.234.567"].map(String::from));
        assert_eq!((percent(0.0), percent(0.123), percent(1.0)), ("0 %".into(), "12,3 %".into(), "100,0 %".into()));
        assert_eq!((mb(1536 << 10), size(3 << 30), size(700 << 20)), ("1,5 MB".into(), "3,0 GB".into(), "700 MB".into()));
        assert_eq!((rate(10.0), rate(2.5 * MB), bits(1.25e6), traffic(1000.0)), ("0 MB/s".into(), "2,5 MB/s".into(), "10,0 MBit/s".into(), "8 KBit/s".into()));
        assert_eq!(uptime(93_784_000), "1:02:03:04");
        assert_eq!((scale(0.0, 100.0), scale(130.0, 100.0), scale(501.0, 100.0)), (100.0, 200.0, 1000.0));
    }
    fn group(program: u32, name: &str, kind: Kind, cpu: f32) -> Group {
        Group { program, title: name.into(), low: name.to_lowercase().into(), kind, sum: Use { cpu, ..Default::default() }, pids: vec![] }
    }
    #[test]
    fn apps_come_first_by_name_but_not_by_number() {
        let mut g = vec![group(1, "alpha", Kind::Windows, 0.1), group(2, "Zeta", Kind::App, 0.0), group(3, "beta", Kind::App, 0.5)];
        let ids = |g: &[Group]| g.iter().map(|g| g.program).collect::<Vec<_>>();
        sort(&mut g, Column::Name, false);
        assert_eq!(ids(&g), [3, 2, 1]);
        sort(&mut g, Column::Name, true);
        assert_eq!(ids(&g), [2, 3, 1]);
        sort(&mut g, Column::Cpu, true);
        assert_eq!(ids(&g), [3, 1, 2]);
    }
    #[test]
    fn a_family_leaves_out_strangers_with_a_used_number() {
        let k = |pid, parent, born| Kin { pid, parent, born };
        // 30 is older than its "parent" 10; 40 and 50 name each other.
        let all = [k(10, 1, 100), k(20, 10, 110), k(21, 20, 120), k(30, 10, 50), k(40, 50, 7), k(50, 40, 7)];
        assert_eq!(family(10, &all), [10, 20, 21]);
        assert_eq!(family(40, &all), [40, 50]);
        assert!(family(99, &all).is_empty());
    }
    #[test]
    fn programs_in_command_lines() {
        for (c, p) in [
            (r#""C:\Program Files\A b\a.exe" --x"#, r"C:\Program Files\A b\a.exe"),
            (r"C:\Program Files\A b\a.EXE /q", r"C:\Program Files\A b\a.EXE"),
            (r"C:\x.exe.d\a.exe", r"C:\x.exe.d\a.exe"),
            ("rundll32 x.dll,Run", "rundll32"),
            (r"C:\Ünï\ß.exe -a", r"C:\Ünï\ß.exe"),
            ("", ""),
            ("\"", ""),
        ] {
            assert_eq!(program_of(c), p, "{c}");
        }
    }
    #[test]
    fn notes_about_starting() {
        assert!(approved(None) && approved(Some(&[])) && approved(Some(&note(true, 5))) && approved(Some(&[6, 0])));
        assert!(!approved(Some(&note(false, 5))));
        assert_eq!(note(false, 0x0102)[..6], [3, 0, 0, 0, 2, 1]);
    }
}
