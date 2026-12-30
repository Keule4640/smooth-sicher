//! The equalizer of the player: how it is set, and what it does to the sound.
use std::f64::consts::{PI, SQRT_2};

/// The middle of each band, in hertz.
pub const BANDS: [f64; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// The most a band is raised or lowered, and the most extra bass, in decibels.
pub const MOST: f32 = 12.0;
/// Everything below about this is bass.
const DEEP: f64 = 95.0;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Sound {
    pub on: bool,
    /// 0 to `MOST`.
    pub bass: f32,
    pub bands: [f32; 10],
}
impl Default for Sound {
    fn default() -> Sound {
        Sound { on: false, bass: 0.0, bands: [0.0; 10] }
    }
}
/// Ready-made ones: the name, the bass, the bands.
pub const READY: [(&str, f32, [f32; 10]); 6] = [
    ("Neutral", 0.0, [0.0; 10]),
    ("Bass", 7.0, [2.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Rock", 2.0, [3.0, 3.0, 2.0, 0.0, -1.0, -0.5, 1.0, 2.5, 3.0, 3.0]),
    ("Pop", 1.0, [-0.5, 0.5, 1.5, 2.5, 3.0, 2.0, 0.5, 0.5, 1.0, 1.5]),
    ("Stimme", 0.0, [-5.0, -4.0, -2.0, 0.0, 1.5, 3.0, 3.5, 2.5, 0.0, -2.0]),
    ("Höhen", 0.0, [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.5, 3.0, 4.5, 5.0]),
];
/// One number for on, one for the bass, ten for the bands.
pub const NUMBERS: usize = 12;

impl Sound {
    /// Nothing out of range and no odd numbers, wherever they came from.
    pub fn sane(mut self) -> Sound {
        let good = |v: f32, least: f32| if v.is_finite() { v.clamp(least, MOST) } else { 0.0 };
        self.bass = good(self.bass, 0.0);
        self.bands = self.bands.map(|v| good(v, -MOST));
        self
    }
    /// 0 is the bass, then the bands.
    pub fn get(&self, n: usize) -> f32 {
        if n == 0 {
            self.bass
        } else {
            self.bands.get(n - 1).copied().unwrap_or(0.0)
        }
    }
    pub fn set(&mut self, n: usize, v: f32) {
        match n {
            0 => self.bass = v,
            n if n <= self.bands.len() => self.bands[n - 1] = v,
            _ => {}
        }
        *self = self.sane();
    }
    pub fn flat(&self) -> bool {
        self.bass == 0.0 && self.bands.iter().all(|b| *b == 0.0)
    }
    /// Which of the ready-made ones it is.
    pub fn ready(&self) -> Option<usize> {
        READY.iter().position(|r| r.1 == self.bass && r.2 == self.bands)
    }
    pub fn numbers(&self) -> [f32; NUMBERS] {
        let mut v = [0.0; NUMBERS];
        v[0] = self.on as u8 as f32;
        v[1] = self.bass;
        v[2..].copy_from_slice(&self.bands);
        v
    }
    pub fn from_numbers(v: &[f32; NUMBERS]) -> Sound {
        let mut s = Sound { on: v[0] > 0.5, bass: v[1], bands: [0.0; 10] };
        s.bands.copy_from_slice(&v[2..]);
        s.sane()
    }
}
/// `0`, `+6`, `−3,5`.
pub fn label(v: f32) -> String {
    let t = (v * 2.0).round() as i32;
    let sign = match t {
        0 => "",
        t if t > 0 => "+",
        _ => "−",
    };
    format!("{sign}{}{}", t.abs() / 2, if t % 2 == 0 { "" } else { ",5" })
}
/// Where a slider was let go, 0 to 1, as decibels in halves. The middle holds on a little.
pub fn dragged(n: usize, at: f64) -> f32 {
    let at = at.clamp(0.0, 1.0) as f32;
    let v = if n == 0 { at * MOST } else { (at * 2.0 - 1.0) * MOST };
    let v = (v * 2.0).round() / 2.0;
    if v.abs() < 0.75 {
        0.0
    } else {
        v
    }
}

/// A filter of the usual kind, after the "Audio EQ Cookbook" by Robert Bristow-Johnson.
#[derive(Clone, Copy, Debug)]
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
}
impl Filter {
    fn peak(rate: f64, hertz: f64, db: f64) -> Filter {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * PI * hertz / rate;
        // One octave wide.
        let al = w.sin() / (2.0 * SQRT_2);
        let n = 1.0 + al / a;
        Filter { b: [(1.0 + al * a) / n, -2.0 * w.cos() / n, (1.0 - al * a) / n], a: [-2.0 * w.cos() / n, (1.0 - al / a) / n] }
    }
    /// Raises everything below.
    fn shelf(rate: f64, hertz: f64, db: f64) -> Filter {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * PI * hertz / rate;
        let (c, k) = (w.cos(), a.sqrt() * w.sin() * SQRT_2);
        let n = (a + 1.0) + (a - 1.0) * c + k;
        Filter {
            b: [a * ((a + 1.0) - (a - 1.0) * c + k) / n, 2.0 * a * ((a - 1.0) - (a + 1.0) * c) / n, a * ((a + 1.0) - (a - 1.0) * c - k) / n],
            a: [-2.0 * ((a - 1.0) + (a + 1.0) * c) / n, ((a + 1.0) + (a - 1.0) * c - k) / n],
        }
    }
    /// How much it changes a tone, in decibels.
    fn at(&self, rate: f64, hertz: f64) -> f64 {
        let w = 2.0 * PI * hertz / rate;
        let part = |k0: f64, k1: f64, k2: f64| {
            let re = k0 + k1 * w.cos() + k2 * (2.0 * w).cos();
            let im = k1 * w.sin() + k2 * (2.0 * w).sin();
            re * re + im * im
        };
        10.0 * (part(self.b[0], self.b[1], self.b[2]) / part(1.0, self.a[0], self.a[1])).log10()
    }
}

/// How fast a new setting comes in: this share of the way with each sample at 48 kHz.
const GLIDE: f64 = 0.002;
/// So many frames at once, and how many decibels a band may move from one to the next.
const PIECE: usize = 32;
const MOVE: f64 = 0.06;
/// Never louder than this.
const CEILING: f64 = 0.98;

/// Works on the sound itself, for one stream.
pub struct Equalizer {
    rate: f64,
    channels: usize,
    filters: Vec<Filter>,
    /// Two numbers for each filter and channel.
    past: Vec<[f64; 2]>,
    /// The bass and the bands as they are now, and as they are to be. In between they glide.
    now: [f64; 11],
    to: [f64; 11],
    /// What the sound is turned down by beforehand, so that there is room.
    room: f64,
    room_to: f64,
    /// 0 is the sound as it came, 1 the changed one.
    mix: f64,
    goal: f64,
    /// Turns down what would still be too loud.
    hold: f64,
}
impl Equalizer {
    pub fn new(rate: u32, channels: u32) -> Equalizer {
        Equalizer {
            rate: rate.clamp(8_000, 768_000) as f64,
            channels: (channels as usize).clamp(1, 16),
            filters: vec![],
            past: vec![],
            now: [0.0; 11],
            to: [0.0; 11],
            room: 1.0,
            room_to: 1.0,
            mix: 0.0,
            goal: 0.0,
            hold: 1.0,
        }
    }
    pub fn configure(&mut self, s: &Sound) {
        let s = s.sane();
        if !s.on || s.flat() {
            // The filters stay until the sound is back as it was.
            self.goal = 0.0;
            return;
        }
        self.to = std::array::from_fn(|n| s.get(n) as f64);
        let f = self.build(&self.to);
        // Half of what is added is taken away again: still louder, but seldom held back.
        let top = self.top();
        let most = (0..=60).map(|i| 20.0 * (1000f64).powf(i as f64 / 60.0)).filter(|h| *h < top).map(|h| f.iter().map(|f| f.at(self.rate, h)).sum::<f64>()).fold(0.0, f64::max);
        self.room_to = 10f64.powf(-most / 40.0);
        self.past.resize(f.len() * self.channels, [0.0; 2]);
        if self.idle() {
            // Nothing is heard of it yet, so it can begin where it is to be.
            self.settle();
        }
        self.goal = 1.0;
    }
    fn top(&self) -> f64 {
        self.rate * 0.45
    }
    /// All of them, also those that do nothing now: what they remember has to stay in its place.
    fn build(&self, db: &[f64; 11]) -> Vec<Filter> {
        let mut f = vec![Filter::shelf(self.rate, DEEP, db[0])];
        f.extend(BANDS.iter().zip(&db[1..]).filter(|(h, _)| **h < self.top()).map(|(h, db)| Filter::peak(self.rate, *h, *db)));
        f
    }
    fn settle(&mut self) {
        (self.now, self.room, self.hold) = (self.to, self.room_to, 1.0);
        self.filters = self.build(&self.now);
        self.past.fill([0.0; 2]);
    }
    /// The sound jumps to another place.
    pub fn reset(&mut self) {
        self.settle();
        self.mix = self.goal;
    }
    pub fn idle(&self) -> bool {
        self.goal == 0.0 && self.mix == 0.0
    }
    /// Samples of all channels one after the other, from -1 to 1.
    pub fn process(&mut self, v: &mut [f32]) {
        if self.idle() || self.filters.is_empty() {
            return;
        }
        let glide = GLIDE * 48_000.0 / self.rate;
        let back = 1.0 / (0.25 * self.rate);
        let mut out = [0.0f64; 16];
        for piece in v.chunks_mut(self.channels * PIECE) {
            if self.now != self.to {
                let step = MOVE * 48_000.0 / self.rate;
                for (d, t) in self.now.iter_mut().zip(self.to) {
                    *d += (t - *d).clamp(-step, step);
                }
                self.filters = self.build(&self.now);
            }
            for frame in piece.chunks_exact_mut(self.channels) {
                self.room += (self.room_to - self.room) * glide;
                let mut peak = 0.0f64;
                for (c, x) in frame.iter().enumerate() {
                    let mut y = if x.is_finite() { *x as f64 } else { 0.0 } * self.room;
                    for (f, z) in self.filters.iter().zip(self.past[c..].iter_mut().step_by(self.channels)) {
                        let o = f.b[0] * y + z[0];
                        z[0] = f.b[1] * y - f.a[0] * o + z[1];
                        z[1] = f.b[2] * y - f.a[1] * o;
                        y = o;
                    }
                    out[c] = y;
                    peak = peak.max(y.abs());
                }
                self.hold = (self.hold + (1.0 - self.hold) * back).min(1.0);
                if peak * self.hold > CEILING {
                    self.hold = CEILING / peak;
                }
                self.mix += (self.goal - self.mix).clamp(-glide, glide);
                for (x, y) in frame.iter_mut().zip(out) {
                    *x = (*x as f64 * (1.0 - self.mix) + y * self.hold * self.mix) as f32;
                }
            }
        }
        // Numbers too small to hear are slow to work with.
        for z in self.past.iter_mut().flatten() {
            if z.abs() < 1e-18 {
                *z = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: f64, hertz: f64, loud: f64, n: usize) -> Vec<f32> {
        (0..n).flat_map(|i| [(2.0 * PI * hertz * i as f64 / rate).sin() * loud; 2]).map(|v| v as f32).collect()
    }
    /// How much louder a tone comes out, without what is taken away beforehand.
    fn gain(rate: u32, s: Sound, hertz: f64) -> f64 {
        let mut e = Equalizer::new(rate, 2);
        e.configure(&s);
        e.reset();
        let n = rate as usize;
        let mut v = tone(rate as f64, hertz, 0.05, n);
        let rms = |v: &[f32]| (v[n..].iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / n as f64).sqrt();
        let before = rms(&v);
        e.process(&mut v);
        20.0 * (rms(&v) / before / e.room).log10()
    }
    fn with(n: usize, v: f32) -> Sound {
        let mut s = Sound { on: true, ..Default::default() };
        s.set(n, v);
        s
    }

    #[test]
    fn each_band_does_what_it_says() {
        for rate in [44_100, 48_000, 96_000] {
            for (i, h) in BANDS.iter().enumerate() {
                for db in [6.0, -9.0] {
                    let g = gain(rate, with(i + 1, db), *h);
                    assert!((g - db as f64).abs() < 0.15, "{rate} {h}: {g}");
                }
            }
        }
        // And leaves alone what is far away.
        assert!(gain(48_000, with(1, 12.0), 1000.0).abs() < 0.1);
        assert!(gain(48_000, with(10, 12.0), 200.0).abs() < 0.1);
    }
    #[test]
    fn bass_is_deep() {
        assert!((gain(48_000, with(0, 10.0), 30.0) - 10.0).abs() < 0.6);
        assert!(gain(48_000, with(0, 10.0), 1000.0).abs() < 0.1);
    }
    #[test]
    fn off_or_flat_changes_nothing() {
        let v = tone(48_000.0, 440.0, 0.9, 5000);
        for s in [Sound::default(), Sound { on: true, ..Default::default() }, Sound { on: false, bass: 9.0, ..Default::default() }] {
            let mut e = Equalizer::new(48_000, 2);
            e.configure(&s);
            let mut w = v.clone();
            e.process(&mut w);
            assert_eq!(v, w);
        }
        // Switched off while it plays: after a moment the sound is untouched again.
        let mut e = Equalizer::new(48_000, 2);
        e.configure(&with(0, 12.0));
        e.process(&mut v.clone());
        e.configure(&Sound::default());
        e.process(&mut v.clone());
        assert!(e.idle());
    }
    #[test]
    fn never_too_loud() {
        for s in [Sound { on: true, bass: 12.0, bands: [12.0; 10] }, with(0, 12.0)] {
            for h in [30.0, 60.0, 1000.0, 9000.0] {
                let mut e = Equalizer::new(44_100, 2);
                e.configure(&s);
                e.reset();
                let mut v = tone(44_100.0, h, 1.0, 44_100);
                e.process(&mut v);
                let peak = v.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                assert!(peak <= 0.981 && peak > 0.5, "{h}: {peak}");
            }
        }
    }
    #[test]
    fn no_clicks_when_changed() {
        let mut e = Equalizer::new(48_000, 2);
        let mut v = tone(48_000.0, 100.0, 0.3, 48_000);
        for (i, part) in v.chunks_mut(960).enumerate() {
            e.configure(&match i % 7 {
                0 => Sound::default(),
                n => with(0, n as f32 * 0.5),
            });
            e.process(part);
        }
        let jump = v.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        // The tone itself moves by 0.004 with each sample, louder and glided a few times that.
        assert!(jump < 0.03, "{jump}");
    }
    #[test]
    fn no_clicks_between_ready_made_ones() {
        for (a, b) in [(1, 4), (5, 1), (2, 4), (0, 1), (1, 0)] {
            for hertz in [60.0, 1000.0] {
                let set = |n: usize| Sound { on: true, bass: READY[n].1, bands: READY[n].2 };
                let mut e = Equalizer::new(48_000, 1);
                e.configure(&set(a));
                e.reset();
                let mut v: Vec<f32> = (0..48_000).map(|i| ((2.0 * PI * hertz * i as f64 / 48_000.0).sin() * 0.3) as f32).collect();
                for (i, part) in v.chunks_mut(480).enumerate() {
                    if i == 50 {
                        e.configure(&set(b));
                    }
                    e.process(part);
                }
                // A click bends the curve sharply. A tone, however loud, never does.
                let bend = v.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
                let tone = (0.98 * (2.0 * PI * hertz / 48_000.0).powi(2)) as f32;
                assert!(bend < tone * 1.5 + 0.0025, "{a} to {b} at {hertz}: {bend} {tone}");
            }
        }
    }
    #[test]
    fn channels_do_not_mix_and_odd_input_is_harmless() {
        let mut v: Vec<f32> = (0..9600).flat_map(|i| [(i as f32 * 0.02).sin() * 0.5, 0.0]).collect();
        let mut e = Equalizer::new(48_000, 2);
        e.configure(&with(0, 12.0));
        e.reset();
        e.process(&mut v);
        assert!(v.chunks(2).all(|f| f[1] == 0.0));
        let mut w = vec![f32::NAN, f32::INFINITY, 0.1, 0.1, 0.3];
        e.process(&mut w);
        assert!(w[2..].iter().all(|x| x.is_finite()));
        let mut later = tone(48_000.0, 500.0, 0.2, 100);
        e.process(&mut later);
        assert!(later.iter().all(|x| x.is_finite()));
        for (rate, ch) in [(0, 0), (8_000, 1), (22_050, 6), (u32::MAX, 99)] {
            let mut e = Equalizer::new(rate, ch);
            e.configure(&Sound { on: true, bass: 12.0, bands: [12.0; 10] });
            let mut v = vec![0.5; 4000];
            e.process(&mut v);
            assert!(v.iter().all(|x| x.is_finite() && x.abs() < 1.0));
        }
    }
    #[test]
    fn numbers_and_words() {
        let s = Sound { on: true, bass: 3.5, bands: [1.0, -2.0, 3.0, -4.0, 5.0, -6.0, 7.0, -8.0, 9.0, -10.0] };
        assert_eq!(Sound::from_numbers(&s.numbers()), s);
        assert_eq!(Sound { on: true, bass: f32::NAN, bands: [99.0; 10] }.sane(), Sound { on: true, bass: 0.0, bands: [12.0; 10] });
        assert_eq!([0.0, 6.0, -3.5, 0.5, -0.5].map(label), ["0", "+6", "−3,5", "+0,5", "−0,5"]);
        assert_eq!([(0, 0.0), (0, 1.0), (1, 0.5), (1, 0.52), (1, 0.0), (1, 2.0)].map(|(n, v)| dragged(n, v)), [0.0, 12.0, 0.0, 0.0, -12.0, 12.0]);
        assert_eq!(READY.iter().map(|r| Sound { on: true, bass: r.1, bands: r.2 }.ready()).collect::<Vec<_>>(), (0..6).map(Some).collect::<Vec<_>>());
    }
}
