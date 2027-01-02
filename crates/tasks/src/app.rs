//! The window: when to measure, when to paint, and what happens when somebody touches it.
use crate::gpu::Gpu;
use crate::history::{self, Past};
use crate::model::{self, Column};
use crate::net::Net;
use crate::pages::{Person, Start, Story, Used};
use crate::perf::Perf;
use crate::procs::{self, Procs};
use crate::programs::{Found, Programs};
use crate::services::{self, Do};
use crate::view::{self, Act, Menu, Pick, Row, Spot, State, Tab, ROW, TABS, TOP};
use crate::{admin, instead, launch, sessions, startup, NAME};
use smooth_compose::{Backdrop, Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_core::color::{rgb, Palette};
use smooth_core::config::{Config, Theme};
use smooth_core::rect;
use smooth_platform::clipboard::{self, Clip};
use smooth_platform::image::Pixels;
use smooth_platform::util::{self, hwnd, id};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const CLASS: PCWSTR = w!("SmoothTaskManagerWindow");
/// The blue of Smooth. The task manager always has it, whatever colour was chosen for the bar.
const BLUE: u32 = 0x7aa2f7;
/// "Come to the front", from another copy.
const SHOW: u32 = WM_APP + 1;
const TICK: usize = 1;
const SECOND: u32 = 1000;
const NOTE: Duration = Duration::from_secs(5);
const ICON: f32 = 18.0;

pub enum Msg {
    Programs(Vec<Found>),
    /// What programs have used, or why that is not known.
    Past(std::result::Result<Vec<Past>, String>),
    /// A service is no longer on its way, and what there is to say about that.
    Service(Option<String>),
    /// This is an old copy, and a newer one is installed.
    Old,
}
/// How other threads reach the window.
#[derive(Clone)]
pub struct Link {
    tx: Sender<Msg>,
    win: isize,
}
impl Link {
    pub fn new(tx: Sender<Msg>, win: isize) -> Link {
        Link { tx, win }
    }
    pub fn send(&self, m: Msg) {
        if self.tx.send(m).is_ok() && self.win != 0 {
            unsafe {
                let _ = PostMessageW(Some(hwnd(self.win)), WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
}

enum Ev {
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Double(i32, i32),
    Menu(i32, i32),
    Wheel(i32),
    Key(u16),
    Char(char),
    Size,
    Dpi(RECT),
    Tick,
    Posted,
    Look,
    Close,
}
thread_local! {
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}
fn push(e: Ev) {
    QUEUE.with_borrow_mut(|q| {
        if matches!((&e, q.back()), (Ev::Move(..), Some(Ev::Move(..))) | (Ev::Tick, Some(Ev::Tick)) | (Ev::Size, Some(Ev::Size))) {
            q.pop_back();
        }
        q.push_back(e);
    });
}
/// Deal with what has happened. While that goes on Windows may send more; it waits in the queue.
fn pump() {
    APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return };
        let Some(app) = a.as_mut() else { return };
        while let Some(e) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            app.event(e);
        }
        app.flush();
    });
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let (x, y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32);
        match m {
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                push(Ev::Move(x, y));
            }
            // WM_MOUSELEAVE
            0x02A3 => push(Ev::Leave),
            WM_LBUTTONDOWN => push(Ev::Down(x, y)),
            WM_LBUTTONDBLCLK => push(Ev::Double(x, y)),
            WM_RBUTTONUP => push(Ev::Menu(x, y)),
            WM_MOUSEWHEEL => push(Ev::Wheel((w.0 >> 16) as i16 as i32)),
            WM_KEYDOWN => push(Ev::Key(w.0 as u16)),
            WM_CHAR => {
                if let Some(c) = char::from_u32(w.0 as u32).filter(|c| !c.is_control()) {
                    push(Ev::Char(c));
                }
            }
            WM_SIZE => push(Ev::Size),
            WM_DPICHANGED => push(Ev::Dpi(*(l.0 as *const RECT))),
            WM_TIMER => push(Ev::Tick),
            WM_APP => push(Ev::Posted),
            SHOW => {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            WM_SETTINGCHANGE => push(Ev::Look),
            WM_ERASEBKGND => return LRESULT(1),
            // The whole window is ours, but Windows goes on treating it as one with a frame:
            // shadow, round corners, and arranging it at the edges of the screen.
            WM_NCCALCSIZE if w.0 != 0 => {
                if IsZoomed(h).as_bool() {
                    let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                    let dpi = GetDpiForWindow(h);
                    let f = |i| GetSystemMetricsForDpi(i, dpi);
                    let pad = f(SM_CXPADDEDBORDER);
                    let (x, y) = (f(SM_CXSIZEFRAME) + pad, f(SM_CYSIZEFRAME) + pad);
                    let r = &mut p.rgrc[0];
                    (r.left, r.top, r.right, r.bottom) = (r.left + x, r.top + y, r.right - x, r.bottom - y);
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                let hit = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.touch(p.x, p.y))));
                return LRESULT(hit.unwrap_or(HTCLIENT) as isize);
            }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(h).max(96) as f32 / 96.0;
                let i = &mut *(l.0 as *mut MINMAXINFO);
                i.ptMinTrackSize = POINT { x: (860.0 * k) as i32, y: (460.0 * k) as i32 };
            }
            WM_CLOSE => push(Ev::Close),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
        pump();
        LRESULT(0)
    }
}

