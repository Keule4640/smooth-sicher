//! Administrator rights: whether we have them, and asking Windows for them.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Handed to the new copy, so that it never asks again.
pub const LIMITED: &str = "--limited";

fn token(access: TOKEN_ACCESS_MASK) -> Result<HANDLE> {
    let mut t = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut t)? };
    Ok(t)
}
pub fn is() -> bool {
    unsafe {
        let Ok(t) = token(TOKEN_QUERY) else { return false };
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        let ok = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        ok && e.TokenIsElevated != 0
    }
}
/// Starts this program again as administrator; Windows asks the user. False when that was refused.
pub fn restart() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (exe, args) = (HSTRING::from(exe.as_os_str()), HSTRING::from(LIMITED));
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
/// Has this program do one thing as administrator, and waits until it is done.
pub fn run(what: &str) -> Result<()> {
    run_by(&std::env::current_exe().map_err(|e| Error::new(E_FAIL, e.to_string()))?, what)
}
/// The same by another copy of it.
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
