//! Services: which there are, and starting and stopping them.
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Services::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Running,
    Paused,
    /// On the way from one to another.
    Changing,
}
impl State {
    fn of(s: SERVICE_STATUS_CURRENT_STATE) -> State {
        match s {
            SERVICE_STOPPED => State::Stopped,
            SERVICE_RUNNING => State::Running,
            SERVICE_PAUSED => State::Paused,
            _ => State::Changing,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub name: String,
    pub title: String,
    pub state: State,
    /// 0 while it does not run.
    pub pid: u32,
    pub stoppable: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Start,
    Stop,
    Restart,
}

struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}
fn manager(access: u32) -> Result<Handle> {
    unsafe { OpenSCManagerW(None, None, access).map(Handle) }
}

/// All of them, by name.
pub fn list() -> Vec<Service> {
    let mut out = vec![];
    unsafe {
        let Ok(m) = manager(SC_MANAGER_ENUMERATE_SERVICE) else { return out };
        type Entry = ENUM_SERVICE_STATUS_PROCESSW;
        // The names follow the entries in the same block, which has to be aligned for these.
        let mut b: Vec<Entry> = vec![Entry::default(); (128 << 10) / size_of::<Entry>()];
        let mut from = 0u32;
        loop {
            let (mut need, mut n) = (0u32, 0u32);
            let bytes = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * size_of::<Entry>());
            let r = EnumServicesStatusExW(m.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(bytes), &mut need, &mut n, Some(&mut from), None);
            let more = r.as_ref().is_err_and(|e| e.code() == ERROR_MORE_DATA.to_hresult());
            if r.is_err() && !more {
                break;
            }
            out.extend(b[..n as usize].iter().map(|e| {
                let s = &e.ServiceStatusProcess;
                Service {
                    name: e.lpServiceName.to_string().unwrap_or_default(),
                    title: e.lpDisplayName.to_string().unwrap_or_default(),
                    state: State::of(s.dwCurrentState),
                    pid: s.dwProcessId,
                    stoppable: s.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
                }
            }));
            if !more || n == 0 {
                break;
            }
        }
    }
    out.sort_by_cached_key(|s| s.name.to_lowercase());
    out
}

/// Waits until it is done; not for the thread of the window.
pub fn act(name: &str, what: Do) -> Result<()> {
    unsafe {
        let m = manager(SC_MANAGER_CONNECT)?;
        let s = Handle(OpenServiceW(m.0, &HSTRING::from(name), SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS)?);
        let wait = |goal: SERVICE_STATUS_CURRENT_STATE| -> Result<()> {
            let since = Instant::now();
            loop {
                let mut now = SERVICE_STATUS::default();
                QueryServiceStatus(s.0, &mut now)?;
                if now.dwCurrentState == goal {
                    return Ok(());
                }
                // One that was to start and has stopped again says why.
                if goal == SERVICE_RUNNING && now.dwCurrentState == SERVICE_STOPPED && now.dwWin32ExitCode != 0 {
                    return Err(WIN32_ERROR(now.dwWin32ExitCode).into());
                }
                if since.elapsed() > Duration::from_secs(30) {
                    return Err(ERROR_SERVICE_REQUEST_TIMEOUT.into());
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        };
        if what != Do::Start {
            let mut now = SERVICE_STATUS::default();
            ControlService(s.0, SERVICE_CONTROL_STOP, &mut now)?;
            wait(SERVICE_STOPPED)?;
        }
        if what != Do::Stop {
            StartServiceW(s.0, None)?;
            wait(SERVICE_RUNNING)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn there_are_services() {
        let l = super::list();
        assert!(l.len() > 50, "{}", l.len());
        let rpc = l.iter().find(|s| s.name.eq_ignore_ascii_case("RpcSs")).unwrap();
        assert!(rpc.state == super::State::Running && rpc.pid > 4 && !rpc.stoppable);
    }
}