/// Our window and its process, unless it is the one of `leaving`, which is about to close. For that one we wait.
fn there<W>(leaving: Option<u32>, mut find: impl FnMut() -> Option<(W, u32)>) -> Option<(W, u32)> {
    // A little more than 5 seconds; after that it will not close any more, or cannot.
    for _ in 0..100 {
        let found = find()?;
        if Some(found.1) != leaving {
            return Some(found);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}
/// Is there a window already? Then it comes to the front.
pub fn call(leaving: Option<u32>) -> bool {
    unsafe {
        let find = || {
            let (h, mut pid) = (FindWindowW(CLASS, None).ok()?, 0);
            GetWindowThreadProcessId(h, Some(&mut pid));
            Some((h, pid))
        };
        let Some((h, pid)) = there(leaving, find) else { return false };
        let _ = AllowSetForegroundWindow(pid);
        PostMessageW(Some(h), SHOW, WPARAM(0), LPARAM(0)).is_ok()
    }
}
fn queue() -> Result<windows::System::DispatcherQueueController> {
    unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }) }
}

pub fn run() -> Result<()> {
    unsafe {
        let _queue = queue()?;
        let hi = GetModuleHandleW(None)?;
        // Inside of Smooth the third one is ours; alone there is only one.
        let icon = |n: usize| LoadImageW(Some(hi.into()), PCWSTR(n as _), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED).map(|h| HICON(h.0));
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: hi.into(),
            lpszClassName: CLASS,
            hIcon: icon(3).or_else(|_| icon(1)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        let app = App::new()?;
        let win = hwnd(app.win);
        APP.set(Some(app));
        let _ = ShowWindow(win, SW_SHOW);
        let _ = SetForegroundWindow(win);
        push(Ev::Tick);
        pump();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        APP.set(None);
        Ok(())
    }
}
/// One page as a picture. It measures for a moment first, as speeds need two looks.
pub fn render(page: &str, file: &str) -> Result<()> {
    let _queue = queue()?;
    let gfx = Gfx::new()?;
    let (tx, rx) = channel();
    let (scale, size) = (1.5, (1040.0, 700.0));
    let mut s = state(Link::new(tx, 0), scale, look(&gfx).0);
    s.size = size;
    let (tab, graph) = match page {
        "startup" => (Tab::Startup, 0),
        "services" => (Tab::Services, 0),
        "processes" | "menu" | "priority" | "start" | "old" => (Tab::Processes, 0),
        "history" => (Tab::Past, 0),
        "users" => (Tab::Users, 0),
        "details" => (Tab::Details, 0),
        // `graph2` is the third one.
        p => (Tab::Performance, p.trim_start_matches("graph").parse().unwrap_or(0)),
    };
    s.tab = tab;
    let mut net = None;
    open(&mut s);
    let looks = match s.tab {
        Tab::Performance => 12,
        // Until it has been read.
        Tab::Past => 20,
        _ => 3,
    };
    for i in 0..looks {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(if looks == 12 { 400 } else { 1000 }));
        }
        measure(&mut s, &mut net);
        if i == 0 {
            // Only now it is known which there are.
            s.graph = graph.min(s.graphs() - 1);
        }
        for m in rx.try_iter() {
            match m {
                Msg::Programs(p) => s.programs.found(p),
                Msg::Past(p) => told(&mut s, p),
                Msg::Service(_) | Msg::Old => {}
            }
        }
        if s.tab == Tab::Past && matches!(s.story, Story::Unasked | Story::Failed(_)) {
            break;
        }
    }
    s.fit_sort();
    if s.tab == Tab::Users {
        s.unfolded.extend(s.people.iter().map(|p| State::fold_of(p.session)));
    }
    s.old = page == "old";
    if page == "start" {
        s.start = Some(Start { text: "notepad".into(), admin: true });
    }
    if s.tab == Tab::Processes {
        s.sort = (Column::Cpu, true);
        s.arrange();
        s.pick = s.rows.get(3).and_then(|r| s.pick_of(*r));
        if page == "menu" {
            s.unfolded.extend(s.groups.iter().filter(|g| g.pids.len() > 1).take(1).map(|g| g.program));
            s.menu = Some(Menu { at: (420.0, 260.0), now: None, entries: s.entries() });
        }
        if page == "priority" {
            s.menu = Some(priorities(&s, (420.0, 260.0)));
        }
    }
    s.arrange();
    let (w, h) = ((size.0 * scale) as u32, (size.1 * scale) as u32);
    let bgra = gfx.offscreen(w, h, scale, |p| {
        p.fill(p.area(), 0.0, s.pal.solid);
        view::paint(p, &s);
    })?;
    smooth_platform::image::save_png(std::path::Path::new(file), &Pixels { w, h, bgra })
}

