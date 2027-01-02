//! Opening instead of the Task Manager of Windows, wherever that is called: Ctrl+Shift+Esc, the taskbar, a command.
//! Windows has a note for it that names another program to start. It counts for the whole computer, so it needs an
//! administrator. Windows may start that program with all rights, so it lies where only administrators can change it.
use crate::{admin, install};
use smooth_platform::util;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{ERROR_CANCELLED, E_FAIL};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE as ALL;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
const VALUE: &str = "Debugger";
pub const ON: &str = "--replace";
pub const OFF: &str = "--restore";

fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}
/// Asked of Windows, not of a variable, which anybody could have changed.
fn exe() -> Result<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)?;
        let dir = p.to_string();
        CoTaskMemFree(Some(p.0 as _));
        Ok(PathBuf::from(dir.map_err(wrong)?).join(crate::NAME).join(install::EXE))
    }
}
fn note(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}
/// Is it this program that opens? Another one may have made the same note for itself.
pub fn is() -> bool {
    exe().is_ok_and(|e| util::reg_text(ALL, KEY, VALUE).is_some_and(|v| v.eq_ignore_ascii_case(&note(&e))))
}
fn same(a: &Path, b: &Path) -> bool {
    std::fs::read(a).is_ok_and(|a| std::fs::read(b).is_ok_and(|b| a == b))
}
/// Puts this program where the note points to.
fn copy(to: &Path) -> Result<()> {
    let from = std::env::current_exe().map_err(wrong)?;
    if from == to || same(&from, to) {
        return Ok(());
    }
    std::fs::create_dir_all(to.parent().unwrap_or(to)).map_err(wrong)?;
    install::replace(&from, to)
}
/// After an update the copy is an old one. The user has just let this one be an administrator.
pub fn refresh() {
    if admin::is() && install::installed() && is() {
        let _ = exe().and_then(|e| copy(&e));
    }
}
/// Is this the copy, and the installed task manager another one by now? Only that one renews the copy, when it starts as
/// administrator: anybody can change it, so the copy must not start it by itself. Takes a moment.
pub fn old() -> bool {
    let (Ok(me), Ok(copy)) = (std::env::current_exe(), exe()) else { return false };
    me.as_os_str().eq_ignore_ascii_case(&copy) && differs(&install::target(), &me)
}
/// The same, seen from Smooth. Copies up to 0.10.1 do not know that they are old and cannot say so themselves.
pub fn copy_is_old() -> bool {
    is() && exe().is_ok_and(|copy| differs(&install::target(), &copy))
}
/// Both are there and not the same. Mostly their lengths tell already.
fn differs(a: &Path, b: &Path) -> bool {
    let len = |p: &Path| p.metadata().ok().filter(|m| m.is_file()).map(|m| m.len());
    let (Some(x), Some(y)) = (len(a), len(b)) else { return false };
    x != y || !same(a, b)
}
/// The same as `set`, asked for by Smooth: the installed task manager does it. False when the user said no to Windows.
pub fn ask(on: bool) -> Result<bool> {
    match admin::run_by(&install::target(), if on { ON } else { OFF }) {
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
        r => r.map(|_| true),
    }
}
/// Who can be asked to do it: to Smooth, which has the task manager removed, `--restore` means something else.
fn doer(me: PathBuf, installed: PathBuf) -> PathBuf {
    let ours = me.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("smooth-tasks"));
    if ours {
        me
    } else {
        installed
    }
}
/// Switches it on or off; Windows asks for permission when that is needed.
pub fn set(on: bool) -> Result<()> {
    if !admin::is() {
        admin::run_by(&doer(std::env::current_exe().map_err(wrong)?, install::target()), if on { ON } else { OFF })?;
        return if is() == on { Ok(()) } else { Err(wrong("Das hat nicht geklappt.")) };
    }
    let exe = exe()?;
    if on {
        // First the program, then the note: it must never point to nothing.
        copy(&exe)?;
        return util::reg_set_text(ALL, KEY, VALUE, &note(&exe));
    }
    if is() {
        util::reg_delete(ALL, KEY, VALUE);
        if is() {
            return Err(wrong("Der Task-Manager von Windows lässt sich nicht zurückholen."));
        }
    }
    if std::fs::remove_file(&exe).is_err() && exe.exists() {
        // It still runs. Under its own name it would also be deleted if it was switched on again before the restart.
        let old = exe.with_extension(format!("exe{}{}", install::OLD, util::now()));
        let gone = if std::fs::rename(&exe, &old).is_ok() { old } else { exe.clone() };
        let _ = unsafe { MoveFileExW(&HSTRING::from(gone.as_os_str()), None, MOVEFILE_DELAY_UNTIL_REBOOT) };
    }
    if let Some(d) = exe.parent() {
        // Copies that had to make way earlier. The folder goes only when it is empty.
        install::sweep(d);
        let _ = std::fs::remove_dir(d);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_copy_gets_old() {
        let dir = std::env::temp_dir().join(format!("smooth-tasks-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, "one").unwrap();
        // Nothing is newer where nothing is installed any more.
        assert!(!differs(&b, &a) && !differs(&dir, &a));
        let with = |t: &str| {
            std::fs::write(&b, t).unwrap();
            differs(&b, &a)
        };
        assert_eq!([with("one"), with("two"), with("three")], [false, true, true]);
        std::fs::remove_dir_all(dir).unwrap();
        // This is not the copy.
        assert!(!old());
    }
    #[test]
    fn smooth_lets_the_task_manager_do_it() {
        let there = PathBuf::from(r"C:\Programs\Smooth Task Manager\smooth-tasks.exe");
        let who = |me: &str| doer(me.into(), there.clone());
        assert_eq!(who(r"C:\Programs\Smooth\smooth.exe"), there);
        assert_eq!(who(r"D:\Smooth-Tasks (1).exe"), PathBuf::from(r"D:\Smooth-Tasks (1).exe"));
    }
}
