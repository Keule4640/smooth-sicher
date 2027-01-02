//! What runs. Windows hands out everything about all processes in one call, so none of them is opened
//! to be measured; only a new one is asked once for its file.
use crate::model::{Group, Kin, Kind, Use};
use crate::programs::Programs;
use smooth_platform::util;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::rc::Rc;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, out: *mut c_void, len: u32, got: *mut u32) -> i32;
}
/// For everybody, and with what really went to the disks, for administrators.
const PLAIN: u32 = 5;
const FULL: u32 = 148;
const TOO_SMALL: i32 = 0xC0000004u32 as i32;
/// The threads lie between an entry and its extension, each this large.
const THREAD: usize = 136;
const PLAIN_THREAD: usize = 80;
/// Inside of a thread: what it does, and why it waits.
const DOES: usize = 68;
/// "Waiting", because of "suspended".
const SUSPENDED: [u32; 2] = [5, 5];
/// The priority of what may wait. Only such processes can be in efficiency mode.
const LOW: i32 = 4;

/// SYSTEM_PROCESS_INFORMATION, for 64 bits.
#[repr(C)]
struct Entry {
    next: u32,
    threads: u32,
    /// Memory that belongs to nobody else, as Task Manager shows it.
    private: i64,
    _faults: [u32; 2],
    _cycles: u64,
    born: i64,
    user: i64,
    kernel: i64,
    name_len: u16,
    _name_max: u16,
    name: *const u16,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    _memory: [usize; 13],
    _counts: [i64; 3],
    read: i64,
    written: i64,
    _other: i64,
}
const _: () = assert!(size_of::<Entry>() == 256);

pub struct Proc {
    pub parent: u32,
    pub born: i64,
    pub name: String,
    pub program: u32,
    pub usage: Use,
    pub session: u32,
    pub threads: u32,
    pub handles: u32,
    pub priority: i32,
    /// In efficiency mode.
    pub eco: bool,
    /// None of its threads may run.
    pub stopped: bool,
    /// Whose it is, once somebody asked; empty where Windows does not say.
    pub user: Option<Rc<str>>,
    /// Efficiency mode was switched, so it is looked at again.
    pub switched: bool,
    time: i64,
    bytes: i64,
    seen: u32,
}