/// The colours, and whether glass may be seen through. Dark or light as chosen in Smooth, or as in
/// Windows where it is not used.
fn look(gfx: &Gfx) -> (Palette, bool) {
    let cfg = std::fs::read_to_string(util::data_dir().join("config.toml")).map(|t| Config::parse(t.trim_start_matches('\u{feff}'))).unwrap_or_default();
    let sys = util::system_look();
    let dark = match cfg.look.theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::Auto => sys.dark,
        Theme::Clock => cfg.look.night(smooth_core::date::minutes(util::local_now())),
    };
    gfx.shared.set_family(&cfg.look.font);
    (Palette::new(dark, rgb(BLUE), cfg.look.tint.max(0.72)), sys.transparency)
}
fn state(link: Link, scale: f32, pal: Palette) -> State {
    let admin = admin::is();
    if admin {
        admin::debug();
    }
    State {
        admin,
        old: false,
        tab: Tab::Processes,
        programs: Programs::new(link.clone(), (ICON * scale).ceil() as i32),
        procs: Procs::new(admin),
        perf: Perf::new(),
        gpu: Gpu::new(),
        heat: None,
        apps: HashSet::new(),
        groups: vec![],
        unfolded: HashSet::new(),
        items: vec![],
        services: vec![],
        hosts: HashMap::new(),
        people: vec![],
        story: Story::Unasked,
        start: None,
        link,
        rows: vec![],
        sort: (Column::Name, false),
        filter: String::new(),
        pick: None,
        menu: None,
        graph: 0,
        scroll: 0.0,
        said: None,
        busy: false,
        zoomed: false,
        size: (0.0, 0.0),
        pal,
        hover: None,
    }
}
/// The history has been read.
fn told(s: &mut State, r: std::result::Result<Vec<Past>, String>) {
    s.story = match r {
        Ok(v) => Story::There(v.into_iter().map(|p| Used { program: s.programs.of(Some(p.path), &p.name), cpu: p.cpu, sent: p.sent, received: p.received }).collect()),
        Err(e) => Story::Failed(e),
    };
}
/// The menu with all priorities, and the one that is set, when only one is.
fn priorities(s: &State, at: (f32, f32)) -> Menu {
    let mut set = s.picked().into_iter().map(|p| s.procs.all[&p].priority);
    let first = set.next();
    let one = first.filter(|f| set.all(|p| p == *f));
    let now = procs::PRIORITIES.iter().position(|p| Some(p.2) == one).map(Act::Priority);
    Menu { at, now, entries: procs::PRIORITIES.iter().enumerate().map(|(i, p)| (p.0, Act::Priority(i))).collect() }
}
/// Another page is on screen: what only that one needs.
fn open(s: &mut State) {
    s.fit_sort();
    if s.tab == Tab::Past && s.admin && matches!(s.story, Story::Unasked | Story::Failed(_)) {
        s.story = Story::Loading;
        let (link, mhz) = (s.link.clone(), s.perf.mhz);
        util::thread("history", move || link.send(Msg::Past(history::load(mhz).map_err(|e| e.message()))));
    }
    if s.tab == Tab::Startup {
        s.items = startup::list();
        for i in &mut s.items {
            i.program = (!i.path.is_empty()).then(|| s.programs.of(Some(i.path.clone()), &i.name));
        }
    }
    if matches!(s.tab, Tab::Services | Tab::Processes | Tab::Users) {
        list_services(s);
    }
    s.arrange();
}
/// True when something has changed.
fn list_services(s: &mut State) -> bool {
    let new = services::list();
    if new == s.services {
        return false;
    }
    // Places may have shifted; what is chosen moves along.
    if let Some(Pick::Service(i)) = s.pick {
        let name = s.services.get(i).map(|x| &x.name);
        s.pick = new.iter().position(|x| Some(&x.name) == name).map(Pick::Service);
    }
    s.hosts.clear();
    for x in new.iter().filter(|x| x.pid != 0) {
        let t = s.hosts.entry(x.pid).or_default();
        if !t.is_empty() {
            t.push_str(", ");
        }
        t.push_str(&x.title);
    }
    s.services = new;
    true
}
/// Once a second, while the window can be seen. Only what the page shows is measured; the few numbers for the
/// whole computer always, so that the graphs have no gaps. True when the page has to be painted again.
fn measure(s: &mut State, net: &mut Option<Net>) -> bool {
    let shown = s.devices().get(s.graph).copied();
    s.perf.sample();
    s.gpu.sample();
    if let Some(d) = shown {
        // One that is gone leaves the first graph.
        s.graph = s.devices().iter().position(|e| *e == d).unwrap_or(0);
    }
    let born = |s: &State| if let Some(Pick::Process(p)) = s.pick { s.procs.all.get(&p).map(|p| p.born) } else { None };
    let was = born(s);
    if !matches!(s.tab, Tab::Processes | Tab::Users) {
        *net = None;
    }
    match s.tab {
        Tab::Processes | Tab::Users => {
            if s.admin && net.is_none() {
                *net = Net::start().ok();
            }
            let bytes = net.as_ref().map(Net::take).unwrap_or_default();
            s.procs.sample(&mut s.programs, &bytes);
            // The number has a new owner, whom nobody has chosen.
            if born(s) != was {
                (s.pick, s.menu) = (None, None);
            }
            s.hosts.retain(|p, _| s.procs.all.contains_key(p));
            s.gpu.share(&mut s.procs.all);
            if s.tab == Tab::Users {
                s.people = sessions::list().into_iter().map(|p| Person { session: p.id, name: p.name, active: p.active, sum: Default::default(), pids: vec![] }).collect();
            } else {
                s.apps = procs::with_windows();
            }
            s.arrange();
            true
        }
        Tab::Performance => {
            s.graph = s.graph.min(s.graphs() - 1);
            s.heat = s.card_shown().and_then(|c| c.heat());
            true
        }
        Tab::Details => {
            s.procs.sample(&mut s.programs, &HashMap::new());
            if born(s) != was {
                (s.pick, s.menu) = (None, None);
            }
            s.procs.name_users();
            s.arrange();
            true
        }
        Tab::Startup | Tab::Past => false,
        Tab::Services => {
            let new = list_services(s);
            if new {
                s.arrange();
            }
            new
        }
    }
}

/// The row that is `by` rows away from the one that is chosen, or from outside of the list. Instead of a heading
/// the next one in that direction, or the other way where there is none.
fn target(rows: &[Row], from: Option<usize>, by: isize) -> Option<usize> {
    let n = rows.len();
    let from = from.map_or(if by > 0 { -1 } else { n as isize }, |i| i as isize);
    let to = (from + by).clamp(0, (n as isize - 1).max(0)) as usize;
    let ok = |i: &usize| !matches!(rows[*i], Row::Part(..));
    let (up, down) = ((0..n.min(to + 1)).rev().find(ok), (to..n).find(ok));
    if by > 0 {
        down.or(up)
    } else {
        up.or(down)
    }
}

