//! What has to be worked out before a piece of a video is saved: size of the picture, bitrates and names.

/// How a video is encoded. Bitrates are in bits per second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub video: u32,
    pub audio: u32,
    pub w: u32,
    pub h: u32,
}

/// The encoder of Windows for AAC knows these and nothing lower.
const SOUND: [u32; 3] = [160_000, 128_000, 96_000];
/// Below this a video is a smear.
pub const LEAST: u32 = 100_000;
/// H.264 encoders go no further.
const MOST: u32 = 200_000_000;
const WIDEST: u32 = 4096;
/// Bits for each point of each picture under which a smaller picture looks better.
const POOR: f64 = 0.06;
/// More than this nobody sees.
const PLENTY: f64 = 0.25;
/// Leaves room for the container and for encoders that take a little more than they were given.
const ROOM: f64 = 0.93;

fn points(w: u32, h: u32, fps: f64) -> f64 {
    w as f64 * h as f64 * rate(fps)
}
fn even(v: f64) -> u32 {
    ((v / 2.0).round() as u32 * 2).max(2)
}
/// A frame rate one can count on. Some files say nothing or nonsense.
pub fn rate(fps: f64) -> f64 {
    if (5.0..=240.0).contains(&fps) {
        fps
    } else {
        30.0
    }
}
/// The same shape with even sides, the shorter one at most `short`, the longer one no more than an encoder takes.
pub fn fit(w: u32, h: u32, short: u32) -> (u32, u32) {
    let (a, b) = (w.max(2) as f64, h.max(2) as f64);
    let k = (short as f64 / a.min(b)).min(WIDEST as f64 / a.max(b)).min(1.0);
    (even(a * k), even(b * k))
}

/// Bitrates and picture for a file of at most `limit` bytes; `None` when that cannot work.
pub fn plan(length: f64, limit: u64, w: u32, h: u32, fps: f64) -> Option<Plan> {
    plan_with(length, limit, w, h, fps, true)
}
/// The same; without sound the picture gets everything.
pub fn plan_with(length: f64, limit: u64, w: u32, h: u32, fps: f64, sound: bool) -> Option<Plan> {
    if !(length.is_finite() && length > 0.0) || w == 0 || h == 0 {
        return None;
    }
    let all = limit as f64 * ROOM * 8.0 / length;
    // Sound may take an eighth. When even the lowest is more than that, it is still the lowest.
    let audio = if sound { SOUND.into_iter().find(|a| *a as f64 <= all / 8.0).unwrap_or(SOUND[2]) } else { 0 };
    let left = all - audio as f64;
    if left < LEAST as f64 {
        return None;
    }
    let sizes = [u32::MAX, 1080, 720, 540, 480, 360].map(|s| fit(w, h, s));
    let (w, h) = sizes.into_iter().find(|s| left / points(s.0, s.1, fps) >= POOR).unwrap_or(sizes[5]);
    let video = left.min(points(w, h, fps) * PLENTY).min(MOST as f64).max(LEAST as f64) as u32;
    Some(Plan { video, audio, w, h })
}
/// The bitrate for a second try after the file came out too big.
/// The `sound`, in bytes, stays as it is.
pub fn again(video: u32, sound: u64, size: u64, limit: u64) -> Option<u32> {
    let v = (video as f64 * limit.saturating_sub(sound) as f64 / size.saturating_sub(sound).max(1) as f64 * 0.95) as u32;
    (v >= LEAST).then_some(v.min(video))
}
/// The bitrate that keeps the look of the source. `source` is its own bitrate, 0 when unknown;
/// `modern` stands for formats that need fewer bits than H.264.
pub fn usual(w: u32, h: u32, fps: f64, source: u64, modern: bool) -> u32 {
    let p = points(w, h, fps);
    let v = match source {
        0 => p * 0.12,
        s => (s as f64 * if modern { 1.7 } else { 1.15 }).min(p * 0.4),
    };
    v.clamp(500_000.0, MOST as f64) as u32
}

/// `Clip (geschnitten).mp4`, then `Clip (geschnitten 2).mp4`.
pub fn named(stem: &str, tag: &str, n: u32, ext: &str) -> String {
    // Windows allows 255 letters.
    let stem: String = stem.chars().take(120).collect();
    let stem = stem.trim_end();
    if n < 2 {
        format!("{stem} ({tag}).{ext}")
    } else {
        format!("{stem} ({tag} {n}).{ext}")
    }
}

/// What to ask Windows for, so that an upright picture of `w` by `h` comes out turned by `turn` degrees:
/// the size for the encoder, and the one for the effect that turns. `lying` is a source that only says
/// itself how it has to be held. Such a one the encoder turns on its own, and wants its size before that.
pub fn sizes(w: u32, h: u32, turn: u32, lying: bool) -> ((u32, u32), (u32, u32)) {
    let seen = if matches!(turn % 360, 90 | 270) { (h, w) } else { (w, h) };
    (if lying { (seen.1, seen.0) } else { seen }, seen)
}

