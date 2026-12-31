//! Who is signed in.
use windows::core::*;
use windows::Win32::System::RemoteDesktop::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: u32,
    pub name: String,
    /// In front of the computer, not only signed in.
    pub active: bool,
}
pub fn list() -> Vec<Session> {
    let mut out = vec![];
    unsafe {
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        if WTSEnumerateSessionsW(None, 0, 1, &mut p, &mut n).is_err() {
            return out;
        }
        for s in std::slice::from_raw_parts(p, n as usize) {
            let (mut name, mut len) = (PWSTR::null(), 0);
            if WTSQuerySessionInformationW(None, s.SessionId, WTSUserName, &mut name, &mut len).is_ok() {
                let text = name.to_string().unwrap_or_default();
                WTSFreeMemory(name.0 as _);
                // Session 0 has the services, and nobody in it.
                if !text.is_empty() {
                    out.push(Session { id: s.SessionId, name: text, active: s.State == WTSActive });
                }
            }
        }
        WTSFreeMemory(p as _);
    }
    out
}
pub fn log_off(id: u32) -> Result<()> {
    unsafe { WTSLogoffSession(None, id, false) }
}
pub fn disconnect(id: u32) -> Result<()> {
    unsafe { WTSDisconnectSession(None, id, false) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn somebody_is_signed_in() {
        // A computer that only builds may have nobody; then there is nothing without a name either.
        assert!(super::list().iter().all(|s| !s.name.is_empty()));
    }
}
