//! What each program has used in the last weeks. Windows writes that down for its own Task Manager, in a database
//! that is always in use. So its tool for such databases makes a copy, which is read and deleted again. That takes
//! seconds: it is done once, on a thread, when the page is opened, and only for administrators.
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// So many days are counted.
pub const DAYS: f64 = 30.0;
const WORK: &str = "{D10CA2FE-6FCF-4F6D-848E-B2E99266FA89}";
const NET: &str = "{973F5D5C-1D90-4944-BE8E-24B94231A174}";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    /// The file, or empty for an app from the Store.
    pub path: String,
    pub name: String,
    /// Seconds of one processor.
    pub cpu: u64,
    pub sent: u64,
    pub received: u64,
}

fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

/// The library for these databases. It is loaded only here, as nothing else needs it.
struct Jet {
    set: unsafe extern "system" fn(*mut usize, usize, u32, usize, PCWSTR) -> i32,
    create: unsafe extern "system" fn(*mut usize, PCWSTR) -> i32,
    init: unsafe extern "system" fn(*mut usize) -> i32,
    begin: unsafe extern "system" fn(usize, *mut usize, PCWSTR, PCWSTR) -> i32,
    attach: unsafe extern "system" fn(usize, PCWSTR, u32) -> i32,
    open: unsafe extern "system" fn(usize, PCWSTR, PCWSTR, *mut u32, u32) -> i32,
    table: unsafe extern "system" fn(usize, u32, PCWSTR, *const c_void, u32, u32, *mut usize) -> i32,
    column: unsafe extern "system" fn(usize, usize, PCWSTR, *mut c_void, u32, u32) -> i32,
    get: unsafe extern "system" fn(usize, usize, u32, *mut c_void, u32, *mut u32, u32, *mut c_void) -> i32,
    go: unsafe extern "system" fn(usize, usize, i32, u32) -> i32,
    end: unsafe extern "system" fn(usize) -> i32,
}
impl Jet {
    #[allow(clippy::missing_transmute_annotations)] // The fields say which types these are.
    fn load() -> Result<Jet> {
        unsafe {
            let m = LoadLibraryW(w!("esent.dll"))?;
            macro_rules! f {
                ($n:literal) => {
                    std::mem::transmute(GetProcAddress(m, s!($n)).ok_or_else(Error::from_thread)?)
                };
            }
            Ok(Jet {
                set: f!("JetSetSystemParameterW"),
                create: f!("JetCreateInstanceW"),
                init: f!("JetInit"),
                begin: f!("JetBeginSessionW"),
                attach: f!("JetAttachDatabaseW"),
                open: f!("JetOpenDatabaseW"),
                table: f!("JetOpenTableW"),
                column: f!("JetGetTableColumnInfoW"),
                get: f!("JetRetrieveColumn"),
                go: f!("JetMove"),
                end: f!("JetTerm"),
            })
        }
    }
}
/// Below zero is an error, above it a warning.
fn ok(code: i32) -> Result<()> {
    if code < 0 {
        Err(wrong(format!("Fehler {code} der Datenbank")))
    } else {
        Ok(())
    }
}
struct Db {
    jet: Jet,
    instance: usize,
    session: usize,
    id: u32,
}
impl Drop for Db {
    fn drop(&mut self) {
        // Closes all that is open.
        unsafe { (self.jet.end)(self.instance) };
    }
}
impl Db {
    fn open(file: &Path) -> Result<Db> {
        const PAGE: u32 = 64;
        const RECOVERY: u32 = 34;
        const QUIET: u32 = 50;
        const TEMPORARY: u32 = 10;
        const READ: u32 = 1;
        unsafe {
            let jet = Jet::load()?;
            ok((jet.set)(std::ptr::null_mut(), 0, PAGE, 4096, PCWSTR::null()))?;
            let mut instance = 0;
            ok((jet.create)(&mut instance, w!("SmoothTaskManager")))?;
            let mut db = Db { jet, instance, session: 0, id: 0 };
            // No journals and no other files beside it: it is only read.
            ok((db.jet.set)(&mut db.instance, 0, RECOVERY, 0, w!("Off")))?;
            ok((db.jet.set)(&mut db.instance, 0, QUIET, 1, PCWSTR::null()))?;
            ok((db.jet.set)(&mut db.instance, 0, TEMPORARY, 0, PCWSTR::null()))?;
            ok((db.jet.init)(&mut db.instance))?;
            ok((db.jet.begin)(db.instance, &mut db.session, PCWSTR::null(), PCWSTR::null()))?;
            let name = HSTRING::from(file.as_os_str());
            ok((db.jet.attach)(db.session, PCWSTR(name.as_ptr()), READ))?;
            ok((db.jet.open)(db.session, PCWSTR(name.as_ptr()), PCWSTR::null(), &mut db.id, READ))?;
            Ok(db)
        }
    }
    /// Hands every row to `each`, as something that reads its columns by their place in `names`.
    fn rows(&self, table: &str, names: &[&str], mut each: impl FnMut(&dyn Fn(usize, &mut [u8]) -> usize)) -> Result<()> {
        const READ: u32 = 4;
        const SEQUENTIAL: u32 = 0x8000;
        unsafe {
            let mut t = 0;
            let name = HSTRING::from(table);
            ok((self.jet.table)(self.session, self.id, PCWSTR(name.as_ptr()), std::ptr::null(), 0, READ | SEQUENTIAL, &mut t))?;
            let mut ids = vec![];
            for n in names {
                // JET_COLUMNDEF; the second number is the one of the column.
                let mut d = [0u32; 7];
                d[0] = size_of_val(&d) as u32;
                let n = HSTRING::from(*n);
                ok((self.jet.column)(self.session, t, PCWSTR(n.as_ptr()), d.as_mut_ptr() as _, d[0], 0))?;
                ids.push(d[1]);
            }
            let mut to = i32::MIN;
            while (self.jet.go)(self.session, t, to, 0) >= 0 {
                to = 1;
                each(&|i, b| {
                    let mut n = 0u32;
                    let r = (self.jet.get)(self.session, t, ids[i], b.as_mut_ptr() as _, b.len() as u32, &mut n, 0, std::ptr::null_mut());
                    if r < 0 {
                        0
                    } else {
                        (n as usize).min(b.len())
                    }
                });
            }
            Ok(())
        }
    }
}
fn number(get: &dyn Fn(usize, &mut [u8]) -> usize, i: usize) -> u64 {
    let mut b = [0u8; 8];
    get(i, &mut b);
    u64::from_le_bytes(b)
}

