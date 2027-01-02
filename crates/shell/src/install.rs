//! Everything written outside the data folder: starting with Windows and the installed
//! copy. All of it belongs to the current user and can be undone.
use crate::jobs::{Link, Msg};
use crate::win::{call, Call};
use smooth_core::i18n::tr;
use smooth_core::release::Version;
use smooth_core::APP;
use smooth_platform::{apps, taskbar, util};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::core::{w, Error, HSTRING};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::WindowsAndMessaging::*;

type Done = windows::core::Result<()>;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's switch for it.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const REMOVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Smooth";

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
/// The equalizer of the player, or nothing when this was built without it.
const KLANG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/klang.dll"));

fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

pub fn autostart() -> bool {
    let off = util::reg_bytes(HKEY_CURRENT_USER, APPROVED, APP).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0));
    !off && util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some()
}
pub fn set_autostart(on: bool) -> Done {
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
    if on {
        util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", exe().display()))
    } else {
        util::reg_delete(HKEY_CURRENT_USER, RUN, APP);
        Ok(())
    }
}

fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
fn home() -> PathBuf {
    folder("LOCALAPPDATA", r"Programs\Smooth")
}
fn shortcut() -> PathBuf {
    folder("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Smooth.lnk")
}

/// Ask the running copy to leave, and wait until its file is free.
fn stop(file: &Path) -> Done {
    call(Call::Quit);
    for _ in 0..60 {
        if !file.exists() || std::fs::OpenOptions::new().write(true).open(file).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(wrong(tr("Smooth is still running")))
}

/// Copy this program to the user's programs, with a shortcut and an entry in Installed apps.
pub fn install() -> Done {
    // Shortcuts are written by a COM object.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let (from, to) = (exe(), home().join("smooth.exe"));
    if from != to {
        stop(&to)?;
        std::fs::create_dir_all(home()).map_err(wrong)?;
        // Beside it first: half a program would be worse than the old one.
        smooth_tasks::install::replace(&from, &to)?;
    }
    let path = to.to_string_lossy();
    apps::write_link(&shortcut(), &path, "", tr("A shell for Windows 11"))?;
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    for (k, v) in [
        ("DisplayName", APP),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", env!("CARGO_PKG_AUTHORS")),
        ("DisplayIcon", &path),
        ("InstallLocation", &home().to_string_lossy()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
    ] {
        util::reg_set_text(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    for (k, v) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
        util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    // Smooth Player is a copy of the same file. Without it the bar still works.
    let player = smooth_player::install::put(&to, KLANG, false);
    // The task manager is another one.
    let tasks = smooth_tasks::install::put(&to);
    if from != to {
        // From now on Windows starts the installed copy, not the downloaded one.
        if util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some() {
            util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{path}\""))?;
        }
        Command::new(&to).spawn().map_err(wrong)?;
    }
    player.map_err(|e| wrong(format!("{} {}", tr("Smooth is installed, but Smooth Player is not:"), e.message())))?;
    tasks.map_err(|e| wrong(format!("{} {}", tr("Smooth is installed, but the task manager is not:"), e.message())))
}

/// After an update: *Installed apps* in Windows should show the version that is there now.
pub fn refresh() {
    let to = home().join("smooth.exe");
    if exe() != to || util::reg_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion").is_none() {
        return;
    }
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    let _ = util::reg_set_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion", env!("CARGO_PKG_VERSION"));
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, "EstimatedSize", size);
}
/// The player and the task manager belong to the same version. Looked at with every start, so that an update that was cut
/// short gets finished. Whoever has removed one of them does not get it back. `from` is the version before an update: the
/// task manager came with 0.10.0, so whoever had an older one gets it now.
pub fn companions(link: &Link, from: Option<Version>) {
    let to = home().join("smooth.exe");
    if exe() == to {
        let link = link.clone();
        util::thread("companions", move || {
            if smooth_player::install::behind(&to, KLANG) {
                if let Err(e) = smooth_player::install::put(&to, KLANG, false) {
                    link.send(Msg::Behind(tr("Smooth Player could not be updated"), e.message()));
                }
            }
            if from.is_some_and(|v| v < Version(0, 10, 0)) || smooth_tasks::install::behind(&to) {
                if let Err(e) = smooth_tasks::install::put(&to) {
                    link.send(Msg::Behind(tr("Smooth Task Manager could not be updated"), e.message()));
                }
            }
            // Only an administrator can change what Ctrl+Shift+Esc opens.
            if smooth_tasks::instead::copy_is_old() {
                link.send(Msg::Behind(tr("Ctrl+Shift+Esc opens an old task manager"), tr("Close it and open Smooth Task Manager once from the Start menu").into()));
            }
        });
    }
}

