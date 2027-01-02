//! The pill's main panel: music, timer, things kept, the day.
use super::bar::{greeting, music_color};
use crate::state::*;
use crate::ui::*;
use smooth_compose::Align;
use smooth_core::date::{clock, countdown, minutes};
use smooth_core::i18n::{capital, long_date, month, tr, weekday_short};
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};

/// Start, end, title, place, and which of the own events it is.
type Entry = (i64, i64, String, String, Option<usize>);

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const LIST: f32 = 186.0;
/// Less than this of the list is not worth showing: two rows, or a to-do and its field.
const LIST_LEAST: f32 = 110.0;
const WEEK: f32 = 40.0;
const WEEK_LEAST: f32 = 28.0;
const EVENTS: usize = 4;
const EVENT: f32 = 40.0;

fn tabs(st: &State) -> Vec<Tab> {
    let h = &st.cfg.home;
    [(h.stash, Tab::Stash), (h.todo, Tab::Todo), (h.notifications, Tab::Notes)].into_iter().filter(|t| t.0).map(|t| t.1).collect()
}
/// The tab on show; the chosen one may have been switched off.
fn tab(st: &State) -> Option<Tab> {
    let t = tabs(st);
    t.iter().copied().find(|x| *x == st.tab).or(t.first().copied())
}
fn weeks(st: &State) -> usize {
    if !st.month {
        return 1;
    }
    let first = smooth_core::date::Date::new(st.day.y, st.day.m, 1);
    let start = first.week_start(st.cfg.general.week_starts_monday);
    ((first.days() - start.days()) as usize + first.month_len() as usize).div_ceil(7)
}
/// What of the panel there is room for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    media: bool,
    timer: bool,
    /// The height of the list under the tabs; `None` leaves out both.
    list: Option<f32>,
    /// The height of a week in the calendar.
    week: f32,
    /// Lines under the calendar.
    events: usize,
    height: f32,
}
/// A panel that is too high for the screen gives way where it hurts least: first the list, which scrolls
/// anyway, then the later events, then whole parts. The field at the bottom is always there.
fn plan(st: &State, room: f32) -> Plan {
    let h = &st.cfg.home;
    let weeks = weeks(st) as f32;
    let events = st.agenda(st.day).len().clamp(1, EVENTS);
    let all = Plan { media: h.media && st.track.is_some(), timer: h.timer, list: tab(st).map(|_| LIST), week: WEEK, events, height: 0.0 };
    let tall = |p: Plan| {
        let mut y = PAD + 50.0 + 12.0;
        if p.media {
            y += 116.0 + 10.0;
        }
        if p.timer {
            y += 52.0 + 10.0;
        }
        if let Some(list) = p.list {
            y += 36.0 + 10.0 + list + 10.0;
        }
        if h.calendar {
            y += 34.0 + 22.0 + weeks * p.week + 8.0 + p.events as f32 * EVENT + 8.0 + 40.0 + PAD - 4.0;
        }
        Plan { height: y, ..p }
    };
    let least = all.list.map(|_| LIST_LEAST);
    let (running, bare) = (all.timer && st.timer.is_some(), Plan { media: false, timer: false, ..all });
    // Somebody who opens the month wants to see it, and the list is one click away.
    let steps = if st.month && h.calendar {
        [all, Plan { list: None, ..all }, Plan { list: None, timer: running, ..all }, Plan { list: None, media: false, ..all }, Plan { list: None, ..bare }]
    } else {
        [all, Plan { timer: running, ..all }, Plan { media: false, ..all }, bare, Plan { list: None, ..bare }]
    };
    // A hair of tolerance: the glass may have been rounded.
    let fits = |p: &Plan| p.height <= room + 0.5;
    for p in steps {
        for events in (1..=events).rev() {
            let p = tall(Plan { events, list: p.list.and(least), ..p });
            if fits(&p) {
                let list = p.list.map(|l| (l + room - p.height).floor().clamp(l, LIST));
                return tall(Plan { list, ..p });
            }
        }
    }
    let last = Plan { list: None, events: 1, ..bare };
    let week = (WEEK - ((tall(last).height - room) / weeks).max(0.0)).floor().clamp(WEEK_LEAST, WEEK);
    Some(tall(Plan { week, ..last })).filter(fits).unwrap_or_else(|| tall(Plan { week, events: 0, ..last }))
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    // Above the bar there is less room than in its place.
    let room = if st.cfg.bar.floating_panels { crate::layout::popover(st, ctx, Rect::default(), (W, f32::MAX)).h } else { ctx.h - 24.0 };
    (W, plan(st, room).height.min(room))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let h = &st.cfg.home;
    let plan = plan(st, ui.p.area().h);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(50.0);
    a.cut_top(12.0);
    let set = head.cut_right(36.0);
    ui.icon_button(set.center(34.0, 34.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General)));
    if let Some(r) = st.update.newer() {
        let b = head.cut_right(36.0).center(30.0, 30.0);
        ui.p.fill(b, 15.0, c.accent.alpha(0.18));
        ui.p.icon(g::DOWNLOAD, b, 14.0, c.accent);
        ui.spot(b, &tr("Update to {}").replace("{}", &r.version.to_string()), 15.0, Act::Open(What::Update));
        head.cut_right(8.0);
    }
    let time = st.clock(minutes(st.now));
    let w = ui.p.measure(&time, 30.0, 600) + 6.0;
    ui.right(&time, head.cut_right(w), 30.0, 600, c.text);
    head.cut_right(10.0);
    ui.text(&greeting(st), rect(head.x, head.y + 2.0, head.w, 26.0), 19.0, 600, c.text);
    ui.text(&capital(&long_date(st.today())), rect(head.x, head.y + 28.0, head.w, 18.0), 12.5, 400, c.dim);

    if plan.media {
        media(ui, a.cut_top(116.0));
        a.cut_top(10.0);
    }
    if plan.timer {
        timer(ui, a.cut_top(52.0));
        a.cut_top(10.0);
    }
    if let (Some(on), Some(height)) = (tab(st), plan.list) {
        let items: Vec<_> = tabs(st)
            .into_iter()
            .map(|t| {
                let (name, n) = match t {
                    Tab::Stash => (tr("Stash"), 0),
                    Tab::Todo => (tr("To do"), st.todos.iter().filter(|t| !t.done).count()),
                    Tab::Notes => (tr("Notifications"), st.unread()),
                };
                (if n > 0 { format!("{name}  {n}") } else { name.to_string() }, t == on, Act::Tab(t))
            })
            .collect();
        ui.segments(a.cut_top(36.0), &items);
        a.cut_top(10.0);
        let mut list = a.cut_top(height);
        a.cut_top(10.0);
        if on == Tab::Todo {
            ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
            list.cut_bottom(6.0);
        }
        let rows = rows(st, on);
        if rows == 0 {
            match on {
                Tab::Stash => ui.empty(list, g::STASH, tr("Nothing here yet"), tr("What you copy waits here for you")),
                Tab::Todo => ui.empty(list, g::TODO, tr("All done"), tr("Write down what you must not forget")),
                Tab::Notes if st.notes_denied => {
                    ui.empty(rect(list.x, list.y, list.w, list.h - 40.0), g::BELL, tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"));
                    let b = rect(list.cx() - 80.0, list.bottom() - 44.0, 160.0, 32.0);
                    ui.button(b, None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-notifications".into()));
                }
                Tab::Notes => ui.empty(list, g::BELL, tr("No notifications"), tr("Enjoy the quiet")),
            }
        } else {
            let extra = if on == Tab::Todo { 0.0 } else { 34.0 };
            ui.out.body = Some((list, rows as f32 * row_height(on) + extra));
        }
    }
    if h.calendar {
        calendar(ui, a, &plan);
    }
}

fn media(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let tint = music_color(st);
    ui.p.fill_gradient(r, 18.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.07))], true);
    let mut a = r.inset(12.0, 12.0);
    let cover = a.cut_left(92.0);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, cover, 13.0, 1.0),
        None => {
            ui.p.fill(cover, 13.0, c.track);
            ui.picture(&IconRef::App(t.app.clone()), cover.center(44.0, 44.0));
        }
    }
    a.cut_left(14.0);
    let mut top = a.cut_top(40.0);
    if t.sources > 1 {
        let b = top.cut_right(30.0);
        ui.icon_button(rect(b.x, b.y, 28.0, 28.0), g::CAST, tr("Another player"), Act::Media(smooth_platform::media::Cmd::Other));
    }
    ui.text(&t.title, rect(top.x, top.y, top.w, 21.0), 14.5, 600, c.text);
    // A film has none.
    if !t.artist.is_empty() {
        ui.text(&t.artist, rect(top.x, top.y + 20.0, top.w, 18.0), 12.5, 400, c.dim);
    }
    let mut keys = a.cut_bottom(32.0);
    let now = t.now();
    if t.duration > 0.0 {
        let line = rect(a.x, a.y + 3.0, a.w, 14.0);
        let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
        let v = (now / t.duration) as f32;
        ui.p.fill(bar, 2.0, c.track);
        ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), 2.0, tint);
        if t.can_seek {
            ui.p.circle(bar.x + bar.w * v, bar.cy(), 5.0, tint.mix(c.text, 0.3));
            let s = ui.spot(line, tr("Position"), 0.0, Act::Slide(Slide::Seek));
            s.role = Role::Slider;
            s.glow = None;
            s.value = v;
        }
        let w = 56.0;
        ui.text(&countdown(now as i64), keys.cut_left(w), 11.5, 400, c.dim);
        ui.right(&countdown(t.duration as i64), keys.cut_right(w), 11.5, 400, c.dim);
    }
    use smooth_platform::media::Cmd;
    transport_keys(ui, keys, t.playing, t.can_prev.then_some(Cmd::Prev), Some(Cmd::Toggle), t.can_next.then_some(Cmd::Next));
}

