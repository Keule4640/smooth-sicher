//! What is on screen, and how it is painted. Painting also writes down the places that can be clicked.
use crate::gpu::{Card, Gpu, ENGINES};
use crate::model::{self, Column, Group, Kind, Use};
use crate::pages::{Person, Start, Story, DETAILS, PAST};
use crate::perf::{History, Perf, KEEP};
use crate::procs::Procs;
use crate::programs::Programs;
use crate::services::{Do, Service, State as Run};
use crate::startup::Item;
use crate::NAME;
use smooth_compose::{Align, Painter, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub const TOP: f32 = 48.0;
const SIDE: f32 = 176.0;
const EDGE: f32 = 12.0;
const HEAD: f32 = 46.0;
const FOOT: f32 = 54.0;
pub const ROW: f32 = 32.0;
/// Room for the numbers, from the left.
const NUMBERS: [(Column, &str, f32); 5] =
    [(Column::Cpu, "CPU", 84.0), (Column::Memory, "Arbeitsspeicher", 122.0), (Column::Disk, "Datenträger", 100.0), (Column::Net, "Netzwerk", 108.0), (Column::Gpu, "GPU", 76.0)];

pub mod g {
    pub const LIST: char = '\u{E71D}';
    pub const PULSE: char = '\u{E9D9}';
    pub const SPEED: char = '\u{EC4A}';
    pub const GEARS: char = '\u{E9F5}';
    pub const SEARCH: char = '\u{E721}';
    pub const CLEAR: char = '\u{E711}';
    pub const SHIELD: char = '\u{EA18}';
    pub const RIGHT: char = '\u{E76C}';
    pub const DOWN: char = '\u{E70D}';
    pub const UP: char = '\u{E70E}';
    pub const MIN: char = '\u{E921}';
    pub const MAX: char = '\u{E922}';
    pub const BACK: char = '\u{E923}';
    pub const CLOSE: char = '\u{E8BB}';
    pub const APP: char = '\u{ECAA}';
    pub const PAST: char = '\u{E81C}';
    pub const PEOPLE: char = '\u{E716}';
    pub const DETAILS: char = '\u{E8FD}';
    pub const LEAF: char = '\u{E8BE}';
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Processes,
    Performance,
    Past,
    Startup,
    Users,
    Details,
    Services,
}
pub const TABS: [(Tab, &str, char); 7] = [
    (Tab::Processes, "Prozesse", g::LIST),
    (Tab::Performance, "Leistung", g::PULSE),
    (Tab::Past, "App-Verlauf", g::PAST),
    (Tab::Startup, "Autostart", g::SPEED),
    (Tab::Users, "Benutzer", g::PEOPLE),
    (Tab::Details, "Details", g::DETAILS),
    (Tab::Services, "Dienste", g::GEARS),
];

/// What is chosen: a program, a process, or an entry of the other lists by its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Program(u32),
    Process(u32),
    Item(usize),
    Service(usize),
    Past(usize),
    /// By the number of the session.
    Person(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Tab(Tab),
    Sort(Column),
    Pick(Pick),
    Unfold(u32),
    Graph(usize),
    End,
    EndTree,
    Eco,
    /// Opens the list of priorities.
    Priorities,
    Priority(usize),
    LogOff,
    Disconnect,
    /// The window that starts something: open it, its switch, its buttons.
    Start,
    StartAdmin,
    StartGo,
    StartNo,
    Reveal,
    Flip(usize),
    Service(Do),
    Clear,
    Elevate,
    Min,
    Max,
    Close,
    /// Takes the click and does nothing.
    Nothing,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Part(Kind, usize),
    Group(usize),
    Process(u32),
    Item(usize),
    Service(usize),
    Past(usize),
    Person(usize),
}
/// What a graph belongs to. Its place changes when drives and adapters come and go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Memory,
    /// By the numbers of Windows.
    Drive(u32),
    Adapter(u32),
    /// These stay as they are.
    Card(usize),
}
pub struct Menu {
    pub at: (f32, f32),
    /// The one that is so already.
    pub now: Option<Act>,
    pub entries: Vec<(&'static str, Act)>,
}

pub struct State {
    pub admin: bool,
    /// A newer one is installed.
    pub old: bool,
    pub tab: Tab,
    pub programs: Programs,
    pub procs: Procs,
    pub perf: Perf,
    pub gpu: Gpu,
    /// Of the card whose page is open.
    pub heat: Option<f32>,
    pub apps: HashSet<u32>,
    pub groups: Vec<Group>,
    pub unfolded: HashSet<u32>,
    pub items: Vec<Item>,
    pub services: Vec<Service>,
    /// What runs inside of a process that hosts services.
    pub hosts: HashMap<u32, String>,
    pub people: Vec<Person>,
    pub story: Story,
    pub start: Option<Start>,
    pub rows: Vec<Row>,
    pub sort: (Column, bool),
    pub filter: String,
    pub pick: Option<Pick>,
    pub menu: Option<Menu>,
    pub graph: usize,
    pub scroll: f32,
    pub said: Option<(String, Instant)>,
    /// A service is on its way.
    pub busy: bool,
    pub link: crate::app::Link,
    pub zoomed: bool,
    pub size: (f32, f32),
    pub pal: Palette,
    pub hover: Option<Act>,
}
pub type Spot = (Rect, Act);

impl State {
    /// A person is unfolded like a program, under a number no program has.
    pub fn fold_of(session: u32) -> u32 {
        session | 1 << 31
    }
    /// What the lists of the page are ordered by, when it does not know the order there was.
    pub fn fit_sort(&mut self) {
        let has = |all: &[Column]| self.sort.0 == Column::Name || all.contains(&self.sort.0);
        let fits = match self.tab {
            Tab::Processes | Tab::Users => has(&NUMBERS.map(|n| n.0)),
            Tab::Details => has(&DETAILS.map(|n| n.0)),
            Tab::Past => has(&PAST.map(|n| n.0)) && self.sort.0 != Column::Name,
            _ => true,
        };
        if !fits {
            self.sort = if self.tab == Tab::Past { (Column::Time, true) } else { (Column::Name, false) };
        }
    }
    /// All that is chosen saves power already.
    pub fn saves(&self) -> bool {
        let p = self.picked();
        !p.is_empty() && p.iter().all(|p| self.procs.all[p].eco)
    }
    /// The part of the window the page is in.
    fn card(&self) -> Rect {
        rect(SIDE, TOP, (self.size.0 - SIDE - EDGE).max(0.0), (self.size.1 - TOP - EDGE).max(0.0))
    }
    /// Where the rows are.
    pub fn list(&self) -> Rect {
        let c = self.card();
        rect(c.x, c.y + HEAD, c.w, (c.h - HEAD - FOOT).max(0.0))
    }
    pub fn most_scroll(&self) -> f32 {
        (self.rows.len() as f32 * ROW - self.list().h).max(0.0)
    }
    /// The processes meant by what is chosen; of a program those its row shows.
    pub fn picked(&self) -> Vec<u32> {
        match self.pick {
            Some(Pick::Program(n)) => self.groups.iter().filter(|g| g.program == n).flat_map(|g| &g.pids).copied().filter(|p| self.procs.all.contains_key(p)).collect(),
            Some(Pick::Process(pid)) if self.procs.all.contains_key(&pid) => vec![pid],
            _ => vec![],
        }
    }
    /// The file behind what is chosen.
    pub fn file(&self) -> Option<&str> {
        let program = |n: u32| self.programs.list.get(n as usize).map(|p| p.path.as_str());
        let path = match self.pick? {
            Pick::Program(n) => program(n),
            Pick::Process(pid) => program(self.procs.all.get(&pid)?.program),
            Pick::Item(i) => self.items.get(i).map(|i| i.path.as_str()),
            Pick::Past(i) => program(self.used().get(i)?.program),
            Pick::Service(_) | Pick::Person(_) => None,
        };
        path.filter(|p| !p.is_empty())
    }
    fn row_of(&self, p: Pick, row: &Row) -> bool {
        match (p, *row) {
            (Pick::Program(n), Row::Group(i)) => self.groups[i].program == n,
            (Pick::Person(n), Row::Person(i)) => self.people[i].session == n,
            (Pick::Process(a), Row::Process(b)) => a == b,
            (Pick::Item(a), Row::Item(b)) | (Pick::Service(a), Row::Service(b)) | (Pick::Past(a), Row::Past(b)) => a == b,
            _ => false,
        }
    }
    pub fn picked_row(&self) -> Option<usize> {
        let p = self.pick?;
        self.rows.iter().position(|r| self.row_of(p, r))
    }
    pub fn pick_of(&self, row: Row) -> Option<Pick> {
        match row {
            Row::Part(..) => None,
            Row::Group(i) => Some(Pick::Program(self.groups[i].program)),
            Row::Process(p) => Some(Pick::Process(p)),
            Row::Item(i) => Some(Pick::Item(i)),
            Row::Service(i) => Some(Pick::Service(i)),
            Row::Past(i) => Some(Pick::Past(i)),
            Row::Person(i) => Some(Pick::Person(self.people[i].session)),
        }
    }
    /// What the list consists of, after something has changed.
    pub fn arrange(&mut self) {
        let f = self.filter.to_lowercase();
        let has = |s: &str| f.is_empty() || s.to_lowercase().contains(&f);
        self.rows.clear();
        match self.tab {
            Tab::Processes => {
                let programs = &self.programs;
                self.groups = self.procs.groups(programs, &self.apps, |pid, p| f.is_empty() || programs.list[p.program as usize].low.contains(&f) || has(&p.name) || pid.to_string() == f);
                model::sort(&mut self.groups, self.sort.0, self.sort.1);
                let parts = self.sort.0 == Column::Name;
                let mut last = None;
                for (i, g) in self.groups.iter_mut().enumerate() {
                    if parts && last != Some(g.kind) {
                        last = Some(g.kind);
                        self.rows.push(Row::Part(g.kind, 0));
                    }
                    if let (true, Some(Row::Part(_, n))) = (parts, self.rows.iter_mut().rev().find(|r| matches!(r, Row::Part(..)))) {
                        *n += g.pids.len();
                    }
                    self.rows.push(Row::Group(i));
                    if self.unfolded.contains(&g.program) && g.pids.len() > 1 {
                        let all = &self.procs.all;
                        g.pids.sort_unstable_by(|a, b| {
                            let o = model::compare(&all[a].usage, &all[b].usage, self.sort.0);
                            if self.sort.1 { o.reverse() } else { o }.then(a.cmp(b))
                        });
                        self.rows.extend(g.pids.iter().map(|p| Row::Process(*p)));
                    }
                }
            }
            Tab::Startup => self.rows.extend(self.items.iter().enumerate().filter(|(_, i)| has(&i.name) || has(&i.path)).map(|(n, _)| Row::Item(n))),
            Tab::Services => self.rows.extend(self.services.iter().enumerate().filter(|(_, s)| has(&s.name) || has(&s.title) || s.pid > 0 && s.pid.to_string() == f).map(|(n, _)| Row::Service(n))),
            Tab::Details => {
                let all = &self.procs.all;
                let user = |p: &crate::procs::Proc| p.user.clone().unwrap_or_default().to_lowercase();
                let mut v: Vec<(u32, String)> =
                    all.iter().filter(|(pid, p)| has(&p.name) || pid.to_string() == f || !f.is_empty() && user(p).contains(&f)).map(|(pid, p)| (*pid, p.name.to_lowercase())).collect();
                let (by, down) = self.sort;
                v.sort_unstable_by(|a, b| {
                    let (p, q) = (&all[&a.0], &all[&b.0]);
                    let name = a.1.cmp(&b.1);
                    let o = match by {
                        Column::Name => name,
                        Column::Pid => a.0.cmp(&b.0),
                        Column::Status => crate::pages::status(p).cmp(crate::pages::status(q)),
                        Column::User => user(p).cmp(&user(q)),
                        Column::Threads => p.threads.cmp(&q.threads),
                        Column::Handles => p.handles.cmp(&q.handles),
                        _ => model::compare(&p.usage, &q.usage, by),
                    };
                    if down { o.reverse() } else { o }.then(name).then(a.0.cmp(&b.0))
                });
                self.rows.extend(v.iter().map(|p| Row::Process(p.0)));
            }
            Tab::Users => {
                let all = &self.procs.all;
                for (i, p) in self.people.iter_mut().enumerate() {
                    p.pids = all.iter().filter(|(pid, q)| q.session == p.session && (has(&p.name) || has(&q.name) || pid.to_string() == f)).map(|q| *q.0).collect();
                    p.sum = Use::default();
                    p.pids.iter().for_each(|q| p.sum += all[q].usage);
                    if p.pids.is_empty() {
                        continue;
                    }
                    self.rows.push(Row::Person(i));
                    if self.unfolded.contains(&(p.session | 1 << 31)) {
                        let (by, down) = self.sort;
                        p.pids.sort_unstable_by(|a, b| {
                            let name = all[a].name.to_lowercase().cmp(&all[b].name.to_lowercase());
                            let o = if by == Column::Name { name } else { model::compare(&all[a].usage, &all[b].usage, by) };
                            if down { o.reverse() } else { o }.then(name).then(a.cmp(b))
                        });
                        self.rows.extend(p.pids.iter().map(|p| Row::Process(*p)));
                    }
                }
            }
            Tab::Past => {
                let Story::There(used) = &self.story else { return };
                let low = |n: u32| self.programs.list.get(n as usize).map(|p| p.low.clone()).unwrap_or_default();
                let mut v: Vec<_> = used.iter().enumerate().map(|(i, u)| (i, u, low(u.program))).filter(|u| u.2.contains(&f)).collect();
                let (by, down) = self.sort;
                v.sort_unstable_by(|a, b| {
                    let o = match by {
                        Column::Time => a.1.cpu.cmp(&b.1.cpu),
                        Column::Total => (a.1.sent + a.1.received).cmp(&(b.1.sent + b.1.received)),
                        Column::Received => a.1.received.cmp(&b.1.received),
                        Column::Sent => a.1.sent.cmp(&b.1.sent),
                        _ => a.2.cmp(&b.2),
                    };
                    if down { o.reverse() } else { o }.then_with(|| a.2.cmp(&b.2)).then(a.0.cmp(&b.0))
                });
                self.rows.extend(v.iter().map(|u| Row::Past(u.0)));
            }
            Tab::Performance => {}
        }
        self.scroll = self.scroll.clamp(0.0, self.most_scroll());
        // Nothing may happen to what cannot be seen.
        if self.pick.is_some() && self.picked_row().is_none() {
            (self.pick, self.menu) = (None, None);
        }
    }
    /// How many graphs there are: processor, memory, drives, adapters, graphics cards.
    pub fn graphs(&self) -> usize {
        2 + self.perf.drives.len() + self.perf.adapters.len() + self.gpu.cards.len()
    }
    /// What they belong to, in the same order.
    pub fn devices(&self) -> Vec<Device> {
        let (drives, adapters) = (self.perf.drives.iter().map(|d| Device::Drive(d.number)), self.perf.adapters.iter().map(|a| Device::Adapter(a.index)));
        [Device::Cpu, Device::Memory].into_iter().chain(drives).chain(adapters).chain((0..self.gpu.cards.len()).map(Device::Card)).collect()
    }
    pub fn card_shown(&self) -> Option<&Card> {
        self.gpu.cards.get(self.graph.checked_sub(2 + self.perf.drives.len() + self.perf.adapters.len())?)
    }
    /// What can be done with what is chosen.
    pub fn entries(&self) -> Vec<(&'static str, Act)> {
        let mut v = vec![];
        match self.pick {
            Some(Pick::Program(n)) => {
                let many = self.groups.iter().any(|g| g.program == n && g.pids.len() > 1);
                v.push((if many { "Alle Prozesse beenden" } else { "Task beenden" }, Act::End));
                v.push(("Prozessstruktur beenden", Act::EndTree));
            }
            Some(Pick::Process(_)) => v.extend([("Task beenden", Act::End), ("Prozessstruktur beenden", Act::EndTree)]),
            Some(Pick::Past(_)) => {}
            Some(Pick::Person(_)) => v.extend([("Verbindung trennen", Act::Disconnect), ("Abmelden", Act::LogOff)]),
            Some(Pick::Item(i)) => v.push((if self.items.get(i).is_some_and(|i| i.on) { "Deaktivieren" } else { "Aktivieren" }, Act::Flip(i))),
            Some(Pick::Service(i)) => v.extend(self.services.get(i).map(can).unwrap_or_default().into_iter().map(|d| (word(d), Act::Service(d)))),
            None => {}
        }
        if !self.picked().is_empty() {
            v.extend([(if self.saves() { "Effizienzmodus beenden" } else { "Effizienzmodus" }, Act::Eco), ("Priorität festlegen …", Act::Priorities)]);
        }
        if self.file().is_some() {
            v.push(("Dateipfad öffnen", Act::Reveal));
        }
        v
    }
}
/// What a service allows right now.
fn can(s: &Service) -> Vec<Do> {
    match s.state {
        Run::Stopped => vec![Do::Start],
        Run::Running | Run::Paused if s.stoppable => vec![Do::Restart, Do::Stop],
        _ => vec![],
    }
}
fn word(d: Do) -> &'static str {
    match d {
        Do::Start => "Starten",
        Do::Stop => "Beenden",
        Do::Restart => "Neu starten",
    }
}

