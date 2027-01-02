//! Painting the parts of the window.
use super::*;

impl App {
    pub(super) fn draw_stage(&self, g: &mut Page) {
        let c = g.pal;
        let mut a = g.p.area();
        a.cut_top(TOP);
        a.cut_bottom(self.deck_height() + EDGE * 2.0);
        if self.open_side && self.mini.is_none() && a.w > SIDE + 320.0 {
            a.cut_right(SIDE + EDGE);
        }
        if let (true, Some(why)) = (self.queue.now().is_some(), self.trouble) {
            let r = a.center(a.w - 40.0, 110.0);
            middle(g.p, &self.title, rect(r.x, r.y, r.w, 28.0), 18.0, 600, c.text);
            middle(g.p, why, rect(r.x, r.y + 34.0, r.w, 22.0), 13.5, 400, c.dim);
            if why == BROKEN && self.queue.now().is_some_and(player::is_video) {
                middle(g.p, "Bei HEVC- oder AV1-Videos fehlt oft die passende Erweiterung aus dem Microsoft Store.", rect(r.x, r.y + 58.0, r.w, 20.0), 12.5, 400, c.faint);
            }
            return;
        }
        if self.queue.now().is_none() {
            let recent: Vec<_> = self.kept.shelf.recent.iter().enumerate().take(4).collect();
            let room = a.h > 250.0 + recent.len() as f32 * 48.0 && !recent.is_empty() && self.mini.is_none();
            let all = 190.0 + if room { 44.0 + recent.len() as f32 * 48.0 } else { 0.0 };
            let mut r = a.center(400.0f32.min(a.w - 24.0), all.min(a.h));
            if a.h > 170.0 {
                let t = r.cut_top(136.0);
                g.p.icon(g::PLAY, rect(t.x, t.y, t.w, 60.0), 44.0, c.accent);
                middle(g.p, "Zieh ein Video oder Musik hierher", rect(t.x, t.y + 74.0, t.w, 26.0), 17.0, 600, c.text);
                middle(g.p, "oder öffne etwas von deinem PC", rect(t.x, t.y + 100.0, t.w, 20.0), 13.0, 400, c.dim);
            }
            r.cut_top(8.0);
            let b = r.cut_top(38.0).center(292.0f32.min(r.w), 38.0).columns(2, 10.0);
            g.word(b[0], "Datei öffnen", Act::OpenFile, true);
            g.word(b[1], "Ordner öffnen", Act::OpenFolder, false);
            if room {
                r.cut_top(20.0);
                put(g.p, "Zuletzt gespielt", r.cut_top(24.0), 12.5, 600, c.dim);
                for (n, x) in recent {
                    let q = r.cut_top(48.0).inset(0.0, 2.0);
                    g.p.fill(q, 12.0, if g.on(Act::Recent(n)) { c.track } else { c.card });
                    let video = player::is_video(&x.path);
                    g.p.icon(if video { g::VIDEO } else { g::MUSIC }, rect(q.x + 8.0, q.y, 26.0, q.h), 15.0, c.dim);
                    let t = rect(q.x + 44.0, q.y, q.w - 56.0, q.h);
                    let share = extra::Shelf::share(x);
                    let bar = video && share > 0.0;
                    put(g.p, player::stem(&x.path), rect(t.x, t.y + if bar { 4.0 } else { 0.0 }, t.w, if bar { 24.0 } else { t.h }), 13.0, 400, c.text);
                    if bar {
                        g.p.fill(rect(t.x, t.bottom() - 13.0, t.w, 3.0), 1.5, c.track);
                        g.p.fill(rect(t.x, t.bottom() - 13.0, (t.w * share).max(3.0), 3.0), 1.5, c.accent);
                    }
                    g.spot(q, Act::Recent(n));
                }
            }
            return;
        }
        let low = self.mini.is_some() || a.h < 190.0;
        let side = if low { a.h } else { (a.h - 86.0).min(a.w - 48.0) }.clamp(40.0, 420.0);
        let picture = if low { rect(a.x + 16.0, a.cy() - side / 2.0, side, side) } else { rect(a.cx() - side / 2.0, a.y + ((a.h - side - 80.0) / 2.0).max(0.0), side, side) };
        match &self.cover {
            Some(b) => g.p.image(b, picture, 22.0f32.min(side / 6.0), 1.0),
            None => {
                g.p.fill_gradient(picture, 22.0f32.min(side / 6.0), &[(0.0, c.accent.alpha(0.55)), (1.0, c.accent.alpha(0.18))], false);
                g.p.icon(g::MUSIC, picture, side * 0.32, Color::WHITE.alpha(0.9));
            }
        }
        g.p.stroke(picture, 22.0f32.min(side / 6.0), 1.0, c.rim);
        if low {
            let x = picture.right() + 14.0;
            let r = rect(x, a.cy() - 22.0, a.right() - x - 14.0, 44.0);
            put(g.p, &self.title, rect(r.x, r.y, r.w, 22.0), 14.5, 600, c.text);
            put(g.p, &self.artist, rect(r.x, r.y + 22.0, r.w, 20.0), 12.5, 400, c.dim);
        } else {
            let y = picture.bottom() + 18.0;
            middle(g.p, &self.title, rect(a.x + 24.0, y, a.w - 48.0, 30.0), 21.0, 600, c.text);
            middle(g.p, &self.artist, rect(a.x + 24.0, y + 31.0, a.w - 48.0, 22.0), 14.0, 400, c.dim);
        }
    }