pub(super) fn transport_keys(
    ui: &mut Ui,
    keys: Rect,
    playing: bool,
    prev: Option<smooth_platform::media::Cmd>,
    toggle: Option<smooth_platform::media::Cmd>,
    next: Option<smooth_platform::media::Cmd>,
) {
    let c = ui.c;
    let m = keys.center(128.0, 32.0);
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| rect(m.x + x, m.y, 32.0, 32.0));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next {
        ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd));
    }
}

fn timer(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(10.0, 9.0);
    if let Some(t) = &st.timer {
        let left = t.left().as_secs_f32();
        let ring = a.cut_left(34.0);
        ui.p.ring(ring.cx(), ring.cy(), 13.0, 3.2, left / t.total.max(1) as f32, c.accent, c.track);
        a.cut_left(10.0);
        ui.text(&countdown(left.ceil() as i64), a.cut_left(86.0), 20.0, 600, c.text);
        ui.icon_button(a.cut_right(34.0), g::CLOSE, tr("End"), Act::TimerStop);
        a.cut_right(4.0);
        let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
        ui.icon_button(a.cut_right(34.0), gl, l, Act::TimerPause);
        ui.text(if t.focus { tr("Focus: alerts are quiet") } else { tr("Timer") }, a, 12.5, 400, c.dim);
        return;
    }
    let focus = a.cut_right(118.0);
    let m = st.cfg.home.focus_minutes;
    ui.button(focus, Some(g::FOCUS), &format!("{} {m}", tr("Focus")), Kind::Primary, Act::Focus);
    a.cut_right(8.0);
    for n in [15, 5] {
        ui.button(a.cut_right(if n > 9 { 62.0 } else { 55.0 }), None, &format!("{n} min"), Kind::Normal, Act::Timer(n * 60)).label = format!("{} {n} min", tr("Timer"));
        a.cut_right(6.0);
    }
    ui.spot(a, tr("Set a timer"), 10.0, Act::Field(Field::Timer)).role = Role::Field;
    ui.p.icon(g::TIMER, a.cut_left(20.0), 15.0, c.dim);
    a.cut_left(6.0);
    ui.edit(a, Field::Timer, tr("Timer: 1h 30…"), 13.0);
}