pub struct Procs {
    pub all: HashMap<u32, Proc>,
    /// Used again every time. Of `u64`, as Windows wants it aligned.
    buffer: Vec<u64>,
    class: u32,
    at: Option<Instant>,
    turn: u32,
    processors: f64,
    /// Names of users, by what Windows calls them.
    users: HashMap<Vec<u8>, Rc<str>>,
}
impl Procs {
    pub fn new(admin: bool) -> Procs {
        let processors = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1) as f64;
        Procs { all: HashMap::new(), buffer: vec![0; 64 << 10], class: if admin { FULL } else { PLAIN }, at: None, turn: 0, processors, users: HashMap::new() }
    }
    /// The number of bytes that are valid.
    fn read(&mut self) -> Option<usize> {
        for _ in 0..8 {
            let (len, mut got) = (self.buffer.len() * 8, 0);
            match unsafe { NtQuerySystemInformation(self.class, self.buffer.as_mut_ptr() as _, len as u32, &mut got) } {
                0 => return Some((got as usize).min(len)),
                // Some room to spare: more may have started by the next call.
                TOO_SMALL => self.buffer.resize((got as usize).max(len) / 8 + (8 << 10), 0),
                _ if self.class == FULL => self.class = PLAIN,
                _ => return None,
            }
        }
        None
    }
    /// `net` has the bytes each process moved since the last time.
    pub fn sample(&mut self, programs: &mut Programs, net: &HashMap<u32, u64>) {
        let Some(len) = self.read() else { return };
        let now = Instant::now();
        let secs = self.at.replace(now).map_or(0.0, |t| (now - t).as_secs_f64());
        let per_sec = |v: f64| if secs > 0.05 { v.max(0.0) / secs } else { 0.0 };
        self.turn = self.turn.wrapping_add(1);
        let base = self.buffer.as_ptr() as *const u8;
        let mut at = 0;
        while at + size_of::<Entry>() <= len {
            // Inside of the buffer. Those for administrators end with a path, so the next one may begin anywhere.
            let e = unsafe { std::ptr::read_unaligned(base.add(at) as *const Entry) };
            let pid = e.pid as u32;
            // Number 0 stands for the time in which nothing runs.
            if pid != 0 {
                let end = if e.next == 0 { len } else { (at + e.next as usize).min(len) };
                let more = at + size_of::<Entry>() + THREAD * e.threads as usize;
                let bytes = if self.class == FULL {
                    if more + 16 <= end {
                        let x = unsafe { std::ptr::read_unaligned(base.add(more) as *const [i64; 2]) };
                        x[0].wrapping_add(x[1])
                    } else {
                        0
                    }
                } else {
                    e.read.wrapping_add(e.written)
                };
                let time = e.user + e.kernel;
                let old = self.all.get_mut(&pid).filter(|p| p.born == e.born);
                let p = match old {
                    Some(p) => {
                        p.usage.cpu = (per_sec((time - p.time) as f64) / 1e7 / self.processors).min(1.0) as f32;
                        p.usage.disk = per_sec(bytes.wrapping_sub(p.bytes) as f64);
                        p
                    }
                    None => {
                        let name =
                            if e.name.is_null() { String::new() } else { file_name(&String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(e.name, e.name_len as usize / 2) })).to_string() };
                        let program = programs.of(util::process_path(pid).filter(|_| pid > 4), &name);
                        let p = Proc {
                            parent: e.parent as u32,
                            born: e.born,
                            name,
                            program,
                            usage: Use::default(),
                            session: e.session,
                            threads: 0,
                            handles: 0,
                            priority: 0,
                            eco: false,
                            stopped: false,
                            user: None,
                            switched: false,
                            time,
                            bytes,
                            seen: 0,
                        };
                        self.all.entry(pid).insert_entry(p).into_mut()
                    }
                };
                (p.time, p.bytes, p.seen) = (time, bytes, self.turn);
                (p.threads, p.handles) = (e.threads, e.handles);
                if p.priority != e.priority || std::mem::take(&mut p.switched) {
                    p.priority = e.priority;
                    p.eco = e.priority == LOW && eco(pid);
                }
                let thread = if self.class == FULL { THREAD } else { PLAIN_THREAD };
                let first = at + size_of::<Entry>();
                // Mostly the first one says no.
                p.stopped = e.threads > 0
                    && first + thread * e.threads as usize <= end
                    && (0..e.threads as usize).all(|i| unsafe { std::ptr::read_unaligned(base.add(first + i * thread + DOES) as *const [u32; 2]) } == SUSPENDED);
                p.usage.mem = e.private.max(0) as u64;
                p.usage.net = per_sec(net.get(&pid).copied().unwrap_or(0) as f64);
            }
            if e.next == 0 {
                break;
            }
            at += e.next as usize;
        }
        let turn = self.turn;
        self.all.retain(|_, p| p.seen == turn);
    }
    /// The processes of one program together. `want` says which ones.
    pub fn groups(&self, programs: &Programs, apps: &HashSet<u32>, want: impl Fn(u32, &Proc) -> bool) -> Vec<Group> {
        let mut place: Vec<u32> = vec![u32::MAX; programs.list.len()];
        let mut out: Vec<Group> = vec![];
        for (&pid, p) in &self.all {
            if !want(pid, p) {
                continue;
            }
            let i = &mut place[p.program as usize];
            if *i == u32::MAX {
                *i = out.len() as u32;
                let q = &programs.list[p.program as usize];
                let kind = if q.system { Kind::Windows } else { Kind::Background };
                out.push(Group { program: p.program, title: q.title.clone(), low: q.low.clone(), kind, sum: Use::default(), pids: vec![] });
            }
            let g = &mut out[*i as usize];
            g.sum += p.usage;
            g.pids.push(pid);
            if apps.contains(&pid) {
                g.kind = Kind::App;
            }
        }
        out
    }
    /// Finds out whose the processes are. Each is asked once.
    pub fn name_users(&mut self) {
        for (&pid, p) in self.all.iter_mut().filter(|p| p.1.user.is_none()) {
            let Some(sid) = owner(pid) else {
                p.user = Some("".into());
                continue;
            };
            p.user = Some(self.users.entry(sid).or_insert_with_key(|s| account(s).into()).clone());
        }
    }
    pub fn kin(&self) -> Vec<Kin> {
        self.all.iter().map(|(&pid, p)| Kin { pid, parent: p.parent, born: p.born }).collect()
    }
}