/// Undo all of it. Settings and lists are deleted only when the user says so.
pub fn uninstall() -> Done {
    let ask = |text: &str, kind| unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), kind | MB_SETFOREGROUND) };
    if ask(tr("Remove Smooth from this computer?"), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let to = home().join("smooth.exe");
    // It saves its lists and gives the taskbar back, which takes as long as Explorer does.
    if let Some(pid) = call(Call::Quit) {
        crate::guard::ended(pid, Duration::from_secs(10));
    }
    taskbar::restore();
    let _ = claude_undo();
    if smooth_player::install::is_there() && ask(tr("Remove Smooth Player too? Your videos and music stay, its history and favourites go."), MB_YESNO | MB_ICONQUESTION) == IDYES {
        if let Err(e) = smooth_player::install::remove(false) {
            failed(&e);
        }
    }
    if smooth_tasks::install::is_there() && ask(tr("Remove Smooth Task Manager too?"), MB_YESNO | MB_ICONQUESTION) == IDYES {
        if let Err(e) = smooth_tasks::install::remove(false) {
            failed(&e);
        }
    }
    set_autostart(false)?;
    let _ = std::fs::remove_file(shortcut());
    util::reg_delete_tree(HKEY_CURRENT_USER, REMOVE);
    // A folder chosen by a variable may hold more than our files.
    let ours = std::env::var_os("SMOOTH_HOME").is_none() && util::data_dir().exists();
    let mut left = false;
    if ours && ask(tr("Delete your settings, notes and lists too?"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        left = std::fs::remove_dir_all(util::data_dir()).is_err() && util::data_dir().exists();
    }
    if left {
        ask(&format!("{}\n{}", tr("Smooth has been removed, but not all of your settings, notes and lists could be deleted. They are here:"), util::data_dir().display()), MB_OK | MB_ICONWARNING);
    } else {
        ask(tr("Smooth has been removed."), MB_OK | MB_ICONINFORMATION);
    }
    if exe() == to {
        crate::update::clean();
    }
    if std::fs::remove_file(&to).is_err() && to.exists() {
        // A program that runs cannot be deleted, and that may also be the one that looks after the taskbar. But it can be moved.
        // No hidden command is needed for that: it goes to the folder for temporary files, which Windows can clear.
        util::move_away(&to, &format!("smooth-removed-{}.exe", std::process::id())).map_err(wrong)?;
    }
    let _ = std::fs::remove_dir(home());
    Ok(())
}

pub fn failed(e: &Error) {
    if std::env::var_os("SMOOTH_TEST").is_some() {
        return eprintln!("{e}");
    }
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), w!("Smooth"), MB_OK | MB_ICONERROR);
    }
}

// Claude Code tells its status line command how much of the limits is used. Being that command is the
// documented way to know, and needs no access to the user's account. This one starts no other program.

const FLAG: &str = "--claude-statusline";
type Json = serde_json::Map<String, serde_json::Value>;

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| folder("USERPROFILE", ".claude")).join("settings.json")
}
fn read_settings() -> Result<Json, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            // Better not to touch a file we do not understand.
            _ => Err(format!("{}: {}", tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn write_settings(m: Json) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(m)).map_err(|e| e.to_string())?;
    smooth_core::store::write_atomic(&claude_settings(), (text + "\n").as_bytes()).map_err(|e| e.to_string())
}
fn is_ours(m: &Json) -> bool {
    m.get("statusLine").and_then(|l| l.get("command")?.as_str()).is_some_and(|c| c.contains(FLAG))
}
pub fn claude_ready() -> bool {
    read_settings().is_ok_and(|m| is_ours(&m))
}
/// Called only when the user asks for it.
pub fn claude_setup() -> Result<(), String> {
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    if m.contains_key("statusLine") && !is_ours(&m) {
        return Err(tr("Claude Code already has a status line of its own. It was left as it is.").into());
    }
    let copy = p.with_extension("json.before-smooth");
    if p.exists() && !copy.exists() {
        std::fs::copy(&p, &copy).map_err(|e| e.to_string())?;
    }
    // Runs in whatever shell Claude Code uses: forward slashes work in all of them.
    let path = util::short_path(&exe()).replace('\\', "/");
    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
    m.insert("statusLine".into(), serde_json::json!({ "type": "command", "command": format!("{path} {FLAG}") }));
    write_settings(m)
}
fn claude_undo() -> Result<(), String> {
    let mut m = read_settings()?;
    if is_ours(&m) {
        m.shift_remove("statusLine");
        write_settings(m)?;
    }
    Ok(())
}

/// The status line itself: remember the limits, then print them.
pub fn claude_line() {
    use std::io::Read;
    let mut json = String::new();
    let _ = std::io::stdin().take(1 << 20).read_to_string(&mut json);
    let plan = smooth_core::usage::claude(&json, util::now());
    let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    if plan.is_some() {
        // Only the limits. The rest, such as folders and the conversation, is none of our business.
        let keep = serde_json::json!({ "rate_limits": v["rate_limits"] });
        let _ = smooth_core::store::write_atomic(&crate::jobs::claude_file(), keep.to_string().as_bytes());
    }
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        out += &format!(" · {} {:.0}%", if w.length < 86400 { "5h" } else { "7d" }, w.used);
    }
    println!("{out}");
}
