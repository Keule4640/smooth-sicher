//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::Games => (g::GAME, tr("Games")),
        Page::Extras => (g::STAR, tr("Profiles and commands")),
        Page::About => (g::INFO, tr("About")),
    }
}

/// How high an entry of the list of pages is. On a small screen they move together, or the last ones could not be reached.
fn entry(room: f32) -> f32 {
    (room / Page::ALL.len() as f32).floor().min(40.0)
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let high = entry(nav.h);
    for x in Page::ALL {
        let r = nav.cut_top(high).inset(0.0, 1.5);
        let round = 12.0_f32.min(r.h / 2.0);
        let on = x == p;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, round));
        }
        ui.spot(r, name, round, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
        }
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(page(p).1, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true };
        rows(&mut l, p);
        1e5 - l.a.h
    };
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    rows(&mut List { ui, a, dry: false }, p);
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn section(&mut self, s: &str) {
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        #[cfg(test)]
        tests::CARDS.with_borrow_mut(|v| v.extend([(title.to_string(), 13.5, w), (sub.to_string(), 12.0, w)]));
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    /// How wide the choices of a row are: not more than their share of it, unless a word would be cut off.
    fn choices<'x>(&self, items: impl ExactSizeIterator<Item = &'x str>) -> f32 {
        let n = items.len() as f32;
        let word = items.map(|i| self.ui.p.measure(i, 12.5, 600)).fold(0.0, f32::max);
        let row = self.a.w - 2.0 * ROW_PAD;
        // Names of screens can be long, and the title needs room as well.
        ((word + 26.0) * n).min((row * 0.62).max((word + 14.0) * n)).min(row * 0.7)
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        let w = self.choices(items.iter().map(|i| i.0));
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let v: Vec<_> = items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect();
        let from = self.ui.out.spots.len();
        self.ui.segments(r, &v);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    /// One place to the left, one to the right.
    fn arrows(&mut self, title: &str, left: Act, right: Act) {
        let Some(q) = self.row(title, "", 84.0) else { return };
        for (x, glyph, label, act) in [(84.0, g::LEFT, tr("Move to the left"), left), (38.0, g::RIGHT, tr("Move to the right"), right)] {
            let r = rect(q.right() - x, q.cy() - 16.0, 38.0, 32.0);
            // At the end there is nowhere to go.
            if !matches!(act, Act::None) {
                self.ui.icon_button(r, glyph, &format!("{title}: {label}"), act);
            }
        }
    }
    fn pair(&mut self, title: &str, sub: &str, first: (&str, Act), second: (&str, Act)) {
        let (a, b) = (self.ui.p.measure(first.0, 13.0, 600) + 32.0, self.ui.p.measure(second.0, 13.0, 600) + 32.0);
        if let Some(q) = self.row(title, sub, a + b + 8.0) {
            self.ui.button(rect(q.right() - b, q.cy() - 16.0, b, 32.0), None, second.0, Kind::Quiet, second.1).detail = title.into();
            self.ui.button(rect(q.right() - b - 8.0 - a, q.cy() - 16.0, a, 32.0), None, first.0, Kind::Normal, first.1).detail = title.into();
        }
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = self.choices(items.iter().map(|i| i.0.as_str()));
        if let Some(q) = self.row(title, sub, w) {
            self.ui.segments(rect(q.right() - w, q.cy() - 17.0, w, 34.0), items);
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Mic => tr("Microphone"),
        Island::Button => tr("My own button"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Gpu => tr("Graphics card"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            l.pick(tr("Language"), "", picks!(cfg.general.language, general.language; tr("Automatic") => Lang::Auto, "Deutsch" => Lang::De, "English" => Lang::En, "Polski" => Lang::Pl));
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, "24 h" => Clock::H24, "12 h" => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Keep awake"), tr("The PC does not go to sleep by itself; the screen still may"), cfg.general.awake, |c| c.general.awake ^= true);
            l.toggle(tr("Ask before switching off"), tr("Also before restarting, sleeping and signing out"), cfg.general.ask_first, |c| c.general.ask_first ^= true);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto, tr("By the clock") => Theme::Clock));
            if cfg.look.theme == Theme::Clock {
                l.pick(tr("Dark from"), "", picks!(cfg.look.dark_from, look.dark_from; "17" => 17, "18" => 18, "19" => 19, "20" => 20, "21" => 21, "22" => 22));
                l.pick(tr("Light again from"), "", picks!(cfg.look.dark_to, look.dark_to; "5" => 5, "6" => 6, "7" => 7, "8" => 8, "9" => 9));
            }
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            accent(l);
            l.toggle(tr("App icons in the accent colour"), tr("Pictures you chose yourself keep their colours"), cfg.look.icon_colour, |c| c.look.icon_colour ^= true);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Bar => {
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.section(tr("Islands"));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(
                    island_name(i),
                    "",
                    on,
                    Act::Set(Rc::new(move |c| {
                        if c.bar.order.contains(&i) == on {
                            c.bar.switch(i)
                        }
                    })),
                );
            }
            l.section(tr("Order on the bar"));
            l.note(tr("From left to right. With the settings closed you can also drag islands along the bar."));
            for i in cfg.bar.order.iter().copied().filter(|i| !cfg.bar.empty(*i)) {
                let go = |right| match cfg.bar.shifted(i, right, |k| !cfg.bar.empty(k)) {
                    Some(o) => Act::Set(Rc::new(move |c: &mut Config| c.bar.order = o.clone())),
                    None => Act::None,
                };
                l.arrows(island_name(i), go(false), go(true));
            }
            l.section(tr("My own button"));
            l.field(tr("My own button"), tr("Name of an app or the path of a program"), Field::Button, "PC-Dashboard");
            if !cfg.bar.button.is_empty() {
                l.button(
                    &st.app_name(&cfg.bar.button),
                    tr("Opens with a click on your own button"),
                    tr("Remove"),
                    Act::Set(Rc::new(|c| {
                        c.bar.button.clear();
                        c.bar.order.retain(|i| *i != Island::Button);
                    })),
                );
            }
            if st.monitors.len() > 1 {
                l.section(tr("Different on each screen"));
                let n = st.edit_screen.min(st.monitors.len() - 1);
                let items: Vec<_> = st.monitors.iter().enumerate().map(|(k, m)| (m.1.clone(), k == n, Act::EditScreen(k))).collect();
                l.choose(tr("Screen"), tr("Choose one, then what it shows"), &items);
                let name = &st.monitors[n].0;
                for i in cfg.bar.order.iter().copied().filter(|i| !i.fixed()) {
                    let on = !cfg.bar.hidden_on.get(name).is_some_and(|h| h.contains(&i));
                    let key = name.clone();
                    l.switch(
                        island_name(i),
                        &st.monitors[n].1,
                        on,
                        Act::Set(Rc::new(move |c| {
                            let h = c.bar.hidden_on.entry(key.clone()).or_default();
                            if on {
                                h.push(i)
                            } else {
                                h.retain(|x| *x != i)
                            }
                        })),
                    );
                }
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; "4 s" => 4, "6 s" => 6, "10 s" => 10, "20 s" => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.pick(tr("Remind me of a break"), tr("After this many minutes at the computer"), picks!(cfg.alerts.rest, alerts.rest; tr("Never") => 0, "45" => 45, "60" => 60, "90" => 90, "120" => 120));
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
            l.button(tr("Windows shows its own banners too"), tr("You can switch them off there"), tr("Open settings"), Act::Url("ms-settings:notifications".into()));
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"]));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            if st.claude_ready {
                l.row("Claude Code", tr("Connected: limits update while you use it"), 0.0);
            } else {
                l.button("Claude Code", tr("Reads your limits from its status line, never your account"), tr("Connect"), Act::ClaudeSetup);
            }
            l.button(tr("Open usage at Claude"), tr("Only a link to the page in your browser"), tr("Open"), Act::Url(super::widgets::USAGE.into()));
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits", ["konto z limitami", "konta z limitami", "kont z limitami"]),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, codes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            if cfg.feeds.clipboard {
                l.pick(
                    tr("Forget it after"),
                    tr("What you keep for good stays"),
                    picks!(cfg.feeds.keep, feeds.keep; tr("1 hour") => Keep::Hour, tr("1 day") => Keep::Day, tr("1 week") => Keep::Week, tr("1 month") => Keep::Month, tr("Never") => Keep::Forever),
                );
                let p = st.clips_paused();
                l.switch(tr("Do not remember anything for 10 minutes"), tr("Before you copy a password, for example"), p, Act::ClipPause);
                l.button(tr("Clear everything"), tr("What you keep for good stays"), tr("Delete"), Act::StashClear);
            }
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::Games => {
            l.section(tr("While playing"));
            l.pick(
                tr("Smooth in a full-screen game"),
                if cfg.games.step_aside { tr("Hides everything and lets go of the keyboard") } else { tr("Windows key, Alt+Tab and the other screens go on as usual") },
                picks!(cfg.games.step_aside, games.step_aside; tr("Goes on") => false, tr("Hides") => true),
            );
            l.toggle(tr("Quiet while playing"), tr("Afterwards the pill says how many notifications there were"), cfg.games.quiet, |c| c.games.quiet ^= true);
            l.toggle(tr("Full power while playing"), tr("Switches the power mode of Windows, and back afterwards"), cfg.games.performance, |c| c.games.performance ^= true);
            l.note(if cfg.games.step_aside {
                tr("Processor and graphics card are not measured while a game is full screen.")
            } else {
                tr("The bar still leaves the screen of the game. If an online game with strict protection against cheating complains, choose “Hides”.")
            });
            {
                l.section(tr("More games"));
                l.note(tr("Steam games are found by themselves. Add others by the name of their program."));
                l.field(tr("Add a game"), "", Field::Game, "game.exe");
                for e in &cfg.games.exes {
                    let k = e.clone();
                    l.button(e, "", tr("Remove"), Act::Set(Rc::new(move |c| c.games.exes.retain(|x| *x != k))));
                }
            }
        }
        Page::Extras => {
            l.section(tr("Profiles"));
            l.note(tr("A profile keeps the look, the islands and “Do not disturb”. Switch with a right-click on the bar, or type its name in Start."));
            l.field(tr("Save how it is now as"), tr("An existing name is replaced"), Field::Profile, tr("Evening"));
            for p in &cfg.extras.profiles {
                let k = p.name.clone();
                l.pair(&p.name, "", (tr("Use"), Act::Profile(p.name.clone())), (tr("Remove"), Act::Set(Rc::new(move |c| c.extras.profiles.retain(|x| x.name != k)))));
            }
            if cfg.extras.profiles.is_empty() {
                l.button(tr("Begin with three examples"), tr("Work, gaming and evening"), tr("Add"), Act::SampleProfiles);
            }
            l.section(tr("My own commands"));
            l.note(tr("One word opens several things at once: apps, files, folders or web pages. Type it in Start."));
            l.field(tr("New command"), tr("A word, an equals sign, then names with commas"), Field::Command, tr("play=Steam, Discord"));
            for x in &cfg.extras.commands {
                let k = x.word.clone();
                l.pair(&x.word, &x.run.join(", "), (tr("Edit"), Act::EditCommand(x.word.clone())), (tr("Remove"), Act::Set(Rc::new(move |c| c.extras.commands.retain(|y| y.word != k)))));
            }
            l.section(tr("Backup"));
            l.button(tr("Back up the settings"), tr("One copy on this PC; a new one replaces it"), tr("Save"), Act::Backup);
            if st.backup {
                l.button(tr("Go back to the backup"), tr("Replaces all settings"), tr("Restore"), Act::Restore);
            }
        }
        Page::About => {
            l.section(smooth_core::APP);
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| format!("{} {}", tr("looked at"), st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
                (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
            if smooth_player::install::is_there() {
                let exe = smooth_player::install::target_dir().join("smooth-player.exe").to_string_lossy().into_owned();
                l.button(smooth_player::NAME, tr("Plays videos and music; comes and is updated with Smooth"), tr("Open"), Act::Url(exe));
                l.button(tr("Open videos and music with it"), tr("Windows asks you to choose"), tr("Choose"), Act::Url("ms-settings:defaultapps?registeredAppUser=Smooth%20Player".into()));
            }
            if smooth_tasks::install::is_there() {
                let exe = smooth_tasks::install::target().to_string_lossy().into_owned();
                l.button(smooth_tasks::NAME, tr("Processes, performance, startup apps and services; opens as administrator"), tr("Open"), Act::Url(exe));
                let on = smooth_tasks::instead::is();
                l.switch(tr("Open instead of the Windows Task Manager"), tr("Also with Ctrl+Shift+Esc; Windows asks for permission"), on, Act::TaskManager(!on));
            }
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::What;
    use std::cell::RefCell;
    thread_local! {
        /// The texts of the cards that were painted, their size and the room they had.
        pub static CARDS: RefCell<Vec<(String, f32, f32)>> = const { RefCell::new(vec![]) };
    }

    /// Everything on the pages that does not fit, in the language that is set.
    fn cut_off(font: &str) -> Vec<String> {
        let gfx = smooth_compose::Gfx::new().unwrap();
        gfx.shared.set_family(font);
        let sh = gfx.shared.clone();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, german: false, accent: None };
        let mut st = State::new(Default::default(), look);
        st.accounts = vec![smooth_core::usage::Plan { id: "a".into(), name: "Claude".into(), maker: "Claude".into(), windows: vec![], seen: 0, spare: 0 }];
        st.cfg.bar.all_screens = true;
        st.cfg.feeds.clipboard = true;
        st.cfg.bar.order.push(Island::Disk);
        (st.cfg.bar.button, st.cfg.bar.hidden_apps, st.cfg.alerts.muted) = ("x".into(), vec!["x".into()], vec!["x".into()]);
        (st.cfg.feeds.calendars, st.cfg.ai.sources, st.cfg.games.exes) = (vec!["https://x.y".into()], vec!["x".into()], vec!["x".into()]);
        st.cfg.extras.commands = Command::parse("x=y").into_iter().collect();
        st.cfg.save_profile("x");
        st.found.own = vec![0];
        st.monitors = vec![("a".into(), tr("Main").into()), ("b".into(), tr("Right").into())];
        let mut out = vec![];
        for turn in 0..3 {
            // What is only there with some settings has its turn as well.
            st.cfg.look.theme = [Theme::Dark, Theme::Clock, Theme::Auto][turn];
            st.cfg.bar.hide = [Hide::Never, Hide::Covered, Hide::Always][turn];
            (st.cfg.games.step_aside, st.claude_ready, st.backup, st.notes_denied) = (turn > 0, turn > 0, turn > 0, turn > 0);
            st.found.t3 = (turn > 0).then_some(2);
            for p in Page::ALL {
                let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
                let (w, h) = (W - NAV - 52.0, 4000.0);
                gfx.offscreen(w as u32, h as u32, 1.0, |q| {
                    let mut ui = Ui::new(q, &st, ctx);
                    crate::views::body(&mut ui, &What::Settings(p));
                    for s in &ui.out.spots {
                        match s.role {
                            // The choices of a row, which are bold once chosen.
                            Role::Radio(_) if s.r.h == 28.0 => CARDS.with_borrow_mut(|v| v.push((s.label.clone(), -12.5, s.r.w - 8.0))),
                            Role::Field => CARDS.with_borrow_mut(|v| v.push((s.label.clone(), 13.0, s.r.w - 28.0))),
                            _ => {}
                        }
                    }
                })
                .unwrap();
                for (t, size, room) in CARDS.take() {
                    let w = sh.measure(&t, size.abs(), if size < 0.0 { 600 } else { 400 }, None).0;
                    let line = format!("{p:?}: {t} ({w:.0} > {room:.0})");
                    if w > room && !out.contains(&line) {
                        out.push(line);
                    }
                }
            }
        }
        // What the pill says itself has two lines at most.
        for t in [
            tr("If Smooth crashes, it may stay hidden. Start Smooth again to protect it"),
            tr("It runs as administrator, so Windows does not let others move it."),
            tr("Connected. The limits appear after its next answer."),
            tr("Close it and open Smooth Task Manager once from the Start menu"),
        ] {
            let h = sh.measure(t, 12.5, 400, Some(crate::views::bar::OWN_WORDS)).1;
            if h > crate::views::bar::TWO_LINES {
                out.push(format!("Pill: {t} ({h:.0} high)"));
            }
        }
        for t in [
            tr("Smooth Task Manager could not be updated"),
            tr("Ctrl+Shift+Esc opens an old task manager"),
            tr("Copied things are not remembered for 10 minutes"),
            tr("Copied things are remembered again"),
        ] {
            let w = sh.measure(t, 13.5, 600, None).0;
            if w > crate::views::bar::OWN_WORDS {
                out.push(format!("Pill: {t} ({w:.0} wide)"));
            }
        }
        out
    }
    /// The language is the same for the whole program, and other tests read English. So each one gets a program of its own.
    #[test]
    fn no_text_is_cut_off() {
        if let Ok(t) = std::env::var("SMOOTH_TEST_TONGUE") {
            use smooth_core::i18n::{set, Tongue};
            set(match t.as_str() {
                "de" => Tongue::German,
                "pl" => Tongue::Polish,
                _ => Tongue::English,
            });
            let _queue = unsafe {
                use windows::Win32::System::WinRT::*;
                let _ = RoInitialize(RO_INIT_SINGLETHREADED);
                let size = size_of::<DispatcherQueueOptions>() as u32;
                CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
            };
            // Not every Windows has the first.
            let bad = ["", "Segoe UI"].map(cut_off).concat();
            assert!(bad.is_empty(), "{}", bad.join("\n"));
            return;
        }
        for t in ["en", "de", "pl"] {
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "views::settings::tests::no_text_is_cut_off", "--nocapture"])
                .env("SMOOTH_TEST_TONGUE", t)
                .output()
                .unwrap();
            assert!(run.status.success(), "{t}: {}", String::from_utf8_lossy(&run.stderr));
        }
    }
    #[test]
    fn every_page_can_be_reached_on_a_small_screen() {
        let n = Page::ALL.len() as f32;
        assert_eq!((entry(620.0), entry(n * 40.0)), (40.0, 40.0), "nothing changes where there is room");
        for room in [370.0, 450.0, 519.0] {
            assert!(entry(room) * n <= room && entry(room) >= 25.0);
        }
    }
}