/// Administrators get the whole path, `\Device\HarddiskVolume3\…\a.exe`, everybody else only its end.
fn file_name(s: &str) -> &str {
    s.rsplit('\\').next().unwrap_or(s)
}

/// The processes that have a window somebody can see.
pub fn with_windows() -> HashSet<u32> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let out = &mut *(l.0 as *mut HashSet<u32>);
            let tool = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if IsWindowVisible(h).as_bool() && !tool && GetWindowTextLengthW(h) > 0 && GetWindow(h, GW_OWNER).is_err() {
                let mut hidden = 0u32;
                let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as _, 4);
                if hidden == 0 {
                    // Apps from the Store live inside of a window that belongs to another program.
                    let inner = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None).unwrap_or(h);
                    let mut pid = 0;
                    GetWindowThreadProcessId(inner, Some(&mut pid));
                    out.insert(pid);
                }
            }
            true.into()
        }
    }
    let mut out = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Without it Windows stops at once.
pub fn critical(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return pid <= 4 };
        let mut yes = BOOL(0);
        let _ = IsProcessCritical(p, &mut yes);
        let _ = CloseHandle(p);
        yes.as_bool()
    }
}
/// Who runs a process.
fn owner(pid: u32) -> Option<Vec<u8>> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut t = HANDLE::default();
        let r = OpenProcessToken(p, TOKEN_QUERY, &mut t);
        let _ = CloseHandle(p);
        r.ok()?;
        let (mut b, mut n) = ([0u64; 32], 0);
        let r = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as _), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(t);
        r.ok()?;
        let sid = (*(b.as_ptr() as *const TOKEN_USER)).User.Sid;
        Some(std::slice::from_raw_parts(sid.0 as *const u8, GetLengthSid(sid) as usize).to_vec())
    }
}
fn account(sid: &[u8]) -> String {
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut n, mut d, mut kind) = (256, 256, SID_NAME_USE::default());
    let r = unsafe { LookupAccountSidW(None, PSID(sid.as_ptr() as _), Some(PWSTR(name.as_mut_ptr())), &mut n, Some(PWSTR(domain.as_mut_ptr())), &mut d, &mut kind) };
    r.map(|_| util::text(&name)).unwrap_or_default()
}
/// Windows lets it run slowly to save power.
fn eco(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut s = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
        let r = GetProcessInformation(p, ProcessPowerThrottling, &mut s as *mut _ as _, size_of_val(&s) as u32);
        let _ = CloseHandle(p);
        r.is_ok() && s.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
    }
}
/// Switches efficiency mode as Windows does it: less speed, and last in line.
pub fn set_eco(pid: u32, born: i64, on: bool) -> Result<()> {
    with(pid, born, PROCESS_SET_INFORMATION, |p| unsafe {
        let bit = if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
        let s = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: bit, StateMask: bit };
        SetProcessInformation(p, ProcessPowerThrottling, &s as *const _ as _, size_of_val(&s) as u32)?;
        SetPriorityClass(p, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS })
    })
}
/// The highest first: its name, how Windows calls it, and the number a process with it has.
pub const PRIORITIES: [(&str, PROCESS_CREATION_FLAGS, i32); 6] = [
    ("Echtzeit", REALTIME_PRIORITY_CLASS, 24),
    ("Hoch", HIGH_PRIORITY_CLASS, 13),
    ("Höher als normal", ABOVE_NORMAL_PRIORITY_CLASS, 10),
    ("Normal", NORMAL_PRIORITY_CLASS, 8),
    ("Niedriger als normal", BELOW_NORMAL_PRIORITY_CLASS, 6),
    ("Niedrig", IDLE_PRIORITY_CLASS, LOW),
];
pub fn set_priority(pid: u32, born: i64, class: PROCESS_CREATION_FLAGS) -> Result<()> {
    with(pid, born, PROCESS_SET_INFORMATION, |p| unsafe { SetPriorityClass(p, class) })
}
pub fn end(pid: u32, born: i64) -> Result<()> {
    with(pid, born, PROCESS_TERMINATE, |p| unsafe {
        TerminateProcess(p, 1).or_else(|e| {
            // One that has ended stays as long as somebody holds on to it, and cannot be ended again.
            let mut code = 0;
            if GetExitCodeProcess(p, &mut code).is_ok() && code != STILL_ACTIVE.0 as u32 {
                Ok(())
            } else {
                Err(e)
            }
        })
    })
}
/// Does something with a process, but only with the one that began at `born`: the number may have a new owner by now.
fn with(pid: u32, born: i64, rights: PROCESS_ACCESS_RIGHTS, what: impl FnOnce(HANDLE) -> Result<()>) -> Result<()> {
    unsafe {
        let p = OpenProcess(rights | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let (mut a, mut b, mut k, mut u) = Default::default();
        let done = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).and_then(|_| {
            let since = ((a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64) as i64;
            if since == born {
                what(p)
            } else {
                Ok(())
            }
        });
        let _ = CloseHandle(p);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn this_process_is_there_and_can_be_measured() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut programs = Programs::new(crate::app::Link::new(tx, 0), 24);
        let mut p = Procs::new(false);
        p.sample(&mut programs, &HashMap::new());
        let me = std::process::id();
        let first = &p.all[&me];
        assert!(first.usage.mem > 100_000 && first.name.to_lowercase().starts_with("smooth_tasks"), "{}", first.name);
        // Work for a while: that has to show, and stay below all processors together.
        let since = Instant::now();
        let mut n = 0u64;
        while since.elapsed().as_millis() < 300 {
            n = std::hint::black_box(n + 1);
        }
        p.sample(&mut programs, &HashMap::from([(me, 1000)]));
        let u = p.all[&me].usage;
        assert!(u.cpu > 0.2 / p.processors as f32 && u.cpu <= 1.0, "{u:?}");
        assert!(u.net > 100.0);
        let g = p.groups(&programs, &HashSet::from([me]), |_, _| true);
        assert_eq!(g.iter().map(|g| g.pids.len()).sum::<usize>(), p.all.len());
        assert_eq!(g.iter().find(|g| g.pids.contains(&me)).unwrap().kind, Kind::App);
    }
    #[test]
    fn names_come_without_their_folder() {
        assert_eq!([r"\Device\HarddiskVolume3\x y\a.exe", "a.exe", "Registry", ""].map(file_name), ["a.exe", "a.exe", "Registry", ""]);
    }
    /// `cargo test -p smooth-tasks -- --ignored`, as administrator.
    #[test]
    #[ignore = "needs an administrator"]
    fn administrators_see_disks_and_networks() {
        use std::io::{Read, Write};
        use std::os::windows::fs::OpenOptionsExt;
        assert!(crate::admin::is());
        const MB: usize = 1 << 20;
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut programs = Programs::new(crate::app::Link::new(tx, 0), 24);
        let mut p = Procs::new(true);
        let net = crate::net::Net::start().unwrap();
        p.sample(&mut programs, &net.take());
        assert_eq!(p.class, FULL);
        let since = Instant::now();
        let file = std::env::temp_dir().join(format!("smooth-tasks-{}.bin", std::process::id()));
        // Written through, so that it reaches the disk now.
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).custom_flags(0x80000000).open(&file).unwrap();
        (0..32).for_each(|i| f.write_all(&vec![i as u8; MB]).unwrap());
        drop(f);
        std::fs::remove_file(&file).unwrap();
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut out = std::net::TcpStream::connect(door.local_addr().unwrap()).unwrap();
        let mut inn = door.accept().unwrap().0;
        let t = std::thread::spawn(move || (0..8).for_each(|_| out.write_all(&vec![7; MB]).unwrap()));
        inn.read_exact(&mut vec![0; 8 * MB]).unwrap();
        t.join().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let bytes = net.take();
        p.sample(&mut programs, &bytes);
        let (me, secs) = (std::process::id(), since.elapsed().as_secs_f64());
        let (u, moved) = (p.all[&me].usage, bytes.get(&me).copied().unwrap_or(0));
        println!("disk {:.1} MB, network {:.1} MB, processes with traffic {}", u.disk * secs / MB as f64, moved as f64 / MB as f64, bytes.len());
        assert!((30.0..40.0).contains(&(u.disk * secs / MB as f64)));
        // Sent and received by the same process.
        assert!((8 * MB as u64..20 * MB as u64).contains(&moved));
        assert!(p.all.values().all(|p| !p.name.contains('\\') && p.usage.disk < 1e10));
    }
    #[test]
    fn only_the_right_process_is_ended() {
        let mut c = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut programs = Programs::new(crate::app::Link::new(tx, 0), 24);
        let mut p = Procs::new(false);
        p.sample(&mut programs, &HashMap::new());
        let born = p.all[&c.id()].born;
        assert!(!critical(c.id()));
        // Efficiency mode and priority show with the next look.
        let turn = |p: &mut Procs, programs: &mut Programs| p.sample(programs, &HashMap::new());
        let me = (c.id(), born);
        set_eco(me.0, me.1, true).unwrap();
        turn(&mut p, &mut programs);
        assert!(p.all[&me.0].eco && p.all[&me.0].priority == LOW);
        set_eco(me.0, me.1, false).unwrap();
        turn(&mut p, &mut programs);
        assert!(!p.all[&me.0].eco && p.all[&me.0].priority == 8);
        for (_, class, number) in &PRIORITIES[1..] {
            set_priority(me.0, me.1, *class).unwrap();
            turn(&mut p, &mut programs);
            assert_eq!(p.all[&me.0].priority, *number);
        }
        // Whose it is, and what it has.
        p.name_users();
        let q = &p.all[&me.0];
        assert!(!q.user.as_ref().unwrap().is_empty() && q.user == p.all[&std::process::id()].user);
        assert!(q.threads > 0 && q.handles > 0 && !q.stopped);
        end(c.id(), born + 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(c.try_wait().unwrap().is_none(), "somebody else was meant");
        end(c.id(), born).unwrap();
        assert_eq!(c.wait().unwrap().code(), Some(1));
    }
    #[test]
    fn one_that_has_ended_already_is_no_failure() {
        let mut c = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut programs = Programs::new(crate::app::Link::new(tx, 0), 24);
        let mut p = Procs::new(false);
        p.sample(&mut programs, &HashMap::new());
        let born = p.all[&c.id()].born;
        c.kill().unwrap();
        c.wait().unwrap();
        // `c` still holds on to it, so its number can be opened.
        end(c.id(), born).unwrap();
    }
}
