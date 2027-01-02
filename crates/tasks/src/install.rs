//! Putting the task manager among the user's programs. Everything belongs to the current user and can be
//! undone, and none of it needs an administrator; only running it does.
use crate::NAME;
use smooth_platform::util;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, Error, Interface, Result, HSTRING};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::HKEY_CURRENT_USER as USER;
use windows::Win32::UI::Shell::{ExtractIconExW, IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;

const REMOVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SmoothTaskManager";
pub const EXE: &str = "smooth-tasks.exe";
/// Between the name of a file that had to make way and a number.
pub const OLD: &str = ".old-";

fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}
fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
/// The folder the task manager is put into.
pub fn target_dir() -> PathBuf {
    folder("LOCALAPPDATA", r"Programs\Smooth Task Manager")
}
fn shortcut() -> PathBuf {
    folder("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Smooth Task Manager.lnk")
}
pub fn target() -> PathBuf {
    target_dir().join(EXE)
}
/// Is there an installed copy?
pub fn is_there() -> bool {
    target().is_file()
}
/// Is this one the installed copy?
pub fn installed() -> bool {
    std::env::current_exe().is_ok_and(|e| e == target())
}
/// Removes what had to make way, unless it still runs.
pub fn clean() {
    sweep(&target_dir());
}
/// The same in any folder. Nothing but these files is touched.
pub fn sweep(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.file_name().to_str().is_some_and(|n| n.starts_with(EXE) && n[EXE.len()..].starts_with(OLD)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
/// Puts the program into its place. One that runs cannot be overwritten, but it can be renamed: it goes on, and
/// `clean` removes it later.
pub fn replace(from: &Path, to: &Path) -> Result<()> {
    let new = to.with_extension("exe.new");
    let mut last = std::fs::copy(from, &new).map(|_| ());
    if last.is_ok() {
        for n in 0..10 {
            // A virus scanner may be looking at it.
            if n > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
            last = std::fs::rename(&new, to);
            if last.is_ok() {
                return Ok(());
            }
            let old = to.with_extension(format!("exe{OLD}{}-{n}", util::now()));
            if std::fs::rename(to, &old).is_ok() {
                last = std::fs::rename(&new, to);
                if last.is_ok() {
                    let _ = std::fs::remove_file(&old);
                    return Ok(());
                }
                let _ = std::fs::rename(&old, to);
            }
        }
    }
    let _ = std::fs::remove_file(&new);
    last.map_err(wrong)
}
/// Which icon of the program is ours: inside of Smooth it is the third one, after those of Smooth and the player.
fn icon(exe: &Path) -> i32 {
    let n = unsafe { ExtractIconExW(&HSTRING::from(exe.as_os_str()), -1, None, None, 0) };
    // So many are in there. An error could look like very many.
    if (3..1000).contains(&n) {
        2
    } else {
        0
    }
}
/// The entry in the Start menu. On a thread of its own: the caller may have set up COM differently.
fn link(at: PathBuf, exe: PathBuf, icon: i32) -> Result<()> {
    let make = move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let made = (|| {
            let exe = HSTRING::from(exe.as_os_str());
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&exe)?;
            l.SetDescription(w!("Prozesse, Leistung, Autostart und Dienste"))?;
            l.SetIconLocation(&exe, icon)?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
        })();
        CoUninitialize();
        made
    };
    std::thread::spawn(make).join().unwrap_or_else(|_| Err(wrong("Der Eintrag im Startmenü lässt sich nicht anlegen.")))
}

/// Installs the program that is running, and starts it.
pub fn install() -> Result<()> {
    let from = std::env::current_exe().map_err(wrong)?;
    put(&from)?;
    if from != target() {
        util::open(&target().to_string_lossy());
    }
    Ok(())
}
/// Installs the task manager from the program `from`, which may be any that contains it. A running one is left in
/// peace, and the new one is there the next time.
pub fn put(from: &Path) -> Result<()> {
    let to = target();
    std::fs::create_dir_all(target_dir()).map_err(wrong)?;
    clean();
    if from != to {
        let new = std::fs::read(from).map_err(wrong)?;
        if !std::fs::read(&to).is_ok_and(|b| b == new) {
            replace(from, &to)?;
        }
    }
    let path = to.to_string_lossy().into_owned();
    let icon = icon(&to);
    // It can be found without it, so all the rest is done first.
    let linked = link(shortcut(), to.clone(), icon);
    for (k, v) in [
        ("DisplayName", NAME),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", env!("CARGO_PKG_AUTHORS")),
        ("DisplayIcon", &format!("{path},{icon}")),
        ("InstallLocation", &target_dir().to_string_lossy()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
    ] {
        util::reg_set_text(USER, REMOVE, k, v)?;
    }
    for (k, v) in [("EstimatedSize", to.metadata().map_or(0, |m| m.len() / 1024) as u32), ("NoModify", 1), ("NoRepair", 1)] {
        util::reg_set_u32(USER, REMOVE, k, v)?;
    }
    linked
}
/// The user has it and has not removed it, but it is not the one in `from`: an update could not finish.
pub fn behind(from: &Path) -> bool {
    util::reg_text(USER, REMOVE, "DisplayVersion").is_some() && !std::fs::read(from).is_ok_and(|a| std::fs::read(target()).is_ok_and(|b| a == b))
}
pub fn uninstall() -> Result<()> {
    remove(true)
}
/// Undoes all of `put`. With `ask` the user is asked first, and told when it is done.
pub fn remove(ask: bool) -> Result<()> {
    let say = |t: &str, k| unsafe { MessageBoxW(None, &HSTRING::from(t), &HSTRING::from(NAME), k | MB_SETFOREGROUND) };
    if ask && say("Smooth Task Manager von diesem PC entfernen?", MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    // Before anything is gone: otherwise no task manager would open any more.
    if crate::instead::is() {
        crate::instead::set(false)?;
    }
    clean();
    if is_there() && std::fs::remove_file(target()).is_err() {
        // A running program cannot be deleted, but it can be moved to where Windows clears up.
        util::move_away(&target(), &format!("smooth-tasks-removed-{}.exe", std::process::id())).map_err(wrong)?;
    }
    util::reg_delete_tree(USER, REMOVE);
    let _ = std::fs::remove_file(shortcut());
    let _ = std::fs::remove_dir(target_dir());
    if ask {
        say("Smooth Task Manager wurde entfernt.", MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}
pub fn failed(e: &Error) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), w!("Smooth Task Manager"), MB_OK | MB_ICONERROR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }
    /// One that runs makes way, is removed later, and nobody else's files go with it.
    #[test]
    fn only_what_had_to_make_way_is_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("smooth-tasks-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from"), dir.join(EXE));
        std::fs::write(&from, "new").unwrap();
        std::fs::write(&to, "old").unwrap();
        let others = ["notes.txt", "smooth-tasks.exe.bak", "smooth-tasks.old-1", "x-smooth-tasks.exe.old-1"];
        for f in others {
            std::fs::write(dir.join(f), "mine").unwrap();
        }
        // 1 and 4: others may read and rename it, but not write to it. That is how a program that runs behaves.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 4).open(&to).unwrap();
        replace(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        drop(held);
        std::fs::write(dir.join("smooth-tasks.exe.old-123-0"), "old").unwrap();
        sweep(&dir);
        let mut left: Vec<String> = others.iter().map(|s| s.to_string()).chain(["from".into(), EXE.into()]).collect();
        left.sort();
        assert_eq!(names(&dir), left);
        // Where there is nothing, nothing happens.
        sweep(&dir.join("nowhere"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
