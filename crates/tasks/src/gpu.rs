//! Graphics cards. The kernel counts for every engine of a card how long it has worked, for all and for each
//! process. Reading these counts is cheap; the performance counters of Windows made from them have hundreds of entries.
use crate::perf::History;
use crate::procs::Proc;
use smooth_platform::util;
use std::collections::HashMap;
use std::time::Instant;
use windows::core::Interface;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::*;

/// The engines with a graph of their own, as Task Manager has them.
pub const ENGINES: [(DXGK_ENGINE_TYPE, &str); 4] =
    [(DXGK_ENGINE_TYPE_3D, "3D"), (DXGK_ENGINE_TYPE_COPY, "Copy"), (DXGK_ENGINE_TYPE_VIDEO_DECODE, "Video Decode"), (DXGK_ENGINE_TYPE_VIDEO_ENCODE, "Video Encode")];
/// Processes that never used a card are asked again only that often, in seconds.
const AGAIN: u32 = 10;

struct Node {
    kind: DXGK_ENGINE_TYPE,
    /// How long it has worked, in units of 100 ns.
    was: i64,
    /// It did something since the processes were looked at.
    busy: bool,
}
pub struct Card {
    luid: LUID,
    handle: u32,
    pub name: String,
    pub driver: String,
    pub dedicated: (u64, u64),
    pub shared: (u64, u64),
    /// The busiest engine stands for the card.
    pub load: History,
    pub memory: History,
    pub engines: [History; ENGINES.len()],
    nodes: Vec<Node>,
    segments: u32,
}
struct User {
    born: i64,
    process: Option<HANDLE>,
    was: Vec<i64>,
}
impl Drop for User {
    fn drop(&mut self) {
        if let Some(p) = self.process {
            unsafe {
                let _ = CloseHandle(p);
            }
        }
    }
}
#[derive(Default)]
pub struct Gpu {
    pub cards: Vec<Card>,
    users: HashMap<u32, User>,
    at: Option<Instant>,
    /// When the processes were looked at.
    looked: Option<Instant>,
    turn: u32,
}

fn ask(what: D3DKMT_QUERYSTATISTICS_TYPE, luid: LUID, process: HANDLE, index: u32) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    // All of it is numbers, for which zero is a value.
    let mut q: D3DKMT_QUERYSTATISTICS = unsafe { std::mem::zeroed() };
    (q.Type, q.AdapterLuid, q.hProcess) = (what, luid, process);
    // Nodes and segments are both named by one number in the same place.
    q.Anonymous.QueryNode = D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: index };
    unsafe { D3DKMTQueryStatistics(&raw mut q) }.is_ok().then_some(q.QueryResult)
}
fn node_time(luid: LUID, i: u32) -> Option<i64> {
    ask(D3DKMT_QUERYSTATISTICS_NODE, luid, HANDLE::default(), i).map(|r| unsafe { r.NodeInformation.GlobalInformation.RunningTime })
}
fn process_time(luid: LUID, process: HANDLE, i: u32) -> Option<i64> {
    ask(D3DKMT_QUERYSTATISTICS_PROCESS_NODE, luid, process, i).map(|r| unsafe { r.ProcessNodeInformation.RunningTime })
}
fn info<T>(card: u32, what: KMTQUERYADAPTERINFOTYPE, data: &mut T) -> bool {
    let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: card, Type: what, pPrivateDriverData: data as *mut T as _, PrivateDriverDataSize: size_of::<T>() as u32 };
    unsafe { D3DKMTQueryAdapterInfo(&mut q) }.is_ok()
}