fn rows(st: &State, t: Tab) -> usize {
    match t {
        Tab::Stash => st.stash.items.len(),
        Tab::Todo => st.todos.len(),
        Tab::Notes => st.notes.len(),
    }
}
fn row_height(t: Tab) -> f32 {
    match t {
        Tab::Stash => 46.0,
        Tab::Todo => 36.0,
        Tab::Notes => 62.0,
    }
}
pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} min", s / 60),
        3600..=86399 => format!("{} h", s / 3600),
        _ => smooth_core::i18n::plural((s / 86400) as u64, "day", "days", ["dzień", "dni", "dni"]),
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = tab(st) else { return };
    let mut a = ui.p.area();
    let h = row_height(t);
    match t {
        Tab::Stash => {
            for i in &st.stash.items {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let title = super::clips::title(i);
                let sub = if matches!(i.kind, StashKind::Code { .. }) { super::clips::about(i) } else { String::new() };
                let s = ui.spot(hit, &format!("{}: {title}", tr("Copy")), 12.0, Act::StashCopy(i.id));
                s.alt = Act::Open(What::Menu(Menu::Stash(i.id)));
                s.take = Some(i.id);
                r.cut_left(6.0);
                super::clips::tile(ui, i, r.cut_left(34.0).center(34.0, 34.0), 9.0);
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Delete"), Act::StashDelete(i.id));
                if i.pinned {
                    ui.p.icon(g::PIN, r.cut_right(20.0), 12.0, c.accent);
                }
                ui.right(&ago(st, i.at), r.cut_right(58.0), 11.5, 400, c.faint);
                r.cut_right(8.0);
                if sub.is_empty() {
                    ui.text(&title, r, 13.0, 400, c.text);
                } else {
                    ui.text(&title, rect(r.x, r.y + 5.0, r.w, 20.0), 14.0, 600, c.text);
                    ui.text(&sub, rect(r.x, r.y + 24.0, r.w, 16.0), 11.5, 400, c.dim);
                }
            }
            let [more, clear] = a.center(a.w.min(340.0), 28.0).columns(2, 8.0)[..] else { return };
            ui.button(more, None, tr("Show everything"), Kind::Quiet, Act::Open(What::Clips));
            ui.button(clear, None, tr("Clear everything"), Kind::Quiet, Act::StashClear);
        }
        Tab::Todo => {
            for (i, t) in st.todos.iter().enumerate() {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let s = ui.spot(hit, &t.text, 10.0, Act::TodoDone(i));
                s.role = Role::Toggle(t.done);
                r.cut_left(8.0);
                let b = r.cut_left(20.0).center(18.0, 18.0);
                if t.done {
                    ui.p.fill(b, 6.0, c.accent);
                    ui.p.icon(g::CHECK, b, 11.0, c.on_accent);
                } else {
                    ui.p.stroke(b, 6.0, 1.6, c.faint);
                }
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::TodoDelete(i));
                ui.text(&t.text, r, 13.0, 400, if t.done { c.faint } else { c.text });
            }
        }
        Tab::Notes => {
            for n in &st.notes {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                ui.spot(hit, &format!("{}: {}. {}", n.app, n.title, n.body), 12.0, Act::NoteOpen(n.id));
                r.cut_left(8.0);
                ui.sender(n, r.cut_left(34.0).center(32.0, 32.0));
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
                ui.right(&ago(st, n.at), rect(r.right() - 60.0, r.y + 8.0, 56.0, 16.0), 11.5, 400, c.faint);
                ui.text(&n.title.replace('\n', " "), rect(r.x, r.y + 6.0, r.w - 64.0, 20.0), 13.0, 600, c.text);
                let body = if n.body.is_empty() { n.app.clone() } else { n.body.replace('\n', " ") };
                ui.p.text(&body, rect(r.x, r.y + 25.0, r.w, 32.0), smooth_compose::TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
            }
            ui.button(a.center(170.0, 28.0), None, tr("Clear everything"), Kind::Quiet, Act::NotesClear);
        }
    }
}

