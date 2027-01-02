//! More of what the media player decides on its own: cutting and looping, playlists, what was played
//! last, times that are typed in, turning the picture and a few labels.
use crate::player::{is_media, stem};
use std::collections::HashSet;

/// The two ends of a range never come closer than this, in seconds.
pub const GAP: f64 = 0.5;
/// Longer playlists are cut off.
pub const MOST: usize = 20_000;
/// So many files are remembered.
pub const RECENT: usize = 60;

/// Zero for everything that is not a sensible amount.
fn sane(v: f64) -> f64 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

/// A piece of a file, for cutting and for the A-B loop. In seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Range {
    pub from: f64,
    pub to: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    From,
    To,
}
impl Range {
    /// The whole file.
    pub fn new(length: f64) -> Range {
        Range { from: 0.0, to: sane(length) }
    }
    /// Too short to cut: it stays whole.
    pub fn set_from(&mut self, t: f64, length: f64) {
        self.set(t, self.to, length, End::From);
    }
    pub fn set_to(&mut self, t: f64, length: f64) {
        self.set(self.from, t, length, End::To);
    }
    fn set(&mut self, from: f64, to: f64, length: f64, moved: End) {
        let length = sane(length);
        if length <= GAP {
            *self = Range::new(length);
            return;
        }
        // Infinity is just very far; what is not a number changes nothing.
        let or = |v: f64, old: f64, last: f64| {
            if !v.is_nan() {
                v
            } else if !old.is_nan() {
                old
            } else {
                last
            }
        };
        let (from, to) = (or(from, self.from, 0.0), or(to, self.to, length));
        *self = match moved {
            End::From => {
                let to = to.clamp(GAP, length);
                Range { from: from.clamp(0.0, to - GAP), to }
            }
            End::To => {
                let from = from.clamp(0.0, length - GAP);
                // Not `clamp`: rounding can put `from + GAP` a hair past the end.
                Range { from, to: to.max(from + GAP).min(length) }
            }
        };
    }
    pub fn len(&self) -> f64 {
        sane(self.to - self.from)
    }
    pub fn is_empty(&self) -> bool {
        self.len() <= 0.0
    }
    /// Nothing is cut away.
    pub fn whole(&self, length: f64) -> bool {
        self.from <= 0.01 && self.to >= sane(length) - 0.01
    }
    /// The end that is grabbed at `t`.
    pub fn near(&self, t: f64, tolerance: f64) -> Option<End> {
        let (a, b) = ((t - self.from).abs(), (t - self.to).abs());
        match (a <= tolerance, b <= tolerance) {
            (false, false) => None,
            (true, false) => Some(End::From),
            (false, true) => Some(End::To),
            // They lie on top of each other. At the start of the file only the right one can still be
            // pulled away, at its end only the left one, and there `t` never gets past `to`.
            _ if self.len() <= GAP.max(tolerance / 4.0) + 1e-6 => Some(if self.from < GAP || t > self.to { End::To } else { End::From }),
            _ => Some(if a <= b { End::From } else { End::To }),
        }
    }
    /// Where to jump so that it stays in the loop. A jump may land a little early, that is let pass.
    pub fn loop_at(&self, now: f64) -> Option<f64> {
        (!self.is_empty() && (now >= self.to || now < self.from - GAP)).then_some(self.from)
    }
}

/// Windows takes no notice of capitals, nor of which slash it is.
fn key(path: &str) -> String {
    path.chars().map(|c| if c == '/' { '\\' } else { c }).flat_map(char::to_lowercase).collect()
}

