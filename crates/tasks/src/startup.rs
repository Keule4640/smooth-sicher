//! What starts with Windows, and switching it on and off the way Windows itself notes it: the entry
//! stays where it is.
use crate::model::{approved, note, program_of};
use smooth_platform::util;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

const NOTES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const APPS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

#[derive(Clone, Debug, PartialEq)]
enum Switch {
    /// A note about the entry: where, and under which name.
    Note(bool, &'static str, String),
    /// An app from the Store has a key of its own.
    App(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// Its file; empty for apps from the Store.
    pub path: String,
    pub on: bool,
    /// For everybody who uses this computer.
    pub all_users: bool,
    /// Its program, once that is known.
    pub program: Option<u32>,
    switch: Switch,
}
fn root(all: bool) -> HKEY {
    if all {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    }
}
pub fn expand(s: &str) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) } as usize;
    if n == 0 || n > b.len() {
        s.into()
    } else {
        util::text(&b)
    }
}
/// Names and texts of a key.
fn values(root: HKEY, path: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        // Names have at most 16383 letters. A longer text is no command.
        let (mut name, mut data) = (vec![0u16; 16384], vec![0u16; 4096]);
        for i in 0.. {
            let (mut n, mut len, mut kind) = (name.len() as u32, data.len() as u32 * 2, 0u32);
            match RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut kind), Some(data.as_mut_ptr() as _), Some(&mut len)) {
                ERROR_SUCCESS if kind == REG_SZ.0 || kind == REG_EXPAND_SZ.0 => {
                    out.push((String::from_utf16_lossy(&name[..n as usize]), util::text(&data[..(len as usize / 2).min(data.len())])));
                }
                ERROR_SUCCESS | ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        let _ = RegCloseKey(k);
    }
    out
}

pub fn list() -> Vec<Item> {
    let mut out = vec![];
    let noted = |all: bool, kind: &'static str, name: &str| approved(util::reg_bytes(root(all), &format!(r"{NOTES}\{kind}"), name).as_deref());
    for (all, key, kind) in [
        (false, r"Software\Microsoft\Windows\CurrentVersion\Run", "Run"),
        (true, r"Software\Microsoft\Windows\CurrentVersion\Run", "Run"),
        (true, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", "Run32"),
    ] {
        for (name, command) in values(root(all), key).into_iter().filter(|v| !v.0.is_empty() && !v.1.is_empty()) {
            let path = expand(program_of(&expand(&command)));
            out.push(Item { on: noted(all, kind, &name), path, all_users: all, program: None, switch: Switch::Note(all, kind, name.clone()), name });
        }
    }
    for (all, var) in [(false, "APPDATA"), (true, "ProgramData")] {
        let dir = PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = f.file_name().to_string_lossy().into_owned();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = f.path().to_string_lossy().into_owned();
            out.push(Item { name: util::file_stem(&file), path, on: noted(all, "StartupFolder", &file), all_users: all, program: None, switch: Switch::Note(all, "StartupFolder", file) });
        }
    }
    for pack in util::reg_keys(HKEY_CURRENT_USER, APPS) {
        let first = out.len();
        for task in util::reg_keys(HKEY_CURRENT_USER, &format!(r"{APPS}\{pack}")) {
            let key = format!(r"{APPS}\{pack}\{task}");
            // 2 and 4: on, by the user or by a rule.
            if let Some(state) = util::reg_u32(HKEY_CURRENT_USER, &key, "State") {
                out.push(Item { name: app_name(&pack).into(), path: String::new(), on: matches!(state, 2 | 4), all_users: false, program: None, switch: Switch::App(key) });
            }
        }
        // An app may start several things; then each says which one it is.
        if out.len() > first + 1 {
            for i in &mut out[first..] {
                if let Switch::App(key) = &i.switch {
                    i.name += &format!(" ({})", key.rsplit('\\').next().unwrap_or(""));
                }
            }
        }
    }
    out.sort_by_cached_key(|i| i.name.to_lowercase());
    out
}
/// `SpotifyAB.SpotifyMusic_zpdnekdrzrea0` is `SpotifyMusic`.
fn app_name(pack: &str) -> &str {
    let name = pack.split('_').next().unwrap_or(pack);
    name.split_once('.').map_or(name, |n| n.1)
}

pub fn set(i: &Item, on: bool) -> Result<()> {
    match &i.switch {
        Switch::Note(all, kind, name) => {
            let t = unsafe { GetSystemTimeAsFileTime() };
            let b = note(on, (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64);
            let key = HSTRING::from(format!(r"{NOTES}\{kind}"));
            unsafe { RegSetKeyValueW(root(*all), &key, &HSTRING::from(name), REG_BINARY.0, Some(b.as_ptr() as _), b.len() as u32).ok() }
        }
        // 1: switched off by the user.
        Switch::App(key) => util::reg_set_u32(HKEY_CURRENT_USER, key, "State", if on { 2 } else { 1 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_of_apps() {
        assert_eq!((app_name("SpotifyAB.SpotifyMusic_zpd"), app_name("Plain_x"), app_name("")), ("SpotifyMusic", "Plain", ""));
    }
    #[test]
    fn variables_are_filled_in() {
        assert!(!expand(r"%SystemRoot%\x.exe").contains('%'));
        list();
    }
}