pub struct Page<'p, 'a> {
    pub p: &'p mut Painter<'a>,
    pub s: &'p State,
    pub c: Palette,
    pub spots: Vec<Spot>,
}
/// The whole window.
pub fn paint(p: &mut Painter, s: &State) -> Vec<Spot> {
    let mut d = Page { p, c: s.pal, s, spots: vec![] };
    d.frame();
    let card = s.card();
    d.p.fill(card, 16.0, d.c.card);
    match s.tab {
        Tab::Performance => d.performance(card),
        _ => d.table(card),
    }
    d.menu();
    d.start();
    d.said(card);
    d.spots
}

impl Page<'_, '_> {
    pub fn on(&self, a: Act) -> bool {
        self.s.hover == Some(a)
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color, align: Align) {
        self.p.text(s, r, TextStyle { size, weight, align, color, wrap: false });
    }
    pub fn left(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.text(s, r, size, weight, color, Align::Left);
    }
    pub fn button(&mut self, r: Rect, label: &str, act: Act, strong: bool, on: bool) {
        let c = self.c;
        let hot = on && self.on(act);
        let (back, ink) = match (on, strong) {
            (false, _) => (c.card, c.faint),
            (_, true) => (if hot { c.accent.mix(Color::WHITE, 0.14) } else { c.accent }, c.on_accent),
            _ => (if hot { c.raised } else { c.track }, c.text),
        };
        self.p.fill(r, 11.0, back);
        self.text(label, r, 13.0, 600, ink, Align::Center);
        if on {
            self.spots.push((r, act));
        }
    }
    /// Title, search, buttons of the window, and the pages.
    fn frame(&mut self) {
        let (c, w, h) = (self.c, self.s.size.0, self.s.size.1);
        self.p.icon(g::PULSE, rect(14.0, 0.0, 22.0, TOP), 17.0, c.accent);
        self.left(NAME, rect(44.0, 0.0, 200.0, TOP), 13.0, 600, c.text);
        let max = if self.s.zoomed { g::BACK } else { g::MAX };
        for (i, (glyph, act)) in [(g::CLOSE, Act::Close), (max, Act::Max), (g::MIN, Act::Min)].into_iter().enumerate() {
            let r = rect(w - 46.0 * (i + 1) as f32, 0.0, 46.0, 34.0);
            let (hot, red) = (self.on(act), act == Act::Close);
            if hot {
                self.p.fill(r, 0.0, if red { Color { r: 0.77, g: 0.17, b: 0.11, a: 1.0 } } else { c.track });
            }
            self.p.icon(glyph, r, 10.0, if hot && red { Color::WHITE } else { c.text });
            self.spots.push((r, act));
        }
        // Only where there are lists to search.
        if self.s.tab != Tab::Performance {
            let room = w - 150.0 - 250.0;
            let q = rect(250.0 + (room - 330.0).max(0.0) / 2.0, 8.0, room.clamp(0.0, 330.0), 32.0);
            self.p.fill(q, 11.0, c.well);
            self.p.icon(g::SEARCH, rect(q.x + 8.0, q.y, 20.0, q.h), 13.0, c.dim);
            let t = rect(q.x + 34.0, q.y, q.w - 66.0, q.h);
            let f = &self.s.filter;
            if f.is_empty() {
                self.left("Einfach tippen, um zu suchen", t, 13.0, 400, c.faint);
            } else {
                self.p.stroke(q, 11.0, 1.5, c.accent);
                self.left(f, t, 13.0, 400, c.text);
                let x = self.p.measure(f, 13.0, 400).min(t.w);
                self.p.fill(rect(t.x + x + 1.0, t.cy() - 8.0, 1.5, 16.0), 0.7, c.accent);
                let r = rect(q.right() - 30.0, q.y, 28.0, q.h);
                self.p.icon(g::CLEAR, r, 10.0, if self.on(Act::Clear) { c.text } else { c.dim });
                self.spots.push((r, Act::Clear));
            }
        }
        for (i, (tab, name, glyph)) in TABS.into_iter().enumerate() {
            let r = rect(EDGE, TOP + i as f32 * 42.0, SIDE - 2.0 * EDGE, 38.0);
            let (now, act) = (self.s.tab == tab, Act::Tab(tab));
            if now {
                self.p.fill(r, 12.0, c.accent.alpha(0.22));
                self.p.fill(rect(r.x, r.cy() - 8.0, 3.0, 16.0), 1.5, c.accent);
            } else if self.on(act) {
                self.p.fill(r, 12.0, c.glow);
            }
            self.p.icon(glyph, rect(r.x + 12.0, r.y, 20.0, r.h), 15.0, if now { c.accent } else { c.dim });
            self.left(name, rect(r.x + 42.0, r.y, r.w - 48.0, r.h), 13.5, if now { 600 } else { 400 }, c.text);
            self.spots.push((r, act));
        }
        // Small windows have no room for it.
        let r = rect(EDGE + 4.0, h - 94.0 - 96.0, SIDE - 2.0 * EDGE - 8.0, 88.0);
        if self.s.old && r.y >= TOP + TABS.len() as f32 * 42.0 {
            let style = TextStyle { size: 11.5, weight: 400, align: Align::Left, color: c.dim, wrap: true };
            self.p.text("Diese Version ist veraltet. Schließe sie und öffne Smooth Task Manager einmal über das Startmenü.", r, style);
        }
        self.button(rect(EDGE, h - 94.0, SIDE - 2.0 * EDGE, 36.0), "Neuer Task", Act::Start, false, true);
        let r = rect(EDGE, h - 50.0, SIDE - 2.0 * EDGE, 38.0);
        if self.s.admin {
            self.p.icon(g::SHIELD, rect(r.x + 12.0, r.y, 20.0, r.h), 14.0, c.accent);
            self.left("Administrator", rect(r.x + 42.0, r.y, r.w - 48.0, r.h), 12.0, 400, c.dim);
        } else {
            self.button(r, "Als Admin starten", Act::Elevate, true, true);
        }
    }

