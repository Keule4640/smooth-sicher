//! What a media player has to decide without asking Windows: which files are media, what comes next,
//! and what a subtitle file says at a moment.
use std::cmp::Ordering;

pub const VIDEO: &[&str] = &["mp4", "m4v", "mkv", "mov", "avi", "wmv", "webm", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "3g2", "asf", "ogv"];
pub const AUDIO: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "wma", "ogg", "oga", "opus", "aif", "aiff", "ac3", "mka"];

fn ext(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase())
}
pub fn is_video(path: &str) -> bool {
    VIDEO.contains(&ext(path).as_str())
}
pub fn is_media(path: &str) -> bool {
    is_video(path) || AUDIO.contains(&ext(path).as_str())
}
/// The name of a file without folder and ending.
pub fn stem(path: &str) -> &str {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |s| if s.0.is_empty() { name } else { s.0 })
}
/// Without the backslash at the end, except for a drive: `E:` alone is not the top of it.
pub fn folder(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or("", |i| if path[..i].ends_with(':') { &path[..=i] } else { &path[..i] })
}

/// The order Explorer uses: `Folge 2` before `Folge 10`, and capitals do not matter.
pub fn natural(a: &str, b: &str) -> Ordering {
    let chars = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<Vec<char>>();
    let (x, y) = (chars(a), chars(b));
    let (mut i, mut j) = (0, 0);
    // The digits from here on without leading zeros, and where they end.
    let number = |v: &[char], from: usize| {
        let end = v[from..].iter().position(|c| !c.is_ascii_digit()).map_or(v.len(), |n| from + n);
        let start = v[from..end].iter().position(|c| *c != '0').map_or(end, |n| from + n);
        (v[start..end].to_vec(), end)
    };
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let ((m, to_i), (n, to_j)) = (number(&x, i), number(&y, j));
            match m.len().cmp(&n.len()).then_with(|| m.cmp(&n)) {
                Ordering::Equal => (i, j) = (to_i, to_j),
                o => return o,
            }
        } else if x[i] != y[j] {
            return x[i].cmp(&y[j]);
        } else {
            (i, j) = (i + 1, j + 1);
        }
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

/// `1:05`, `1:02:09`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// What is played, one after the other.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub files: Vec<String>,
    pub at: usize,
    pub repeat: Repeat,
    /// The order in which a shuffled list is gone through.
    order: Option<Vec<usize>>,
}
impl Queue {
    pub fn now(&self) -> Option<&str> {
        self.files.get(self.at).map(|s| s.as_str())
    }
    pub fn set(&mut self, files: Vec<String>, at: usize, seed: u64) {
        (self.files, self.at) = (files, at);
        if self.order.is_some() {
            self.shuffle(true, seed);
        }
    }
    pub fn add(&mut self, files: Vec<String>, seed: u64) {
        for f in files {
            if !self.files.contains(&f) {
                self.files.push(f);
            }
        }
        if self.order.is_some() {
            self.shuffle(true, seed);
        }
    }
    pub fn remove(&mut self, i: usize) {
        if i >= self.files.len() {
            return;
        }
        // In a shuffled list the next one is not the neighbour.
        let next = self.order.as_ref().filter(|_| i == self.at).and_then(|o| {
            let p = o.iter().position(|x| *x == i)?;
            o.get(p + 1).or_else(|| o.get(p.checked_sub(1)?)).copied()
        });
        self.files.remove(i);
        if i < self.at {
            self.at -= 1;
        }
        if let Some(n) = next {
            self.at = if n > i { n - 1 } else { n };
        }
        self.at = self.at.min(self.files.len().saturating_sub(1));
        if let Some(o) = &mut self.order {
            o.retain(|x| *x != i);
            o.iter_mut().filter(|x| **x > i).for_each(|x| *x -= 1);
        }
    }
    pub fn shuffled(&self) -> bool {
        self.order.is_some()
    }
    /// The one that plays stays first, the rest is mixed.
    pub fn shuffle(&mut self, on: bool, seed: u64) {
        if !on {
            self.order = None;
            return;
        }
        let mut rest: Vec<usize> = (0..self.files.len()).filter(|i| *i != self.at).collect();
        let mut x = seed | 1;
        for i in (1..rest.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            rest.swap(i, (x % (i as u64 + 1)) as usize);
        }
        if self.at < self.files.len() {
            rest.insert(0, self.at);
        }
        self.order = Some(rest);
    }
    /// Which one is `by` further on. Going past the end works only when the whole list is repeated.
    fn step(&self, by: isize) -> Option<usize> {
        let n = self.files.len() as isize;
        if n == 0 {
            return None;
        }
        let place = match &self.order {
            Some(o) => o.iter().position(|i| *i == self.at)? as isize,
            None => self.at as isize,
        };
        let mut to = place + by;
        if !(0..n).contains(&to) {
            if self.repeat != Repeat::All {
                return None;
            }
            to = to.rem_euclid(n);
        }
        Some(self.order.as_ref().map_or(to as usize, |o| o[to as usize]))
    }
    /// Go there; `false` when there is nothing.
    pub fn go(&mut self, by: isize) -> bool {
        let to = self.step(by);
        self.at = to.unwrap_or(self.at);
        to.is_some()
    }
    /// The file has come to its end: is there something to play now?
    pub fn ended(&mut self) -> bool {
        self.repeat == Repeat::One && !self.files.is_empty() || self.go(1)
    }
}