struct App {
    win: isize,
    _target: DesktopWindowTarget,
    base: Glass,
    page: Layer,
    gfx: Rc<Gfx>,
    scale: f32,
    link: Link,
    rx: Receiver<Msg>,
    s: State,
    net: Option<Net>,
    spots: Vec<Spot>,
    dirty: bool,
    /// Measuring goes on; not while the window is minimized.
    awake: bool,
    wheel: f32,
}
impl App {
    fn new() -> Result<App> {
        unsafe {
            let hi = GetModuleHandleW(None)?;
            let win = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
                CLASS,
                &HSTRING::from(NAME),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1000,
                680,
                None,
                None,
                Some(hi.into()),
                None,
            )?;
            // Programs without administrator rights may ask this one thing.
            let _ = ChangeWindowMessageFilterEx(win, SHOW, MSGFLT_ALLOW, None);
            let scale = GetDpiForWindow(win).max(96) as f32 / 96.0;
            SetWindowPos(win, None, 0, 0, (1040.0 * scale) as i32, (700.0 * scale) as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE)?;
            let _ = DwmSetWindowAttribute(win, DWMWA_USE_HOSTBACKDROPBRUSH, &BOOL(1) as *const _ as _, 4);
            let _ = DwmSetWindowAttribute(win, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
            let _ = DwmExtendFrameIntoClientArea(win, &MARGINS { cyBottomHeight: 1, ..Default::default() });

            let gfx = Gfx::new()?;
            let c = &gfx.compositor;
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(win, false)?;
            let root = c.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let base = Glass::new(&gfx, (1.0, 1.0))?;
            let page = gfx.layer()?;
            root.Children()?.InsertAtTop(&base.root)?;
            root.Children()?.InsertAtTop(&page.visual)?;
            let (tx, rx) = channel();
            let link = Link::new(tx, id(win));
            let s = state(link.clone(), scale, look(&gfx).0);
            let mut a = App { win: id(win), _target: target, base, page, gfx, scale, link, rx, s, net: None, spots: vec![], dirty: true, awake: false, wheel: 0.0 };
            a.restyle();
            open(&mut a.s);
            let link = a.link.clone();
            util::thread("old", move || {
                if instead::old() {
                    link.send(Msg::Old);
                }
            });
            a.resize();
            Ok(a)
        }
    }
    fn restyle(&mut self) {
        let (pal, clear) = look(&self.gfx);
        self.s.pal = pal;
        if let Ok(g) = GlassStyle::new(&self.gfx, if clear { Backdrop::Live } else { Backdrop::Solid }, self.scale, 0.0) {
            let _ = self.base.style(&g, &pal);
        }
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd(self.win), DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL(pal.dark as i32) as *const _ as _, 4);
        }
        self.dirty = true;
    }
    fn resize(&mut self) {
        unsafe {
            let win = hwnd(self.win);
            let small = IsIconic(win).as_bool();
            self.rest(small);
            if small {
                return;
            }
            let mut r = RECT::default();
            let _ = GetClientRect(win, &mut r);
            let (w, h) = (r.right.max(1) as f32, r.bottom.max(1) as f32);
            self.s.size = (w / self.scale, h / self.scale);
            self.s.zoomed = IsZoomed(win).as_bool();
            self.s.menu = None;
            let _ = self.base.resize_overlay(w, h).and_then(|_| self.base.move_to(Shape { rect: rect(0.0, 0.0, w, h), radius: 0.0 }, None)).and_then(|_| self.base.show());
        }
        self.s.scroll = self.s.scroll.min(self.s.most_scroll());
        self.dirty = true;
    }
    /// Minimized, nothing runs at all: no timer, no events from the network, and memory goes back.
    fn rest(&mut self, on: bool) {
        let win = Some(hwnd(self.win));
        if on && self.awake {
            unsafe {
                let _ = KillTimer(win, TICK);
            }
            self.net = None;
            self.gfx.trim();
            util::give_back();
        } else if !on && !self.awake {
            // Windows may move it a little, so that the processor wakes up for several things at once.
            unsafe { SetCoalescableTimer(win, TICK, SECOND, None, TIMERV_DEFAULT_COALESCING) };
            push(Ev::Tick);
        }
        self.awake = !on;
    }
    fn flush(&mut self) {
        if !self.awake || !std::mem::take(&mut self.dirty) {
            return;
        }
        let (w, h) = self.s.size;
        let mut spots = vec![];
        let painted = self.page.paint(w, h, self.scale, |p| spots = view::paint(p, &self.s));
        self.spots = spots;
        if painted.is_err() && self.gfx.recover() {
            self.restyle();
        }
    }

    fn spot(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        self.spots.iter().rev().find(|s| s.0.contains(x, y)).map(|s| s.1)
    }
    /// What Windows should take a place in the window for.
    fn touch(&self, x: i32, y: i32) -> u32 {
        let (fx, fy) = (x as f32 / self.scale, y as f32 / self.scale);
        if !self.s.zoomed {
            const B: f32 = 6.0;
            let (l, r, t, b) = (fx < B, fx >= self.s.size.0 - B, fy < B, fy >= self.s.size.1 - B);
            match (l, r, t, b) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => {}
            }
        }
        if fy < TOP && self.spot(x, y).is_none() {
            HTCAPTION
        } else {
            HTCLIENT
        }
    }
    fn hover(&mut self, a: Option<Act>) {
        if self.s.hover != a {
            self.s.hover = a;
            self.dirty = true;
        }
    }
    fn event(&mut self, e: Ev) {
        match e {
            Ev::Move(x, y) => {
                let a = self.spot(x, y);
                self.hover(a);
            }
            Ev::Leave => self.hover(None),
            Ev::Down(x, y) => match self.spot(x, y) {
                Some(a) => self.act(a),
                None => self.choose(None),
            },
            Ev::Double(x, y) => match self.spot(x, y) {
                Some(Act::Pick(Pick::Program(n))) => self.act(Act::Unfold(n)),
                Some(Act::Pick(Pick::Person(n))) => self.act(Act::Unfold(State::fold_of(n))),
                Some(a) => self.act(a),
                None => {}
            },
            Ev::Menu(..) | Ev::Wheel(_) if self.s.start.is_some() => {}
            Ev::Menu(x, y) => {
                self.s.menu = None;
                self.dirty = true;
                // What was under an open menu is behind its own spots.
                let (fx, fy) = (x as f32 / self.scale, y as f32 / self.scale);
                let row = self.spots.iter().rev().find_map(|s| if let Act::Pick(p) = s.1 { s.0.contains(fx, fy).then_some(p) } else { None });
                if let Some(p) = row {
                    self.s.pick = Some(p);
                    let entries = self.s.entries();
                    if !entries.is_empty() && !(self.s.busy && matches!(p, Pick::Service(_))) {
                        self.s.menu = Some(Menu { at: (fx, fy), now: None, entries });
                    }
                }
            }
            Ev::Wheel(d) => {
                // Fine wheels send many small steps.
                self.wheel += d as f32 / 120.0 * 3.0 * ROW;
                let to = (self.s.scroll - self.wheel).clamp(0.0, self.s.most_scroll());
                self.wheel = 0.0;
                if to != self.s.scroll && self.s.tab != Tab::Performance {
                    self.s.scroll = to;
                    self.s.menu = None;
                    self.dirty = true;
                }
            }
            Ev::Key(k) => self.key(VIRTUAL_KEY(k)),
            Ev::Char(c) if self.s.start.is_some() => {
                if let Some(l) = self.s.start.as_mut().filter(|l| l.text.chars().count() < 1000) {
                    l.text.push(c);
                    self.dirty = true;
                }
            }
            Ev::Char(c) => {
                if self.s.tab != Tab::Performance && self.s.filter.chars().count() < 60 && (c != ' ' || !self.s.filter.is_empty()) {
                    self.s.filter.push(c);
                    self.filtered();
                }
            }
            Ev::Size => self.resize(),
            Ev::Dpi(r) => {
                self.scale = unsafe { GetDpiForWindow(hwnd(self.win)) }.max(96) as f32 / 96.0;
                self.restyle();
                unsafe {
                    let _ = SetWindowPos(hwnd(self.win), None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                self.resize();
            }
            Ev::Tick if self.awake => {
                if self.s.said.as_ref().is_some_and(|s| s.1.elapsed() > NOTE) {
                    self.s.said = None;
                    self.dirty = true;
                }
                self.dirty |= measure(&mut self.s, &mut self.net);
            }
            Ev::Tick => {}
            Ev::Posted => {
                while let Ok(m) = self.rx.try_recv() {
                    match m {
                        Msg::Programs(p) => {
                            self.s.programs.found(p);
                            self.s.arrange();
                        }
                        Msg::Past(p) => {
                            told(&mut self.s, p);
                            self.s.arrange();
                        }
                        Msg::Old => self.s.old = true,
                        Msg::Service(r) => {
                            self.s.busy = false;
                            if let Some(t) = r {
                                self.say(&t);
                            }
                            list_services(&mut self.s);
                            self.s.arrange();
                        }
                    }
                    self.dirty = true;
                }
            }
            Ev::Look => self.restyle(),
            Ev::Close => unsafe {
                // Ends the session with the network before the window is gone.
                self.net = None;
                let _ = DestroyWindow(hwnd(self.win));
            },
        }
    }
    fn say(&mut self, t: &str) {
        self.s.said = Some((t.trim().into(), Instant::now()));
        self.dirty = true;
    }
    fn failed(&mut self, what: &str, e: &Error) {
        let why = if e.code() == E_ACCESSDENIED { "Windows erlaubt das nicht.".to_string() } else { e.message() };
        self.say(&format!("{what} {why}"));
    }
    fn choose(&mut self, p: Option<Pick>) {
        // A menu belongs to what was chosen before.
        (self.s.pick, self.s.menu) = (p, None);
        self.dirty = true;
    }
    fn filtered(&mut self) {
        self.s.scroll = 0.0;
        self.s.arrange();
        self.dirty = true;
    }
    fn act(&mut self, a: Act) {
        let menu = self.s.menu.take();
        self.dirty = true;
        let win = hwnd(self.win);
        match a {
            Act::Tab(t) if t != self.s.tab => {
                self.s.tab = t;
                (self.s.pick, self.s.scroll) = (None, 0.0);
                self.s.filter.clear();
                open(&mut self.s);
                measure(&mut self.s, &mut self.net);
            }
            Act::Tab(_) | Act::Nothing => {}
            Act::Sort(by) => {
                // Numbers begin with the largest, names with A.
                self.s.sort = if self.s.sort.0 == by { (by, !self.s.sort.1) } else { (by, by != Column::Name) };
                self.filtered();
            }
            Act::Pick(p) => self.choose(Some(p)),
            Act::Unfold(n) => {
                if !self.s.unfolded.remove(&n) {
                    self.s.unfolded.insert(n);
                }
                self.s.arrange();
            }
            Act::Graph(i) => {
                self.s.graph = i;
                self.s.heat = self.s.card_shown().and_then(|c| c.heat());
            }
            Act::End => self.end(self.s.picked()),
            Act::EndTree => {
                let kin = self.s.procs.kin();
                let mut all: Vec<u32> = vec![];
                for p in self.s.picked() {
                    for q in model::family(p, &kin) {
                        if !all.contains(&q) {
                            all.push(q);
                        }
                    }
                }
                self.end(all);
            }
            Act::Eco => self.eco(),
            Act::Priorities => {
                if let Some(m) = &menu {
                    self.s.menu = Some(priorities(&self.s, m.at));
                }
            }
            Act::Priority(i) => {
                let (name, class, _) = procs::PRIORITIES[i];
                if i > 0 || self.ask(&format!("Mit der Priorität „{name}“ kann ein Programm alles andere anhalten, auch Maus und Tastatur.\n\nTrotzdem festlegen?")) {
                    self.change("Die Priorität ließ sich nicht festlegen.", |p, born| procs::set_priority(p, born, class));
                }
            }
            Act::LogOff | Act::Disconnect => self.leave(a == Act::LogOff),
            Act::Start => self.s.start = Some(Start::default()),
            Act::StartAdmin => {
                if let Some(l) = &mut self.s.start {
                    l.admin = !l.admin;
                }
            }
            Act::StartNo => self.s.start = None,
            Act::StartGo => self.launch(),
            Act::Reveal => {
                if let Some(f) = self.s.file() {
                    util::reveal(f);
                }
            }
            Act::Flip(i) => {
                let Some(item) = self.s.items.get(i).cloned() else { return };
                match startup::set(&item, !item.on) {
                    Ok(()) => self.s.items[i].on = !item.on,
                    Err(e) => self.failed(&format!("„{}“ lässt sich nicht umschalten.", item.name), &e),
                }
            }
            Act::Service(d) => self.service(d),
            Act::Clear => {
                self.s.filter.clear();
                self.filtered();
            }
            Act::Elevate => {
                if admin::restart() {
                    push(Ev::Close);
                }
            }
            Act::Min => unsafe {
                let _ = ShowWindow(win, SW_MINIMIZE);
            },
            Act::Max => unsafe {
                let _ = ShowWindow(win, if self.s.zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Act::Close => push(Ev::Close),
        }
        if menu.is_some() {
            self.s.hover = None;
        }
    }
    /// Changes something about all processes that are chosen.
    fn change(&mut self, sorry: &str, what: impl Fn(u32, i64) -> Result<()>) {
        let mut wrong = None;
        for p in self.s.picked() {
            let Some(born) = self.s.procs.all.get(&p).map(|p| p.born) else { continue };
            wrong = what(p, born).err().or(wrong);
        }
        if let Some(e) = wrong {
            self.failed(sorry, &e);
        }
        push(Ev::Tick);
    }
    fn eco(&mut self) {
        let on = !self.s.saves();
        if on && self.s.picked().iter().any(|p| procs::critical(*p)) {
            return self.say("Wichtige Teile von Windows dürfen nicht langsamer laufen.");
        }
        self.change("Der Effizienzmodus ließ sich nicht umschalten.", |p, born| procs::set_eco(p, born, on));
        // The priority may be the same as before.
        for p in self.s.picked() {
            self.s.procs.all.entry(p).and_modify(|p| p.switched = true);
        }
    }
    fn leave(&mut self, off: bool) {
        let Some(Pick::Person(id)) = self.s.pick else { return };
        let Some(name) = self.s.people.iter().find(|p| p.session == id).map(|p| p.name.clone()) else { return };
        let r = if off {
            if !self.ask(&format!("{name} abmelden? Alle Programme werden beendet, und nicht gespeicherte Arbeit geht verloren.")) {
                return;
            }
            sessions::log_off(id)
        } else {
            if !self.ask(&format!("Die Verbindung von {name} trennen? Die Programme laufen weiter, bis zur nächsten Anmeldung sieht man sie nicht.")) {
                return;
            }
            sessions::disconnect(id)
        };
        if let Err(e) = r {
            self.failed("Das hat nicht geklappt.", &e);
        }
    }
    fn launch(&mut self) {
        let Some(l) = self.s.start.take().filter(|l| !l.text.trim().is_empty()) else { return };
        // The desktop, which starts it without rights, does not say whether it found something.
        let r = if self.s.admin && !l.admin && !launch::known(&l.text) { Err(ERROR_FILE_NOT_FOUND.into()) } else { launch::start(&l.text, l.admin, self.s.admin) };
        if let Err(e) = r {
            if e.code() != ERROR_CANCELLED.to_hresult() {
                self.failed(&format!("„{}“ lässt sich nicht starten.", l.text.trim()), &e);
            }
            // Mostly it is a slip of the finger.
            self.s.start = Some(l);
        }
    }
    fn ask(&self, text: &str) -> bool {
        unsafe { MessageBoxW(Some(hwnd(self.win)), &HSTRING::from(text), &HSTRING::from(NAME), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
    }
    fn end(&mut self, mut pids: Vec<u32>) {
        // Who is meant is settled now: while a question is open, numbers can get new owners.
        let me = std::process::id();
        let born: HashMap<u32, i64> = pids.iter().filter_map(|p| Some((*p, self.s.procs.all.get(p)?.born))).collect();
        // Ourselves last, or the rest would stay.
        pids.sort_by_key(|p| *p == me);
        if pids.iter().any(|p| procs::critical(*p)) {
            if !self.ask("Das ist ein wichtiger Teil von Windows. Wenn du ihn beendest, stürzt Windows sofort ab und nicht gespeicherte Arbeit geht verloren.\n\nTrotzdem beenden?") {
                return;
            }
        } else if pids.len() > 1 && !self.ask(&format!("{} Prozesse beenden? Nicht gespeicherte Arbeit darin geht verloren.", pids.len())) {
            return;
        }
        let mut wrong = None;
        for p in &pids {
            let Some(b) = born.get(p).filter(|_| *p != me) else { continue };
            // One that ended by itself in the meantime is no failure.
            if let Err(e) = procs::end(*p, *b).or_else(|e| if e.code() == ERROR_INVALID_PARAMETER.to_hresult() { Ok(()) } else { Err(e) }) {
                wrong = Some(e);
            }
        }
        if let Some(e) = wrong {
            self.failed("Das ließ sich nicht beenden.", &e);
        }
        push(Ev::Tick);
        // Closed properly, or the session with the network would go on without us.
        if born.contains_key(&me) {
            push(Ev::Close);
        }
    }
    fn service(&mut self, d: Do) {
        let Some(Pick::Service(i)) = self.s.pick else { return };
        let Some(x) = self.s.services.get(i).filter(|_| !self.s.busy) else { return };
        let (name, title, link) = (x.name.clone(), x.title.clone(), self.link.clone());
        self.s.busy = true;
        util::thread("service", move || {
            let said = match services::act(&name, d) {
                Ok(true) => None,
                Ok(false) => Some(format!("„{title}“ ist gestartet und hat sich gleich wieder beendet.")),
                Err(e) => {
                    let why = if e.code() == E_ACCESSDENIED { "Windows erlaubt das nicht.".into() } else { e.message() };
                    Some(format!("„{title}“: {}", why.trim()))
                }
            };
            link.send(Msg::Service(said));
        });
    }
    /// Choose the next row that can be chosen, and bring it into view.
    fn step(&mut self, by: isize) {
        let Some(to) = target(&self.s.rows, self.s.picked_row(), by) else { return };
        let (y, h) = (to as f32 * ROW, self.s.list().h);
        self.s.scroll = self.s.scroll.min(y).max(y + ROW - h).clamp(0.0, self.s.most_scroll());
        let p = self.s.pick_of(self.s.rows[to]);
        self.choose(p);
    }
    fn key(&mut self, k: VIRTUAL_KEY) {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let page = (self.s.list().h / ROW).max(1.0) as isize;
        if let Some(l) = &mut self.s.start {
            self.dirty = true;
            match k {
                VK_RETURN => self.act(Act::StartGo),
                VK_ESCAPE => self.act(Act::StartNo),
                VK_BACK => _ = l.text.pop(),
                VK_V if down(VK_CONTROL) => {
                    if let Some(Clip::Text(t)) = clipboard::read(self.win) {
                        l.text.extend(t.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).take(1000));
                    }
                }
                _ => {}
            }
            return;
        }
        match k {
            VK_N if down(VK_CONTROL) => self.act(Act::Start),
            VK_ESCAPE if self.s.menu.take().is_some() => self.dirty = true,
            VK_ESCAPE if !self.s.filter.is_empty() => self.act(Act::Clear),
            VK_ESCAPE => self.choose(None),
            VK_BACK if self.s.filter.pop().is_some() => self.filtered(),
            VK_TAB if down(VK_CONTROL) => {
                let i = TABS.iter().position(|t| t.0 == self.s.tab).unwrap_or(0);
                let n = TABS.len();
                self.act(Act::Tab(TABS[(i + if down(VK_SHIFT) { n - 1 } else { 1 }) % n].0));
            }
            VK_UP | VK_DOWN if self.s.tab == Tab::Performance => {
                let i = self.s.graph as isize + if k == VK_UP { -1 } else { 1 };
                self.act(Act::Graph(i.clamp(0, self.s.graphs() as isize - 1) as usize));
            }
            VK_UP => self.step(-1),
            VK_DOWN => self.step(1),
            VK_PRIOR => self.step(-page),
            VK_NEXT => self.step(page),
            VK_HOME => self.step(-(self.s.rows.len() as isize)),
            VK_END => self.step(self.s.rows.len() as isize),
            VK_LEFT | VK_RIGHT => {
                let fold = match self.s.pick {
                    Some(Pick::Program(n)) => Some(n),
                    Some(Pick::Person(n)) => Some(State::fold_of(n)),
                    _ => None,
                };
                if let Some(n) = fold {
                    if self.s.unfolded.contains(&n) != (k == VK_RIGHT) {
                        self.act(Act::Unfold(n));
                    }
                }
            }
            VK_DELETE if !self.s.picked().is_empty() => self.act(Act::End),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    use crate::perf::Drive;
    use std::process::{Child, Command, Stdio};
    use windows::Win32::System::Threading::IDLE_PRIORITY_CLASS;
    /// A process of our own that may be ended.
    struct Ping(Child);
    impl Ping {
        fn new() -> Ping {
            Ping(Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap())
        }
        fn id(&self) -> u32 {
            self.0.id()
        }
    }
    impl Drop for Ping {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn page(tab: Tab) -> State {
        let mut s = state(Link::new(channel().0, 0), 1.0, Palette::new(true, rgb(BLUE), 0.72));
        (s.admin, s.tab) = (false, tab);
        measure(&mut s, &mut None);
        s
    }
    #[test]
    fn what_is_not_in_the_list_is_not_chosen() {
        let (x, y) = (Ping::new(), Ping::new());
        let mut s = page(Tab::Details);
        s.pick = Some(Pick::Process(x.id()));
        s.arrange();
        assert_eq!(s.picked(), [x.id()]);
        s.menu = Some(Menu { at: (0.0, 0.0), now: None, entries: s.entries() });
        s.filter = y.id().to_string();
        s.arrange();
        assert!(s.pick.is_none() && s.picked().is_empty() && s.menu.is_none());
        // Folded away with its program.
        let mut s = page(Tab::Processes);
        let n = s.procs.all[&x.id()].program;
        s.unfolded.insert(n);
        s.pick = Some(Pick::Process(x.id()));
        s.arrange();
        assert_eq!(s.picked(), [x.id()]);
        s.unfolded.clear();
        s.arrange();
        assert!(s.picked().is_empty());
    }
    #[test]
    fn a_used_number_is_not_chosen() {
        let x = Ping::new();
        for tab in [Tab::Details, Tab::Processes] {
            let mut s = page(tab);
            s.unfolded.extend(s.groups.iter().map(|g| g.program));
            // Two of them, so that there is a row for each.
            let _y = Ping::new();
            measure(&mut s, &mut None);
            s.pick = Some(Pick::Process(x.id()));
            measure(&mut s, &mut None);
            assert_eq!(s.picked(), [x.id()]);
            // Until now somebody else had the number.
            s.procs.all.get_mut(&x.id()).unwrap().born -= 1;
            measure(&mut s, &mut None);
            assert!(s.picked().is_empty());
        }
    }
    #[test]
    fn a_program_means_the_processes_its_row_shows() {
        let (x, _y) = (Ping::new(), Ping::new());
        let mut s = page(Tab::Processes);
        s.pick = Some(Pick::Program(s.procs.all[&x.id()].program));
        assert!(s.picked().len() > 1);
        s.filter = x.id().to_string();
        s.arrange();
        assert_eq!((s.entries()[0].0, s.picked()), ("Task beenden", vec![x.id()]));
    }
    /// With its window, which is never shown. None where Windows cannot draw one.
    fn app(tab: Tab) -> Option<App> {
        static ONCE: std::sync::Once = std::sync::Once::new();
        std::mem::forget(queue().ok()?);
        ONCE.call_once(|| unsafe {
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(None).unwrap().into(), lpszClassName: CLASS, ..Default::default() };
            assert!(RegisterClassW(&wc) != 0);
        });
        let mut a = App::new().ok()?;
        a.s = page(tab);
        Some(a)
    }
    #[test]
    fn a_menu_closes_when_something_else_is_chosen() {
        let Some(mut a) = app(Tab::Details) else { return };
        a.s.pick = a.s.pick_of(a.s.rows[1]);
        a.s.menu = Some(Menu { at: (0.0, 0.0), now: None, entries: a.s.entries() });
        a.key(VK_DOWN);
        assert!(a.s.picked_row() == Some(2) && a.s.menu.is_none());
    }
    #[test]
    fn efficiency_mode_shows_at_low_priority_too() {
        let x = Ping::new();
        let Some(mut a) = app(Tab::Details) else { return };
        a.choose(Some(Pick::Process(x.id())));
        procs::set_priority(x.id(), a.s.procs.all[&x.id()].born, IDLE_PRIORITY_CLASS).unwrap();
        measure(&mut a.s, &mut None);
        assert!(!a.s.saves());
        a.eco();
        measure(&mut a.s, &mut None);
        assert!(a.s.saves());
        a.eco();
        measure(&mut a.s, &mut None);
        assert!(!a.s.saves());
    }
    #[test]
    fn keys_reach_the_first_and_the_last_row() {
        let rows = [Row::Part(Kind::App, 2), Row::Group(0), Row::Group(1), Row::Part(Kind::Windows, 1), Row::Group(2)];
        let n = rows.len() as isize;
        let to = |from, by| target(&rows, from, by);
        // Home and End, without a choice and with one.
        assert_eq!([to(None, -n), to(None, n), to(Some(4), -n), to(Some(1), n)], [Some(1), Some(4), Some(1), Some(4)]);
        // A page up and down, and single steps over a heading.
        assert_eq!([to(Some(2), -9), to(Some(1), 2), to(Some(2), 1), to(Some(4), -1)], [Some(1), Some(4), Some(4), Some(2)]);
        assert_eq!([to(None, 1), to(None, -1), to(Some(1), -1), to(Some(4), 1)], [Some(1), Some(4), Some(1), Some(4)]);
        assert_eq!([target(&[], None, 1), target(&rows[..1], None, -1)], [None, None]);
    }
    #[test]
    fn a_service_on_its_way_blocks_only_menus_of_services() {
        let Some(mut a) = app(Tab::Details) else { return };
        a.s.busy = true;
        let p = a.s.pick_of(a.s.rows[1]).unwrap();
        a.spots = vec![(rect(0.0, 0.0, 99.0, 99.0), Act::Pick(p))];
        a.event(Ev::Menu(9, 9));
        assert!(a.s.pick == Some(p) && a.s.menu.is_some());
        a.s.services = services::list();
        let i = a.s.services.iter().position(|x| x.state == services::State::Stopped).unwrap();
        a.spots = vec![(rect(0.0, 0.0, 99.0, 99.0), Act::Pick(Pick::Service(i)))];
        a.event(Ev::Menu(9, 9));
        assert!(a.s.pick == Some(Pick::Service(i)) && a.s.menu.is_none());
    }
    #[test]
    fn the_graph_stays_with_its_device() {
        let mut s = page(Tab::Performance);
        let real = s.perf.drives[0].number;
        // One more drive, until `measure` looks which there are.
        let pulled = |s: &mut State| {
            s.perf = Perf::new();
            s.perf.drives = vec![Drive::default(), Drive::default()];
            (s.perf.drives[0].number, s.perf.drives[1].number) = (999, real);
        };
        pulled(&mut s);
        s.graph = 3;
        measure(&mut s, &mut None);
        assert_eq!((s.graph, s.perf.drives[0].number), (2, real));
        // That one itself.
        pulled(&mut s);
        s.graph = 2;
        measure(&mut s, &mut None);
        assert_eq!(s.graph, 0);
        // What is not a device moves nowhere.
        s.graph = 1;
        measure(&mut s, &mut None);
        assert_eq!(s.graph, 1);
    }
    #[test]
    fn a_window_that_closes_is_not_called() {
        let mut left = 3;
        // The old one is there for a moment, then nobody is.
        let old = || {
            left -= 1;
            (left > 0).then_some(((), 7))
        };
        assert_eq!(there(Some(7), old), None);
        assert_eq!(left, 0);
        // That of somebody else counts at once.
        assert_eq!(there(Some(7), || Some(((), 8))), Some(((), 8)));
        assert_eq!(there(None, || Some(((), 7))), Some(((), 7)));
    }
    #[test]
    fn names_of_services_go_with_their_process() {
        let mut s = page(Tab::Processes);
        // No process has an odd number.
        s.hosts = [(std::process::id(), "a".to_string()), (7, "b".to_string())].into();
        measure(&mut s, &mut None);
        assert_eq!(s.hosts.into_keys().collect::<Vec<_>>(), [std::process::id()]);
    }
    #[test]
    fn our_own_process_closes_its_window() {
        let Some(mut a) = app(Tab::Details) else { return };
        // Were it ended like any other, this test would not get any further.
        a.end(vec![std::process::id()]);
        assert!(QUEUE.with_borrow(|q| matches!(q.back(), Some(Ev::Close))));
    }
}
