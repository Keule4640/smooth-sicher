//! Connection, Wi-Fi networks, Bluetooth.
use crate::Post;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Devices::Bluetooth::*;
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::*;
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wifi {
    pub ssid: String,
    /// 0–100.
    pub signal: u32,
    pub secure: bool,
    pub known: bool,
    pub connected: bool,
    /// What Windows calls it; not always the name of the network.
    pub profile: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bluetooth {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    pub online: bool,
    /// Name of the connection; the network's name on Wi-Fi.
    pub name: String,
    pub wireless: bool,
    /// 0–4.
    pub bars: u8,
    /// `None`: this computer has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub networks: Vec<Wifi>,
    /// Windows wants the location permission before it lists networks.
    pub blocked: bool,
    /// The network that could not be joined last time.
    pub failed: Option<String>,
    pub devices: Vec<Bluetooth>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    /// Look around for networks and devices.
    Scan,
    WifiPower(bool),
    BluetoothPower(bool),
    Connect(String, Option<String>),
    /// See whether an attempt to join a network has worked, by its number; so many looks are left.
    Check(u32, u8),
    Disconnect,
}

fn radio(kind: RadioKind) -> Option<Radio> {
    Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind().is_ok_and(|k| k == kind))
}
fn power(kind: RadioKind, on: bool) {
    let _ = Radio::RequestAccessAsync().and_then(|a| a.join());
    if let Some(r) = radio(kind) {
        let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join());
    }
}

fn status(n: &mut Net) {
    (n.online, n.name, n.wireless, n.bars) = (false, String::new(), false, 0);
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return };
    n.online = p.GetNetworkConnectivityLevel().is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess);
    n.wireless = p.IsWlanConnectionProfile().unwrap_or(false);
    n.name = p.ProfileName().map(|s| s.to_string()).unwrap_or_default();
    n.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4);
}

/// The network somebody wants to be in, and the passwords nobody knows to be right yet.
#[derive(Default)]
struct Joining {
    /// Counts the attempts. A look that belongs to an earlier one says nothing any more.
    turn: u32,
    ssid: String,
    /// Saved with a password that has not worked so far. If another network is chosen meanwhile it stays, as it may be right.
    /// The next attempt shows, and then a wrong one goes, or nobody would be asked for the right one.
    unproven: Vec<String>,
}
impl Joining {
    /// An attempt has begun; `new` with a password just typed. The number to look for, if there is something to find out.
    fn begin(&mut self, ssid: &str, new: bool) -> Option<u32> {
        self.stop();
        self.ssid = ssid.into();
        if new && !self.unproven.iter().any(|s| s == ssid) {
            self.unproven.push(ssid.into());
        }
        self.unproven.iter().any(|s| s == ssid).then_some(self.turn)
    }
    /// Nobody waits for it any more.
    fn stop(&mut self) {
        self.turn = self.turn.wrapping_add(1);
    }
    /// The network this look is for, unless something else was wanted since.
    fn wanted(&self, turn: u32) -> Option<&str> {
        (turn == self.turn).then_some(&self.ssid)
    }
    /// In this network, so the password is right.
    fn proven(&mut self, ssid: &str) {
        self.unproven.retain(|s| s != ssid);
    }
    /// It has not worked, and the password goes.
    fn give_up(&mut self) {
        self.stop();
        self.unproven.retain(|s| *s != self.ssid);
    }
}