impl Card {
    fn new(a: &IDXGIAdapter1) -> Option<Card> {
        let d = unsafe { a.GetDesc1() }.ok()?;
        if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            return None;
        }
        let luid = d.AdapterLuid;
        let all = unsafe { ask(D3DKMT_QUERYSTATISTICS_ADAPTER, luid, HANDLE::default(), 0)?.AdapterInformation };
        let mut o = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
        let _ = unsafe { D3DKMTOpenAdapterFromLuid(&mut o) };
        let kind = |i: u32| {
            let mut m: D3DKMT_NODEMETADATA = unsafe { std::mem::zeroed() };
            m.NodeOrdinalAndAdapterIndex = i;
            info(o.hAdapter, KMTQAITYPE_NODEMETADATA, &mut m);
            // The structure is packed.
            let data = m.NodeData;
            data.EngineType
        };
        let version = unsafe { a.CheckInterfaceSupport(&IDXGIDevice::IID) }.unwrap_or(0);
        let part = |n: i32| version >> n & 0xffff;
        Some(Card {
            luid,
            handle: o.hAdapter,
            name: util::text(&d.Description).trim().into(),
            driver: format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0)),
            dedicated: (0, d.DedicatedVideoMemory as u64),
            shared: (0, d.SharedSystemMemory as u64),
            load: History::default(),
            memory: History::default(),
            engines: Default::default(),
            nodes: (0..all.NodeCount.min(256)).map(|i| Node { kind: kind(i), was: node_time(luid, i).unwrap_or(0), busy: false }).collect(),
            segments: all.NbSegments.min(256),
        })
    }
    fn sample(&mut self, ticks: f64) {
        let (mut load, mut engines) = (0f32, [0f32; ENGINES.len()]);
        for (i, n) in self.nodes.iter_mut().enumerate() {
            let Some(now) = node_time(self.luid, i as u32) else { continue };
            let worked = now.wrapping_sub(std::mem::replace(&mut n.was, now)).max(0);
            n.busy |= worked > 0;
            let share = (worked as f64 / ticks).min(1.0) as f32;
            load = load.max(share);
            if let Some(e) = ENGINES.iter().position(|e| e.0 == n.kind) {
                engines[e] = engines[e].max(share);
            }
        }
        self.load.push(load);
        self.engines.iter_mut().zip(engines).for_each(|(h, v)| h.push(v));
        (self.dedicated.0, self.shared.0) = (0, 0);
        for i in 0..self.segments {
            let Some(s) = ask(D3DKMT_QUERYSTATISTICS_SEGMENT, self.luid, HANDLE::default(), i).map(|r| unsafe { r.SegmentInformation }) else { continue };
            // An aperture is a window to the memory of the computer.
            *(if s.Aperture != 0 { &mut self.shared.0 } else { &mut self.dedicated.0 }) += s.BytesResident;
        }
        // Built-in ones have next to no memory of their own.
        let (used, total) = self.main_memory();
        self.memory.push((used as f64 / total.max(1) as f64) as f32);
    }
    /// What it works in: used, there at all.
    pub fn main_memory(&self) -> (u64, u64) {
        if self.dedicated.1 >= 512 << 20 {
            self.dedicated
        } else {
            self.shared
        }
    }
    /// In degrees. Asks the driver, so only for the page that shows it.
    pub fn heat(&self) -> Option<f32> {
        let mut d: D3DKMT_ADAPTER_PERFDATA = unsafe { std::mem::zeroed() };
        let ok = info(self.handle, KMTQAITYPE_ADAPTERPERFDATA, &mut d);
        let tenths = d.Temperature;
        (ok && tenths > 0 && tenths < 2000).then_some(tenths as f32 / 10.0)
    }
}
impl Drop for Card {
    fn drop(&mut self) {
        let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.handle }) };
    }
}