/// A playlist other players can read as well.
pub fn m3u_write(files: &[String]) -> String {
    let mut out = String::from("#EXTM3U\r\n");
    for f in files.iter().filter(|f| !f.trim().is_empty() && !f.contains(char::is_control)) {
        // One that begins with `#` would be taken for a comment.
        let here = if f.starts_with('#') { ".\\" } else { "" };
        out += &format!("#EXTINF:-1,{}\r\n{here}{f}\r\n", stem(f));
    }
    out
}
/// The files of a playlist that lies in `folder`.
pub fn m3u_read(text: &str, folder: &str) -> Vec<String> {
    let (mut out, mut seen) = (vec![], HashSet::new());
    for l in text.trim_start_matches('\u{feff}').split(['\n', '\r']).map(str::trim) {
        if out.len() >= MOST {
            break;
        }
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let path = match l.get(..5) {
            Some(s) if s.eq_ignore_ascii_case("file:") => from_url(&l[5..]),
            _ if l.contains("://") => continue,
            _ => l.to_string(),
        };
        let path = resolve(&path, folder);
        if is_media(&path) && !path.contains(char::is_control) && seen.insert(key(&path)) {
            out.push(path);
        }
    }
    out
}
/// What comes after `file:`.
fn from_url(rest: &str) -> String {
    let path = percent(rest).replace('\\', "/");
    let drive = |s: &str| s.as_bytes().get(1) == Some(&b':');
    let path = match path.strip_prefix("//").map(|p| p.split_at(p.find('/').unwrap_or(p.len()))) {
        None => path,
        Some((host, p)) if host.is_empty() || host.eq_ignore_ascii_case("localhost") => p.to_string(),
        Some((host, p)) if drive(host) => format!("{host}{p}"),
        Some((host, p)) => format!("//{host}{p}"),
    };
    let bare = path.trim_start_matches('/');
    match path.len() - bare.len() {
        _ if drive(bare) => bare.to_string(),
        0 | 1 => path,
        _ => format!("//{bare}"),
    }
}
fn percent(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|e| e.as_bytes().iter().map(|c| *c as char).collect())
}
/// `C:` or `\\server\share`, and what comes after it.
fn root(path: &str) -> (&str, &str) {
    let end = if let Some(p) = path.strip_prefix("\\\\") {
        p.match_indices('\\').nth(1).map_or(path.len(), |m| m.0 + 2)
    } else if path.as_bytes().get(1) == Some(&b':') {
        2
    } else {
        0
    };
    path.split_at(end)
}
/// The full path, without `.` and `..`.
fn resolve(path: &str, folder: &str) -> String {
    let (path, folder) = (path.replace('/', "\\"), folder.replace('/', "\\"));
    let ((mut start, rest), (base, inside)) = (root(&path), root(&folder));
    let mut whole = rest.to_string();
    if start.is_empty() {
        start = base;
        if !rest.starts_with('\\') {
            whole = if folder.is_empty() { whole } else { format!("{inside}\\{rest}") };
        }
    }
    let mut parts = vec![];
    for p in whole.split('\\') {
        match p {
            "" | "." => {}
            ".." => drop(parts.pop()),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return String::new();
    }
    let slash = if start.is_empty() && !whole.starts_with('\\') { "" } else { "\\" };
    format!("{start}{slash}{}", parts.join("\\"))
}

/// A name Windows takes for a file, as close as possible to what was typed. Without an ending.
pub fn safe_name(name: &str) -> Option<String> {
    let bad = |c: char| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    // Marks that turn the direction of writing can disguise a name.
    let unseen = |c: char| c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    let edge = |c: char| c == '.' || c.is_whitespace();
    if name.chars().all(|c| bad(c) || unseen(c) || edge(c)) {
        return None;
    }
    let short = |s: &str| s.trim_start_matches(edge).chars().take(80).collect::<String>().trim_end_matches(edge).to_string();
    let clean: String = name.chars().filter(|c| !unseen(*c)).map(|c| if bad(c) { '-' } else { c }).collect();
    let s = short(&clean);
    // Reserved with any ending, too.
    let first = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = first.strip_prefix("COM").or(first.strip_prefix("LPT"));
    let taken = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered.is_some_and(|n| n.chars().count() == 1 && n.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c)));
    Some(if taken { short(&format!("_{s}")) } else { s })
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Recent {
    pub path: String,
    /// How far it was played and how long it is, in seconds.
    pub at: f64,
    pub length: f64,
    /// Unix time in seconds.
    pub when: i64,
}
/// What was played last, newest first, and what is liked.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub recent: Vec<Recent>,
    pub favourites: Vec<String>,
}
impl Shelf {
    pub fn played(&mut self, path: &str, at: f64, length: f64, when: i64) {
        if path.is_empty() {
            return;
        }
        self.forget(path);
        // JSON has no NaN: saved as it is, it would make the whole file unreadable.
        self.recent.insert(0, Recent { path: path.into(), at: sane(at), length: sane(length), when });
        // Songs come and go, but where a film was left is worth knowing for longer.
        let mut n = 0;
        self.recent.retain(|r| {
            n += 1;
            n <= RECENT || r.at > 0.0 && n <= 400
        });
    }
    /// Takes it out of the last played ones; a favourite it stays.
    pub fn forget(&mut self, path: &str) {
        let k = key(path);
        self.recent.retain(|r| key(&r.path) != k);
    }
    pub fn clear_recent(&mut self) {
        self.recent.clear();
    }
    /// Is it a favourite now?
    pub fn toggle(&mut self, path: &str) -> bool {
        let (k, before) = (key(path), self.favourites.len());
        self.favourites.retain(|f| key(f) != k);
        let new = before == self.favourites.len() && !path.is_empty();
        if new {
            self.favourites.push(path.into());
        }
        new
    }
    pub fn is_favourite(&self, path: &str) -> bool {
        let k = key(path);
        self.favourites.iter().any(|f| key(f) == k)
    }
    /// How much of it was played, 0 to 1.
    pub fn share(r: &Recent) -> f32 {
        let (at, length) = (sane(r.at), sane(r.length));
        if length > 0.0 {
            (at / length).min(1.0) as f32
        } else {
            0.0
        }
    }
}