struct Wlan {
    handle: HANDLE,
    interface: GUID,
}
impl Wlan {
    fn open() -> Option<Wlan> {
        unsafe {
            let (mut v, mut h) = (0, HANDLE::default());
            if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
                return None;
            }
            let mut l = std::ptr::null_mut();
            let mut w = Wlan { handle: h, interface: GUID::zeroed() };
            if WlanEnumInterfaces(h, None, &mut l) != 0 || l.is_null() {
                return None;
            }
            let found = (*l).dwNumberOfItems > 0;
            if found {
                w.interface = (*l).InterfaceInfo[0].InterfaceGuid;
            }
            WlanFreeMemory(l as _);
            found.then_some(w)
        }
    }
    fn list(&self) -> std::result::Result<Vec<Wifi>, u32> {
        Ok(self.seen()?.into_iter().map(|s| s.0).collect())
    }
    /// The networks, and whether Windows would join each with WPA3. It would also where WPA2 is offered beside it.
    fn seen(&self) -> std::result::Result<Vec<(Wifi, bool)>, u32> {
        unsafe {
            let mut l = std::ptr::null_mut();
            let r = WlanGetAvailableNetworkList(self.handle, &self.interface, 0, None, &mut l);
            if r != 0 || l.is_null() {
                return Err(r);
            }
            let mut out: Vec<(Wifi, bool)> = vec![];
            for n in std::slice::from_raw_parts((*l).Network.as_ptr(), (*l).dwNumberOfItems as usize) {
                let s = &n.dot11Ssid;
                let ssid = String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned();
                if ssid.is_empty() {
                    continue;
                }
                let w = Wifi {
                    ssid,
                    signal: n.wlanSignalQuality,
                    secure: n.bSecurityEnabled.as_bool(),
                    known: n.dwFlags & 2 != 0,
                    connected: n.dwFlags & 1 != 0,
                    profile: crate::util::text(&n.strProfileName),
                };
                let sae = n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_WPA3_SAE;
                match out.iter_mut().find(|o| o.0.ssid == w.ssid) {
                    Some((o, all)) => {
                        *all &= sae;
                        o.signal = o.signal.max(w.signal);
                        o.known |= w.known;
                        // Two different ones can have the same name. Better to ask for a password in vain.
                        o.secure |= w.secure;
                        if o.profile.is_empty() {
                            o.profile = w.profile;
                        }
                        o.connected |= w.connected;
                    }
                    None => out.push((w, sae)),
                }
            }
            WlanFreeMemory(l as _);
            out.sort_by_key(|(w, _)| (!w.connected, !w.known, std::cmp::Reverse(w.signal)));
            Ok(out)
        }
    }
    /// Whether one of the stations with this name takes the older way, WPA2, as well.
    fn takes_wpa2(&self, ssid: &str) -> bool {
        let mut name = DOT11_SSID { uSSIDLength: ssid.len().min(32) as u32, ..Default::default() };
        for (to, from) in name.ucSSID.iter_mut().zip(ssid.bytes()) {
            *to = from;
        }
        unsafe {
            let mut l = std::ptr::null_mut();
            if WlanGetNetworkBssList(self.handle, &self.interface, Some(&name), dot11_BSS_type_infrastructure, true, None, &mut l) != 0 || l.is_null() {
                return false;
            }
            let first = (*l).wlanBssEntries.as_ptr();
            let found = (0..(*l).dwNumberOfItems as usize).any(|i| {
                let e = first.add(i);
                wpa2(std::slice::from_raw_parts((e as *const u8).add((*e).ulIeOffset as usize), (*e).ulIeSize as usize))
            });
            WlanFreeMemory(l as _);
            found
        }
    }
    /// `false` when there was nothing to try.
    fn connect(&self, ssid: &str, password: Option<&str>) -> bool {
        let list = self.seen().unwrap_or_default();
        // Gone since the list was shown.
        let Some((w, sae)) = list.iter().find(|w| w.0.ssid == ssid) else { return false };
        let save = |xml: String, replace: bool| unsafe {
            let mut why = 0;
            WlanSetProfile(self.handle, &self.interface, 0, &HSTRING::from(xml), None, replace, None, &mut why);
        };
        let name = match password {
            // Without one it would be joined as an open network, and anybody can put up one with the same name.
            Some("") => return false,
            Some(p) => {
                save(profile(ssid, p, *sae && !self.takes_wpa2(ssid)), true);
                ssid
            }
            None if w.known => &w.profile,
            None if !w.secure => {
                save(profile(ssid, "", false), false);
                ssid
            }
            None => return false,
        };
        let name = HSTRING::from(name);
        let c = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(name.as_ptr()), dot11BssType: dot11_BSS_type_any, ..Default::default() };
        unsafe { WlanConnect(self.handle, &self.interface, &c, None) };
        true
    }
    fn forget(&self, profile: &str) {
        unsafe {
            WlanDeleteProfile(self.handle, &self.interface, &HSTRING::from(profile), None);
        }
    }
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, None);
        }
    }
}
/// Whether a station that says this about itself lets somebody in with a WPA2 password. What it says is a row of pieces: kind,
/// length, content. The one of kind 48 names the ciphers and then the ways to log in, each as three bytes for who has defined
/// it and one for which.
fn wpa2(mut says: &[u8]) -> bool {
    while let [kind, len, rest @ ..] = says {
        let Some((piece, next)) = rest.split_at_checked(*len as usize) else { return false };
        says = next;
        let count = |at: usize| piece.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
        // Version and group cipher, the pairwise ciphers, the ways to log in.
        let Some(ways) = (*kind == 48).then(|| count(6)).flatten().map(|n| 8 + n * 4) else { continue };
        let all = piece.get(ways + 2..).unwrap_or_default().as_chunks::<4>().0;
        // With a password: as ever, while changing stations, and with a newer sum.
        if all.iter().take(count(ways).unwrap_or(0)).any(|w| matches!(w, [0, 0x0f, 0xac, 2 | 4 | 6])) {
            return true;
        }
    }
    false
}
/// `sae`: the network takes nothing but WPA3. A profile for that does not join one with WPA2.
fn profile(ssid: &str, password: &str, sae: bool) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let security = if password.is_empty() {
        "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string()
    } else {
        let how = if sae { "WPA3SAE" } else { "WPA2PSK" };
        // 64 hexadecimal digits are no password but the key itself. WPA3 knows nothing of the kind.
        let kind = if !sae && password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit()) { "networkKey" } else { "passPhrase" };
        format!("<authEncryption><authentication>{how}</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>{kind}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>", esc(password))
    };
    // Anybody can put up an open network with the same name, so those are never joined unasked.
    let mode = if password.is_empty() { "manual" } else { "auto" };
    let s = esc(ssid);
    format!("<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{s}</name><SSIDConfig><SSID><name>{s}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>")
}

