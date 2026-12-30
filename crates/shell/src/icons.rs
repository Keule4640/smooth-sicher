//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use smooth_core::color::Color;
use smooth_core::config::Look;
use smooth_platform::image::Pixels;
use smooth_platform::{apps, image};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

/// A picture file, such as an icon chosen by the user.
fn picture(key: &str) -> bool {
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str())
}

/// Whether the picture is the icon of an app or a kind of file, and may be recoloured.
pub fn plain(key: &str) -> bool {
    !["preview:", BIG, "wall:", FACE, "tray:"].iter().any(|p| key.starts_with(p)) && !picture(key)
}

/// The picture as it is shown: icons in shades of the accent, if that is wanted.
pub fn dress(key: &str, mut p: Pixels, look: &Look, accent: Color) -> Pixels {
    if look.icon_colour && plain(key) {
        smooth_core::color::in_shades(&mut p.bgra, accent);
    }
    p
}

/// Slow; runs on a worker thread.
pub fn load(key: &str) -> Option<Pixels> {
    if let Some(p) = key.strip_prefix("preview:") {
        return apps::preview(p, 256);
    }
    if let Some(p) = key.strip_prefix(BIG) {
        return image::load(p, crate::jobs::BIG).ok().or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix("wall:") {
        return image::load(p, 280).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return image::load(p, 128).ok();
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    if picture(key) {
        return image::load(key, 96).ok();
    }
    apps::icon(key, SIZE.load(Relaxed)).or_else(|| apps::sender_icon(key))
}
