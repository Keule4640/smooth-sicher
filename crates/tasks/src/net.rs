//! How much each process sends and receives. Windows reports this to administrators as events, which
//! arrive in bundles about once a second. Runs only while the list of processes is on screen.
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Etw::*;

const SESSION: PCWSTR = w!("SmoothTaskManagerNetwork");
/// Microsoft-Windows-Kernel-Network
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const IPV4_IPV6: u64 = 0x10 | 0x20;
/// Sent and received, over TCP and UDP, for both kinds of addresses.
const DATA: [u16; 8] = [10, 11, 26, 27, 42, 43, 58, 59];

static BYTES: Mutex<Option<HashMap<u32, u64>>> = Mutex::new(None);

#[repr(C)]
struct Setup {
    p: EVENT_TRACE_PROPERTIES,
    /// Windows writes the name of the session here.
    name: [u16; 64],
}
fn setup() -> Setup {
    let mut s = Setup { p: Default::default(), name: [0; 64] };
    s.p.Wnode.BufferSize = size_of::<Setup>() as u32;
    s.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    s.p.Wnode.ClientContext = 1;
    s.p.BufferSize = 64;
    s.p.MinimumBuffers = 4;
    s.p.MaximumBuffers = 32;
    s.p.FlushTimer = 1;
    s.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    s.p.LoggerNameOffset = std::mem::offset_of!(Setup, name) as u32;
    s
}
fn stop_session() {
    unsafe {
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), SESSION, &mut setup().p, EVENT_TRACE_CONTROL_STOP);
    }
}

unsafe extern "system" fn event(e: *mut EVENT_RECORD) {
    let e = unsafe { &*e };
    // Each of them begins with the process and the number of bytes.
    if e.UserDataLength < 8 || e.UserData.is_null() || !DATA.contains(&e.EventHeader.EventDescriptor.Id) {
        return;
    }
    let [pid, size] = unsafe { std::ptr::read_unaligned(e.UserData as *const [u32; 2]) };
    if let Some(m) = BYTES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        *m.entry(pid).or_default() += size as u64;
    }
}

pub struct Net {
    trace: PROCESSTRACE_HANDLE,
}
impl Net {
    pub fn start() -> Result<Net> {
        // One that was left over when a copy did not end properly.
        stop_session();
        unsafe {
            let mut session = CONTROLTRACE_HANDLE::default();
            StartTraceW(&mut session, SESSION, &mut setup().p).ok()?;
            let on = EnableTraceEx2(session, &PROVIDER, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, IPV4_IPV6, 0, 0, None);
            let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(SESSION.0 as *mut _), ..Default::default() };
            log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            log.Anonymous2.EventRecordCallback = Some(event);
            let trace = if on == ERROR_SUCCESS { OpenTraceW(&mut log) } else { PROCESSTRACE_HANDLE { Value: u64::MAX } };
            if trace.Value == u64::MAX {
                let e = Error::from_thread();
                stop_session();
                return Err(e);
            }
            *BYTES.lock().unwrap_or_else(|e| e.into_inner()) = Some(HashMap::new());
            // Comes back once the session has ended.
            smooth_platform::util::thread("network", move || {
                let _ = ProcessTrace(&[trace], None, None);
            });
            Ok(Net { trace })
        }
    }
    /// The bytes since the last call, by process.
    pub fn take(&self) -> HashMap<u32, u64> {
        BYTES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(std::mem::take).unwrap_or_default()
    }
}
impl Drop for Net {
    fn drop(&mut self) {
        stop_session();
        unsafe {
            let _ = CloseTrace(self.trace);
        }
        *BYTES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
