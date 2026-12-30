//! Which small picture stands for which moment of a film.

/// Seconds between two pictures.
fn step(length: f64) -> f64 {
    if length.is_finite() {
        (length / 150.0).max(1.0)
    } else {
        1.0
    }
}
/// Which picture stands for this moment.
pub fn bucket(length: f64, seconds: f64) -> i64 {
    let s = step(length);
    let last = if length.is_finite() && length > 0.0 { (length / s).ceil() as i64 - 1 } else { i64::MAX };
    ((seconds.max(0.0) / s).floor() as i64).clamp(0, last.max(0))
}
/// The moment that is shown for it: the middle of its stretch, never past the end.
pub fn moment(length: f64, bucket: i64) -> f64 {
    inside(length, (bucket.max(0) as f64 + 0.5) * step(length))
}
/// `count` moments spread evenly, each in the middle of its share.
pub fn spread(length: f64, count: usize) -> impl Iterator<Item = f64> {
    let length = if length.is_finite() { length.max(0.0) } else { 0.0 };
    (0..count).map(move |i| inside(length, length * (i as f64 + 0.5) / count as f64))
}
/// The very end has no picture any more.
fn inside(length: f64, t: f64) -> f64 {
    if length.is_finite() && length > 0.0 {
        t.min((length - 0.1).max(length / 2.0))
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buckets() {
        // Short: one a second. Long: 150 in all.
        assert_eq!((bucket(60.0, 0.0), bucket(60.0, 0.99), bucket(60.0, 1.0), bucket(60.0, 59.9)), (0, 0, 1, 59));
        assert_eq!((bucket(1500.0, 9.9), bucket(1500.0, 10.0), bucket(1500.0, 1499.0)), (0, 1, 149));
        // The end and beyond belong to the last one.
        assert_eq!((bucket(60.0, 60.0), bucket(1500.0, 9e9), bucket(0.4, 0.4)), (59, 149, 0));
        assert_eq!((bucket(60.0, -5.0), bucket(60.0, f64::NAN), bucket(60.0, f64::INFINITY)), (0, 0, 59));
        // No length known.
        for l in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(bucket(l, 7.5), 7);
        }
    }
    #[test]
    fn moments_lie_in_their_bucket() {
        for l in [0.05, 0.4, 1.0, 1.01, 59.95, 60.0, 149.0, 151.0, 5400.0, 40000.0] {
            for b in 0..=bucket(l, l) {
                let t = moment(l, b);
                assert!(t >= 0.0 && t < l, "{l} {b} {t}");
                assert!(bucket(l, t) == b || l - t <= 0.11, "{l} {b} {t}");
            }
        }
        assert_eq!(moment(f64::NAN, -3), 0.5);
    }
    #[test]
    fn spreading() {
        assert_eq!(spread(100.0, 4).collect::<Vec<_>>(), [12.5, 37.5, 62.5, 87.5]);
        assert_eq!(spread(100.0, 0).count(), 0);
        assert!(spread(f64::NAN, 3).all(|t| t == 0.0));
        assert!(spread(0.05, 9).all(|t| t < 0.05));
    }
}