/// A picture of four bytes a point, turned clockwise by quarters.
pub fn turned(w: u32, h: u32, from: &[u8], turn: u32) -> (u32, u32, Vec<u8>) {
    let (iw, ih) = (w as usize, h as usize);
    let quarter = turn % 360 / 90;
    if quarter == 0 || from.len() < iw * ih * 4 {
        return (w, h, from.to_vec());
    }
    let (nw, nh) = if quarter == 2 { (iw, ih) } else { (ih, iw) };
    let mut out = Vec::with_capacity(iw * ih * 4);
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match quarter {
                1 => (y, ih - 1 - x),
                2 => (iw - 1 - x, ih - 1 - y),
                _ => (iw - 1 - y, x),
            };
            let i = (sy * iw + sx) * 4;
            out.extend_from_slice(&from[i..i + 4]);
        }
    }
    (nw as u32, nh as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MB: u64 = 1_000_000;

    #[test]
    fn player_export_keeps_the_limit() {
        for limit in [8 * MB, 10 * MB, 25 * MB, 50 * MB, 500 * MB] {
            for length in [3.0, 12.5, 60.0, 180.0, 600.0] {
                for (w, h) in [(1920, 1080), (1080, 1920), (3840, 2160), (640, 360), (853, 481)] {
                    let Some(p) = plan(length, limit, w, h, 60.0) else { continue };
                    assert!((p.video + p.audio) as f64 * length / 8.0 <= limit as f64 * 0.931, "{p:?}");
                    assert!(p.video >= LEAST && p.w % 2 == 0 && p.h % 2 == 0 && p.w <= w + 1 && p.h <= h + 1, "{p:?}");
                    assert!((p.w as f64 / p.h as f64 / (w as f64 / h as f64) - 1.0).abs() < 0.01, "{p:?}");
                }
            }
        }
    }
    #[test]
    fn player_export_shrinks_the_picture() {
        let p = plan(60.0, 10 * MB, 1920, 1080, 30.0).unwrap();
        assert_eq!((p.w, p.h, p.audio, p.video), (960, 540, 128_000, 1_112_000));
        assert_eq!(plan(60.0, 10 * MB, 1080, 1920, 30.0).map(|p| (p.w, p.h)), Some((540, 960)));
        assert_eq!(plan(10.0, 10 * MB, 1920, 1080, 30.0).map(|p| (p.w, p.h)), Some((1920, 1080)));
        // Small ones do not grow.
        assert_eq!(plan(300.0, 10 * MB, 320, 240, 30.0).map(|p| (p.w, p.h)), Some((320, 240)));
        let p = plan(300.0, 10 * MB, 1920, 1080, 30.0).unwrap();
        assert_eq!((p.h, p.audio), (360, 96_000));
    }
    #[test]
    fn player_export_says_when_it_cannot_work() {
        assert_eq!(plan(3600.0, 10 * MB, 1920, 1080, 30.0), None);
        assert_eq!((plan(0.0, MB, 10, 10, 30.0), plan(f64::NAN, MB, 10, 10, 30.0), plan(1.0, MB, 0, 10, 30.0), plan(1.0, 0, 10, 10, 30.0)), (None, None, None, None));
        // Just enough without sound.
        assert!(plan(450.0, 10 * MB, 1280, 720, 30.0).is_none() && plan_with(450.0, 10 * MB, 1280, 720, 30.0, false).is_some_and(|p| p.audio == 0));
    }
    #[test]
    fn player_export_tries_lower() {
        assert_eq!(again(1_000_000, 0, 20 * MB, 10 * MB), Some(475_000));
        assert_eq!((again(150_000, 0, 20 * MB, 10 * MB), again(1_000_000, 0, 0, MB)), (None, Some(1_000_000)));
        assert_eq!(again(1_000_000, 4 * MB, 16 * MB, 10 * MB), Some(475_000));
    }
    #[test]
    fn player_export_bitrates_and_sizes() {
        assert_eq!(usual(1920, 1080, 60.0, 8_000_000, false), 9_200_000);
        assert_eq!(usual(1920, 1080, 60.0, 8_000_000, true), 13_600_000);
        assert_eq!(usual(1920, 1080, 0.0, 0, false), usual(1920, 1080, 30.0, 0, false));
        assert_eq!((usual(2, 2, 30.0, 1, false), usual(7680, 4320, 240.0, u64::MAX, true)), (500_000, MOST));
        assert_eq!((fit(7680, 4320, u32::MAX), fit(1919, 1079, u32::MAX), fit(1, 1, 1)), ((4096, 2304), (1920, 1080), (2, 2)));
        assert_eq!((rate(59.94), rate(0.0), rate(f64::NAN), rate(90_000.0)), (59.94, 30.0, 30.0, 30.0));
    }
    #[test]
    fn player_export_names() {
        assert_eq!((named("Clip", "geschnitten", 1, "mp4"), named("Clip", "geschnitten", 2, "mp4")), ("Clip (geschnitten).mp4".into(), "Clip (geschnitten 2).mp4".into()));
        assert!(named(&"ü".repeat(400), "x", 12, "mp4").chars().count() < 140);
    }
    #[test]
    fn player_export_of_films_from_a_phone() {
        let (up, flat) = ((720, 1280), (1280, 720));
        assert_eq!([0, 90, 180, 270].map(|t| sizes(1280, 720, t, false)), [(flat, flat), (up, up), (flat, flat), (up, up)]);
        assert_eq!([0, 90, 180, 270].map(|t| sizes(720, 1280, t, true)), [(flat, up), (up, flat), (flat, up), (up, flat)]);
    }
    #[test]
    fn player_export_turns() {
        // a b c
        // d e f
        let px = |s: &str| s.bytes().flat_map(|b| [b; 4]).collect::<Vec<u8>>();
        let p = px("abcdef");
        assert_eq!(turned(3, 2, &p, 90), (2, 3, px("daebfc")));
        assert_eq!(turned(3, 2, &p, 180), (3, 2, px("fedcba")));
        assert_eq!(turned(3, 2, &p, 270), (2, 3, px("cfbead")));
        assert_eq!((turned(3, 2, &p, 360), turned(3, 2, &p[..5], 90).0), ((3, 2, p.clone()), 3));
    }
}
