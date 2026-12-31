//! The pages that came later: what programs have used, who is signed in, every process by itself, and the window
//! that starts something.
use crate::model::{self, Column, Use};
use crate::procs::Proc;
use crate::view::{g, Act, Page, State, ROW};
use smooth_compose::Align;
use smooth_core::color::Color;
use smooth_core::{rect, Rect};

/// By what, its name, its room, and on which side.
pub type Col = (Column, &'static str, f32, Align);
/// The most important ones first: a narrow window shows fewer.
pub const DETAILS: [Col; 7] = [
    (Column::Pid, "PID", 66.0, Align::Right),
    (Column::Status, "Status", 128.0, Align::Left),
    (Column::Cpu, "CPU", 70.0, Align::Right),
    (Column::Memory, "Speicher", 96.0, Align::Right),
    (Column::User, "Benutzer", 124.0, Align::Left),
    (Column::Threads, "Threads", 72.0, Align::Right),
    (Column::Handles, "Handles", 78.0, Align::Right),
];
pub const PAST: [Col; 4] = [
    (Column::Time, "CPU-Zeit", 110.0, Align::Right),
    (Column::Total, "Netzwerk", 110.0, Align::Right),
    (Column::Received, "Empfangen", 110.0, Align::Right),
    (Column::Sent, "Gesendet", 110.0, Align::Right),
];
/// The places of those that fit beside the names.
fn places(r: Rect, cols: &[Col]) -> Vec<(Rect, Col)> {
    let mut left = r.w - 28.0 - 180.0;
    let n = cols
        .iter()
        .take_while(|c| {
            left -= c.2;
            left >= 0.0
        })
        .count();
    let mut x = r.right() - 10.0 - cols[..n].iter().map(|c| c.2).sum::<f32>();
    let mut out = vec![];
    for c in &cols[..n] {
        out.push((rect(x, r.y, c.2, r.h), *c));
        x += c.2;
    }
    out
}
/// Text in a cell keeps off its neighbours.
fn inner(r: Rect) -> Rect {
    rect(r.x + 14.0, r.y, r.w - 24.0, r.h)
}
/// Hours, minutes, seconds.
pub fn clock(s: u64) -> String {
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
pub fn status(p: &Proc) -> &'static str {
    match (p.stopped, p.eco) {
        (true, _) => "Angehalten",
        (_, true) => "Effizienzmodus",
        _ => "Wird ausgeführt",
    }
}

/// Everybody who is signed in, with what their processes use.
pub struct Person {
    pub session: u32,
    pub name: String,
    pub active: bool,
    pub sum: Use,
    pub pids: Vec<u32>,
}
/// What is being typed to be started.
#[derive(Default)]
pub struct Start {
    pub text: String,
    pub admin: bool,
}
pub struct Used {
    pub program: u32,
    pub cpu: u64,
    pub sent: u64,
    pub received: u64,
}
pub enum Story {
    Unasked,
    Loading,
    There(Vec<Used>),
    Failed(String),
}

impl State {
    pub fn used(&self) -> &[Used] {
        match &self.story {
            Story::There(v) => v,
            _ => &[],
        }
    }
    /// Why a list has nothing in it.
    pub fn nothing(&self) -> &str {
        match (&self.story, self.tab) {
            (Story::Loading, crate::view::Tab::Past) => "Verlauf wird gelesen …",
            (Story::Failed(e), crate::view::Tab::Past) => e,
            (Story::Unasked, crate::view::Tab::Past) => "Den App-Verlauf zeigt Windows nur Administratoren.",
            _ => "Nichts gefunden",
        }
    }
}

impl Page<'_, '_> {
    pub fn heads(&mut self, head: Rect, cols: &[Col]) {
        let (c, sort) = (self.c, self.s.sort);
        let all = places(head, cols);
        let end = all.first().map_or(head.right(), |a| a.0.x);
        let name = rect(head.x + 4.0, head.y, end - head.x - 4.0, head.h);
        for (r, (by, label, _, side)) in [(name, (Column::Name, "Name", 0.0, Align::Left))].into_iter().chain(all) {
            let act = Act::Sort(by);
            if self.on(act) {
                self.p.fill(r.inset(2.0, 7.0), 8.0, c.glow);
            }
            self.spots.push((r, act));
            let t = inner(r);
            let now = sort.0 == by;
            self.text(label, t, 12.0, 600, if now { c.accent } else { c.dim }, side);
            if now {
                let w = self.p.measure(label, 12.0, 600);
                let x = if side == Align::Right { t.right() - w - 16.0 } else { t.x + w + 4.0 };
                self.p.icon(if sort.1 { g::DOWN } else { g::UP }, rect(x, t.y, 12.0, t.h), 7.0, c.accent);
            }
        }
    }
    fn cells(&self, r: Rect, cols: &[Col], what: impl Fn(Column) -> String) -> f32 {
        let all = places(r, cols);
        for (q, (by, _, _, side)) in &all {
            let t = what(*by);
            let quiet = t.starts_with("0 ") || matches!(by, Column::Pid | Column::Status | Column::User);
            self.text(&t, inner(*q), 12.5, 400, if quiet { self.c.dim } else { self.c.text }, *side);
        }
        all.first().map_or(r.right(), |a| a.0.x)
    }
    fn named(&self, r: Rect, end: f32, program: u32, name: &str) {
        self.picture(Some(program), rect(r.x + 18.0, r.cy() - 9.0, 18.0, 18.0));
        self.left(name, rect(r.x + 46.0, r.y, end - r.x - 46.0, r.h), 13.0, 400, self.c.text);
    }
    pub fn detail(&mut self, r: Rect, pid: u32) {
        let Some(p) = self.s.procs.all.get(&pid) else { return };
        let end = self.cells(r, &DETAILS, |by| match by {
            Column::Pid => pid.to_string(),
            Column::Status => status(p).into(),
            Column::Cpu => model::percent(p.usage.cpu),
            Column::Memory => model::mb(p.usage.mem),
            Column::User => p.user.as_deref().unwrap_or("").into(),
            Column::Threads => model::whole(p.threads as u64),
            _ => model::whole(p.handles as u64),
        });
        self.named(r, end, p.program, &p.name);
    }
    pub fn used(&mut self, r: Rect, u: &Used) {
        let end = self.cells(r, &PAST, |by| match by {
            Column::Time => clock(u.cpu),
            Column::Total => model::mb(u.sent + u.received),
            Column::Received => model::mb(u.received),
            _ => model::mb(u.sent),
        });
        let title = self.s.programs.list.get(u.program as usize).map(|p| p.title.clone());
        self.named(r, end, u.program, title.as_deref().unwrap_or(""));
    }
    pub fn person(&mut self, r: Rect, p: &Person) {
        let c = self.c;
        self.usage(r, &p.sum);
        let end = Self::numbers(r)[0].x - 8.0;
        let (act, t) = (Act::Unfold(State::fold_of(p.session)), rect(r.x + 8.0, r.y, 24.0, r.h));
        let open = self.s.unfolded.contains(&State::fold_of(p.session));
        self.p.icon(if open { g::DOWN } else { g::RIGHT }, t, 9.0, if self.on(act) { c.accent } else { c.dim });
        let list = self.s.list();
        if t.cy() > list.y && t.cy() < list.bottom() {
            self.spots.push((t, act));
        }
        self.p.icon(g::PEOPLE, rect(r.x + 34.0, r.cy() - 9.0, 18.0, 18.0), 14.0, c.accent);
        let away = if p.active { "" } else { " – getrennt" };
        self.left(&format!("{} ({}){away}", p.name, p.pids.len()), rect(r.x + 62.0, r.y, end - r.x - 62.0, r.h), 13.0, 600, c.text);
    }
    /// The window that starts something, on top of everything else.
    pub fn start(&mut self) {
        let Some(l) = &self.s.start else { return };
        let (c, area) = (self.c, self.p.area());
        self.spots.push((area, Act::Nothing));
        self.p.fill(area, 0.0, Color::BLACK.alpha(0.45));
        let (w, h) = (460.0, 206.0);
        let r = rect(area.cx() - w / 2.0, area.cy() - h / 2.0, w, h);
        self.lifted(r, 18.0);
        let r = r.inset(22.0, 18.0);
        self.left("Neuen Task ausführen", rect(r.x, r.y, r.w, 24.0), 16.0, 600, c.text);
        let q = rect(r.x, r.y + 38.0, r.w, 36.0);
        self.p.fill(q, 11.0, c.well);
        self.p.stroke(q, 11.0, 1.5, c.accent);
        let t = q.inset(12.0, 0.0);
        if l.text.is_empty() {
            self.left("Programm, Ordner, Dokument oder Internetadresse", rect(t.x + 5.0, t.y, t.w, t.h), 13.0, 400, c.faint);
        }
        // The end is where one types, so that has to be seen.
        let mut seen = l.text.as_str();
        while self.p.measure(seen, 13.0, 400) > t.w - 4.0 {
            let mut rest = seen.chars();
            rest.next();
            seen = rest.as_str();
        }
        self.left(seen, t, 13.0, 400, c.text);
        self.p.fill(rect(t.x + self.p.measure(seen, 13.0, 400) + 1.0, t.cy() - 8.0, 1.5, 16.0), 0.7, c.accent);
        let line = rect(r.x, q.bottom() + 10.0, r.w, ROW);
        let k = rect(line.x, line.cy() - 10.0, 36.0, 20.0);
        self.p.fill(k, 10.0, if l.admin { c.accent } else { c.track });
        self.p.circle(if l.admin { k.right() - 10.0 } else { k.x + 10.0 }, k.cy(), 7.0, if l.admin { c.on_accent } else { c.dim });
        self.left("Mit Administratorrechten starten", rect(k.right() + 10.0, line.y, line.w, line.h), 13.0, 400, c.text);
        self.spots.push((line, Act::StartAdmin));
        let y = r.bottom() - 34.0;
        self.button(rect(r.right() - 110.0, y, 110.0, 34.0), "Ausführen", Act::StartGo, true, !l.text.trim().is_empty());
        self.button(rect(r.right() - 110.0 - 8.0 - 104.0, y, 104.0, 34.0), "Abbrechen", Act::StartNo, false, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_windows_show_fewer_columns() {
        let n = |w: f32| places(rect(0.0, 0.0, w, 10.0), &DETAILS).len();
        assert_eq!((n(850.0), n(100.0)), (DETAILS.len(), 0));
        assert!(n(672.0) >= 4);
        let all = places(rect(0.0, 0.0, 850.0, 10.0), &DETAILS);
        assert_eq!(all.last().unwrap().0.right(), 840.0);
        assert!(all[0].0.x >= 180.0);
    }
    #[test]
    fn long_times() {
        assert_eq!((clock(0), clock(3661), clock(360_000)), ("0:00:00".into(), "1:01:01".into(), "100:00:00".into()));
    }
}