fn calendar(ui: &mut Ui, mut a: Rect, plan: &Plan) {
    let (st, c) = (ui.st, ui.c);
    let monday = st.cfg.general.week_starts_monday;
    let today = st.today();
    let mut head = a.cut_top(34.0);
    let step = |n: i64| Act::Day(if st.month { st.day.add_months(n as i32) } else { st.day.add(n * 7) });
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), step(1));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), step(-1));
    if st.day != today {
        ui.button(head.cut_right(68.0).inset(2.0, 3.0), None, tr("Today"), Kind::Normal, Act::Day(today));
    }
    let title = format!("{} {}", month(st.day.m), st.day.y);
    let w = ui.p.measure(&title, 14.0, 600) + 34.0;
    let mut t = head.cut_left(w);
    ui.spot(t.inset(-4.0, 3.0), tr("Whole month"), 9.0, Act::Month).role = Role::Toggle(st.month);
    ui.p.icon(g::DOWN, t.cut_right(20.0), 10.0, c.dim);
    ui.text(&title, t, 14.0, 600, c.text);

    let first = if st.month { smooth_core::date::Date::new(st.day.y, st.day.m, 1) } else { st.day }.week_start(monday);
    let names = a.cut_top(22.0).columns(7, 4.0);
    for (i, r) in names.into_iter().enumerate() {
        ui.center(weekday_short(first.add(i as i64).weekday()).trim_end_matches('.'), r, 11.5, 400, c.faint);
    }
    for week in 0..weeks(st) {
        for (i, r) in a.cut_top(plan.week).inset(0.0, 1.0).columns(7, 4.0).into_iter().enumerate() {
            let d = first.add((week * 7 + i) as i64);
            let on = d == st.day;
            let side = r.h - 2.0;
            let q = r.center(side, side);
            if on {
                ui.p.fill(q, 12.0, c.accent);
            } else if d == today {
                ui.p.stroke(q, 12.0, 1.5, c.accent);
            }
            let col = if on {
                c.on_accent
            } else if st.month && d.m != st.day.m {
                c.faint
            } else {
                c.text
            };
            ui.center(&d.d.to_string(), rect(q.x, q.y - 1.0, q.w, q.h - 4.0), 13.5, 600, col);
            for k in 0..st.agenda(d).len().min(3) {
                let n = st.agenda(d).len().min(3) as f32;
                ui.p.circle(q.cx() + (k as f32 - (n - 1.0) / 2.0) * 5.0, q.bottom() - 6.5, 1.7, if on { c.on_accent } else { c.accent });
            }
            ui.spot(q, &long_date(d), 12.0, Act::Day(d)).role = Role::Radio(on);
        }
    }
    a.cut_top(8.0);
    let list = st.agenda(st.day);
    if list.is_empty() && plan.events > 0 {
        ui.text(tr("Nothing planned"), a.cut_top(EVENT).inset(4.0, 0.0), 13.0, 400, c.dim);
    }
    let all_day = |(start, end, _, _, own): &Entry| end - start >= 86400 || minutes(*start) == 0 && (own.is_some() || end > start && minutes(*end) == 0);
    let past = |e: &Entry| if all_day(e) { st.day < today } else { e.1.max(e.0) < st.now };
    // With too little room for the day, what is over goes first.
    let skip = if plan.events < list.len().min(EVENTS) { list.iter().position(|e| !past(e)).unwrap_or(0).min(list.len() - plan.events) } else { 0 };
    for (i, e) in list.iter().skip(skip).take(plan.events).enumerate() {
        let (start, _, title, place, own) = e;
        let (all_day, past) = (all_day(e), past(e));
        let mut r = a.cut_top(EVENT).inset(0.0, 2.0);
        ui.p.fill(r, 11.0, c.card);
        ui.p.fill(rect(r.x + 7.0, r.y + 8.0, 3.0, r.h - 16.0), 1.5, if past { c.faint } else { c.accent });
        r.cut_left(18.0);
        let when = if all_day { tr("All day").to_string() } else { clock(minutes(*start), st.h24()) };
        ui.text(&when, r.cut_left(62.0), 12.5, 600, c.dim);
        if let Some(k) = own {
            ui.icon_button(r.cut_right(32.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::EventDelete(*k));
        }
        if i + 1 == plan.events && list.len() > plan.events {
            ui.right(&format!("+{}", list.len() - plan.events), r.cut_right(34.0).inset(6.0, 0.0), 12.0, 600, c.dim);
        }
        let w = ui.p.measure(title, 13.0, 400).min(r.w);
        ui.text(title, r, 13.0, 400, if past { c.dim } else { c.text });
        if !place.is_empty() && r.w - w > 60.0 {
            ui.text(place, rect(r.x + w + 10.0, r.y, r.w - w - 18.0, r.h), 12.0, 400, c.faint);
        }
    }
    a.cut_top(8.0);
    let hint = if st.day == today { tr("Add to today: lunch 13:00") } else { tr("Add to this day: lunch 13:00") };
    ui.field(a.cut_top(40.0), Field::Agenda, hint, Some(g::ADD), 13.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::store::OwnEvent;

    fn day(events: usize) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, german: false, accent: None };
        let mut st = State::new(Default::default(), look);
        // A month that needs six weeks.
        st.day = smooth_core::date::Date::new(2026, 8, 14);
        st.now = st.day.at(0);
        st.own = (0..events).map(|i| OwnEvent { title: "x".into(), start: st.day.at(600 + i as i64) }).collect();
        st.track = Some(smooth_platform::media::Track {
            app: String::new(),
            title: "x".into(),
            artist: String::new(),
            cover: None,
            playing: true,
            position: 0.0,
            duration: 0.0,
            at: std::time::Instant::now(),
            can_next: false,
            can_prev: false,
            can_seek: false,
            sources: 1,
        });
        st
    }
    fn on(st: &State, h: f32) -> f32 {
        size(st, Ctx { apps: 0, monitor: 1, w: 1920.0, h }).1
    }

    #[test]
    fn nothing_changes_where_there_is_room() {
        for (events, height) in [(0, 716.0), (3, 796.0), (4, 836.0), (9, 836.0)] {
            let mut st = day(events);
            assert_eq!(on(&st, 1080.0), height);
            assert_eq!(on(&st, height + 24.0), height);
            st.month = true;
            assert_eq!(on(&st, 1080.0), height + 200.0);
            let p = plan(&st, 1056.0);
            assert!(p.media && p.timer && p.list == Some(LIST) && p.week == WEEK);
        }
    }
    #[test]
    fn a_low_screen_squeezes_nothing() {
        for (events, month, floating) in (0..10).flat_map(|n| [(n, false, false), (n, true, false), (n, false, true), (n, true, true)]) {
            let mut st = day(events);
            (st.month, st.cfg.bar.floating_panels) = (month, floating);
            // From 1280×720 at 150 % up.
            for h in 480..1100 {
                let h = h as f32;
                let high = on(&st, h);
                let room = if floating { h - 74.0 } else { h - 24.0 };
                assert!(high <= room, "{events} events, month {month}, {h}: {high}");
                let p = plan(&st, high);
                assert_eq!(p.height, high, "what is drawn is what was measured");
                assert!(p.week >= WEEK_LEAST && p.list.is_none_or(|l| (LIST_LEAST..=LIST).contains(&l)));
                assert!(h < 540.0 || p.events > 0);
            }
        }
    }
    #[test]
    fn the_list_gives_way_before_the_events_and_those_before_whole_parts() {
        // 1920×1080 at 150 %.
        let p = plan(&day(3), 696.0);
        assert_eq!((p.media, p.timer, p.list, p.events), (true, true, Some(126.0), 2));
        let p = plan(&day(1), 696.0);
        assert_eq!((p.media, p.timer, p.list, p.events), (true, true, Some(166.0), 1));
        let mut st = day(3);
        st.month = true;
        let p = plan(&st, 696.0);
        assert_eq!((p.media, p.timer, p.list, p.events, p.week), (true, true, None, 1, WEEK));
    }
}