/// A time as people type it: `1:02:03`, `2:05`, `95`, `12,5`, `1h 5m`, `1h30`.
pub fn parse_time(s: &str) -> Option<f64> {
    fn number(s: &str, whole: bool) -> Option<f64> {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        let s = s.trim().replace(',', ".");
        let fine = s.split_once('.').map_or(digits(&s), |(a, b)| !whole && digits(a) && digits(b));
        s.parse().ok().filter(|v: &f64| fine && v.is_finite())
    }
    let s = s.trim().to_lowercase();
    let mut t = 0.0;
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        for (i, p) in parts.iter().enumerate() {
            let v = number(p, i + 1 < parts.len())?;
            if parts.len() > 3 || i > 0 && v >= 60.0 {
                return None;
            }
            t = t * 60.0 + v;
        }
        return Some(t).filter(|t| t.is_finite());
    }
    if let Some(v) = number(&s, false) {
        return Some(v);
    }
    // Each unit has to be smaller than the one before it.
    let (mut rest, mut last) = (s.as_str(), None);
    while !rest.is_empty() {
        let (n, r) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(rest.len()));
        let r = r.trim_start();
        let (unit, r) = r.split_at(r.find(|c: char| !c.is_alphabetic()).unwrap_or(r.len()));
        let size = match (unit, last) {
            ("h" | "std" | "stunde" | "stunden", _) => 3600.0,
            ("m" | "min" | "minute" | "minuten", _) => 60.0,
            ("s" | "sek" | "sec" | "sekunde" | "sekunden", _) => 1.0,
            // `1h30`, `5m30`
            ("", Some(l)) if l > 1.0 && r.is_empty() => l / 60.0,
            _ => return None,
        };
        let v = number(n, false)?;
        if last.is_some_and(|l| size >= l || v * size >= l) {
            return None;
        }
        t += v * size;
        (rest, last) = (r.trim_start(), Some(size));
    }
    (last.is_some() && t.is_finite()).then_some(t)
}
/// `1:05,3`: like `player::clock`, with tenths.
pub fn precise(seconds: f64) -> String {
    let tenths = (sane(seconds) * 10.0).round() as u64;
    format!("{},{}", crate::player::clock((tenths / 10) as f64), tenths % 10)
}

/// What has become of a file that was played once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    There,
    /// Its folder can be reached, and it is not in there any more.
    Gone,
    /// Nobody can tell: the drive is not connected, the other computer is off, or it may not be read.
    Unknown,
}
/// May take long when it has to ask another computer.
pub fn whereabouts(path: &str) -> Whereabouts {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => Whereabouts::There,
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Whereabouts::Unknown,
        _ if std::path::Path::new(path).parent().is_some_and(|d| std::fs::read_dir(d).is_ok()) => Whereabouts::Gone,
        _ => Whereabouts::Unknown,
    }
}

/// What a second start does with its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handing {
    Done,
    Again,
    /// Nobody takes them: a window of its own.
    Alone,
}
/// `taken`: what the window of the first one said, `None` without a window. That one may be about to
/// begin, to end, or be stuck; after `waited` somebody wants to see the film all the same.
pub fn handing(taken: Option<bool>, waited: std::time::Duration) -> Handing {
    match taken {
        Some(true) => Handing::Done,
        Some(false) if waited.as_secs() < 12 => Handing::Again,
        None if waited.as_secs() < 3 => Handing::Again,
        _ => Handing::Alone,
    }
}

/// A quarter turn further. 0 to 3.
pub fn rotate(turn: u32) -> u32 {
    (turn % 4 + 1) % 4
}
/// Where a picture of `w` by `h` is seen after `turn` quarter turns: x, y, width and height on the
/// screen, so for a picture on its side the width is what was its height.
pub fn fitted(w: f32, h: f32, turn: u32, box_w: f32, box_h: f32) -> (f32, f32, f32, f32) {
    let good = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (w, h) = if turn % 2 == 1 { (good(h), good(w)) } else { (good(w), good(h)) };
    let (bw, bh) = (good(box_w), good(box_h));
    if w == 0.0 || h == 0.0 {
        return (bw / 2.0, bh / 2.0, 0.0, 0.0);
    }
    let scale = (bw / w).min(bh / h);
    let (w, h) = ((w * scale).min(bw), (h * scale).min(bh));
    ((bw - w) / 2.0, (bh - h) / 2.0, w, h)
}

