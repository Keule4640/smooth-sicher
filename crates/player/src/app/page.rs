//! What the painted parts are made of: texts, buttons, sliders, and the places that can be clicked.
use super::*;

pub(super) fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
    TextStyle { size, weight, align, color, wrap: false }
}
pub(super) fn put(p: &Painter, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
    p.text(s, r, style(size, weight, color, Align::Left));
}
pub(super) fn middle(p: &Painter, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
    p.text(s, r, style(size, weight, color, Align::Center));
}

/// What a page is painted with: the painter, the places to click, and what the mouse is on.
pub(super) struct Page<'p, 'a> {
    pub(super) p: &'p mut Painter<'a>,
    pub(super) spots: Vec<Spot>,
    pub(super) hover: Option<Act>,
    pub(super) pal: Palette,
}
impl Page<'_, '_> {
    pub(super) fn on(&self, a: Act) -> bool {
        self.hover == Some(a)
    }
    pub(super) fn spot(&mut self, r: Rect, act: Act) {
        self.spots.push(Spot { r, act });
    }
    pub(super) fn button(&mut self, r: Rect, glyph: char, size: f32, act: Act, active: bool) {
        if self.on(act) {
            self.p.fill(r, r.h / 2.0, self.pal.track);
        }
        self.p.icon(glyph, r, size, if active { self.pal.accent } else { self.pal.text });
        self.spot(r, act);
    }
    pub(super) fn word(&mut self, r: Rect, label: &str, act: Act, strong: bool) {
        let c = self.pal;
        let on = self.on(act);
        self.p.fill(
            r,
            12.0,
            if strong {
                c.accent
            } else if on {
                c.raised
            } else {
                c.track
            },
        );
        middle(self.p, label, r, 13.0, 600, if strong { c.on_accent } else { c.text });
        self.spot(r, act);
    }
    pub(super) fn slider(&mut self, r: Rect, v: f32, act: Act, big: bool) {
        let on = self.on(act) || big;
        let h = if on { 6.0 } else { 4.0 };
        let v = v.clamp(0.0, 1.0);
        self.p.fill(rect(r.x, r.cy() - h / 2.0, r.w, h), h / 2.0, self.pal.track);
        self.p.fill(rect(r.x, r.cy() - h / 2.0, (r.w * v).max(h), h), h / 2.0, self.pal.accent);
        if on {
            self.p.circle(r.x + r.w * v, r.cy(), 7.0, Color::WHITE);
        }
        self.spot(r.inset(-6.0, 0.0), act);
    }
}
