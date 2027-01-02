//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(Edge { Bottom, Top });
choice!(
    /// Which open apps the bar of a screen shows, when there is one on every screen. `MainAndOwn`: all of them on the
    /// main one, elsewhere those with a window there. `Own`: on each those with a window there; pins stay on the main one.
    AppsOn { Everywhere, MainAndOwn, Own }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(
    /// What the disk island tells: the space that is left, or how busy the drive is.
    DiskShows { Free, Activity }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(
    /// `Clock`: dark in the evening and at night.
    Theme { Dark, Light, Auto, Clock }
);
choice!(
    /// How long copied things are remembered. Pinned ones stay.
    Keep { Day, Hour, Week, Month, Forever }
);
impl Keep {
    pub fn seconds(self) -> Option<i64> {
        match self {
            Keep::Hour => Some(3600),
            Keep::Day => Some(86400),
            Keep::Week => Some(7 * 86400),
            Keep::Month => Some(30 * 86400),
            Keep::Forever => None,
        }
    }
}
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Lang { Auto, En, Pl, De });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Gpu,
    Disk,
    Network,
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
    Tray,
    /// The microphone, and a click to mute it.
    Mic,
    /// One program of the user's choice.
    Button,
}

impl Island {
    pub const ALL: &'static [Island] = &[
        Island::Status,
        Island::Pill,
        Island::Apps,
        Island::Memory,
        Island::Cpu,
        Island::Gpu,
        Island::Disk,
        Island::Network,
        Island::Ai,
        Island::Github,
        Island::ScreenTime,
        Island::Wallpaper,
        Island::Mic,
        Island::Button,
        Island::Tray,
    ];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
    pub extras: Extras,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// Ask GitHub for new versions.
    pub updates: bool,
    pub language: Lang,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    pub clock: Clock,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Keep the computer from falling asleep by itself.
    pub awake: bool,
    /// A question before shutting down and the like.
    pub ask_first: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    /// Hours between which `Theme::Clock` is dark.
    pub dark_from: i64,
    pub dark_to: i64,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub marquee: bool,
    pub album_colour: bool,
    /// App icons in shades of the accent.
    pub icon_colour: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub edge: Edge,
    pub order: Vec<Island>,
    /// For islands that are switched off: what stood before them, so that they come back there.
    pub places: BTreeMap<Island, Vec<Island>>,
    pub all_screens: bool,
    /// Islands that are left out on a screen, by the name Windows has for it.
    pub hidden_on: BTreeMap<String, Vec<Island>>,
    /// What the island `Button` opens: an app id or a path.
    pub button: String,
    /// Only with a bar on every screen.
    pub apps_on: AppsOn,
    /// Open panels beside the bar without moving its islands.
    pub floating_panels: bool,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    /// App icon size in device-independent pixels.
    pub icon_size: f32,
    pub magnify: bool,
    pub middle_click_closes: bool,
    pub labels: bool,
    pub disk: DiskShows,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
    /// Persistent notification icon identities, in the order they were pinned.
    pub tray_pins: Vec<String>,
}

impl Bar {
    /// On or off. It comes back where it was.
    pub fn switch(&mut self, i: Island) {
        if let Some(at) = self.order.iter().position(|o| *o == i) {
            if !i.fixed() {
                self.places.insert(i, self.order[..at].to_vec());
                self.order.remove(at);
            }
            return;
        }
        let at = match self.places.remove(&i) {
            // After the nearest of them that is still there.
            Some(before) => before.iter().rev().find_map(|b| self.order.iter().position(|o| o == b)).map_or(0, |n| n + 1),
            None => self.order.len(),
        };
        self.order.insert(at, i);
    }
    /// One place to the left or right. `seen` says which islands are there to be passed; the others do not count.
    pub fn shifted(&self, i: Island, right: bool, seen: impl Fn(Island) -> bool) -> Option<Vec<Island>> {
        let at = self.order.iter().position(|o| *o == i)?;
        let to = if right { (at + 1..self.order.len()).find(|n| seen(self.order[*n]))? } else { (0..at).rev().find(|n| seen(self.order[*n]))? };
        let mut order = self.order.clone();
        crate::layout::move_item(&mut order, at, to);
        Some(order)
    }
    /// The tray and the own button are nothing as long as nothing is in them.
    pub fn empty(&self, i: Island) -> bool {
        i == Island::Tray && self.tray_pins.is_empty() || i == Island::Button && self.button.is_empty()
    }
    pub fn toggle_tray_pin(&mut self, key: &str) {
        if self.tray_pins.iter().any(|k| k == key) {
            self.tray_pins.retain(|k| k != key);
        } else {
            self.tray_pins.push(key.to_owned());
            if !self.order.contains(&Island::Tray) {
                let at = self.order.iter().position(|i| *i == Island::Status).unwrap_or(0);
                self.order.insert(at, Island::Tray);
            }
        }
    }
}