/// Who uses this computer, as the bytes Windows knows them by.
fn me() -> Vec<u8> {
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return vec![];
        }
        let (mut b, mut n) = ([0u64; 32], 0);
        let r = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as _), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(t);
        if r.is_err() {
            return vec![];
        }
        let sid = (*(b.as_ptr() as *const TOKEN_USER)).User.Sid;
        std::slice::from_raw_parts(sid.0 as *const u8, GetLengthSid(sid) as usize).to_vec()
    }
}
/// `\device\harddiskvolume3` and the letter that stands for it.
fn drives() -> Vec<(String, String)> {
    ('A'..='Z')
        .filter_map(|c| {
            let letter = format!("{c}:");
            let mut b = [0u16; 260];
            let n = unsafe { QueryDosDeviceW(&HSTRING::from(&letter), Some(&mut b)) };
            (n > 0).then(|| (smooth_platform::util::text(&b).to_lowercase(), letter))
        })
        .collect()
}
/// The file and the name of an entry. Windows names programs by their file on the device, apps from the Store by their
/// package, and services by something of its own, which are left out.
fn who(id: &str, drives: &[(String, String)]) -> Option<(String, String)> {
    if id.starts_with('!') || id.is_empty() {
        return None;
    }
    if id.starts_with('\\') {
        let low = id.to_lowercase();
        let path = drives.iter().find(|d| low.strip_prefix(&d.0).is_some_and(|r| r.starts_with('\\'))).map_or_else(|| id.to_string(), |d| format!("{}{}", d.1, &id[d.0.len()..]));
        let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
        return Some((path, name));
    }
    let pack = id.split('_').next().unwrap_or(id);
    Some((String::new(), pack.split_once('.').map_or(pack, |n| n.1).to_string()))
}

/// Everything in the database `file`, for the one who runs this. `mhz` turns cycles into time.
fn read(file: &Path, mhz: u32) -> Result<Vec<Past>> {
    let db = Db::open(file)?;
    let (mine, mut user, mut names) = (me(), None, HashMap::new());
    let mut b = vec![0u8; 4096];
    db.rows("SruDbIdMapTable", &["IdType", "IdIndex", "IdBlob"], |get| {
        let (kind, id) = (number(get, 0) as u8, number(get, 1) as i32);
        let n = get(2, &mut b);
        if kind == 3 {
            if b[..n] == mine[..] {
                user = Some(id);
            }
        } else {
            let text: Vec<u16> = b[..n].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            names.insert(id, smooth_platform::util::text(&text));
        }
    })?;
    let user = user.ok_or_else(|| wrong("Windows hat für dich noch nichts aufgezeichnet."))?;
    // Days since 1899, as the database counts.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() / 86400.0 + 25569.0);
    let mut sums: HashMap<i32, [u64; 3]> = HashMap::new();
    let mut count = |table, columns: [&str; 2], net: bool| {
        db.rows(table, &["TimeStamp", "UserId", "AppId", columns[0], columns[1]], |get| {
            if number(get, 1) as i32 != user || f64::from_bits(number(get, 0)) < now - DAYS {
                return;
            }
            let s = sums.entry(number(get, 2) as i32).or_default();
            if net {
                s[1] = s[1].saturating_add(number(get, 3));
                s[2] = s[2].saturating_add(number(get, 4));
            } else {
                s[0] = s[0].saturating_add(number(get, 3)).saturating_add(number(get, 4));
            }
        })
    };
    count(WORK, ["ForegroundCycleTime", "BackgroundCycleTime"], false)?;
    count(NET, ["BytesSent", "BytesRecvd"], true)?;
    let drives = drives();
    let mut out: HashMap<String, Past> = HashMap::new();
    for (id, s) in sums {
        let Some((path, name)) = names.get(&id).and_then(|n| who(n, &drives)) else { continue };
        let key = if path.is_empty() { &name } else { &path }.to_lowercase();
        let p = out.entry(key).or_insert_with(|| Past { path, name, ..Default::default() });
        p.cpu += s[0] / (mhz.max(1) as u64 * 1_000_000);
        p.sent += s[1];
        p.received += s[2];
    }
    Ok(out.into_values().filter(|p| p.cpu + p.sent + p.received > 0).collect())
}

