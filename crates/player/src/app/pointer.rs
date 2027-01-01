//! Where the mouse is, and what shows because of it.
use super::*;

impl App {
    // Where the mouse is.

    pub(super) fn spot_at(&self, x: f32, y: f32) -> Option<(Part, Act)> {
        for part in PARTS.iter().rev().copied() {
            let bar = matches!(part, Part::Top | Part::Deck | Part::Side | Part::Menu | Part::Peek | Part::Sound);
            if bar && !self.shown {
                continue;
            }
            // The last one painted lies on top.
            if let Some(s) = self.spots[part as usize].iter().rev().find(|s| s.r.contains(x, y)) {
                return Some((part, s.act));
            }
            let glass = match part {
                Part::Deck => Some(self.deck_at()),
                Part::Side if self.open_side && self.mini.is_none() => Some(self.side_at()),
                Part::Menu if self.open_menu.is_some() => Some(self.menu_at()),
                Part::Sound if self.open_sound => Some(self.sound_at()),
                Part::Note if self.note.is_some() => Some(self.note_at()),
                Part::Ask if self.asking() => Some(self.ask_at()),
                _ => None,
            };
            if glass.is_some_and(|r| r.contains(x, y)) {
                return Some((part, Act::None));
            }
        }
        None
    }
    /// What Windows should take a point of the window for.
    pub(super) fn touch(&self, x: i32, y: i32) -> u32 {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        if self.full.is_some() || self.drag.is_some() {
            return HTCLIENT;
        }
        let zoomed = unsafe { IsZoomed(hwnd(self.win)).as_bool() };
        if !zoomed {
            const B: f32 = 6.0;
            let (l, r, t, b) = (x < B, x >= self.w - B, y < B, y >= self.h - B);
            match (l, r, t, b) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => {}
            }
        }
        match self.spot_at(x, y) {
            None if y < TOP || self.mini.is_some() => HTCAPTION,
            _ => HTCLIENT,
        }
    }
    pub(super) fn point(&mut self, x: i32, y: i32) {
        let new = self.spot_at(x as f32 / self.scale, y as f32 / self.scale).filter(|s| s.1 != Act::None);
        let seek = |s: Option<(Part, Act)>| s.is_some_and(|s| s.1 == Act::Seek);
        if new != self.hover || seek(new) {
            for p in [self.hover, new].into_iter().flatten() {
                self.touch_up(&[p.0]);
            }
            self.hover = new;
        }
        self.look_ahead();
    }
    /// How far along a slider the mouse is, 0 to 1.
    pub(super) fn along(&self, act: Act) -> Option<f64> {
        // The strip for cutting is exactly as wide as it looks; sliders can be hit a little beside.
        let r = self.spots[Part::Deck as usize].iter().find(|s| s.act == act)?.r;
        let r = if self.edit.is_some() { r } else { r.inset(6.0, 0.0) };
        let off = if matches!(self.drag, Some(Act::Handle(_))) { self.grab } else { 0.0 };
        (r.w > 0.0).then(|| (((self.mouse.0 as f32 / self.scale) - off - r.x) / r.w).clamp(0.0, 1.0) as f64)
    }
    pub(super) fn follow(&mut self) {
        match self.drag {
            Some(Act::Seek) => {
                if let Some(v) = self.along(Act::Seek) {
                    self.dragged = v * self.engine.length();
                }
            }
            Some(Act::Handle(end)) => {
                let length = self.engine.length();
                if let (Some(v), Some(e)) = (self.along(Act::Seek), &mut self.edit) {
                    if end == End::From {
                        e.range.set_from(v * length, length);
                    } else {
                        e.range.set_to(v * length, length);
                    }
                    self.chase = Some(if end == End::From { e.range.from } else { e.range.to });
                }
            }
            Some(a @ Act::Band(n)) => {
                let r = self.spots[Part::Sound as usize].iter().find(|s| s.act == a).map(|s| s.r.inset(0.0, 9.0));
                if let Some(r) = r.filter(|r| r.h > 0.0) {
                    let v = sound::dragged(n, 1.0 - ((self.mouse.1 as f32 / self.scale - r.y) / r.h) as f64);
                    let mut s = self.kept.sound;
                    s.set(n, v);
                    s.on = true;
                    self.set_sound(s);
                }
            }
            Some(Act::Volume) => {
                if let Some(v) = self.along(Act::Volume) {
                    self.set_volume(v);
                }
            }
            _ => {}
        }
        self.touch_up(&[Part::Deck]);
        self.look_ahead();
    }
    /// The small picture over the bar: ask for it, and put it where the mouse is.
    pub(super) fn look_ahead(&mut self) {
        if let Some((_, t)) = self.pointed() {
            if !self.pictures.contains_key(&Peek::bucket(self.engine.length(), t)) {
                self.peek.want(self.engine.length(), t);
            }
        }
        let on = self.peeking();
        if on || self.peeked {
            self.peeked = on;
            self.settle();
            self.touch_up(&[Part::Peek, Part::Deck]);
        }
    }

    /// Show the controls, or let the film have the window.
    pub(super) fn wake(&mut self) {
        self.awake = Instant::now() + REST;
        self.show();
    }
    pub(super) fn show(&mut self) {
        let busy = self.drag.is_some() || self.open_menu.is_some() || self.typing.is_some() || self.edit.is_some() || self.open_sound;
        let calm = self.film() || self.full.is_some();
        let on = !calm || busy || !self.engine.playing() || Instant::now() < self.awake;
        HIDDEN.set(!on);
        if on != self.shown {
            self.shown = on;
            let (to, time) = if on { (1.0, 120) } else { (0.0, 260) };
            for v in [&self.deck.glass.root, &self.side.glass.root] {
                let _ = fade(v, None, to, Duration::from_millis(time), Duration::ZERO);
            }
            let _ = fade(&self.top.visual, None, to, Duration::from_millis(time), Duration::ZERO);
            if on {
                self.touch_up(&[Part::Deck, Part::Top]);
            } else {
                self.hover = None;
                if self.mouse.0 >= 0 {
                    unsafe { SetCursor(None) };
                }
                self.settle();
            }
            self.touch_up(&[Part::Said]);
        }
    }
}