/// How many files in a row could not be played. Only one that was really heard or seen ends the row:
/// some open without complaint and fail right after that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Misses {
    row: usize,
    /// Where the file was the last time, and how much of it has been played.
    at: Option<f64>,
    ran: f64,
}
impl Misses {
    /// Another one. `true` when in a list of `files` there is one left to try.
    pub fn missed(&mut self, files: usize) -> bool {
        *self = Misses { row: self.row + 1, ..Default::default() };
        self.row < files
    }
    /// Where the file is, asked again and again; `None` while nothing plays.
    pub fn at(&mut self, at: Option<f64>) {
        // More than a second at once is a jump.
        if let (Some(a), Some(b)) = (self.at, at) {
            self.ran += Some(b - a).filter(|d| (0.0..1.0).contains(d)).unwrap_or(0.0);
        }
        self.at = at;
        if self.ran >= 1.0 {
            *self = Misses { at, ..Default::default() };
        }
    }
}

/// A line of a subtitle file: from, to, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub from: f64,
    pub to: f64,
    pub text: String,
}
/// Text files with subtitles are written in all kinds of ways.
pub fn decode(b: &[u8]) -> String {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        // Not UTF-8: the old Western code page, near enough to Latin-1.
        _ => String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|c| *c as char).collect()),
    }
}
/// SubRip and WebVTT.
pub fn subtitles(text: &str) -> Vec<Cue> {
    fn time(s: &str) -> Option<f64> {
        let s = s.split_whitespace().next()?.replace(',', ".");
        let mut t = 0.0;
        for part in s.split(':') {
            t = t * 60.0 + part.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)?;
        }
        Some(t)
    }
    let mut out = vec![];
    let mut lines = text.lines().peekable();
    // The line before a time is its number.
    let number = |l: &str| l.trim().parse::<u64>().ok();
    let mut before = "";
    while let Some(l) = lines.next() {
        let own = number(std::mem::replace(&mut before, l));
        let Some((a, b)) = l.split_once("-->") else { continue };
        let (Some(from), Some(to)) = (time(a), time(b)) else { continue };
        let mut said = vec![];
        while let Some(l) = lines.next_if(|l| !l.trim().is_empty() && !l.contains("-->")) {
            said.push(plain(l));
            before = l;
        }
        // Without an empty line in between, the last one is already the number of the next.
        if lines.peek().is_some_and(|l| l.contains("-->")) && own.is_some() && number(before).and_then(|n| n.checked_sub(1)) == own {
            said.pop();
        }
        let text = said.join("\n").trim().to_string();
        if !text.is_empty() && to > from {
            out.push(Cue { from, to, text });
        }
    }
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}
/// Without `<i>` and `{\an8}`.
pub fn plain(s: &str) -> String {
    // Where the next `c` is. Remembered until it is passed: a long line full of `<` would take for ever.
    fn next(s: &str, from: usize, c: char, seen: &mut Option<usize>) -> Option<usize> {
        if seen.is_none_or(|n| n < from) {
            *seen = Some(s[from..].find(c).map_or(s.len(), |n| n + from));
        }
        seen.filter(|n| *n < s.len())
    }
    let (mut out, mut at) = (String::new(), 0);
    let (mut angle, mut curly, mut colon) = (None, None, None);
    while let Some(i) = s[at..].find(['<', '{']).map(|i| at + i) {
        out.push_str(&s[at..i]);
        let end = if s[i..].starts_with('<') { next(s, i, '>', &mut angle) } else { next(s, i, '}', &mut curly) };
        // Only what is closed again is a tag: "I <3 you" is not.
        at = match end {
            Some(n) if !s[i + 1..].starts_with(|c: char| c.is_ascii_digit() || c.is_whitespace()) || next(s, i + 1, ':', &mut colon).is_some_and(|c| c < n) => n + 1,
            _ => {
                out.push_str(&s[i..i + 1]);
                i + 1
            }
        }
    }
    out.push_str(&s[at..]);
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").trim().to_string()
}
pub fn said(cues: &[Cue], at: f64) -> String {
    let end = cues.partition_point(|c| c.from <= at);
    // Overlapping ones are rare and close together.
    cues[end.saturating_sub(8)..end].iter().filter(|c| at < c.to).map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// Where to go on with a long file: not at its very beginning, and not in the credits.
pub fn worth_keeping(at: f64, length: f64) -> bool {
    length >= 600.0 && at >= 30.0 && at < length * 0.95
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        assert!(is_video(r"C:\a.b\Film.MKV") && is_media("x.flac") && !is_media("x.txt") && !is_media(r"C:\a.mp3\x"));
        assert_eq!((stem(r"C:\a\Folge 1.2.mp4"), stem("mp4"), folder(r"C:\a\b.mp4")), ("Folge 1.2", "mp4", r"C:\a"));
        assert_eq!((folder(r"E:\b.mp4"), folder("E:/b.mp4"), folder("b.mp4"), folder(r"\\nas\film\b.mp4")), (r"E:\", "E:/", "", r"\\nas\film"));
    }
    #[test]
    fn like_explorer() {
        let mut v = ["Folge 10", "folge 2", "Folge 02b", "Folge 1", "a", "Folge"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a", "Folge", "Folge 1", "folge 2", "Folge 02b", "Folge 10"]);
        assert_eq!((natural("1", "1"), natural("007", "7"), natural("7x", "007")), (Ordering::Equal, Ordering::Less, Ordering::Greater));
    }
    #[test]
    fn times() {
        assert_eq!([0.0, 65.9, 3729.0, -3.0].map(clock), ["0:00", "1:05", "1:02:09", "0:00"]);
        assert!(worth_keeping(100.0, 3600.0) && !worth_keeping(3590.0, 3600.0) && !worth_keeping(100.0, 200.0));
    }
    fn three() -> Queue {
        let mut q = Queue::default();
        q.set(["a", "b", "c"].map(String::from).to_vec(), 1, 7);
        q
    }
    #[test]
    fn one_after_the_other() {
        let mut q = three();
        assert!(q.ended() && q.now() == Some("c") && !q.ended() && q.now() == Some("c"));
        q.repeat = Repeat::All;
        assert!(q.ended() && q.now() == Some("a") && q.go(-1) && q.now() == Some("c"));
        q.repeat = Repeat::One;
        assert!(q.ended() && q.now() == Some("c") && !q.go(1));
        assert!(!Queue::default().ended() && !Queue::default().go(-1));
    }
    /// How many files are tried until it stops, at most 50. Each one says these places, then it fails.
    fn tries(mut m: Misses, files: usize, places: &[f64]) -> usize {
        let mut q = Queue { repeat: Repeat::All, ..Default::default() };
        q.set((0..files).map(|i| i.to_string()).collect(), 0, 1);
        for n in 1..50 {
            places.iter().for_each(|p| m.at(Some(*p)));
            if !m.missed(files) || !q.go(1) {
                return n;
            }
            m.at(None);
        }
        50
    }
    #[test]
    fn gives_up_when_nothing_plays() {
        let new = Misses::default();
        assert_eq!((tries(new, 3, &[]), tries(new, 3, &[0.0, 0.0, 0.0])), (3, 3));
        // Going on in the middle of a film is not playing it.
        assert_eq!(tries(new, 3, &[0.0, 1800.0, 1800.0, 1800.1]), 3);
        // These do play for a while.
        let played: Vec<f64> = (0..20).map(|i| i as f64 * 0.1).collect();
        assert_eq!(tries(new, 3, &played), 50);
    }
    #[test]
    fn mixed_but_each_once() {
        let mut q = Queue::default();
        q.set((0..20).map(|i| i.to_string()).collect(), 5, 1);
        q.shuffle(true, 99);
        let mut seen = vec![q.now().unwrap().to_string()];
        while q.go(1) {
            seen.push(q.now().unwrap().to_string());
        }
        assert_eq!((seen.len(), seen[0].as_str()), (20, "5"));
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 20);
    }
    #[test]
    fn taking_out() {
        let mut q = three();
        q.shuffle(true, 3);
        q.remove(0);
        assert_eq!((q.now(), q.files.len()), (Some("b"), 2));
        assert!(q.go(1) && q.now() == Some("c") && !q.go(1));
        q.remove(1);
        q.remove(0);
        q.remove(0);
        assert_eq!(q.now(), None);
        q.add(vec!["x".into(), "x".into()], 1);
        assert_eq!(q.files, ["x"]);
    }
    #[test]
    fn reads_subtitles() {
        let c = subtitles("1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>Hallo</i>\r\n{\\an8}Welt &amp; so\r\n\r\n2\r\n00:00:02,000 --> 00:00:04,000\r\nZwei\r\n");
        assert_eq!((c.len(), c[0].text.as_str()), (2, "Hallo\nWelt & so"));
        assert_eq!([said(&c, 1.0), said(&c, 2.5), said(&c, 3.5), said(&c, 4.0)], ["", "Hallo\nWelt & so\nZwei", "Zwei", ""]);
        let v = subtitles("WEBVTT\n\n01:00.000 --> 01:02.000 line:90%\nHi\n\nx --> y\nno\n");
        assert_eq!(v, [Cue { from: 60.0, to: 62.0, text: "Hi".into() }]);
        assert!(subtitles("").is_empty() && said(&[], 1.0).is_empty());
    }
    #[test]
    fn subtitles_without_empty_lines() {
        let t = |a: u32| format!("00:00:0{a},000 --> 00:00:0{},000", a + 1);
        let read = |s: String| subtitles(&s).into_iter().map(|c| c.text).collect::<Vec<_>>();
        assert_eq!(read(format!("1\n{}\nA\n2\n{}\nB\n3\n{}\nC\n", t(1), t(2), t(3))), ["A", "B", "C"]);
        assert_eq!(read(format!("1\n{}\n2\n{}\nB\n", t(1), t(2))), ["B"]);
        // Somebody who counts down says so.
        assert_eq!(read(format!("{}\n3\n{}\n2\n{}\n1\n", t(1), t(2), t(3))), ["3", "2", "1"]);
        assert_eq!(read(format!("1\n{}\n3\n\n2\n{}\n2\n\n3\n{}\n1\n", t(1), t(2), t(3))), ["3", "2", "1"]);
    }
    #[test]
    fn removing_keeps_the_shuffled_order() {
        for seed in 0..40 {
            let mut q = Queue::default();
            q.set((0..8).map(|i| i.to_string()).collect(), 3, seed);
            q.shuffle(true, seed);
            q.go(1);
            let mut seen = vec!["3".to_string()];
            q.remove(q.at);
            loop {
                seen.push(q.now().unwrap().into());
                if !q.go(1) {
                    break;
                }
            }
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), 7, "{seen:?}");
        }
    }
    #[test]
    fn tags_and_hearts() {
        assert_eq!(plain("I <3 you > me"), "I <3 you > me");
        assert_eq!(plain("<b>x</b> {\\an8}<00:01.000>y {"), "x y {");
    }
    #[test]
    fn tags_are_found_in_one_go() {
        // Looks for the end of each tag anew: simple, and far too slow for a long line.
        fn simple(s: &str) -> String {
            let (mut out, mut rest) = (String::new(), s);
            while let Some(i) = rest.find(['<', '{']) {
                let (before, tag) = rest.split_at(i);
                out.push_str(before);
                match tag.find(if tag.starts_with('<') { '>' } else { '}' }) {
                    Some(n) if !tag[1..].starts_with(|c: char| c.is_ascii_digit() || c.is_whitespace()) || tag[1..n].contains(':') => rest = &tag[n + 1..],
                    _ => {
                        out.push_str(&tag[..1]);
                        rest = &tag[1..];
                    }
                }
            }
            (out + rest).trim().to_string()
        }
        let (mut x, signs) = (7u32, ['<', '>', '{', '}', ':', '3', ' ', 'b', 'ü', '/']);
        for _ in 0..50_000 {
            let s: String = (0..12)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    signs[(x >> 16) as usize % signs.len()]
                })
                .collect();
            assert_eq!(plain(&s), simple(&s), "{s:?}");
        }
        for s in ["<".repeat(1_000_000), "<1".repeat(500_000) + ">", "{ ".repeat(500_000) + "}"] {
            let start = std::time::Instant::now();
            assert_eq!(plain(&s), s);
            assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        }
    }
    #[test]
    fn any_encoding() {
        assert_eq!(decode("Tür".as_bytes()), "Tür");
        assert_eq!(decode(b"T\xfcr"), "Tür");
        assert_eq!(decode(b"\xef\xbb\xbfa"), "a");
        assert_eq!(decode(b"\xff\xfeT\0\xfc\0"), "Tü");
    }
}