    fn table(&mut self, card: Rect) {
        let (c, s) = (self.c, self.s);
        let head = rect(card.x, card.y, card.w, HEAD);
        match s.tab {
            Tab::Processes | Tab::Users => self.process_head(head),
            Tab::Details => self.heads(head, &DETAILS),
            Tab::Past => self.heads(head, &PAST),
            Tab::Startup => {
                self.left("Name", head.inset(18.0, 0.0), 12.0, 600, c.dim);
                self.text("Gilt für", rect(head.right() - 250.0, head.y, 110.0, HEAD), 12.0, 600, c.dim, Align::Left);
                self.text("Startet mit Windows", rect(head.right() - 148.0, head.y, 130.0, HEAD), 12.0, 600, c.dim, Align::Right);
            }
            _ => {
                let [name, title, pid, state] = service_columns(head);
                for (t, r, a) in [("Name", name, Align::Left), ("Beschreibung", title, Align::Left), ("PID", pid, Align::Right), ("Status", state, Align::Left)] {
                    self.text(t, r, 12.0, 600, c.dim, a);
                }
            }
        }
        let list = s.list();
        self.p.fill(rect(card.x, list.y - 1.0, card.w, 1.0), 0.0, c.line);
        self.p.fill(rect(card.x, list.bottom(), card.w, 1.0), 0.0, c.line);
        self.p.clip(list);
        // Only what can be seen.
        let first = (s.scroll / ROW) as usize;
        let count = (list.h / ROW) as usize + 2;
        for (i, row) in s.rows.iter().enumerate().skip(first).take(count) {
            let r = rect(list.x, list.y + i as f32 * ROW - s.scroll, list.w, ROW);
            let pick = s.pick_of(*row);
            if let Some(p) = pick {
                let act = Act::Pick(p);
                let seen = rect(r.x, r.y.max(list.y), r.w, r.bottom().min(list.bottom()) - r.y.max(list.y));
                self.spots.push((seen, act));
                if s.pick == pick {
                    self.p.fill(r.inset(6.0, 1.0), 9.0, c.accent.alpha(0.30));
                } else if self.on(act) {
                    self.p.fill(r.inset(6.0, 1.0), 9.0, c.glow);
                }
            }
            match *row {
                Row::Part(kind, n) => {
                    let name = match kind {
                        Kind::App => "Apps",
                        Kind::Background => "Hintergrundprozesse",
                        Kind::Windows => "Windows-Prozesse",
                    };
                    self.left(&format!("{name} ({n})"), rect(r.x + 18.0, r.y + 4.0, r.w, ROW - 4.0), 12.5, 600, c.accent);
                }
                Row::Group(i) => self.group(r, &s.groups[i]),
                Row::Process(pid) if s.tab == Tab::Details => self.detail(r, pid),
                Row::Process(pid) => self.process(r, pid),
                Row::Past(i) => {
                    if let Some(u) = s.used().get(i) {
                        self.used(r, u);
                    }
                }
                Row::Person(i) => self.person(r, &s.people[i]),
                Row::Item(i) => self.item(r, i),
                Row::Service(i) => self.service(r, &s.services[i]),
            }
        }
        self.p.unclip();
        if s.rows.is_empty() {
            self.text(s.nothing(), list, 13.0, 400, c.faint, Align::Center);
        }
        let most = s.most_scroll();
        if most > 0.0 {
            let h = (list.h * list.h / (most + list.h)).max(28.0);
            self.p.fill(rect(list.right() - 5.0, list.y + (list.h - h) * s.scroll / most, 3.0, h), 1.5, c.faint);
        }
        self.foot(rect(card.x, list.bottom(), card.w, FOOT));
    }
    pub fn numbers(r: Rect) -> [Rect; 5] {
        let mut x = r.right() - 10.0;
        let mut out = [r; 5];
        for (o, n) in out.iter_mut().zip(NUMBERS).rev() {
            x -= n.2;
            *o = rect(x, r.y, n.2, r.h);
        }
        out
    }
    fn process_head(&mut self, head: Rect) {
        let (c, s) = (self.c, self.s);
        let cells = Self::numbers(head);
        let (used, total) = s.perf.memory();
        let sums = [
            model::percent(s.perf.cpu.last()),
            format!("{:.0} %", used as f64 * 100.0 / total.max(1) as f64),
            format!("{:.0} %", s.perf.disk() * 100.0),
            model::bits(s.perf.net()),
            format!("{:.0} %", s.gpu.load() * 100.0),
        ];
        let name = rect(head.x + 18.0, head.y, cells[0].x - head.x - 18.0, head.h);
        let arrow = |by: Column| (s.sort.0 == by).then_some(if s.sort.1 { g::DOWN } else { g::UP });
        for (r, act) in cells.iter().zip(NUMBERS).map(|(r, n)| (*r, Act::Sort(n.0))).chain([(name, Act::Sort(Column::Name))]) {
            if self.on(act) {
                self.p.fill(r.inset(2.0, 4.0), 8.0, c.glow);
            }
            self.spots.push((r, act));
        }
        self.left("Name", name, 12.0, 600, c.dim);
        if let Some(a) = arrow(Column::Name) {
            self.p.icon(a, rect(name.x + 38.0, name.y, 12.0, name.h), 8.0, c.accent);
        }
        for ((r, n), sum) in cells.iter().zip(NUMBERS).zip(sums) {
            let now = arrow(n.0);
            self.text(&sum, rect(r.x, r.y + 5.0, r.w - 10.0, 20.0), 14.0, 600, c.text, Align::Right);
            self.text(n.1, rect(r.x, r.y + 24.0, r.w - 10.0, 16.0), 11.0, 400, if now.is_some() { c.accent } else { c.dim }, Align::Right);
            if let Some(a) = now {
                let w = self.p.measure(n.1, 11.0, 400);
                self.p.icon(a, rect(r.right() - 26.0 - w, r.y + 24.0, 12.0, 16.0), 7.0, c.accent);
            }
        }
    }
    /// The busier, the bluer.
    pub fn usage(&self, r: Rect, u: &Use) {
        let c = self.c;
        let total = self.s.perf.memory().1.max(1) as f32;
        let heat = [u.cpu.sqrt(), (u.mem as f32 / total * 6.0).min(1.0).sqrt(), ((u.disk / 50e6) as f32).min(1.0).sqrt(), ((u.net / 6e6) as f32).min(1.0).sqrt(), u.gpu.sqrt()];
        let texts = [model::percent(u.cpu), model::mb(u.mem), model::rate(u.disk), model::bits(u.net), model::percent(u.gpu)];
        for ((r, k), t) in Self::numbers(r).iter().zip(heat).zip(texts) {
            self.p.fill(rect(r.x + 1.0, r.y, r.w - 2.0, r.h), 0.0, c.accent.alpha(0.05 + 0.42 * k));
            let quiet = t.starts_with("0 ");
            self.text(&t, rect(r.x, r.y, r.w - 10.0, r.h), 12.5, 400, if quiet { c.dim } else { c.text }, Align::Right);
        }
    }
    pub fn picture(&self, program: Option<u32>, r: Rect) {
        match program.and_then(|n| self.s.programs.list.get(n as usize)?.icon.as_ref()) {
            Some(i) => self.p.image_fit(i, r, 1.0),
            None => self.p.icon(g::APP, r, 14.0, self.c.faint),
        }
    }
    fn group(&mut self, r: Rect, q: &Group) {
        let c = self.c;
        self.usage(r, &q.sum);
        let end = Self::numbers(r)[0].x - 8.0;
        let many = q.pids.len() > 1;
        if many {
            let (act, t) = (Act::Unfold(q.program), rect(r.x + 8.0, r.y, 24.0, r.h));
            let glyph = if self.s.unfolded.contains(&q.program) { g::DOWN } else { g::RIGHT };
            self.p.icon(glyph, t, 9.0, if self.on(act) { c.accent } else { c.dim });
            let list = self.s.list();
            if t.cy() > list.y && t.cy() < list.bottom() {
                self.spots.push((t, act));
            }
        }
        self.picture(Some(q.program), rect(r.x + 34.0, r.cy() - 9.0, 18.0, 18.0));
        let name = if many { format!("{} ({})", q.title, q.pids.len()) } else { q.title.to_string() };
        let eco = q.pids.iter().any(|p| self.s.procs.all.get(p).is_some_and(|p| p.eco));
        let room = if eco { 86.0 } else { 62.0 };
        self.left(&name, rect(r.x + 62.0, r.y, end - r.x - room, r.h), 13.0, 400, c.text);
        if eco {
            self.leaf(r, end);
        }
    }
    /// The sign of efficiency mode, as Windows has it.
    fn leaf(&self, r: Rect, end: f32) {
        self.p.icon(g::LEAF, rect(end - 20.0, r.y, 18.0, r.h), 12.0, self.c.accent);
    }
    fn process(&mut self, r: Rect, pid: u32) {
        let Some(p) = self.s.procs.all.get(&pid) else { return };
        self.usage(r, &p.usage);
        let end = Self::numbers(r)[0].x - 8.0;
        let id = format!("PID {pid}");
        let w = self.p.measure(&id, 11.5, 400);
        self.left(self.s.hosts.get(&pid).unwrap_or(&p.name), rect(r.x + 62.0, r.y, end - r.x - 74.0 - w, r.h), 12.5, 400, self.c.dim);
        self.text(&id, rect(end - w - 4.0, r.y, w + 4.0, r.h), 11.5, 400, self.c.faint, Align::Right);
    }
    fn item(&mut self, r: Rect, n: usize) {
        let (c, i) = (self.c, &self.s.items[n]);
        self.picture(i.program, rect(r.x + 18.0, r.cy() - 9.0, 18.0, 18.0));
        self.left(&i.name, rect(r.x + 46.0, r.y, r.w - 310.0, r.h), 13.0, 400, if i.on { c.text } else { c.dim });
        self.left(if i.all_users { "Alle Benutzer" } else { "Nur dich" }, rect(r.right() - 250.0, r.y, 110.0, r.h), 12.0, 400, c.dim);
        let t = rect(r.right() - 54.0, r.cy() - 10.0, 36.0, 20.0);
        self.left(if i.on { "Ein" } else { "Aus" }, rect(t.x - 34.0, r.y, 30.0, r.h), 12.0, 400, c.dim);
        self.p.fill(t, 10.0, if i.on { c.accent } else { c.track });
        self.p.circle(if i.on { t.right() - 10.0 } else { t.x + 10.0 }, t.cy(), 7.0, if i.on { c.on_accent } else { c.dim });
        let list = self.s.list();
        if t.cy() > list.y && t.cy() < list.bottom() {
            self.spots.push((t.inset(-4.0, -4.0), Act::Flip(n)));
        }
    }
    fn service(&mut self, r: Rect, s: &Service) {
        let c = self.c;
        let [name, title, pid, state] = service_columns(r);
        self.left(&s.name, name, 13.0, 400, c.text);
        self.left(&s.title, title, 12.5, 400, c.dim);
        if s.pid > 0 {
            self.text(&s.pid.to_string(), pid, 12.5, 400, c.dim, Align::Right);
        }
        let (word, dot) = match s.state {
            Run::Running => ("Wird ausgeführt", c.accent),
            Run::Stopped => ("Beendet", c.track),
            Run::Paused => ("Angehalten", c.warn),
            Run::Changing => ("Moment …", c.warn),
        };
        self.p.circle(state.x + 4.0, state.cy(), 3.5, dot);
        self.left(word, rect(state.x + 14.0, state.y, state.w - 14.0, state.h), 12.5, 400, if s.state == Run::Stopped { c.faint } else { c.text });
    }
    fn foot(&mut self, r: Rect) {
        let (c, s) = (self.c, self.s);
        let mut x = r.right() - 12.0;
        let mut place = |w: f32| {
            x -= w;
            let q = rect(x, r.cy() - 17.0, w, 34.0);
            x -= 8.0;
            q
        };
        let count = match s.tab {
            Tab::Processes | Tab::Details => {
                self.button(place(124.0), "Task beenden", Act::End, true, !s.picked().is_empty());
                self.button(place(138.0), "Effizienzmodus", Act::Eco, false, !s.picked().is_empty());
                self.button(place(140.0), "Dateipfad öffnen", Act::Reveal, false, s.file().is_some());
                format!("{} Prozesse", model::whole(s.procs.all.len() as u64))
            }
            Tab::Users => {
                let on = matches!(s.pick, Some(Pick::Person(_)));
                self.button(place(112.0), "Abmelden", Act::LogOff, true, on);
                self.button(place(96.0), "Trennen", Act::Disconnect, false, on);
                format!("{} angemeldet", s.people.len())
            }
            Tab::Past => {
                self.button(place(140.0), "Dateipfad öffnen", Act::Reveal, false, s.file().is_some());
                if s.used().is_empty() {
                    String::new()
                } else {
                    format!("Dein Verlauf der letzten {:.0} Tage", crate::history::DAYS)
                }
            }
            Tab::Startup => {
                self.button(place(140.0), "Dateipfad öffnen", Act::Reveal, false, s.file().is_some());
                format!("{} von {} aktiv", s.items.iter().filter(|i| i.on).count(), s.items.len())
            }
            _ => {
                let able = match s.pick {
                    Some(Pick::Service(i)) if !s.busy => s.services.get(i).map(can).unwrap_or_default(),
                    _ => vec![],
                };
                for (d, w) in [(Do::Restart, 112.0), (Do::Stop, 96.0), (Do::Start, 96.0)] {
                    self.button(place(w), word(d), Act::Service(d), d == Do::Start, able.contains(&d));
                }
                format!("{} von {} laufen", s.services.iter().filter(|s| s.state == Run::Running).count(), s.services.len())
            }
        };
        self.left(&count, rect(r.x + 18.0, r.y, (x - r.x - 18.0).max(0.0), r.h), 12.5, 400, c.dim);
    }

