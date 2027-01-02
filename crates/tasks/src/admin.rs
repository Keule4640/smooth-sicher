//! Administrator rights: whether we have them, and asking Windows for them.
use smooth_platform::util;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Handed to the new copy, so that it never asks again. After it comes the number of the process that makes way for it.
pub const LIMITED: &str = "--limited";

fn token(access: TOKEN_ACCESS_MASK) -> Result<HANDLE> {
    let mut t = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut t)? };
    Ok(t)
}
/// None when Windows does not say.
fn elevated(t: HANDLE) -> Option<bool> {
    let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
    unsafe { GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n) }.ok()?;
    Some(e.TokenIsElevated != 0)
}
pub fn is() -> bool {
    let Ok(t) = token(TOKEN_QUERY) else { return false };
    let r = elevated(t);
    let _ = unsafe { CloseHandle(t) };
    r == Some(true)
}
/// The rights of whoever is signed in here, without those of an administrator. Our own token does lead to the one it was
/// made from, but Windows lets only itself start something with that. So it is taken from a part of Windows that is there
/// in every session from the beginning, also without Explorer. None when everything here runs as administrator.
fn plain() -> Option<Owned<HANDLE>> {
    let host = crate::launch::windows().join(r"System32\sihost.exe");
    unsafe {
        let mut mine = 0;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut mine).ok()?;
        let s = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*s, &mut e).is_ok();
        while more {
            let (pid, mut session) = (e.th32ProcessID, 0);
            let here = util::text(&e.szExeFile).eq_ignore_ascii_case("sihost.exe") && ProcessIdToSessionId(pid, &mut session).is_ok() && session == mine;
            if here && util::process_path(pid).is_some_and(|p| host.as_os_str().eq_ignore_ascii_case(&p)) {
                if let Some(t) = copy_of(pid).filter(|t| elevated(**t) == Some(false)) {
                    return Some(t);
                }
            }
            more = Process32NextW(*s, &mut e).is_ok();
        }
    }
    None
}
/// The token of a process, to start another one with.
fn copy_of(pid: u32) -> Option<Owned<HANDLE>> {
    unsafe {
        let p = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let (mut t, mut new) = (HANDLE::default(), HANDLE::default());
        OpenProcessToken(*p, TOKEN_DUPLICATE, &mut t).ok()?;
        let t = Owned::new(t);
        let access = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID;
        DuplicateTokenEx(*t, access, None, SecurityImpersonation, TokenPrimary, &mut new).ok()?;
        Some(Owned::new(new))
    }
}
/// Starts a program without the rights of an administrator, although we have them, and without the desktop.
pub fn start_plain(exe: &std::path::Path, dir: &std::path::Path) -> Result<()> {
    let token = plain().ok_or_else(|| Error::new(E_FAIL, "Das geht hier nur mit Administratorrechten."))?;
    let (exe, dir) = (HSTRING::from(exe.as_os_str()), HSTRING::from(dir.as_os_str()));
    let s = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut p = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessWithTokenW(*token, Default::default(), &exe, None, Default::default(), None, &dir, &s, &mut p)?;
        let _ = CloseHandle(p.hThread);
        let _ = CloseHandle(p.hProcess);
    }
    Ok(())
}
/// Starts this program again as administrator; Windows asks the user. False when that was refused.
pub fn restart() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (exe, args) = (HSTRING::from(exe.as_os_str()), HSTRING::from(format!("{LIMITED} {}", std::process::id())));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The caller ends right after this, and must not take the question along.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i) }.is_ok()
}
/// Has a copy of this program do one thing as administrator, and waits until it is done.
pub fn run_by(exe: &std::path::Path, what: &str) -> Result<()> {
    let (exe, args) = (HSTRING::from(exe.as_os_str()), HSTRING::from(what));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut i)?;
        let mut code = 1;
        WaitForSingleObject(i.hProcess, INFINITE);
        let got = GetExitCodeProcess(i.hProcess, &mut code);
        let _ = CloseHandle(i.hProcess);
        got?;
        // It has told the user itself what went wrong.
        if code == 0 {
            Ok(())
        } else {
            Err(Error::new(E_FAIL, "Das hat nicht geklappt."))
        }
    }
}
/// Administrators may look at and end the processes of others, but the right has to be switched on.
pub fn debug() {
    unsafe {
        let Ok(t) = token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY) else { return };
        let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        if LookupPrivilegeValueW(None, SE_DEBUG_NAME, &mut p.Privileges[0].Luid).is_ok() {
            p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = AdjustTokenPrivileges(t, false, Some(&p), 0, None, None);
        }
        let _ = CloseHandle(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_rights_are_not_those_of_an_administrator() {
        // None where nobody is signed in, or only as administrator.
        let t = plain();
        println!("{}", t.is_some());
        assert!(t.is_none_or(|t| elevated(*t) == Some(false)));
    }
}
