//! Putting the player among the user's programs, and telling Windows what it can open. Everything
//! belongs to the current user and can be undone. Which program opens a file by default is decided
//! by the user alone, in the settings of Windows.
use crate::NAME;
use smooth_core::player::{AUDIO, VIDEO};
use smooth_platform::util;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, Error, Interface, Result, HSTRING};
use windows::Win32::Foundation::{E_FAIL, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::HKEY_CURRENT_USER as USER;
use windows::Win32::UI::Shell::{ExtractIconExW, IShellLinkW, SHChangeNotify, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows::Win32::UI::WindowsAndMessaging::*;

const REMOVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SmoothPlayer";
const ABOUT: &str = r"Software\Clients\Media\SmoothPlayer";
const LIST: &str = r"Software\RegisteredApplications";
const EXE: &str = "smooth-player.exe";
/// Between the name of a file that had to make way and a number.
const OLD: &str = ".old-";
const KINDS: [(&str, &str); 2] = [("SmoothPlayer.Video", "Video"), ("SmoothPlayer.Audio", "Musik")];

fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}
fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
/// The folder the player is put into.
pub fn target_dir() -> PathBuf {
    folder("LOCALAPPDATA", r"Programs\Smooth Player")
}
fn shortcut() -> PathBuf {
    folder("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Smooth Player.lnk")
}
fn target() -> PathBuf {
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

/// Asks the running one once. While it writes a file it stays, and that is right.
fn leave() -> Result<()> {
    for n in 0..80 {
        let Ok(h) = (unsafe { FindWindowW(crate::app::CLASS, None) }) else {
            std::thread::sleep(Duration::from_millis(300));
            return Ok(());
        };
        if n == 0 {
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(wrong("Smooth Player speichert gerade noch etwas. Warte, bis es fertig ist, und versuche es noch einmal."))
}
/// `a.exe` and `.new` make `a.exe.new`.
fn beside(p: &Path, end: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(end);
    s.into()
}
/// Puts a file into its place; `make` writes it. One that is in use cannot be overwritten, but it can
/// be renamed: whoever has it open goes on with it, and `clean` removes it later.
fn replace(to: &Path, make: impl Fn(&Path) -> std::io::Result<()>) -> Result<()> {
    let new = beside(to, ".new");
    let mut last = make(&new);
    if last.is_ok() {
        for n in 0..10 {
            // A virus scanner may be looking at it.
            if n > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
            last = std::fs::rename(&new, to);
            if last.is_ok() {
                break;
            }
            let old = beside(to, &format!("{OLD}{}-{n}", util::now()));
            if std::fs::rename(to, &old).is_ok() {
                last = std::fs::rename(&new, to);
                if last.is_ok() {
                    let _ = std::fs::remove_file(&old);
                    break;
                }
                let _ = std::fs::rename(&old, to);
            }
        }
    }
    if last.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    last.map_err(wrong)
}
/// Removes what had to make way, unless it still runs.
pub fn clean() {
    let ours = [EXE, crate::klang::FILE].map(|f| format!("{f}{OLD}"));
    for f in std::fs::read_dir(target_dir()).into_iter().flatten().flatten() {
        if f.file_name().to_str().is_some_and(|n| ours.iter().any(|o| n.starts_with(o))) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
/// Which icon of the program is ours: inside of Smooth the first one is that of Smooth.
fn icon(exe: &Path) -> i32 {
    let n = unsafe { ExtractIconExW(&HSTRING::from(exe.as_os_str()), -1, None, None, 0) };
    // So many are in there. An error could look like very many.
    if (2..1000).contains(&n) {
        1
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
            l.SetDescription(w!("Videos und Musik abspielen"))?;
            l.SetIconLocation(&exe, icon)?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
        })();
        CoUninitialize();
        made
    };
    std::thread::spawn(make).join().unwrap_or_else(|_| Err(wrong("Der Eintrag im Startmenü lässt sich nicht anlegen.")))
}

/// Installs the program that is running, with the equalizer that lies next to it, and starts it.
pub fn install() -> Result<()> {
    let from = std::env::current_exe().map_err(wrong)?;
    // Without the equalizer everything else works.
    let klang = from.with_file_name(crate::klang::FILE);
    let klang = if klang.is_file() { std::fs::read(klang).map_err(wrong)? } else { vec![] };
    put(&from, &klang, true)
}
/// Installs the player from the program `from`, which may be any that contains it, and the equalizer
/// `klang`; when that is empty there is none. With `start` a running player is closed and the new one
/// opened. Without, a running one is left in peace, and the new one is there the next time.
pub fn put(from: &Path, klang: &[u8], start: bool) -> Result<()> {
    let (to, sound) = (target(), target().with_file_name(crate::klang::FILE));
    let other = from != to;
    if other && start {
        leave()?;
    }
    std::fs::create_dir_all(target_dir()).map_err(wrong)?;
    clean();
    // Without one to put there, the one that is there stays.
    if !klang.is_empty() && !std::fs::read(&sound).is_ok_and(|b| b == klang) {
        replace(&sound, |p| std::fs::write(p, klang))?;
    }
    if other {
        let new = std::fs::read(from).map_err(wrong)?;
        if !std::fs::read(&to).is_ok_and(|b| b == new) {
            replace(&to, |p| std::fs::copy(from, p).map(|_| ()))?;
        }
    }
    let path = to.to_string_lossy().into_owned();
    let icon = icon(&to);
    // The player can be found without it, so all the rest is done first.
    let linked = link(shortcut(), to.clone(), icon);
    let text = |k: &str, n: &str, v: &str| util::reg_set_text(USER, k, n, v);
    for (id, name) in KINDS {
        let k = format!(r"Software\Classes\{id}");
        text(&k, "", name)?;
        text(&format!(r"{k}\DefaultIcon"), "", &format!("\"{path}\",{icon}"))?;
        // Else Windows would show the name of the program it is contained in.
        text(&format!(r"{k}\shell\open"), "FriendlyAppName", NAME)?;
        text(&format!(r"{k}\shell\open\command"), "", &format!("\"{path}\" \"%1\""))?;
    }
    let can = format!(r"{ABOUT}\Capabilities");
    text(&can, "ApplicationName", NAME)?;
    text(&can, "ApplicationDescription", "Videos und Musik im Design von Smooth")?;
    for (ends, id) in [(VIDEO, KINDS[0].0), (AUDIO, KINDS[1].0)] {
        for e in ends {
            text(&format!(r"{can}\FileAssociations"), &format!(".{e}"), id)?;
            text(&format!(r"Software\Classes\.{e}\OpenWithProgids"), id, "")?;
        }
    }
    text(LIST, NAME, &can)?;
    for (k, v) in [
        ("DisplayName", NAME),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", env!("CARGO_PKG_AUTHORS")),
        ("DisplayIcon", &if icon == 0 { path.clone() } else { format!("{path},{icon}") }),
        ("InstallLocation", &target_dir().to_string_lossy()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
    ] {
        text(REMOVE, k, v)?;
    }
    for (k, v) in [("EstimatedSize", to.metadata().map_or(0, |m| m.len() / 1024) as u32), ("NoModify", 1), ("NoRepair", 1)] {
        util::reg_set_u32(USER, REMOVE, k, v)?;
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    if other && start {
        std::process::Command::new(&to).spawn().map_err(wrong)?;
    }
    linked
}
/// The user has it and has not removed it, but it is not the one in `from`: an update could not finish.
pub fn behind(from: &Path, klang: &[u8]) -> bool {
    let same = |a: &Path, b: &[u8]| std::fs::read(a).is_ok_and(|a| a == b);
    let old = || !std::fs::read(from).is_ok_and(|b| same(&target(), &b)) || !klang.is_empty() && !same(&target().with_file_name(crate::klang::FILE), klang);
    util::reg_text(USER, REMOVE, "DisplayVersion").is_some() && old()
}
/// The page of Windows where the user can choose this player for each kind of file.
pub fn defaults() {
    util::open("ms-settings:defaultapps?registeredAppUser=Smooth%20Player");
}

pub fn uninstall() -> Result<()> {
    remove(true)
}
/// Undoes all of `put`, and forgets what was played. With `ask` the user is asked first, and told
/// when it is done.
pub fn remove(ask: bool) -> Result<()> {
    let say = |t: &str, k| unsafe { MessageBoxW(None, &HSTRING::from(t), &HSTRING::from(NAME), k | MB_SETFOREGROUND) };
    if ask && say("Smooth Player von diesem PC entfernen? Deine Videos und deine Musik bleiben.", MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    leave()?;
    for (ends, id) in [(VIDEO, KINDS[0].0), (AUDIO, KINDS[1].0)] {
        for e in ends {
            util::reg_delete(USER, &format!(r"Software\Classes\.{e}\OpenWithProgids"), id);
        }
        util::reg_delete_tree(USER, &format!(r"Software\Classes\{id}"));
    }
    util::reg_delete(USER, LIST, NAME);
    util::reg_delete_tree(USER, ABOUT);
    util::reg_delete_tree(USER, REMOVE);
    let _ = std::fs::remove_file(shortcut());
    let _ = std::fs::remove_file(crate::app::memory());
    let _ = crate::app::memory().parent().map(std::fs::remove_dir);
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    clean();
    let klang = target().with_file_name(crate::klang::FILE);
    if klang.is_file() && std::fs::remove_file(&klang).is_err() {
        let _ = std::fs::rename(&klang, std::env::temp_dir().join(format!("smooth-klang-removed-{}.dll", std::process::id())));
    }
    if installed() {
        // A running program cannot delete itself, but it can be moved to where Windows clears up.
        std::fs::rename(target(), std::env::temp_dir().join(format!("smooth-player-removed-{}.exe", std::process::id()))).map_err(wrong)?;
    } else {
        // The one that just ran may hold its file a moment longer than its window.
        for _ in 0..25 {
            if std::fs::remove_file(target()).is_ok() || !is_there() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if is_there() {
            return Err(wrong("Smooth Player läuft noch und lässt sich nicht löschen."));
        }
    }
    let _ = std::fs::remove_dir(target_dir());
    if ask {
        say("Smooth Player wurde entfernt.", MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}
pub fn failed(e: &Error) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), w!("Smooth Player"), MB_OK | MB_ICONERROR);
    }
}