/// Another user's task manager may be reading its copy right now.
fn in_use(pid: u32) -> bool {
    pid != std::process::id() && smooth_platform::util::process_path(pid).is_some_and(|p| p.to_lowercase().contains("smooth"))
}
/// Removes copies that were left over when the window was closed while one was read.
fn clean(folder: &Path, in_use: impl Fn(u32) -> bool) {
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = f.file_name();
        let id = name.to_str().and_then(|n| n.strip_prefix("smooth-tasks-")).and_then(|n| n.strip_suffix(".dat").or(n.strip_suffix(".jfm")));
        let id = id.filter(|i| i.bytes().all(|b| b.is_ascii_digit())).and_then(|i| i.parse().ok());
        if id.is_some_and(|i| !in_use(i)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
/// Takes seconds, and needs an administrator.
pub fn load(mhz: u32) -> Result<Vec<Past>> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x08000000;
    let mut b = [0u16; 260];
    unsafe { GetSystemWindowsDirectoryW(Some(&mut b)) };
    let windows = PathBuf::from(smooth_platform::util::text(&b));
    let sru = windows.join(r"System32\sru");
    // Where only administrators can change it while it is read.
    let copy = windows.join(format!(r"Temp\smooth-tasks-{}.dat", std::process::id()));
    clean(&windows.join("Temp"), in_use);
    let done = std::process::Command::new(windows.join(r"System32\esentutl.exe"))
        .arg("/y")
        .arg(sru.join("SRUDB.dat"))
        .args(["/vssrec", "sru"])
        .arg(&sru)
        .arg("/d")
        .arg(&copy)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(NO_WINDOW)
        .status()
        .map_err(wrong)?;
    let r = if done.success() { read(&copy, mhz) } else { Err(wrong("Windows gibt den Verlauf gerade nicht her.")) };
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(copy.with_extension("jfm"));
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entries_have_a_file_or_a_name() {
        let d = [(r"\device\harddiskvolume3".to_string(), "C:".to_string())];
        let is = |id: &str| who(id, &d).map(|w| (w.0, w.1));
        let both = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(is(r"\Device\HarddiskVolume3\Program Files\A\b.exe"), both(r"C:\Program Files\A\b.exe", "b.exe"));
        // Not the third one.
        assert_eq!(is(r"\Device\HarddiskVolume31\b.exe"), both(r"\Device\HarddiskVolume31\b.exe", "b.exe"));
        assert_eq!(is("SpotifyAB.SpotifyMusic_1.2_x64__zpd"), both("", "SpotifyMusic"));
        assert_eq!((is("!!svchost.exe!2026/01/01!1!x"), is("")), (None, None));
    }
    /// `SMOOTH_SRU` names a copy of the database.
    #[test]
    #[ignore = "needs a copy of the database"]
    fn a_copy_can_be_read() {
        let t = std::time::Instant::now();
        let mut l = read(Path::new(&std::env::var("SMOOTH_SRU").unwrap()), 3400).unwrap();
        println!("{} in {:?}", l.len(), t.elapsed());
        l.sort_by_key(|p| std::cmp::Reverse(p.cpu));
        l.iter().take(25).for_each(|p| println!("{p:?}"));
        assert!(!l.is_empty());
    }
    #[test]
    fn old_copies_are_removed_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("smooth-tasks-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let all = ["smooth-tasks-12.dat", "smooth-tasks-12.jfm", "smooth-tasks-12.bin", "smooth-tasks-x.dat", "smooth-tasks-.dat", "other-12.dat", "smooth-tasks-16.dat"];
        all.iter().for_each(|n| std::fs::write(dir.join(n), "").unwrap());
        clean(&dir, |pid| pid == 16);
        let left = all.map(|n| dir.join(n).exists());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, [false, false, true, true, true, true, true]);
    }
}