impl Gpu {
    pub fn new() -> Gpu {
        let mut cards: Vec<Card> = vec![];
        unsafe {
            if let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() {
                for i in 0.. {
                    let Ok(a) = f.EnumAdapters1(i) else { break };
                    cards.extend(Card::new(&a).filter(|c| !cards.iter().any(|d| d.luid == c.luid)));
                }
            }
        }
        Gpu { cards, at: Some(Instant::now()), ..Default::default() }
    }
    pub fn load(&self) -> f32 {
        self.cards.iter().map(|c| c.load.last()).fold(0.0, f32::max)
    }
    pub fn sample(&mut self) {
        let now = Instant::now();
        let ticks = self.at.replace(now).map_or(0.0, |t| (now - t).as_secs_f64()) * 1e7;
        if ticks > 1e5 {
            self.cards.iter_mut().for_each(|c| c.sample(ticks));
        }
    }
    /// Notes in every process how busy it keeps its busiest engine. Comes after `sample`.
    pub fn share(&mut self, all: &mut HashMap<u32, Proc>) {
        let now = Instant::now();
        let ticks = self.looked.replace(now).map_or(0.0, |t| (now - t).as_secs_f64()) * 1e7;
        self.turn = self.turn.wrapping_add(1);
        self.users.retain(|pid, u| all.get(pid).is_some_and(|p| p.born == u.born));
        let again = self.turn.is_multiple_of(AGAIN);
        for (&pid, p) in all.iter_mut() {
            p.usage.gpu = 0.0;
            let known = self.users.get_mut(&pid);
            if known.as_ref().is_some_and(|u| u.process.is_none()) && !again {
                continue;
            }
            if let Some((h, u)) = known.and_then(|u| Some((u.process?, u))) {
                let nodes = self.cards.iter().flat_map(|c| c.nodes.iter().enumerate().map(|(i, n)| (c.luid, i as u32, n.busy)));
                let mut most = 0;
                for ((luid, i, busy), was) in nodes.zip(&mut u.was) {
                    // An engine at rest did nothing for this process either.
                    if busy {
                        if let Some(t) = process_time(luid, h, i) {
                            most = most.max(t.wrapping_sub(std::mem::replace(was, t)));
                        }
                    }
                }
                if ticks > 1e5 {
                    p.usage.gpu = (most as f64 / ticks).clamp(0.0, 1.0) as f32;
                }
                continue;
            }
            // Seen for the first time, or without any use of a card so far.
            let mut u = User { born: p.born, process: unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) }.ok(), was: vec![] };
            if let Some(h) = u.process {
                u.was = self.cards.iter().flat_map(|c| (0..c.nodes.len() as u32).map(move |i| process_time(c.luid, h, i).unwrap_or(0))).collect();
                if u.was.iter().all(|t| *t == 0) {
                    let _ = unsafe { CloseHandle(h) };
                    u.process = None;
                }
            }
            self.users.insert(pid, u);
        }
        self.cards.iter_mut().flat_map(|c| &mut c.nodes).for_each(|n| n.busy = false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_can_be_measured() {
        let mut g = Gpu::new();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let t = Instant::now();
        g.sample();
        println!("{:?}", t.elapsed());
        for c in &g.cards {
            println!("{} {} load {} memory {:?} {:?} heat {:?} engines {:?}", c.name, c.driver, c.load.last(), c.dedicated, c.shared, c.heat(), c.nodes.iter().map(|n| n.kind.0).collect::<Vec<_>>());
            assert!((0.0..=1.0).contains(&c.load.last()) && c.dedicated.0 <= c.dedicated.1.max(1 << 30) && !c.nodes.is_empty());
        }
    }
    #[test]
    fn work_is_remembered_until_the_processes_are_looked_at() {
        let mut g = Gpu::new();
        g.cards.iter_mut().flat_map(|c| &mut c.nodes).for_each(|n| n.busy = true);
        // Some engine rests here.
        (0..2).for_each(|_| g.cards.iter_mut().for_each(|c| c.sample(1e7)));
        assert!(g.cards.iter().flat_map(|c| &c.nodes).all(|n| n.busy));
        g.share(&mut HashMap::new());
        assert!(!g.cards.iter().flat_map(|c| &c.nodes).any(|n| n.busy));
    }
}