/// In full screen a picture may be enlarged by this much beyond its edges, so that no thin margins stay.
/// That covers 16:9 on a 16:10 screen and 2:1 on a 16:9 one, but not films in wide screen.
pub const CROP: f32 = 1.126;
/// Where the picture is seen, in whole pixels. What lies outside of the box is cut off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Something is cut off.
    pub cropped: bool,
    /// The whole picture leaves margins worth asking about.
    pub choice: bool,
}
/// Like `fitted`, but decides whether the whole picture is shown or the whole box is filled. `fill` is
/// what the user wants; in full screen it is also done when hardly anything is lost.
pub fn view(w: f32, h: f32, turn: u32, box_w: f32, box_h: f32, full: bool, fill: bool) -> View {
    let good = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (bw, bh) = (good(box_w), good(box_h));
    let (x, y, fw, fh) = fitted(w, h, turn, bw, bh);
    if fw <= 0.0 || fh <= 0.0 {
        return View { x, y, ..View::default() };
    }
    let more = (bw / fw).max(bh / fh);
    let cover = fill || full && more <= CROP;
    let grow = if cover { more } else { 1.0 };
    // The same whole number on both sides: then the middle stays the middle, also when it is turned.
    // Below zero it is rounded away from the box; a sum that is off by a hair does not count.
    let margin = |v: f32, room: f32| {
        let m = (room - v * grow) / 2.0;
        if cover {
            (m + 0.02).floor().min(0.0)
        } else {
            // Rather a hair too large: Windows keeps the shape of the picture, and in a box that is too low
            // it would leave a black line left and right.
            (m + 0.02).floor().max(0.0)
        }
    };
    let (x, y) = (margin(fw, bw), margin(fh, bh));
    View { x, y, w: (bw - 2.0 * x).max(1.0), h: (bh - 2.0 * y).max(1.0), cropped: x < 0.0 || y < 0.0, choice: more > if full { CROP } else { 1.01 } }
}

/// What the sleep timer says.
pub fn sleep_label(minutes_left: i64) -> String {
    match (minutes_left / 60, minutes_left % 60) {
        _ if minutes_left <= 0 => "gleich".into(),
        (0, m) => format!("noch {m} Min."),
        (h, 0) => format!("noch {h} Std."),
        (h, m) => format!("noch {h} Std. {m} Min."),
    }
}
/// Subtitles later (or earlier) by `by`, in quarters of a second, half a minute at most.
pub fn later(cue_shift: f64, by: f64) -> f64 {
    let old = if cue_shift.is_finite() { cue_shift } else { 0.0 };
    let by = if by.is_finite() { by } else { 0.0 };
    // `+ 0.0` turns a negative zero into a plain one.
    ((old + by).clamp(-30.0, 30.0) * 4.0).round() / 4.0 + 0.0
}
/// `+0,5 s`
pub fn shift_label(shift: f64) -> String {
    let s = later(shift, 0.0);
    let sign = if s > 0.0 {
        "+"
    } else if s < 0.0 {
        "−"
    } else {
        ""
    };
    format!("{sign}{} s", s.abs()).replace('.', ",")
}

