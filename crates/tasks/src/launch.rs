//! Starting something by its name, as the Run window of Windows does.
use crate::model;
use smooth_platform::util;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetShellWindow, ASFW_ANY, SW_SHOWNORMAL};

/// What to start, and what to hand to it. A path with spaces that is there needs no quotes.
fn split(text: &str, there: impl Fn(&str) -> bool) -> (&str, &str) {
    let t = text.trim();
    if there(t) {
        return (t, "");
    }
    let file = model::program_of(t);
    let after = t.find(file).map_or(t.len(), |i| i + file.len());
    (file, t[after..].trim_start_matches('"').trim())
}
/// The folder of Windows, asked of Windows itself and not of a variable.
pub fn windows() -> PathBuf {
    let mut b = [0u16; 260];
    unsafe { GetSystemWindowsDirectoryW(Some(&mut b)) };
    PathBuf::from(util::text(&b))
}
/// Is Explorer itself meant, the one in the folder of Windows, and not a folder it is to open?
fn explorer(file: &str, args: &str, windows: &Path) -> bool {
    let name = file.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    args.is_empty() && (name == "explorer" || name == windows.join("explorer").to_string_lossy().to_lowercase())
}
/// Without `admin` it gets the rights of the desktop, also when this program has more.
pub fn start(text: &str, admin: bool, elevated: bool) -> Result<()> {
    let text = crate::startup::expand(text.trim());
    let (file, args) = split(&text, |t| std::path::Path::new(t).exists());
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if elevated && !admin {
            // Without Explorer there is no desktop that could start it. Started by us it would be an administrator, and so
            // would be everything that is opened from it.
            let windows = windows();
            if GetShellWindow().is_invalid() && explorer(file, args, &windows) {
                return crate::admin::start_plain(&windows.join("explorer.exe"), &windows);
            }
            return from_desktop(file, args, &home);
        }
        let (file, args, home) = (HSTRING::from(file), HSTRING::from(args), HSTRING::from(home));
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: if admin { w!("runas") } else { w!("open") },
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            lpDirectory: PCWSTR(home.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // Pages of the settings and links do not know the verb for administrators, but this one may have the rights already.
        if admin && elevated {
            i.lpVerb = w!("open");
        }
        ShellExecuteExW(&mut i)
    }
}
/// Has the desktop start it, which runs without the rights of an administrator.
unsafe fn from_desktop(file: &str, args: &str, dir: &str) -> Result<()> {
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut h = 0;
        let desk = all.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desk.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let view: IDispatch = browser.QueryActiveShellView()?.GetItemObject(SVGIO_BACKGROUND)?;
        let shell: IShellDispatch2 = view.cast::<IShellFolderViewDual>()?.Application()?.cast()?;
        let text = |s: &str| VARIANT::from(BSTR::from(s));
        shell.ShellExecute(&BSTR::from(file), &text(args), &text(dir), &text("open"), &VARIANT::from(1i32))
    }
}
/// Is there anything to start under this name? The desktop does not tell.
pub fn known(text: &str) -> bool {
    let text = crate::startup::expand(text.trim());
    let (file, _) = split(&text, |t| std::path::Path::new(t).exists());
    if std::path::Path::new(file).exists() || file.contains(':') && !file.contains('\\') {
        return true;
    }
    use windows::Win32::Storage::FileSystem::SearchPathW;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let name = if file.contains('.') { file.to_string() } else { format!("{file}.exe") };
    let paths = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{name}");
    // Programs, and what the control panel and the like consist of.
    [name.clone(), format!("{file}.msc"), format!("{file}.cpl")].iter().any(|n| unsafe { SearchPathW(None, &HSTRING::from(n.as_str()), None, None, None) } > 0)
        || [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|r| util::reg_text(*r, &paths, "").is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_come_apart() {
        let no = |_: &str| false;
        assert_eq!(split("notepad a b.txt", no), ("notepad", "a b.txt"));
        assert_eq!(split(r#" "C:\a b\c.exe" -x "y z" "#, no), (r"C:\a b\c.exe", r#"-x "y z""#));
        assert_eq!(split(r"C:\a b\c.exe -x", no), (r"C:\a b\c.exe", "-x"));
        assert_eq!(split(r"C:\My Files", |_| true), (r"C:\My Files", ""));
        assert_eq!(split("", no), ("", ""));
    }
    #[test]
    fn only_explorer_itself_is_the_desktop() {
        let is = |file, args| explorer(file, args, Path::new(r"C:\Windows"));
        assert!(is("explorer", "") && is("Explorer.EXE", "") && is(r"c:\windows\explorer.exe", ""));
        // A folder, and programs of the same name elsewhere.
        assert!(!is("explorer", r"C:\Users") && !is(r"D:\explorer.exe", "") && !is(r".\explorer.exe", "") && !is("notepad", "") && !is("iexplorer", ""));
        assert!(windows().join("explorer.exe").is_file());
    }
    #[test]
    fn names_are_looked_up() {
        assert!(known("notepad") && known("cmd.exe /k dir") && known("ms-settings:display") && known("https://example.com") && known("%SystemRoot%"));
        assert!(!known("this-is-no-program-at-all"));
    }
}