fn paired() -> Vec<Bluetooth> {
    const CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
    const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    let ask = |selector: Result<HSTRING>| -> Result<Vec<Bluetooth>> {
        let props: windows_collections::IIterable<HSTRING> = vec![CONNECTED.clone()].into();
        let all = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector?, &props)?.join()?;
        Ok(all
            .into_iter()
            .filter_map(|d| {
                let on = d.Properties().ok()?.Lookup(CONNECTED).ok().and_then(|v| v.cast::<windows::Foundation::IReference<bool>>().ok()?.Value().ok()).unwrap_or(false);
                Some(Bluetooth { name: d.Name().ok()?.to_string(), connected: on, battery: None })
            })
            .collect())
    };
    let mut out = ask(BluetoothDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default();
    for d in ask(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default() {
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => o.connected |= d.connected,
            None => out.push(d),
        }
    }
    // Battery levels hang on a driver-level device with a similar name.
    if out.iter().any(|d| d.connected) {
        let levels = || -> Result<Vec<(String, u8)>> {
            let props: windows_collections::IIterable<HSTRING> = vec![BATTERY.clone()].into();
            let all = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(h!("System.Devices.DeviceInstanceId:~<\"BTH\""), &props, DeviceInformationKind::Device)?.join()?;
            Ok(all
                .into_iter()
                .filter_map(|d| {
                    let v = d.Properties().ok()?.Lookup(BATTERY).ok()?.cast::<windows::Foundation::IReference<u8>>().ok()?.Value().ok()?;
                    Some((d.Name().ok()?.to_string(), v))
                })
                .collect())
        };
        for (name, v) in levels().unwrap_or_default() {
            if let Some(d) = out.iter_mut().find(|d| d.connected && name.starts_with(&d.name)) {
                d.battery = Some(v.min(100));
            }
        }
    }
    out.retain(|d| !d.name.is_empty());
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

pub fn start(post: Post<Net>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("network", move || {
        let send = own.clone();
        let _ = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            let _ = send.send(Cmd::Refresh);
            Ok(())
        }));
        for kind in [RadioKind::WiFi, RadioKind::Bluetooth] {
            if let Some(r) = radio(kind) {
                let send = own.clone();
                let _ = r.StateChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
                    let _ = send.send(Cmd::Refresh);
                    Ok(())
                }));
                // Keep it: the event dies with the object.
                std::mem::forget(r);
            }
        }
        let mut net = Net::default();
        let mut joining = Joining::default();
        let mut last = None;
        let mut cmd = Cmd::Refresh;
        loop {
            let scan = matches!(cmd, Cmd::Scan);
            match cmd {
                Cmd::WifiPower(on) => {
                    joining.stop();
                    power(RadioKind::WiFi, on)
                }
                Cmd::BluetoothPower(on) => power(RadioKind::Bluetooth, on),
                Cmd::Connect(ssid, pw) => {
                    net.failed = None;
                    if Wlan::open().is_some_and(|w| w.connect(&ssid, pw.as_deref())) {
                        if let Some(turn) = joining.begin(&ssid, pw.is_some()) {
                            later(&own, 1500, Cmd::Check(turn, 10));
                        }
                    }
                    later(&own, 2500, Cmd::Scan);
                }
                Cmd::Check(turn, left) => {
                    if let (Some(ssid), Some(w)) = (joining.wanted(turn).map(str::to_string), Wlan::open()) {
                        let on = w.list().is_ok_and(|l| l.iter().any(|w| w.ssid == ssid && w.connected));
                        if on {
                            joining.proven(&ssid);
                            later(&own, 0, Cmd::Scan);
                        } else if left > 0 {
                            later(&own, 1500, Cmd::Check(turn, left - 1));
                        } else {
                            joining.give_up();
                            w.forget(&ssid);
                            net.failed = Some(ssid);
                            later(&own, 0, Cmd::Scan);
                        }
                    }
                }
                Cmd::Disconnect => {
                    joining.stop();
                    if let Some(w) = Wlan::open() {
                        unsafe { WlanDisconnect(w.handle, &w.interface, None) };
                    }
                }
                _ => {}
            }
            status(&mut net);
            let on = |k| radio(k).map(|r| r.State().is_ok_and(|s| s == RadioState::On));
            (net.wifi, net.bluetooth) = (on(RadioKind::WiFi), on(RadioKind::Bluetooth));
            if scan {
                if let Some(w) = Wlan::open() {
                    unsafe { WlanScan(w.handle, &w.interface, None, None, None) };
                    match w.list() {
                        Ok(l) => {
                            l.iter().filter(|w| w.connected).for_each(|w| joining.proven(&w.ssid));
                            (net.networks, net.blocked) = (l, false)
                        }
                        Err(e) => net.blocked = e == ERROR_ACCESS_DENIED.0,
                    }
                }
                net.devices = if net.bluetooth == Some(true) { paired() } else { vec![] };
            }
            if last.as_ref() != Some(&net) {
                last = Some(net.clone());
                post(net.clone());
            }
            cmd = match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            };
        }
    });
    tx
}
fn later(tx: &Sender<Cmd>, ms: u64, c: Cmd) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = tx.send(c);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_cannot_break_the_profile() {
        let p = super::profile("a<b>&\"c", "p&<w", false);
        assert!(p.contains("<name>a&lt;b&gt;&amp;&quot;c</name>") && p.contains("<keyMaterial>p&amp;&lt;w</keyMaterial>"));
        let open = super::profile("open", "", false);
        assert!(!open.contains("sharedKey") && open.contains(">manual<") && p.contains(">auto<"));
    }
    #[test]
    fn choosing_another_network_keeps_a_password_that_may_be_right() {
        let mut j = super::Joining::default();
        let a = j.begin("A", true).unwrap();
        assert_eq!(j.wanted(a), Some("A"));
        // B is known, so there is nothing to find out, and nobody looks for A any more.
        assert_eq!((j.begin("B", false), j.wanted(a)), (None, None));
        // Back to A, which is known now: whether the password was right is still open.
        let again = j.begin("A", false).unwrap();
        assert_eq!((j.wanted(a), j.wanted(again)), (None, Some("A")));
        // It was wrong, so it goes, and the next one is asked for.
        j.give_up();
        assert_eq!(j.wanted(again), None);
        assert_eq!(j.begin("A", false), None);
        // A second password for the same network: the first look must not judge it.
        let (first, second) = (j.begin("A", true).unwrap(), j.begin("A", true).unwrap());
        assert_eq!((j.wanted(first), j.wanted(second)), (None, Some("A")));
        // It works, and from then on it is never taken away.
        j.proven("A");
        assert_eq!(j.begin("A", false), None);
        // Leaving, or switching the radio off, is no failure either.
        let c = j.begin("C", true).unwrap();
        j.stop();
        assert_eq!(j.wanted(c), None);
    }
    #[test]
    fn a_network_with_only_wpa3_gets_its_own_profile() {
        let new = super::profile("home", "password", true);
        assert!(new.contains("<authentication>WPA3SAE</authentication><encryption>AES</encryption>") && new.contains("<keyMaterial>password</keyMaterial>"));
        assert_eq!(new.replace("WPA3SAE", "WPA2PSK"), super::profile("home", "password", false), "nothing else is different");
        assert!(super::profile("open", "", true).contains(">open<"));
    }
    #[test]
    fn a_key_in_hexadecimal_is_no_password() {
        let kind = |p: &str, sae| super::profile("home", p, sae).contains("<keyType>networkKey</keyType>");
        let key = "0123456789abcdefABCDEF0123456789".repeat(2);
        assert!(kind(&key, false) && !kind(&key, true));
        assert!(!kind(&key[1..], false) && !kind(&key.replace('a', "g"), false) && !kind("password", false));
    }
    /// A name, and then the ciphers and ways to log in of a station.
    fn says(ciphers: &[u8], ways: &[u8]) -> Vec<u8> {
        let suites = |v: &[u8]| [&(v.len() as u16).to_le_bytes()[..], &v.iter().flat_map(|n| [0, 0x0f, 0xac, *n]).collect::<Vec<_>>()].concat();
        let piece = [&[1, 0, 0, 0x0f, 0xac, 4][..], &suites(ciphers), &suites(ways), &[0xc0, 0]].concat();
        [&[0, 4, b'h', b'o', b'm', b'e', 48, piece.len() as u8][..], &piece, &[221, 3, 1, 2, 3]].concat()
    }
    #[test]
    fn stations_say_how_to_log_in() {
        for (ways, old) in [(&[2u8][..], true), (&[8], false), (&[2, 8], true), (&[8, 6], true), (&[8, 9, 24], false), (&[1], false), (&[], false)] {
            assert_eq!(super::wpa2(&says(&[4], ways)), old, "{ways:?}");
            assert_eq!(super::wpa2(&says(&[2, 4], ways)), old, "{ways:?} after two ciphers");
        }
        // Cut off anywhere, or nonsense.
        let all = says(&[4], &[8, 2]);
        for n in 0..all.len() {
            super::wpa2(&all[..n]);
        }
        assert!(!super::wpa2(&[48, 0]) && !super::wpa2(&[48, 8, 1, 0, 0, 0x0f, 0xac, 4, 255, 255]) && !super::wpa2(&[48]));
    }
}