/// Windows remembers the place of a window counted from the corner of the work area, `[x, y, w, h]`.
/// This is the same place counted from the corner of the screen, as it is needed to put it back.
pub fn on_screen([x, y, w, h]: [i32; 4], screen: (i32, i32), work: (i32, i32)) -> [i32; 4] {
    [x + work.0 - screen.0, y + work.1 - screen.1, w, h]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ODD: [f64; 9] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -5.0, 0.0, 0.3, 9.8, 10.0, 1e9];

    #[test]
    fn stays_where_it_was() {
        // A bar at the top, one on the left of a second screen, and none.
        assert_eq!(on_screen([100, 50, 800, 600], (0, 0), (0, 48)), [100, 98, 800, 600]);
        assert_eq!(on_screen([-1800, 20, 800, 600], (-1920, -200), (-1860, -200)), [-1740, 20, 800, 600]);
        assert_eq!(on_screen([100, 50, 800, 600], (0, 0), (0, 0)), [100, 50, 800, 600]);
    }
    #[test]
    fn cutting() {
        let mut r = Range::new(10.0);
        assert!(r.whole(10.0) && r.len() == 10.0);
        r.set_from(3.0, 10.0);
        r.set_to(1.0, 10.0);
        assert_eq!(r, Range { from: 3.0, to: 3.5 });
        r.set_from(9.0, 10.0);
        assert_eq!(r, Range { from: 3.0, to: 3.5 });
        r.set_to(f64::INFINITY, 10.0);
        r.set_from(f64::NAN, 10.0);
        assert_eq!(r, Range { from: 3.0, to: 10.0 });
        assert!(!r.whole(10.0));
        // The file turns out shorter than thought.
        r.set_from(8.0, 6.0);
        assert_eq!(r, Range { from: 5.5, to: 6.0 });
    }
    #[test]
    fn never_outside() {
        for length in ODD {
            for a in ODD {
                for b in ODD {
                    let mut r = Range { from: b, to: a };
                    for (first, second) in [(a, b), (b, a)] {
                        r.set_from(first, length);
                        let whole = sane(length);
                        let ok = |r: Range| r.from >= 0.0 && r.to <= whole && r.len() >= whole.min(GAP) - 1e-9;
                        assert!(ok(r), "{r:?} {length}");
                        r.set_to(second, length);
                        assert!(ok(r), "{r:?} {length}");
                    }
                }
            }
        }
        for i in 1..20_000 {
            let length = GAP + i as f64 * 0.0371;
            let mut r = Range::new(length);
            r.set_from(length, length);
            r.set_to(0.0, length);
            assert!(r.to <= length && r.len() > GAP - 1e-6, "{r:?} {length}");
        }
        assert!(Range::new(0.0).whole(0.0) && Range::new(f64::NAN).is_empty());
        assert_eq!(Range::new(0.0).loop_at(0.0), None);
    }
    #[test]
    fn grabbing() {
        let r = Range { from: 10.0, to: 20.0 };
        assert_eq!([5.0, 9.0, 13.0, 16.0, 21.0, 25.0].map(|t| r.near(t, 5.5)), [End::From, End::From, End::From, End::To, End::To, End::To].map(Some));
        assert_eq!([4.0, 15.0, 26.0, f64::NAN].map(|t| r.near(t, 2.0)), [None; 4]);
        assert_eq!((r.near(10.0, f64::NAN), r.near(10.0, -1.0), r.near(15.0, 5.0)), (None, None, Some(End::From)));
    }
    #[test]
    fn always_pulled_apart() {
        let length = 7200.0;
        let start = Range { from: 0.0, to: 0.5 };
        let end = Range { from: 7199.5, to: 7200.0 };
        let middle = Range { from: 100.0, to: 100.5 };
        assert_eq!([start.near(0.0, 20.0), start.near(9.0, 20.0)], [Some(End::To); 2]);
        assert_eq!([end.near(length, 20.0), end.near(7190.0, 20.0)], [Some(End::From); 2]);
        assert_eq!([middle.near(90.0, 20.0), middle.near(100.2, 20.0), middle.near(110.0, 20.0)], [End::From, End::From, End::To].map(Some));
        // The same when they are apart, but by less than can be seen.
        assert_eq!(Range { from: 7197.0, to: 7200.0 }.near(length, 20.0), Some(End::From));
        assert_eq!(Range { from: 0.0, to: 3.0 }.near(0.0, 20.0), Some(End::To));
        assert_eq!(Range { from: 0.0, to: 0.0 }.near(0.0, 1.0), Some(End::To));
    }
    #[test]
    fn looping() {
        let r = Range { from: 10.0, to: 20.0 };
        assert_eq!([9.8, 10.0, 19.9, f64::NAN].map(|t| r.loop_at(t)), [None; 4]);
        assert_eq!([0.0, 9.0, 20.0, 99.0].map(|t| r.loop_at(t)), [Some(10.0); 4]);
    }

    fn read(text: &str) -> Vec<String> {
        m3u_read(text, r"C:\Musik\Listen")
    }
    #[test]
    fn playlist_there_and_back() {
        let files = [r"C:\Musik\Über [Live] (1).mp3", r"\\nas\film\100% Größe #1.mkv", r"D:\a.b\Straße, 2.flac"].map(String::from);
        let text = m3u_write(&files);
        assert!(text.starts_with("#EXTM3U\r\n#EXTINF:-1,Über [Live] (1)\r\nC:\\Musik\\"));
        assert_eq!(read(&text), files);
        assert_eq!((m3u_write(&[]).as_str(), read("#EXTM3U\r\n"), read("")), ("#EXTM3U\r\n", vec![], vec![]));
        assert_eq!(read(&m3u_write(&["#1.mp3".into(), "a\nb.mp3".into(), "".into()])), [r"C:\Musik\Listen\#1.mp3"]);
    }
    #[test]
    fn playlist_paths() {
        let v = read("\u{feff}#EXTM3U\r\n  a [x].mp3 \r\n\r\n..\\b.mp3\n./sub/c.mp3\r/d.mp3\nE:/e.mp3\n..\\..\\..\\..\\f.mp3\n");
        assert_eq!(v, [r"C:\Musik\Listen\a [x].mp3", r"C:\Musik\b.mp3", r"C:\Musik\Listen\sub\c.mp3", r"C:\d.mp3", r"E:\e.mp3", r"C:\f.mp3"]);
        assert_eq!(m3u_read("a.mp3\n\\b.mp3\n..\\..\\c.mp3", r"\\nas\film\x"), [r"\\nas\film\x\a.mp3", r"\\nas\film\b.mp3", r"\\nas\film\c.mp3"]);
        assert_eq!((m3u_read("a.mp3", ""), m3u_read("a.mp3", r"C:\")), (vec!["a.mp3".to_string()], vec![r"C:\a.mp3".to_string()]));
    }
    #[test]
    fn playlist_urls() {
        let v = read(
            "file:///C:/M%C3%BCll%20%5B1%5D.mp3\nFILE://localhost/C:/a.mp3\nfile://nas/film/b.mkv\nfile:////nas/film/c.mkv\nfile:/C:/d.mp3\nfile://C:/e.mp3\nfile:///C:/100%.mp3\nfile:///C:/T%FCr.mp3\nfile:///C:/%zz%ä.mp3",
        );
        assert_eq!(v, [r"C:\Müll [1].mp3", r"C:\a.mp3", r"\\nas\film\b.mkv", r"\\nas\film\c.mkv", r"C:\d.mp3", r"C:\e.mp3", r"C:\100%.mp3", r"C:\Tür.mp3", r"C:\%zz%ä.mp3"]);
        assert!(read("http://x.de/a.mp3\nHTTPS://x.de/a.mp3\nrtsp://x/a.mp4\nfile:\nfile://\nfile:///C:/a%00.mp3\nfile:///C:/a%0A.mp3").is_empty());
    }
    #[test]
    fn playlist_only_media_once() {
        assert_eq!(read("a.txt\nx\n..\nÄ.mp3\nä.MP3\n.\\Ä.mp3\nC:/Musik/Listen/Ä.mp3\nb.exe\nöäü"), [r"C:\Musik\Listen\Ä.mp3"]);
        let many: String = (0..MOST + 5).map(|i| format!("{i}.mp3\n")).collect();
        assert_eq!(read(&many).len(), MOST);
    }
    #[test]
    fn names() {
        let name = |s: &str| safe_name(s).unwrap();
        assert_eq!(["Für Auto [1]", " AC/DC: Best? ", "Ende. . ", ".hidden", "a\tb\u{202e}c"].map(name), ["Für Auto [1]", "AC-DC- Best-", "Ende", "hidden", "abc"]);
        assert_eq!(["CON", "lpt1", "nul.txt", "COM² ", "con .x", "CONIN$"].map(name), ["_CON", "_lpt1", "_nul.txt", "_COM²", "_con .x", "_CONIN$"]);
        assert_eq!(["Console", "COM10", "COM", "LPT"].map(name), ["Console", "COM10", "COM", "LPT"]);
        assert_eq!(["", "  ", "..", "../..", r"\\", "\0", "???"].map(safe_name), [const { None }; 7]);
        assert_eq!([r"..\..\Windows\x", r"C:\x"].map(name), [r"-..-Windows-x", "C--x"]);
        assert_eq!(name(&"ü".repeat(200)).chars().count(), 80);
        // Cutting it off must not bring back what was just avoided.
        assert_eq!(name(&format!("CON{}x", " ".repeat(90))), "_CON");
        assert_eq!(name(&format!("{}. x", "a".repeat(79))), "a".repeat(79));
        assert!(name(&format!("CON.{}", "x".repeat(90))).chars().count() == 80);
    }

    #[test]
    fn last_played() {
        let mut s = Shelf::default();
        s.played(r"C:\Ä [1].mp4", 10.0, 100.0, 1);
        s.played("b.mp3", f64::NAN, f64::INFINITY, 2);
        s.played(r"c:/ä [1].MP4", 50.0, 100.0, 3);
        s.played("", 1.0, 1.0, 4);
        assert_eq!((s.recent.len(), s.recent[0].at, s.recent[0].when), (2, 50.0, 3));
        assert_eq!(s.recent.iter().map(Shelf::share).collect::<Vec<_>>(), [0.5, 0.0]);
        let back: Shelf = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        s.forget("B.mp3");
        assert_eq!(s.recent.len(), 1);
        for i in 0..100 {
            s.played(&format!("{i}.mp3"), 0.0, 0.0, i);
        }
        assert_eq!((s.recent.len(), s.recent[0].path.as_str(), s.recent[59].path.as_str()), (RECENT + 1, "99.mp3", "40.mp3"));
        // The film that was left in the middle is still known, the songs are not.
        assert_eq!((s.recent[60].path.as_str(), s.recent[60].at), (r"c:/ä [1].MP4", 50.0));
        s.clear_recent();
        s.forget("x");
        assert!(s.recent.is_empty());
    }
    #[test]
    fn only_what_is_really_gone() {
        let dir = std::env::temp_dir().join(format!("smooth-where-{}", std::process::id()));
        let file = dir.join("film.mp4").to_string_lossy().into_owned();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "x").unwrap();
        let there = whereabouts(&file);
        std::fs::remove_file(&file).unwrap();
        let gone = whereabouts(&file);
        std::fs::remove_dir(&dir).unwrap();
        // A whole folder that is missing looks the same as one on a drive that is.
        assert_eq!((there, gone, whereabouts(&file)), (Whereabouts::There, Whereabouts::Gone, Whereabouts::Unknown));
        assert_eq!((whereabouts("film-that-is-nowhere.mp4"), whereabouts("")), (Whereabouts::Unknown, Whereabouts::Unknown));
    }
    #[test]
    fn files_are_never_lost() {
        let after = |taken, ms| handing(taken, std::time::Duration::from_millis(ms));
        assert_eq!((after(Some(true), 0), after(Some(true), 60_000)), (Handing::Done, Handing::Done));
        // Busy or ending: once more, but not for ever.
        assert_eq!((after(Some(false), 0), after(Some(false), 11_000), after(Some(false), 12_000)), (Handing::Again, Handing::Again, Handing::Alone));
        assert_eq!((after(None, 0), after(None, 2900), after(None, 3000)), (Handing::Again, Handing::Again, Handing::Alone));
    }
    #[test]
    fn share_stays_in_bounds() {
        let r = |at, length| Shelf::share(&Recent { at, length, ..Default::default() });
        assert_eq!([r(5.0, 0.0), r(9.0, 3.0), r(-1.0, 3.0), r(f64::NAN, 3.0), r(1.0, f64::NAN)], [0.0, 1.0, 0.0, 0.0, 0.0]);
    }
    #[test]
    fn favourites() {
        let mut s = Shelf::default();
        assert!(!s.is_favourite("a") && !s.toggle("") && s.toggle(r"C:\Öl.mp3"));
        s.played(r"C:\Öl.mp3", 1.0, 2.0, 0);
        s.forget(r"C:\Öl.mp3");
        s.clear_recent();
        assert!(s.is_favourite("c:/öL.mp3") && !s.toggle("c:/öL.mp3") && s.favourites.is_empty());
        assert_eq!(serde_json::from_str::<Shelf>("{}").unwrap(), Shelf::default());
        assert_eq!(serde_json::from_str::<Shelf>(r#"{"recent":[{"path":"a","new":1}]}"#).unwrap().recent[0].path, "a");
    }

    #[test]
    fn typed_times() {
        let good = [("1:02:03", 3723.0), ("2:05", 125.0), ("95", 95.0), ("1h 5m", 3900.0), ("3m", 180.0), ("12,5", 12.5), (" 1:05,3 ", 65.3), ("0", 0.0), ("90:00", 5400.0)];
        let more = [("1h30", 5400.0), ("5m30", 330.0), ("1,5 h", 5400.0), ("90 Min", 5400.0), ("1 Std 2 min 3 sek", 3723.0), ("2H", 7200.0)];
        for (s, t) in good.into_iter().chain(more) {
            assert_eq!(parse_time(s), Some(t), "{s}");
        }
        for s in [
            "", " ", "-5", "-1:05", "1:-5", "1:75", "1:60:00", "1:2:3:4", ":", "1:", ":5", "1,5:00", "abc", "5x", "m", "5m 1h", "1h 1h", "1h 75m", "3s 5", "1 2", "1,2,3", ",", "5,", "NaN", "inf",
            "1e3", "+5", "ü", "5 ü", "1h -5m", "٣",
        ] {
            assert_eq!(parse_time(s), None, "{s}");
        }
        assert_eq!(parse_time(&"9".repeat(400)), None);
    }
    #[test]
    fn tenths() {
        assert_eq!([65.3, 59.96, 3599.99, 0.04, 9.95, -1.0, f64::NAN].map(precise), ["1:05,3", "1:00,0", "1:00:00,0", "0:00,0", "0:10,0", "0:00,0", "0:00,0"]);
        for i in 0..50_000 {
            let t = i as f64 / 10.0;
            assert!((parse_time(&precise(t)).unwrap() - t).abs() < 1e-6, "{t}");
        }
    }

    #[test]
    fn turning() {
        assert_eq!([0, 1, 2, 3, 7, u32::MAX].map(rotate), [1, 2, 3, 0, 0, 0]);
        assert_eq!(fitted(1920.0, 1080.0, 0, 960.0, 1000.0), (0.0, 230.0, 960.0, 540.0));
        assert_eq!(fitted(200.0, 100.0, 1, 400.0, 400.0), (100.0, 0.0, 200.0, 400.0));
        assert_eq!(fitted(200.0, 100.0, 2, 400.0, 400.0), (0.0, 100.0, 400.0, 200.0));
        assert_eq!(fitted(0.0, 100.0, 1, 400.0, 200.0), (200.0, 100.0, 0.0, 0.0));
        assert_eq!(fitted(200.0, 100.0, 3, 0.0, 0.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(fitted(f32::NAN, 1.0, 0, f32::INFINITY, -4.0), (0.0, 0.0, 0.0, 0.0));
    }
    #[test]
    fn no_thin_margins() {
        let at = |v: View| (v.x, v.y, v.w, v.h);
        let hd = |w, h, turn, full, fill| view(w, h, turn, 1920.0, 1080.0, full, fill);
        // What fits is left exactly as it is.
        let v = hd(1920.0, 1080.0, 0, true, false);
        assert_eq!((at(v), v.cropped, v.choice), ((0.0, 0.0, 1920.0, 1080.0), false, false));
        assert_eq!(at(view(1280.0, 720.0, 0, 3840.0, 2160.0, true, true)), (0.0, 0.0, 3840.0, 2160.0));
        // Odd sizes, 1.85:1, 2:1 and 16:10 fill the screen, a window shows all of them.
        for (w, h) in [(1918.0, 1078.0), (1920.0, 1088.0), (1998.0, 1080.0), (2000.0, 1000.0), (1920.0, 1200.0)] {
            let v = hd(w, h, 0, true, false);
            assert!(v.x <= 0.0 && v.y <= 0.0 && v.x + v.w >= 1920.0 && v.y + v.h >= 1080.0 && v.cropped && !v.choice, "{v:?}");
            let v = hd(w, h, 0, false, false);
            assert!(v.x >= 0.0 && v.y >= 0.0 && v.w <= 1920.0 && v.h <= 1080.0 && !v.cropped, "{v:?}");
        }
        assert_eq!(at(view(1920.0, 1080.0, 0, 1920.0, 1200.0, true, false)), (-107.0, 0.0, 2134.0, 1200.0));
        // A film in wide screen, an old one and one from a phone stay whole, until somebody wants it otherwise.
        assert_eq!(at(hd(2390.0, 1000.0, 0, true, false)), (0.0, 138.0, 1920.0, 804.0));
        for (w, h, turn) in [(2390.0, 1000.0, 0), (640.0, 480.0, 0), (1080.0, 1920.0, 0), (1920.0, 1080.0, 1)] {
            let (v, all) = (hd(w, h, turn, true, false), hd(w, h, turn, true, true));
            assert!(v.choice && !v.cropped && (v.x > 0.0) != (v.y > 0.0), "{v:?}");
            assert!(all.choice && all.cropped && all.w >= 1920.0 && all.h >= 1080.0, "{all:?}");
        }
        // Turned, the film from a phone fits.
        assert_eq!(at(hd(1080.0, 1920.0, 3, true, false)), (0.0, 0.0, 1920.0, 1080.0));
    }
    #[test]
    fn never_a_gap() {
        for (bw, bh) in [(1366.0, 768.0), (1920.0, 1080.0), (2560.0, 1600.0), (3440.0, 1440.0), (1081.0, 1921.0), (853.0, 479.0)] {
            for w in (40..4000).step_by(37) {
                for h in (40..2300).step_by(41) {
                    for turn in 0..2 {
                        for (full, fill) in [(true, false), (false, true), (false, false)] {
                            let v = view(w as f32, h as f32, turn, bw, bh, full, fill);
                            assert_eq!((v.x.fract(), v.y.fract(), v.x * 2.0 + v.w, v.y * 2.0 + v.h), (0.0, 0.0, bw, bh));
                            // One direction always fits exactly; the other one hangs over or leaves margins.
                            assert!(v.x == 0.0 || v.y == 0.0, "{v:?}");
                            assert!(!fill || v.x <= 0.0 && v.y <= 0.0, "{v:?}");
                            assert!(!full || v.choice || v.x <= 0.0 && v.y <= 0.0, "{v:?}");
                        }
                    }
                }
            }
        }
        for odd in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            assert_eq!(view(odd, 100.0, 0, 400.0, 200.0, true, true), View { x: 200.0, y: 100.0, ..View::default() });
            let v = view(200.0, 100.0, 0, odd, odd, true, false);
            assert_eq!((v.w, v.h), (0.0, 0.0));
        }
    }
    #[test]
    fn labels() {
        assert_eq!([-3, 0, 1, 59, 60, 61, 120].map(sleep_label), ["gleich", "gleich", "noch 1 Min.", "noch 59 Min.", "noch 1 Std.", "noch 1 Std. 1 Min.", "noch 2 Std."]);
        assert_eq!([0.5, -0.5, 0.25, 0.0, -0.0, 1.0, -30.0, 99.0, f64::NAN].map(shift_label), ["+0,5 s", "−0,5 s", "+0,25 s", "0 s", "0 s", "+1 s", "−30 s", "+30 s", "0 s"]);
    }
    #[test]
    fn shifting() {
        assert_eq!([later(0.0, 0.25), later(29.9, 0.25), later(-30.0, -0.25), later(1.0, f64::NAN), later(f64::NAN, 0.5)], [0.25, 30.0, -30.0, 1.0, 0.5]);
        assert!(later(0.25, -0.25).is_sign_positive() && later(-0.1, 0.0).is_sign_positive());
        let there = (0..200).fold(0.0, |s, _| later(s, 0.25));
        assert_eq!((there, (0..120).fold(there, |s, _| later(s, -0.25))), (30.0, 0.0));
    }
}