    fn performance(&mut self, card: Rect) {
        let (c, s) = (self.c, self.s);
        let p = &s.perf;
        let (used, total) = p.memory();
        const CARD: f32 = 64.0;
        // Small screens get narrower cards.
        let side = rect(card.x + 8.0, card.y + 8.0, 214.0f32.min(card.w * 0.36), card.h - 16.0);
        self.p.clip(side);
        for i in 0..s.graphs() {
            let r = rect(side.x, side.y + i as f32 * (CARD + 4.0), side.w, CARD);
            if r.y >= side.bottom() {
                break;
            }
            let act = Act::Graph(i);
            if s.graph == i {
                self.p.fill(r, 12.0, c.accent.alpha(0.22));
            } else if self.on(act) {
                self.p.fill(r, 12.0, c.glow);
            }
            self.spots.push((r, act));
            let (title, value, h, top) = match self.which(i) {
                Which::Cpu => ("CPU".into(), model::percent(p.cpu.last()), &p.cpu, 1.0),
                Which::Memory => ("Arbeitsspeicher".into(), format!("{} / {}", model::size(used), model::size(total)), &p.mem, 1.0),
                Which::Drive(d) => (format!("Datenträger {} ({})", d.number, d.letters), model::percent(d.busy.last()), &d.busy, 1.0),
                Which::Card(n, g) => (format!("GPU {n}"), format!("{} · {}", model::percent(g.load.last()), g.name), &g.load, 1.0),
                Which::Adapter(a) => (a.name.clone(), format!("↓ {}", model::traffic(a.down.last() as f64)), &a.down, model::scale(a.down.peak() as f64 * 8.0, 1e5) as f32 / 8.0),
            };
            let g = rect(r.x + 10.0, r.y + 12.0, 58.0, 40.0);
            self.p.fill(g, 6.0, c.well);
            self.curve(g, h, top, c.accent, true, 1.2);
            self.left(&title, rect(r.x + 78.0, r.y + 12.0, r.w - 84.0, 20.0), 13.0, 600, c.text);
            self.left(&value, rect(r.x + 78.0, r.y + 32.0, r.w - 84.0, 18.0), 12.0, 400, c.dim);
        }
        self.p.unclip();

        let x = side.right() + 16.0;
        let main = rect(x, card.y + 14.0, card.right() - x - 18.0, card.h - 28.0);
        let pair = |a: &str, b: String| (a.to_string(), b);
        let page = p.now.PageSize as u64;
        let (title, about, unit, facts);
        let mut curves: Vec<(&History, Color, bool)> = vec![];
        let mut card = None;
        let mut top = 1.0;
        let mut most = "100 %".to_string();
        match self.which(s.graph) {
            Which::Cpu => {
                (title, about, unit) = ("CPU".to_string(), p.chip.clone(), "Auslastung".to_string());
                curves.push((&p.cpu, c.accent, true));
                facts = vec![
                    pair("Auslastung", model::percent(p.cpu.last())),
                    pair("Basistakt", format!("{},{:02} GHz", p.mhz / 1000, p.mhz % 1000 / 10)),
                    pair("Prozesse", model::whole(p.now.ProcessCount as u64)),
                    pair("Threads", model::whole(p.now.ThreadCount as u64)),
                    pair("Handles", model::whole(p.now.HandleCount as u64)),
                    pair("Kerne", p.cores.to_string()),
                    pair("Logische Prozessoren", p.threads.to_string()),
                    pair("Betriebszeit", model::uptime(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() })),
                ];
            }
            Which::Memory => {
                (title, about, unit) = ("Arbeitsspeicher".to_string(), model::size(total), "Speichernutzung".to_string());
                curves.push((&p.mem, c.accent, true));
                facts = vec![
                    pair("In Verwendung", model::size(used)),
                    pair("Verfügbar", model::size(total - used)),
                    pair("Zugesichert", format!("{} / {}", model::size(p.now.CommitTotal as u64 * page), model::size(p.now.CommitLimit as u64 * page))),
                    pair("Im Cache", model::size(p.now.SystemCache as u64 * page)),
                    pair("Ausgelagerter Pool", model::size(p.now.KernelPaged as u64 * page)),
                    pair("Nicht ausgelagerter Pool", model::size(p.now.KernelNonpaged as u64 * page)),
                ];
            }
            Which::Drive(d) => {
                (title, about, unit) = (format!("Datenträger {} ({})", d.number, d.letters), model::size(d.total), "Aktive Zeit".to_string());
                curves.push((&d.busy, c.accent, true));
                facts = vec![
                    pair("Aktive Zeit", model::percent(d.busy.last())),
                    pair("Lesen", model::rate(d.read.last() as f64)),
                    pair("Schreiben", model::rate(d.written.last() as f64)),
                    pair("Frei", model::size(d.free)),
                    pair("Kapazität", model::size(d.total)),
                ];
            }
            Which::Card(n, g) => {
                (title, about, unit) = (format!("GPU {n}"), g.name.clone(), String::new());
                most = String::new();
                card = Some(g);
                facts = vec![
                    pair("Auslastung", model::percent(g.load.last())),
                    pair("Dedizierter Speicher", format!("{} / {}", model::size(g.dedicated.0), model::size(g.dedicated.1))),
                    pair("Gemeinsamer Speicher", format!("{} / {}", model::size(g.shared.0), model::size(g.shared.1))),
                    pair("Temperatur", s.heat.map_or("–".into(), |t| format!("{t:.0} °C"))),
                    pair("Treiberversion", g.driver.clone()),
                ];
            }
            Which::Adapter(a) => {
                (title, about, unit) = (a.name.clone(), a.about.clone(), "Durchsatz".to_string());
                top = model::scale(a.down.peak().max(a.up.peak()) as f64 * 8.0, 1e5) as f32 / 8.0;
                most = model::traffic(top as f64);
                curves.extend([(&a.up, c.dim, false), (&a.down, c.accent, true)]);
                facts = vec![
                    pair("Empfangen", model::traffic(a.down.last() as f64)),
                    pair("Senden", model::traffic(a.up.last() as f64)),
                    pair("Verbindung", format!("{} MBit/s", model::whole(a.speed / 1_000_000))),
                ];
            }
        }
        let w = self.p.measure(&title, 22.0, 600);
        self.left(&title, rect(main.x, main.y, main.w, 32.0), 22.0, 600, c.text);
        self.text(&about, rect(main.x + w + 16.0, main.y + 4.0, main.w - w - 16.0, 28.0), 12.5, 400, c.dim, Align::Right);
        let line = rect(main.x, main.y + 38.0, main.w, 18.0);
        self.left(&unit, line, 11.5, 400, c.dim);
        self.text(&most, line, 11.5, 400, c.dim, Align::Right);
        // The facts below keep their room; the graph gets the rest.
        let across = ((main.w / 150.0) as usize).clamp(1, 4);
        let need = facts.len().div_ceil(across) as f32 * 50.0;
        let g = rect(main.x, line.bottom() + 4.0, main.w, (main.h - 38.0 - 18.0 - 4.0 - 26.0 - need).max(60.0));
        if let Some(d) = card {
            self.engines(rect(g.x, g.y - 22.0, g.w, g.h + 22.0), d);
        } else {
            self.graph(g, &curves, top);
        }
        let under = rect(g.x, g.bottom() + 2.0, g.w, 18.0);
        self.left("60 Sekunden", under, 11.0, 400, c.faint);
        self.text("jetzt", under, 11.0, 400, c.faint, Align::Right);
        let y = under.bottom() + 6.0;
        for (i, (k, v)) in facts.iter().enumerate() {
            let cell = main.w / across as f32;
            let r = rect(main.x + (i % across) as f32 * cell, y + (i / across) as f32 * 50.0, cell - 8.0, 44.0);
            self.left(k, rect(r.x, r.y, r.w, 18.0), 11.5, 400, c.dim);
            self.left(v, rect(r.x, r.y + 17.0, r.w, 24.0), 16.0, 600, c.text);
        }
    }
    fn graph(&self, g: Rect, curves: &[(&History, Color, bool)], top: f32) {
        let c = self.c;
        self.p.fill(g, 10.0, c.well);
        for i in 1..4 {
            self.p.fill(rect(g.x, g.y + g.h * i as f32 / 4.0, g.w, 1.0), 0.0, c.line);
            self.p.fill(rect(g.x + g.w * i as f32 / 4.0, g.y, 1.0, g.h), 0.0, c.line);
        }
        for (h, color, fill) in curves {
            self.curve(g, h, top, *color, *fill, 2.0);
        }
        self.p.stroke(g, 10.0, 1.0, c.accent.alpha(0.45));
    }
    /// The engines of a graphics card, two in a row, and its memory below.
    fn engines(&self, r: Rect, d: &Card) {
        const NAME: f32 = 18.0;
        let h = (r.h - 12.0) / 3.0;
        let named = |at: Rect, name: &str, value: &str, v: &History| {
            let line = rect(at.x, at.y, at.w, NAME);
            self.left(name, line, 11.5, 400, self.c.dim);
            self.text(value, line, 11.5, 600, self.c.text, Align::Right);
            self.graph(rect(at.x, at.y + NAME, at.w, at.h - NAME), &[(v, self.c.accent, true)], 1.0);
        };
        for (i, ((_, name), v)) in ENGINES.iter().zip(&d.engines).enumerate() {
            let w = (r.w - 12.0) / 2.0;
            let at = rect(r.x + (i % 2) as f32 * (w + 12.0), r.y + (i / 2) as f32 * (h + 6.0), w, h);
            named(at, name, &model::percent(v.last()), v);
        }
        let name = if d.main_memory() == d.dedicated { "Dedizierter GPU-Speicher" } else { "Gemeinsamer GPU-Speicher" };
        named(rect(r.x, r.y + 2.0 * (h + 6.0), r.w, h), name, &model::size(d.main_memory().1), &d.memory);
    }
    fn which(&self, i: usize) -> Which<'_> {
        let p = &self.s.perf;
        match i {
            1 => Which::Memory,
            i if i >= 2 && i - 2 < p.drives.len() => Which::Drive(&p.drives[i - 2]),
            i if i >= 2 + p.drives.len() => {
                let i = i - 2 - p.drives.len();
                let n = i.wrapping_sub(p.adapters.len());
                p.adapters.get(i).map(Which::Adapter).or_else(|| self.s.gpu.cards.get(n).map(|g| Which::Card(n, g))).unwrap_or(Which::Cpu)
            }
            _ => Which::Cpu,
        }
    }
    /// The newest value is at the right edge, also while there are only a few.
    fn curve(&self, r: Rect, h: &History, top: f32, color: Color, fill: bool, width: f32) {
        if h.0.len() < 2 {
            return;
        }
        let v: Vec<f32> = h.0.iter().map(|v| v / top).collect();
        let w = r.w * (v.len() - 1) as f32 / (KEEP - 1) as f32;
        self.p.chart(rect(r.right() - w, r.y + 1.0, w, r.h - 2.0), &v, width, color, fill);
    }

    fn said(&self, card: Rect) {
        let Some((t, _)) = &self.s.said else { return };
        let w = (self.p.measure(t, 13.0, 500) + 36.0).min(card.w - 24.0);
        let r = rect(card.cx() - w / 2.0, card.bottom() - FOOT - 50.0, w, 38.0);
        self.lifted(r, 19.0);
        self.text(t, r.inset(16.0, 0.0), 13.0, 500, self.c.text, Align::Center);
    }
    /// Something that lies on top of the page.
    pub fn lifted(&self, r: Rect, radius: f32) {
        for i in 1..5 {
            let d = i as f32 * 2.0;
            self.p.fill(r.inset(-d, -d).offset(0.0, 3.0), radius + d, Color::BLACK.alpha(0.07));
        }
        self.p.fill(r, radius, self.c.solid);
        self.p.fill(r, radius, self.c.track);
        self.p.stroke(r, radius, 1.0, self.c.rim);
    }
    fn menu(&mut self) {
        let Some(m) = &self.s.menu else { return };
        // A click anywhere else only closes it.
        self.spots.push((self.p.area(), Act::Nothing));
        let (w, h) = (214.0, m.entries.len() as f32 * 34.0 + 12.0);
        let r = rect(m.at.0.min(self.s.size.0 - w - 8.0).max(8.0), m.at.1.min(self.s.size.1 - h - 8.0).max(8.0), w, h);
        self.lifted(r, 14.0);
        for (i, (name, act)) in m.entries.iter().enumerate() {
            let e = rect(r.x + 6.0, r.y + 6.0 + i as f32 * 34.0, r.w - 12.0, 34.0);
            if self.on(*act) {
                self.p.fill(e, 9.0, self.c.accent.alpha(0.3));
            }
            self.left(name, e.inset(12.0, 0.0), 13.0, 400, self.c.text);
            if m.now == Some(*act) {
                self.p.circle(e.right() - 14.0, e.cy(), 3.5, self.c.accent);
            }
            self.spots.push((e, *act));
        }
    }
}
enum Which<'a> {
    Cpu,
    Memory,
    Drive(&'a crate::perf::Drive),
    Adapter(&'a crate::perf::Adapter),
    Card(usize, &'a Card),
}
fn service_columns(r: Rect) -> [Rect; 4] {
    let (state, pid) = (136.0, 60.0);
    let rest = (r.w - 18.0 - 12.0 - state - pid - 18.0).max(0.0);
    let name = rest * 0.4;
    let x = r.x + 18.0;
    [rect(x, r.y, name - 10.0, r.h), rect(x + name, r.y, rest - name, r.h), rect(x + rest, r.y, pid, r.h), rect(x + rest + pid + 18.0, r.y, state, r.h)]
}