impl Bar {
    pub const ICON_SIZE_MIN: f32 = 16.0;
    pub const ICON_SIZE_MAX: f32 = 32.0;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    /// Remind of a break after so many minutes at the computer; 0 never.
    pub rest: i64,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    /// No notifications while playing; afterwards the pill says how many there were.
    pub quiet: bool,
    /// Switch Windows to its fastest mode while playing.
    pub performance: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
    pub keep: Keep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Read what T3 Code knows.
    pub t3: bool,
    pub codex: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

/// A word that starts several things at once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Command {
    pub word: String,
    /// Names of apps, paths, or addresses.
    pub run: Vec<String>,
}
impl Command {
    /// `play = Steam, Discord, "C:\Foo, Inc\a.exe"`
    pub fn parse(s: &str) -> Option<Command> {
        let (word, rest) = s.split_once('=')?;
        let (pairs, mut quoted) = (rest.matches('"').count() % 2 == 0, false);
        let comma = |c: char| {
            quoted ^= pairs && c == '"';
            c == ',' && !quoted
        };
        let run: Vec<String> = rest.split(comma).map(|t| t.trim().trim_matches('"').to_string()).filter(|t| !t.is_empty()).take(12).collect();
        let word = word.trim().to_string();
        (!word.is_empty() && !run.is_empty()).then_some(Command { word, run })
    }
    pub fn text(&self) -> String {
        let run: Vec<String> = self.run.iter().map(|r| if r.contains(',') { format!("\"{r}\"") } else { r.clone() }).collect();
        format!("{} = {}", self.word, run.join(", "))
    }
}
/// How everything looks, under a name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub quiet: bool,
    pub order: Vec<Island>,
    pub look: Look,
    pub hidden_on: BTreeMap<String, Vec<Island>>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extras {
    pub commands: Vec<Command>,
    pub profiles: Vec<Profile>,
}
impl Config {
    /// Keep how things are now under this name.
    pub fn save_profile(&mut self, name: &str) {
        let p = Profile { name: name.into(), quiet: self.alerts.do_not_disturb, order: self.bar.order.clone(), look: self.look.clone(), hidden_on: self.bar.hidden_on.clone() };
        self.add_profile(p);
    }
    fn add_profile(&mut self, p: Profile) {
        match self.extras.profiles.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&p.name)) {
            Some(x) => *x = p,
            None => self.extras.profiles.push(p),
        }
    }
    pub fn use_profile(&mut self, name: &str) {
        let Some(p) = self.extras.profiles.iter().find(|p| p.name == name).cloned() else { return };
        self.alerts.do_not_disturb = p.quiet;
        self.bar.order = p.order;
        self.bar.hidden_on = p.hidden_on;
        self.look = p.look;
    }
    /// Three to begin with, made from how things are now.
    pub fn sample_profiles(&mut self, work: &str, play: &str, evening: &str) {
        use Island::*;
        let base = |name: &str, quiet, order: &[Island]| Profile { name: name.into(), quiet, order: order.to_vec(), look: self.look.clone(), hidden_on: self.bar.hidden_on.clone() };
        let mut a = base(work, false, &[Memory, Cpu, Status, Pill, Apps, Mic, ScreenTime]);
        a.look.accent = "#7aa2f7".into();
        let mut b = base(play, true, &[Memory, Cpu, Gpu, Status, Pill, Apps, Mic, Network]);
        (b.look.accent, b.look.theme) = ("#fb7185".into(), Theme::Dark);
        let mut c = base(evening, true, &[Status, Pill, Apps]);
        (c.look.accent, c.look.theme, c.look.style) = ("#fb923c".into(), Theme::Dark, MotionStyle::Calm);
        for mut p in [a, b, c] {
            if !self.bar.button.is_empty() {
                p.order.push(Button);
            }
            self.add_profile(p);
        }
    }
}
impl Look {
    /// Whether it is dark by the clock, at so many minutes after midnight.
    pub fn night(&self, minutes: i64) -> bool {
        let (h, from, to) = (minutes / 60, self.dark_from, self.dark_to);
        if from <= to {
            (from..to).contains(&h)
        } else {
            h >= from || h < to
        }
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            updates: true,
            language: Lang::Auto,
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            alt_tab: true,
            media_keys: true,
            clips_key: true,
            clock: Clock::Auto,
            week_starts_monday: true,
            welcomed: false,
            awake: false,
            ask_first: true,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            accent: String::new(),
            dark_from: 19,
            dark_to: 7,
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            marquee: true,
            album_colour: true,
            icon_colour: true,
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Gpu, Status, Pill, Apps, Ai],
            places: BTreeMap::new(),
            all_screens: true,
            hidden_on: BTreeMap::new(),
            button: String::new(),
            apps_on: AppsOn::Everywhere,
            floating_panels: false,
            hide: Hide::Never,
            reserve_space: true,
            icon_size: 26.0,
            magnify: true,
            middle_click_closes: false,
            labels: true,
            disk: DiskShows::Free,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            tray_pins: vec![],
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, recent: true, all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { do_not_disturb: false, in_pill: true, codes: true, seconds: 6, agents: Agents::Off, shots: true, rest: 0, muted: vec![] }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, quiet: true, performance: false, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true, keep: Keep::Day }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { t3: true, codex: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
    }
}
impl Ai {
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
        }
    }
}
/// As much of a value as makes sense: a list or a table loses only the entries that do not.
fn sound(v: &toml::Value, ok: &dyn Fn(toml::Value) -> bool) -> Option<toml::Value> {
    use toml::Value::{Array, Table};
    if ok(v.clone()) {
        return Some(v.clone());
    }
    let one = |k: &str, e| Table([(k.to_string(), e)].into_iter().collect());
    let rest = match v {
        Array(a) => Array(a.iter().filter_map(|e| sound(e, &|e| ok(Array(vec![e])))).collect()),
        Table(t) => Table(t.iter().filter_map(|(k, e)| Some((k.clone(), sound(e, &|e| ok(one(k, e)))?))).collect()),
        _ => return None,
    };
    let empty = rest.as_array().is_some_and(Vec::is_empty) || rest.as_table().is_some_and(toml::Table::is_empty);
    (!empty && ok(rest.clone())).then_some(rest)
}
impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(t) = text.parse::<toml::Table>() else { return Config::default() };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop what does not parse, keep the rest.
            sound(v, &|v| v.try_into::<T>().is_ok()).and_then(|v| v.try_into().ok()).unwrap_or_default()
        }
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            ai: section(&t, "ai"),
            extras: section(&t, "extras"),
        };
        c.repair();
        c
    }
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        self.bar.icon_size = if self.bar.icon_size.is_finite() { self.bar.icon_size.clamp(Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX).round() } else { 26.0 };
        if !matches!(self.look.accent.as_str(), "" | "windows") && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        self.look.dark_from = self.look.dark_from.clamp(0, 23);
        self.look.dark_to = self.look.dark_to.clamp(0, 23);
        self.alerts.rest = self.alerts.rest.clamp(0, 600);
        for v in self.bar.hidden_on.values_mut() {
            v.retain(|i| !i.fixed());
        }
        self.bar.hidden_on.retain(|_, v| !v.is_empty());
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    /// The settings in a backup, or `None` if there is none or it is damaged. What is in use now would be lost for defaults.
    pub fn restore(path: &Path) -> Option<Config> {
        let t = crate::store::read(path)?;
        let whole = t.parse::<toml::Table>().is_ok_and(|t| !t.is_empty());
        whole.then(|| Config::parse(&t))
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn islands_move_and_come_back() {
        use Island::*;
        let mut b = Bar { order: vec![Memory, Cpu, Gpu, Status, Pill, Apps, Mic], ..Default::default() };
        let all = b.order.clone();
        b.switch(Cpu);
        assert_eq!(b.order, [Memory, Gpu, Status, Pill, Apps, Mic]);
        b.switch(Cpu);
        assert_eq!(b.order, all);
        // Its neighbour is gone in the meantime, or it was the first.
        b.switch(Gpu);
        b.switch(Cpu);
        b.switch(Gpu);
        assert_eq!(b.order, [Memory, Gpu, Status, Pill, Apps, Mic]);
        b.switch(Memory);
        b.switch(Memory);
        assert_eq!(b.order[0], Memory);
        // The bar itself stays, and what was never there goes to the end.
        b.switch(Pill);
        b.switch(Disk);
        assert_eq!(b.order, [Memory, Gpu, Status, Pill, Apps, Mic, Disk]);
        assert_eq!(b.shifted(Disk, false, |i| i != Mic).unwrap(), [Memory, Gpu, Status, Pill, Disk, Apps, Mic]);
        assert_eq!(b.shifted(Memory, true, |_| true).unwrap()[..2], [Gpu, Memory]);
        assert_eq!((b.shifted(Memory, false, |_| true), b.shifted(Disk, true, |_| true), b.shifted(Cpu, true, |_| true)), (None, None, None));
        let mut c = Config { bar: b, ..Default::default() };
        c.bar.switch(Mic);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn middle_click_keeps_the_old_default_and_remembers_the_choice() {
        let mut c = Config::parse("[bar]\nmagnify = false");
        assert!(!c.bar.middle_click_closes);
        c.bar.middle_click_closes = true;
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        assert!(saved.bar.middle_click_closes);
        assert!(!saved.bar.magnify);
    }

    #[test]
    fn commands_and_profiles() {
        let c = Command::parse(" zocken = Steam, \"C:\\x y.exe\", ,https://a.b/?q=1 ").unwrap();
        assert_eq!((c.word.as_str(), c.run.len()), ("zocken", 3));
        assert_eq!(Command::parse(&c.text()), Some(c.clone()));
        assert!(["", "x", "= a", "x = ", "x = ,"].iter().all(|s| Command::parse(s).is_none()));
        let mut a = Config::default();
        a.extras.commands.push(c);
        a.bar.hidden_on.insert(r"\\.\DISPLAY2".into(), vec![Island::Cpu, Island::Pill]);
        a.look.accent = "#123456".into();
        a.repair();
        assert_eq!(a.bar.hidden_on[r"\\.\DISPLAY2"], [Island::Cpu]);
        a.save_profile("Eins");
        a.sample_profiles("Arbeit", "Zocken", "Abend");
        let mut b = Config::parse(&toml::to_string_pretty(&a).unwrap());
        assert_eq!(a, b);
        b.use_profile("Abend");
        b.repair();
        assert!(b.alerts.do_not_disturb && !b.bar.order.contains(&Island::Cpu) && b.bar.order.contains(&Island::Apps));
        b.use_profile("Eins");
        assert_eq!((b.look, b.bar), (a.look, a.bar));
    }
    #[test]
    fn dark_by_the_clock() {
        let mut l = Look::default();
        assert_eq!([18, 19, 23, 0, 6, 7].map(|h| l.night(h * 60)), [false, true, true, true, true, false]);
        (l.dark_from, l.dark_to) = (1, 5);
        assert_eq!([0, 1, 4, 5].map(|h| l.night(h * 60)), [false, true, true, false]);
    }
    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert!(!Config::parse("[bar]\nall_screens = false").bar.floating_panels);
        c.bar.floating_panels = true;
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }

    #[test]
    fn tray_pins_keep_their_order_and_their_place_on_the_bar() {
        let mut c = Config::parse("[bar]\norder = [\"status\", \"pill\", \"apps\"]");
        assert!(c.bar.tray_pins.is_empty() && !c.bar.order.contains(&Island::Tray));
        c.bar.toggle_tray_pin("app:chat:1");
        c.bar.toggle_tray_pin("guid:2222");
        assert_eq!(c.bar.tray_pins, ["app:chat:1", "guid:2222"]);
        assert!(c.bar.order.windows(2).any(|pair| pair == [Island::Tray, Island::Status]));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.tray_pins, ["guid:2222"]);
        c.bar.order.rotate_left(1);
        c.bar.toggle_tray_pin("guid:2222");
        c.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(c.bar.order.last(), Some(&Island::Tray));
        assert_eq!(c.bar.order.iter().filter(|i| **i == Island::Tray).count(), 1);
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
        assert_eq!(Config::parse("[look]\naccent = \"windows\"\n").look.accent, "windows");
    }
    #[test]
    fn one_bad_entry_costs_one_entry() {
        use Island::*;
        let mut c = Config::default();
        c.sample_profiles("A", "B", "C");
        c.ai.accounts = [("claude".to_string(), Seat::Hidden), ("codex".to_string(), Seat::Bar)].into();
        c.bar.order = vec![Status, Pill, Apps, Mic];
        let text = toml::to_string_pretty(&c).unwrap();
        let (head, profiles) = text.split_at(text.find("[[extras.profiles]]").unwrap());
        let bad = format!("{}{}", head.replacen("codex = \"bar\"", "codex = \"roof\"", 1).replacen("\"mic\"", "\"new\"", 1), profiles.replacen("\"memory\"", "\"new\"", 1));
        let mut want = c.clone();
        want.ai.accounts.remove("codex");
        want.bar.order.pop();
        want.extras.profiles[0].order.remove(0);
        assert_eq!(Config::parse(&bad), want);
        // Half a town is none, and a list in which nothing makes sense is as good as not there.
        let c = Config::parse("[weather]\nunits = \"fahrenheit\"\ntown = { name = \"X\", region = \"\", lat = \"far\", lon = 1.0 }\n[bar]\npins = [5]\norder = [\"new\"]\n");
        assert_eq!((c.weather.town, c.weather.units, c.bar.pins, c.bar.order), (None, Units::Fahrenheit, None, Bar::default().order));
    }
    #[test]
    fn a_comma_in_quotes_belongs_to_the_name() {
        let c = Command::parse(r#"play = "C:\Foo, Inc\a.exe", Steam"#).unwrap();
        assert_eq!(c.run, [r"C:\Foo, Inc\a.exe", "Steam"]);
        assert_eq!(c.text(), r#"play = "C:\Foo, Inc\a.exe", Steam"#);
        assert_eq!(Command::parse(&c.text()), Some(c));
        // A quote that is never closed holds nothing together.
        assert_eq!(Command::parse("play = \"Steam, Discord").unwrap().run, ["Steam", "Discord"]);
    }
    #[test]
    fn a_damaged_backup_is_no_backup() {
        let p = std::env::temp_dir().join(format!("smooth-backup-{}.toml", std::process::id()));
        assert_eq!(Config::restore(&p), None, "not there");
        for bad in ["", " \n", "# nothing\n", "\0\0\0\0", "[look\ntint = 0.5"] {
            std::fs::write(&p, bad).unwrap();
            assert_eq!(Config::restore(&p), None, "{bad:?}");
        }
        let mut c = Config::default();
        c.look.tint = 0.5;
        c.save(&p).unwrap();
        assert_eq!(Config::restore(&p), Some(c));
        let _ = std::fs::remove_file(p);
    }
}