    pub(super) fn draw_peek(&self, g: &mut Page) {
        let Some((_, t)) = self.pointed() else { return };
        let Some(b) = self.pictures.get(&Peek::bucket(self.engine.length(), t)) else { return };
        let a = g.p.area().inset(6.0, 6.0);
        let r = rect(a.x, a.y, a.w, a.h - 20.0);
        g.p.fill(r, 9.0, Color::BLACK);
        g.p.image_fit(b, r, 1.0);
        middle(g.p, &player::clock(t), rect(a.x, a.bottom() - 18.0, a.w, 18.0), 12.0, 600, g.pal.text);
    }
    pub(super) fn draw_sound(&self, g: &mut Page) {
        let c = g.pal;
        let s = &self.kept.sound;
        let mut a = g.p.area().inset(16.0, 12.0);
        let mut t = a.cut_top(30.0);
        g.button(t.cut_right(30.0), g::REMOVE, 10.0, Act::Klang, false);
        t.cut_right(8.0);
        let r = t.cut_right(64.0).center(64.0, 28.0);
        g.word(r, if s.on { "An" } else { "Aus" }, Act::SoundOn, s.on);
        put(g.p, "Equalizer", t, 14.5, 600, c.text);
        a.cut_top(8.0);
        // In a low window the sliders are more important.
        if a.h > 190.0 {
            let row = a.cut_top(28.0);
            let n = ((row.w + 6.0) / 70.0).floor().clamp(1.0, sound::READY.len() as f32) as usize;
            for (i, r) in row.columns(n, 6.0).into_iter().enumerate() {
                g.word(r, sound::READY[i].0, Act::Ready(i), s.on && s.ready() == Some(i));
            }
            a.cut_top(8.0);
        }
        if a.h > 150.0 {
            let r = a.cut_bottom(18.0);
            let say = match () {
                _ if s.on && !klang::there() => "Die Datei smooth_player_klang.dll fehlt neben dem Player",
                _ if self.heard.2 => "Bei dieser Datei wirkt der Equalizer nicht",
                _ if !s.on => "Aus. Ein Regler oder eine Vorlage schaltet ihn ein",
                _ => "Doppelklick setzt einen Regler zurück",
            };
            middle(g.p, say, r, 12.0, 400, c.dim);
        }
        let names = ["Bass", "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
        // The bass stands a little apart.
        let first = a.cut_left(a.w / 9.0);
        a.cut_left(8.0);
        let all = std::iter::once(first).chain(a.columns(10, 0.0));
        for (n, (r, name)) in all.zip(names).enumerate() {
            let v = s.get(n);
            let mut q = r;
            let top = q.cut_top(18.0);
            let low = q.cut_bottom(18.0);
            let act = Act::Band(n);
            let on = g.on(act) || self.drag == Some(act);
            middle(g.p, &sound::label(v), top, 11.5, 600, if s.on && v != 0.0 { c.text } else { c.dim });
            middle(g.p, name, low, 11.5, if n == 0 { 600 } else { 400 }, if n == 0 { c.text } else { c.dim });
            let way = q.inset(0.0, 9.0);
            let part = if n == 0 { v / sound::MOST } else { (v / sound::MOST + 1.0) / 2.0 };
            let (y, zero) = (way.bottom() - way.h * part, if n == 0 { way.bottom() } else { way.cy() });
            let w = if n == 0 { 6.0 } else { 4.0 };
            g.p.fill(rect(way.cx() - w / 2.0, way.y, w, way.h), w / 2.0, c.track);
            let color = if s.on { c.accent } else { c.faint };
            g.p.fill(rect(way.cx() - w / 2.0, y.min(zero), w, (y - zero).abs().max(1.0)), w / 2.0, color);
            g.p.circle(way.cx(), y, if on { 8.0 } else { 6.5 }, if s.on { Color::WHITE } else { c.dim });
            g.spot(q, act);
        }
    }
    pub(super) fn draw_note(&self, g: &mut Page) {
        let Some(n) = &self.note else { return };
        let c = g.pal;
        let mut a = g.p.area().inset(8.0, 0.0);
        let r = a.cut_right(34.0).center(30.0, 30.0);
        g.button(r, g::REMOVE, 10.0, Act::NoteEnd, false);
        if let Some((name, _)) = &n.button {
            let r = a.cut_right(112.0).center(106.0, 28.0);
            g.word(r, name, Act::NoteDo, true);
        }
        if let Some(v) = n.progress {
            let r = a.cut_right(124.0).center(112.0, 5.0);
            g.p.fill(r, 2.5, c.track);
            g.p.fill(rect(r.x, r.y, (r.w * v.clamp(0.0, 1.0)).max(5.0), r.h), 2.5, c.accent);
        }
        a.cut_left(8.0);
        let h = g.p.height(&n.text, 13.0, 600, a.w).min(a.h);
        g.p.text(&n.text, rect(a.x, a.cy() - h / 2.0, a.w, h + 2.0), TextStyle { size: 13.0, weight: 600, align: Align::Left, color: c.text, wrap: true });
    }
    pub(super) fn asking(&self) -> bool {
        matches!(self.typing, Some(Typing::ListName | Typing::Moment | Typing::Bin))
    }
    pub(super) fn draw_ask(&self, g: &mut Page) {
        let c = g.pal;
        let list = self.typing == Some(Typing::ListName);
        let mut a = g.p.area().inset(18.0, 14.0);
        if self.typing == Some(Typing::Bin) {
            let r = a.cut_top(26.0);
            put(g.p, "In den Papierkorb legen?", r, 14.5, 600, c.text);
            let r = a.cut_top(42.0);
            let name = self.queue.now().and_then(|f| f.rsplit(['\\', '/']).next()).unwrap_or("");
            put(g.p, name, r, 13.0, 400, c.dim);
            a.cut_top(10.0);
            let b = a.cut_top(32.0).columns(2, 10.0);
            g.word(b[0], "Abbrechen", Act::AskEnd, false);
            g.word(b[1], "In den Papierkorb", Act::AskDone, true);
            return;
        }
        let r = a.cut_top(26.0);
        put(g.p, if list { "Liste speichern als" } else { "Zu welcher Zeit?" }, r, 14.5, 600, c.text);
        a.cut_top(6.0);
        let f = a.cut_top(36.0);
        g.p.fill(f, 12.0, c.raised);
        let t = f.inset(12.0, 0.0);
        if self.answer.is_empty() {
            put(g.p, if list { "z. B. Autofahrt" } else { "z. B. 1:25:00 oder 12:30" }, t.offset(4.0, 0.0), 13.5, 400, c.faint);
        }
        put(g.p, &self.answer, t, 13.5, 400, c.text);
        let x = g.p.measure(&self.answer, 13.5, 400).min(t.w - 2.0);
        g.p.fill(rect(t.x + x + 1.0, t.cy() - 9.0, 1.5, 18.0), 0.7, c.accent);
        a.cut_top(10.0);
        let b = a.cut_top(32.0).columns(2, 10.0);
        g.word(b[0], "Abbrechen", Act::AskEnd, false);
        g.word(b[1], if list { "Speichern" } else { "Springen" }, Act::AskDone, true);
    }
    /// The strip with the pictures and the two handles, instead of the usual bar.
    fn draw_edit(&self, g: &mut Page, e: &Editing) {
        let c = g.pal;
        let length = self.engine.length().max(0.001);
        let mut a = g.p.area().inset(18.0, 0.0);
        a.cut_top(12.0);
        let strip = a.cut_top(58.0).inset(12.0, 0.0);
        g.p.fill(strip, 8.0, Color::BLACK.alpha(0.4));
        let cells = strip.columns(STRIP, 0.0);
        g.p.clip(strip);
        for (r, b) in cells.iter().zip(&e.pictures) {
            if let Some(b) = b {
                g.p.image(b, *r, 0.0, 0.9);
            }
        }
        let x = |t: f64| strip.x + strip.w * (t / length).clamp(0.0, 1.0) as f32;
        let (l, r) = (x(e.range.from), x(e.range.to));
        for q in [rect(strip.x, strip.y, l - strip.x, strip.h), rect(r, strip.y, strip.right() - r, strip.h)] {
            g.p.fill(q, 0.0, Color::BLACK.alpha(0.66));
        }
        g.p.unclip();
        g.spot(strip, Act::Seek);
        g.p.stroke(rect(l - 2.0, strip.y - 2.0, r - l + 4.0, strip.h + 4.0), 8.0, 2.5, c.accent);
        for (at, end) in [(l, End::From), (r, End::To)] {
            let w = 12.0;
            let h = rect(if end == End::From { at - w } else { at }, strip.y - 2.0, w, strip.h + 4.0);
            let on = g.on(Act::Handle(end)) || self.drag == Some(Act::Handle(end));
            g.p.fill(h, 6.0, if on { c.accent.mix(Color::WHITE, 0.25) } else { c.accent });
            g.p.fill(h.center(2.5, 18.0), 1.2, c.on_accent);
            // Easier to hit than it looks, but never over the other one.
            let wide = if end == End::From { rect(h.x - 8.0, h.y, w + 8.0, h.h) } else { rect(h.x, h.y, w + 8.0, h.h) };
            g.spot(wide, Act::Handle(end));
        }
        let now = x(self.at());
        g.p.fill(rect(now - 1.0, strip.y - 4.0, 2.0, strip.h + 8.0), 1.0, Color::WHITE);
        a.cut_top(8.0);
        let t = a.cut_top(20.0);
        put(g.p, &extra::precise(e.range.from), t.inset(12.0, 0.0), 12.0, 500, c.dim);
        g.p.text(&extra::precise(e.range.to), t.inset(12.0, 0.0), style(12.0, 500, c.dim, Align::Right));
        middle(g.p, &format!("Ausschnitt: {}", extra::precise(e.range.len())), t, 12.5, 600, c.text);
        a.cut_top(8.0);
        let mut b = a.cut_top(40.0);
        let play = if self.engine.playing() { g::PAUSE } else { g::PLAY };
        let r = b.cut_left(44.0).center(40.0, 40.0);
        g.p.fill(r, 20.0, c.accent);
        g.p.icon(play, r, 16.0, c.on_accent);
        g.spot(r, Act::Play);
        let r = b.cut_left(42.0).center(36.0, 36.0);
        g.button(r, g::LOOP, 15.0, Act::Loop, e.repeat);
        let wide = b.w > 460.0;
        if wide {
            b.cut_left(8.0);
            for (s, end) in [("Anfang hier", End::From), ("Ende hier", End::To)] {
                let r = b.cut_left(104.0).center(98.0, 32.0);
                g.word(r, s, Act::Here(end), false);
            }
        }
        let r = b.cut_right(112.0).center(108.0, 34.0);
        let busy = self.work.is_some();
        g.word(r, "Speichern…", Act::Menu(Menu::Save), !busy);
        b.cut_right(6.0);
        let r = b.cut_right(92.0).center(90.0, 34.0);
        g.word(r, "Fertig", Act::EditEnd, false);
    }

    pub(super) fn draw_said(&self, g: &mut Page) {
        let a = g.p.area();
        let size = (self.h / 24.0).clamp(15.0, 44.0);
        let w = a.w * 0.86;
        let h = g.p.height(&self.said, size, 600, w).min(a.h);
        let up = if self.shown { self.h - self.deck_at().y + 14.0 } else { self.h * 0.05 };
        let r = rect((a.w - w) / 2.0, (a.h - up - h).max(0.0), w, h + 4.0);
        let t = |x: f32, y: f32, color| g.p.text(&self.said, r.offset(x, y), TextStyle { size, weight: 600, align: Align::Center, color, wrap: true });
        let d = (size / 16.0).max(1.0);
        for (x, y) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d), (d, d), (-d, d)] {
            t(x, y, Color::BLACK.alpha(0.75));
        }
        t(0.0, 0.0, Color::WHITE);
    }

    pub(super) fn draw_top(&self, g: &mut Page) {
        let c = g.pal;
        let all = g.p.area();
        if self.film() {
            g.p.fill_gradient(all, 0.0, &[(0.0, Color::BLACK.alpha(0.62)), (1.0, Color::BLACK.alpha(0.0))], false);
        }
        let mut a = rect(0.0, 0.0, all.w, TOP);
        if self.full.is_none() {
            let zoomed = unsafe { IsZoomed(hwnd(self.win)).as_bool() };
            for (glyph, act) in [(g::CLOSE, Act::Close), (if zoomed { g::NOT_MAX } else { g::MAX }, Act::Maximize), (g::MIN, Act::Minimize)] {
                if self.mini.is_some() && act != Act::Close {
                    continue;
                }
                let r = a.cut_right(46.0);
                if g.on(act) {
                    g.p.fill(r.inset(5.0, 7.0), 9.0, if act == Act::Close { c.bad } else { c.track });
                }
                g.p.icon(glyph, r, 10.0, c.text);
                g.spot(r, act);
            }
        }
        a.cut_right(6.0);
        let r = a.cut_right(36.0).center(34.0, 30.0);
        g.button(r, if self.mini.is_some() { g::MAX } else { g::MINI }, 14.0, Act::Mini, false);
        a.cut_left(18.0);
        let film = self.film();
        put(g.p, if film { &self.title } else { NAME }, a, 13.0, 600, if film { c.text } else { c.dim });
    }
    pub(super) fn draw_deck(&self, g: &mut Page) {
        let c = g.pal;
        let all = g.p.area();
        let small = self.mini.is_some();
        let length = self.engine.length();
        let part = if length > 0.0 { (self.at() / length) as f32 } else { 0.0 };
        let play = if self.engine.playing() { g::PAUSE } else { g::PLAY };
        let bar = |g: &mut Page, r: Rect| {
            let long = length >= 3600.0;
            let w = if long { 58.0 } else { 44.0 };
            let mut r = r;
            let (l, e) = (r.cut_left(w), r.cut_right(w));
            put(g.p, &player::clock(self.at()), l, 12.0, 500, c.dim);
            g.p.text(&player::clock(length), e, style(12.0, 500, c.dim, Align::Right));
            let r = r.inset(8.0, 0.0);
            g.slider(r, part, Act::Seek, self.drag == Some(Act::Seek));
            // The time under the mouse.
            if g.on(Act::Seek) && length > 0.0 && self.drag.is_none() && !self.peeking() {
                let d = self.deck_at();
                let x = (self.mouse.0 as f32 / self.scale - d.x).clamp(r.x, r.right());
                let t = player::clock(((x - r.x) / r.w) as f64 * length);
                let w = g.p.measure(&t, 11.0, 600) + 12.0;
                let b = rect(x - w / 2.0, r.y - 7.0, w, 16.0);
                g.p.fill(b, 8.0, c.solid);
                middle(g.p, &t, b, 11.0, 600, c.text);
            }
        };
        if small {
            let mut a = all.inset(12.0, 0.0);
            let r = a.cut_left(40.0).center(38.0, 38.0);
            g.button(r, play, 17.0, Act::Play, false);
            let r = a.cut_left(34.0).center(32.0, 32.0);
            g.button(r, g::NEXT, 13.0, Act::Next, false);
            a.cut_left(8.0);
            bar(g, a);
            return;
        }
        if let Some(e) = &self.edit {
            return self.draw_edit(g, e);
        }
        let mut a = all.inset(18.0, 0.0);
        a.cut_top(8.0);
        let r = a.cut_top(30.0);
        bar(g, r);
        a.cut_bottom(10.0);
        // The middle first; the sides get what is left.
        let mid = a.center(236.0, 48.0);
        let mut m = mid;
        for (w, glyph, size, act) in
            [(44.0, g::PREV, 15.0, Act::Previous), (44.0, g::BACK10, 17.0, Act::Skip(-10)), (60.0, play, 20.0, Act::Play), (44.0, g::FORTH30, 17.0, Act::Skip(30)), (44.0, g::NEXT, 15.0, Act::Next)]
        {
            let r = m.cut_left(w);
            if act == Act::Play {
                let r = r.center(48.0, 48.0);
                g.p.fill(r, 24.0, if g.on(act) { c.accent.mix(Color::WHITE, 0.12) } else { c.accent });
                g.p.icon(glyph, r, size, c.on_accent);
                g.spot(r, act);
            } else {
                g.button(r.center(40.0, 40.0), glyph, size, act, false);
            }
        }
        let mut l = rect(a.x, a.y, mid.x - a.x - 6.0, a.h);
        let level = if self.kept.muted || self.kept.volume <= 0.0 { g::MUTE } else { g::VOLUME[(self.kept.volume * 3.99).min(3.0) as usize] };
        let one = |l: &mut Rect| l.cut_left(36.0).center(34.0, 34.0);
        if l.w >= 36.0 {
            let r = one(&mut l);
            g.button(r, level, 15.0, Act::Mute, false);
        }
        if l.w >= 72.0 {
            l.cut_left(8.0);
            let w = (l.w - if l.w > 160.0 { 80.0 } else { 0.0 }).min(96.0);
            let r = l.cut_left(w).center(w, 30.0);
            g.slider(r, if self.kept.muted { 0.0 } else { self.kept.volume as f32 }, Act::Volume, self.drag == Some(Act::Volume));
            l.cut_left(8.0);
        }
        if l.w >= 72.0 {
            let r = one(&mut l);
            g.button(r, g::SHUFFLE, 14.0, Act::Shuffle, self.queue.shuffled());
            let r = one(&mut l);
            g.button(r, if self.queue.repeat == Repeat::One { g::REPEAT_ONE } else { g::REPEAT }, 14.0, Act::Repeat, self.queue.repeat != Repeat::Off);
        }
        let mut r = rect(mid.right() + 6.0, a.y, a.right() - mid.right() - 6.0, a.h);
        // The most important ones at the edge, so that they stay in a narrow window.
        let texts = !self.tracks.is_empty() || !self.cues.is_empty() || self.sounds.0.len() > 1;
        let open = |m: Menu| self.open_menu == Some(m);
        for (glyph, act, on, wanted) in [
            (if self.full.is_some() { g::NOT_FULL } else { g::FULL }, Act::Full, false, true),
            (g::LIST, Act::List, self.open_side, true),
            (g::MORE, Act::Menu(Menu::More), open(Menu::More), true),
            (g::CUT, Act::Menu(Menu::Tools), open(Menu::Tools) || open(Menu::Size) || open(Menu::Sleep) || self.sleep.is_some(), self.queue.now().is_some() && self.trouble.is_none()),
            (g::TEXTS, Act::Menu(Menu::Texts), open(Menu::Texts) || self.texts != Texts::Off, texts),
            (g::FILL, Act::Fill, self.kept.fill, self.view().is_some_and(|v| v.choice)),
        ] {
            if wanted && r.w >= 36.0 {
                let b = r.cut_right(36.0).center(34.0, 34.0);
                g.button(b, glyph, 14.0, act, on);
            }
        }
        if r.w >= 48.0 {
            let b = r.cut_right(48.0).center(44.0, 28.0);
            let act = Act::Menu(Menu::Speed);
            if g.on(act) {
                g.p.fill(b, 14.0, c.track);
            }
            let s = format!("{}×", (self.speed as f32 / 100.0).to_string().replace('.', ","));
            middle(g.p, &s, b, 12.5, 600, if self.speed != 100 { c.accent } else { c.text });
            g.spot(b, act);
        }
        // Also in the menu, so it is the first to go when there is no room.
        if r.w >= 36.0 && self.mini.is_none() {
            let b = r.cut_right(36.0).center(34.0, 34.0);
            g.button(b, g::SOUND, 14.0, Act::Klang, self.open_sound || self.kept.sound.on);
        }
    }
    pub(super) fn draw_side(&self, g: &mut Page) {
        let c = g.pal;
        let mut a = g.p.area().inset(10.0, 0.0);
        a.cut_top(10.0);
        let tabs = a.cut_top(36.0);
        g.p.fill(tabs, 12.0, c.well);
        for (i, (r, s)) in tabs.inset(3.0, 3.0).columns(4, 3.0).into_iter().zip(["Liste", "Musik", "Videos", "Meins"]).enumerate() {
            if self.tab == i {
                g.p.fill(r, 9.5, c.raised);
            }
            middle(g.p, s, r, 12.5, if self.tab == i { 600 } else { 400 }, if self.tab == i { c.text } else { c.dim });
            g.spot(r, Act::Tab(i));
        }
        a.cut_top(8.0);
        let mut f = a.cut_top(34.0);
        if matches!(self.tab, 1 | 2) {
            let b = f.cut_right(34.0).center(32.0, 32.0);
            f.cut_right(6.0);
            g.button(b, g::FOLDER, 14.0, Act::PickFolder, false);
        }
        g.p.fill(f, 12.0, if self.typing == Some(Typing::Search) { c.raised } else { c.well });
        g.p.icon(g::SEARCH, rect(f.x + 8.0, f.y, 20.0, f.h), 13.0, c.dim);
        let t = rect(f.x + 36.0, f.y, f.w - 46.0, f.h);
        if self.filter.is_empty() && self.typing != Some(Typing::Search) {
            put(g.p, "Suchen", t, 13.0, 400, c.faint);
        } else {
            put(g.p, &self.filter, t, 13.0, 400, c.text);
            if self.typing == Some(Typing::Search) {
                let x = (g.p.measure(&self.filter, 13.0, 400) + 1.0).min(t.w);
                g.p.fill(rect(t.x + x, t.cy() - 8.0, 1.5, 16.0), 0.7, c.accent);
            }
        }
        g.spot(f, Act::Search);
        a.cut_top(8.0);
        a.cut_bottom(8.0);
        let files = self.list();
        if self.rows.is_empty() {
            let loading = self.tab == 1 && self.music.is_none() || self.tab == 2 && self.videos.is_none();
            let s = match () {
                _ if loading => "Wird gesucht…",
                _ if !self.filter.is_empty() => "Nichts gefunden",
                _ if self.tab == 0 => "Die Liste ist leer",
                _ if self.tab == 3 => "Noch keine Favoriten oder Listen",
                _ if self.tab == 1 => "Keine Musik in diesem Ordner",
                _ => "Keine Videos in diesem Ordner",
            };
            middle(g.p, s, a, 13.0, 400, c.faint);
            return;
        }
        g.p.clip(a);
        let first = (self.scroll / ROW) as usize;
        for (n, i) in self.rows.iter().enumerate().skip(first).take((a.h / ROW) as usize + 2) {
            let Some(file) = files.get(*i) else { continue };
            let r = rect(a.x, a.y + n as f32 * ROW - self.scroll, a.w, ROW - 2.0);
            let now = self.queue.now() == Some(file.as_str());
            let (row, out) = (Act::Row(n), Act::Drop(n));
            if now || g.on(row) || g.on(out) {
                g.p.fill(r, 12.0, if now { c.accent.alpha(0.24) } else { c.card });
            }
            let video = player::is_video(file);
            let kind = match () {
                _ if engine::is_list(file) => g::LIST,
                _ if self.tab == 3 => g::STAR,
                _ if video => g::VIDEO,
                _ => g::MUSIC,
            };
            g.p.icon(kind, rect(r.x + 6.0, r.y, 26.0, r.h), 14.0, if now { c.accent } else { c.dim });
            let place = player::folder(file).trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("");
            let w = r.w - 44.0 - 34.0;
            put(g.p, player::stem(file), rect(r.x + 40.0, r.y + 5.0, w, 18.0), 13.0, if now { 600 } else { 400 }, c.text);
            put(g.p, place, rect(r.x + 40.0, r.y + 23.0, w, 16.0), 11.5, 400, c.faint);
            // Only what can be seen can be clicked.
            g.spot(within(r, a), row);
            if (self.tab == 0 || self.tab == 3 && !engine::is_list(file)) && (g.on(row) || g.on(out)) {
                let b = rect(r.right() - 34.0, r.y, 30.0, r.h).center(28.0, 28.0);
                g.button(b, g::REMOVE, 10.0, out, false);
                if let Some(s) = g.spots.last_mut() {
                    s.r = within(b, a);
                }
            }
        }
        g.p.unclip();
        let most = self.most_scroll();
        if most > 0.0 {
            let h = (a.h * a.h / (a.h + most)).max(28.0);
            g.p.fill(rect(a.right() + 4.0, a.y + (a.h - h) * self.scroll / most, 3.0, h), 1.5, c.track);
        }
    }

    pub(super) fn draw_menu(&self, g: &mut Page) {
        let c = g.pal;
        let seen = g.p.area().inset(6.0, 6.0);
        let mut a = rect(seen.x, seen.y - self.menu_scroll, seen.w, self.menu_length());
        g.p.clip(seen);
        for e in self.entries() {
            let Some((name, on, act)) = e else {
                let r = a.cut_top(9.0);
                g.p.fill(rect(r.x + 8.0, r.cy(), r.w - 16.0, 1.0), 0.0, c.line);
                continue;
            };
            let r = a.cut_top(LINE);
            if g.on(act) {
                g.p.fill(r, 10.0, c.track);
            }
            if on {
                g.p.icon(g::CHECK, rect(r.x + 6.0, r.y, 20.0, r.h), 12.0, c.accent);
            }
            put(g.p, &name, rect(r.x + 32.0, r.y, r.w - 38.0, r.h), 13.0, if on { 600 } else { 400 }, c.text);
            g.spot(within(r, seen), act);
        }
        g.p.unclip();
    }
}
