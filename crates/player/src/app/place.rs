//! How the window looks, and where its parts are.
use super::*;

impl App {
    // How it looks.

    /// Colours, glass and typeface as chosen in Smooth, or as in Windows where it is not used.
    pub(super) fn look(&mut self) {
        let cfg = std::fs::read_to_string(util::data_dir().join("config.toml")).map(|t| Config::parse(t.trim_start_matches('\u{feff}'))).unwrap_or_default();
        let sys = util::system_look();
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
            Theme::Clock => cfg.look.night(smooth_core::date::minutes(util::local_now())),
        };
        let accent = Color::parse(&cfg.look.accent).or(sys.accent.map(|c| readable(rgb(c)))).unwrap_or(rgb(0x8b7cf6));
        self.gfx.shared.set_family(&cfg.look.font);
        self.pal = Palette::new(dark, accent, cfg.look.tint);
        self.light = Palette::new(true, accent, cfg.look.tint);
        let backdrop = if sys.transparency { Backdrop::Live } else { Backdrop::Solid };
        if let Ok(s) = GlassStyle::new(&self.gfx, backdrop, self.scale, 0.9) {
            let _ = self.base.style(&s, &self.pal);
            for p in [&self.deck, &self.side, &self.menu, &self.peek_page, &self.note_page, &self.ask_page, &self.sound_page] {
                let _ = p.glass.style(&s, &self.colors());
            }
        }
        self.dirty = [true; 10];
    }
    pub(super) fn film(&self) -> bool {
        self.queue.now().is_some_and(player::is_video) && self.trouble.is_none()
    }
    fn colors(&self) -> Palette {
        if self.film() {
            self.light
        } else {
            self.pal
        }
    }
    pub(super) fn touch_up(&mut self, parts: &[Part]) {
        for p in parts {
            self.dirty[*p as usize] = true;
        }
    }

    pub(super) fn deck_height(&self) -> f32 {
        match () {
            _ if self.mini.is_some() => SMALL_DECK,
            _ if self.edit.is_some() => EDIT_DECK,
            _ => DECK,
        }
    }
    pub(super) fn note_at(&self) -> Rect {
        let Some(n) = &self.note else { return Rect::default() };
        let text = self.gfx.shared.measure(&n.text, 13.0, 600, None).0;
        let other = if n.button.is_some() { 118.0 } else { 0.0 } + if n.progress.is_some() { 130.0 } else { 0.0 } + 66.0;
        let w = text + other;
        let most = (self.w - 2.0 * EDGE).clamp(160.0, 640.0);
        // What is long goes on in further lines.
        let lines = if w > most { (text / (most - other).max(60.0) * 1.2).ceil().clamp(2.0, 6.0) } else { 1.0 };
        let w = w.clamp(160.0, most);
        rect((self.w - w) / 2.0, TOP + 6.0, w, 24.0 + lines * 18.0)
    }
    pub(super) fn ask_at(&self) -> Rect {
        let w = 360.0f32.min(self.w - 2.0 * EDGE);
        rect((self.w - w) / 2.0, ((self.h - 150.0) / 2.0 - 20.0).max(TOP), w, 150.0)
    }
    /// Which moment the mouse is on, along the bar.
    pub(super) fn pointed(&self) -> Option<(f32, f64)> {
        let length = self.engine.length();
        let on = self.hover.is_some_and(|h| h.1 == Act::Seek) || self.drag == Some(Act::Seek);
        if !on || length <= 0.0 || !self.film() || self.edit.is_some() || self.mini.is_some() {
            return None;
        }
        Some((self.mouse.0 as f32 / self.scale, self.along(Act::Seek)? * length))
    }
    pub(super) fn sound_at(&self) -> Rect {
        let room = self.deck_at().y - 10.0 - TOP;
        // Without room above the deck it lies over it, but never over the buttons of the window.
        let (y, h) = if room >= 160.0 {
            let h = room.min(300.0);
            (TOP + room - h, h)
        } else {
            (TOP, (self.h - TOP - EDGE).clamp(60.0, 300.0))
        };
        // Beside the list, when both fit.
        let free = if self.open_side && self.mini.is_none() { self.side_at().x } else { self.w };
        let free = if free - 2.0 * EDGE >= 340.0 { free } else { self.w };
        let w = 520.0f32.min(free - 2.0 * EDGE);
        rect((free - w) / 2.0, y, w, h)
    }
    fn peek_at(&self) -> Rect {
        let x = self.pointed().map_or(self.w / 2.0, |p| p.0);
        rect((x - PEEK.0 / 2.0).clamp(EDGE, (self.w - PEEK.0 - EDGE).max(EDGE)), self.deck_at().y - PEEK.1 - 10.0, PEEK.0, PEEK.1)
    }
    pub(super) fn peeking(&self) -> bool {
        self.shown && self.pointed().is_some_and(|p| self.pictures.contains_key(&Peek::bucket(self.engine.length(), p.1)))
    }
    pub(super) fn deck_at(&self) -> Rect {
        let h = self.deck_height();
        let w = (self.w - EDGE * 2.0).min(888.0);
        rect((self.w - w) / 2.0, self.h - h - EDGE, w, h)
    }
    pub(super) fn side_at(&self) -> Rect {
        let w = SIDE.min(self.w - EDGE * 2.0);
        rect(self.w - w - EDGE, TOP + 4.0, w, (self.h - TOP - self.deck_height() - EDGE * 2.0 - 4.0).max(60.0))
    }
    /// Entries of the open menu: a name, whether it is chosen, and what it does. `None` is a line.
    pub(super) fn entries(&self) -> Vec<Option<(String, bool, Act)>> {
        let i = |s: &str, on: bool, a: Act| Some((s.to_string(), on, a));
        match self.open_menu {
            None => vec![],
            Some(Menu::Speed) => [200, 175, 150, 125, 100, 75, 50].map(|v| i(&format!("{}×", (v as f32 / 100.0).to_string().replace('.', ",")), self.speed == v, Act::Speed(v))).to_vec(),
            Some(Menu::Texts) => {
                let mut v = vec![i("Untertitel aus", self.texts == Texts::Off, Act::Texts(Texts::Off))];
                if !self.cues.is_empty() {
                    v.push(i("Datei neben dem Video", self.texts == Texts::File, Act::Texts(Texts::File)));
                }
                v.extend(self.tracks.iter().take(8).map(|t| i(&t.name, self.texts == Texts::Track(t.index), Act::Texts(Texts::Track(t.index)))));
                if self.sounds.0.len() > 1 {
                    v.push(None);
                    v.extend(self.sounds.0.iter().take(8).map(|t| i(&format!("Ton: {}", t.name), self.sounds.1 == t.index, Act::Sound(t.index))));
                }
                if self.texts == Texts::File {
                    v.push(None);
                    v.push(i(&format!("Text früher ({})", extra::shift_label(self.shift)), false, Act::Shift(-1)));
                    v.push(i("Text später", false, Act::Shift(1)));
                }
                v
            }
            Some(Menu::Tools) => {
                let film = self.film();
                let mut v = vec![i("Schneiden…", self.edit.is_some(), Act::Edit(false)), i("Stelle wiederholen…", self.edit.as_ref().is_some_and(|e| e.repeat), Act::Edit(true)), None];
                if film {
                    v.push(i("Für Discord verkleinern…", false, Act::Menu(Menu::Size)));
                    v.push(i("Bild speichern", false, Act::Frame));
                    v.push(i("Drehen", self.turn != 0, Act::Turn));
                    v.push(i("Bild füllt das Fenster", self.kept.fill, Act::Fill));
                    v.push(i("Nur Ton speichern (MP3)", false, Act::Export(What::Mp3, None, false)));
                    v.push(None);
                }
                v.push(i("Zu einer Zeit springen…", false, Act::Ask(Typing::Moment)));
                v.push(i("Einschlaf-Timer…", self.sleep.is_some(), Act::Menu(Menu::Sleep)));
                v
            }
            Some(Menu::Size) => [10, 20, 50, 100, 500].map(|n| i(&format!("Höchstens {n} MB"), false, Act::Export(What::Video, Some(n), true))).to_vec(),
            Some(Menu::Save) => {
                let mut v = vec![];
                if self.film() {
                    v.push(i("Video, schnell", false, Act::Export(What::Video, None, false)));
                    v.push(i("Video, genau auf das Bild", false, Act::Export(What::Video, None, true)));
                    v.push(None);
                    v.extend([10, 20, 50, 100].map(|n| i(&format!("Video, höchstens {n} MB"), false, Act::Export(What::Video, Some(n), true))));
                    v.push(None);
                }
                v.push(i("Ton als MP3", false, Act::Export(What::Mp3, None, true)));
                v.push(i("Ton als M4A", false, Act::Export(What::Audio, None, true)));
                v
            }
            Some(Menu::Sleep) => {
                let mut v = vec![i("Aus", self.sleep.is_none(), Act::Sleep(0))];
                v.extend([15, 30, 45, 60, 90].map(|m| i(&format!("In {m} Minuten"), false, Act::Sleep(m))));
                v.push(i("Am Ende dieser Datei", self.sleep == Some(Sleep::File), Act::Sleep(-1)));
                v
            }
            Some(Menu::More) => {
                let mut v = vec![i("Datei öffnen…", false, Act::OpenFile), i("Ordner öffnen…", false, Act::OpenFolder), i("Zur Liste hinzufügen…", false, Act::AddFiles), None];
                if self.queue.now().is_some() {
                    v.push(i("Im Ordner zeigen", false, Act::Reveal));
                    v.push(i("Datei kopieren", false, Act::CopyFile));
                    v.push(i("In den Papierkorb…", false, Act::Ask(Typing::Bin)));
                }
                if let Some(f) = self.queue.now() {
                    v.push(i("Favorit", self.kept.shelf.is_favourite(f), Act::Favourite));
                }
                if self.queue.files.len() > 1 {
                    v.push(i("Liste speichern…", false, Act::Ask(Typing::ListName)));
                }
                if !self.kept.shelf.recent.is_empty() {
                    v.push(i("Verlauf löschen", false, Act::ClearRecent));
                }
                v.push(None);
                v.push(i("Equalizer und Bass…", self.kept.sound.on, Act::Klang));
                if self.queue.now().is_some() && self.trouble.is_none() {
                    v.push(i("Schere und Werkzeuge…", false, Act::Menu(Menu::Tools)));
                }
                v.push(i("Mini-Player", self.mini.is_some(), Act::Mini));
                v.push(i("Immer im Vordergrund", self.on_top, Act::OnTop));
                v.push(None);
                v.push(i("Als Standard-Player festlegen…", false, Act::Defaults));
                v
            }
        }
    }
    /// Some menus were opened from another one; they stay over its button.
    pub(super) fn menu_button(&self) -> Option<Act> {
        Some(Act::Menu(match self.open_menu? {
            Menu::Size | Menu::Sleep => Menu::Tools,
            m => m,
        }))
    }
    pub(super) fn menu_at(&self) -> Rect {
        let v = self.entries();
        let w = v.iter().flatten().map(|e| self.gfx.shared.measure(&e.0, 13.0, 400, None).0).fold(90.0, f32::max) + 62.0;
        let h: f32 = 12.0 + v.iter().map(|e| if e.is_some() { LINE } else { 9.0 }).sum::<f32>();
        let d = self.deck_at();
        // Over the button that opened it.
        let from = self.spots[Part::Deck as usize].iter().find(|s| Some(s.act) == self.menu_button()).map_or(d.right() - 60.0, |s| s.r.cx());
        // In a small window it lies over everything, and is scrolled.
        let h = h.min(self.h - EDGE * 2.0).max(LINE);
        rect((from - w / 2.0).clamp(EDGE, (self.w - w - EDGE).max(EDGE)), (d.y - h - 10.0).max(EDGE), w, h)
    }
    pub(super) fn menu_length(&self) -> f32 {
        12.0 + self.entries().iter().map(|e| if e.is_some() { LINE } else { 9.0 }).sum::<f32>()
    }

    /// Everything to its place.
    pub(super) fn arrange(&mut self) {
        unsafe {
            // Minimized there is nothing to arrange.
            if IsIconic(hwnd(self.win)).as_bool() {
                return;
            }
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd(self.win), &mut r);
            let (w, h) = ((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32);
            (self.w, self.h) = (w / self.scale, h / self.scale);
            // A taller list has less to scroll.
            self.scroll = self.scroll.min(self.most_scroll());
            let _ = self.place(w, h);
        }
        self.dirty = [true; 10];
    }
    pub(super) fn settle(&self) {
        let _ = self.place((self.w * self.scale).round(), (self.h * self.scale).round());
    }
    fn place(&self, w: f32, h: f32) -> Result<()> {
        let k = self.scale;
        let shape = |r: Rect, radius: f32| {
            let r = r.scale(k);
            Shape { rect: rect(r.x.round(), r.y.round(), r.w.round(), r.h.round()), radius: radius * k }
        };
        self.base.resize_overlay(w, h)?;
        self.base.move_to(Shape { rect: rect(0.0, 0.0, w, h), radius: 0.0 }, None)?;
        self.base.show()?;
        for (p, r, q, on) in [
            (&self.deck, self.deck_at(), 26.0, true),
            (&self.side, self.side_at(), 20.0, self.open_side && self.mini.is_none()),
            (&self.menu, self.menu_at(), 16.0, self.open_menu.is_some()),
            (&self.sound_page, self.sound_at(), 20.0, self.open_sound),
            (&self.peek_page, self.peek_at(), 14.0, self.peeking()),
            (&self.note_page, self.note_at(), 21.0, self.note.is_some()),
            (&self.ask_page, self.ask_at(), 20.0, self.asking()),
        ] {
            p.glass.resize_overlay(w, h)?;
            let s = shape(r, q);
            p.glass.move_to(s, None)?;
            p.page.visual.SetOffset(Vector3 { X: s.rect.x, Y: s.rect.y, Z: 0.0 })?;
            if on != p.glass.visible() {
                if on {
                    p.glass.show()?;
                    fade(&p.glass.root, Some(0.0), 1.0, Duration::from_millis(140), Duration::ZERO)?;
                } else {
                    p.glass.hide()?;
                }
            }
        }
        self.black.SetSize(Vector2 { X: w, Y: h })?;
        self.fit(w, h)
    }
    /// How the picture lies in the window right now.
    pub(super) fn view(&self) -> Option<extra::View> {
        let (pw, ph) = self.engine.picture().filter(|_| self.film())?;
        Some(extra::view(pw, ph, self.turn / 90, (self.w * self.scale).round(), (self.h * self.scale).round(), self.full.is_some(), self.kept.fill))
    }
    /// The picture as large as possible, in its own shape.
    fn fit(&self, w: f32, h: f32) -> Result<()> {
        let picture = self.engine.picture().filter(|_| self.film());
        self.black.SetIsVisible(self.film())?;
        self.film.SetIsVisible(picture.is_some())?;
        if let Some((pw, ph)) = picture {
            let v = extra::view(pw, ph, self.turn / 90, w, h, self.full.is_some(), self.kept.fill);
            // The visual itself lies unturned around the same middle.
            let (fw, fh) = if self.turn % 180 == 90 { (v.h, v.w) } else { (v.w, v.h) };
            let (cx, cy) = (v.x + v.w / 2.0, v.y + v.h / 2.0);
            self.film.SetSize(Vector2 { X: fw, Y: fh })?;
            self.film.SetCenterPoint(Vector3 { X: fw / 2.0, Y: fh / 2.0, Z: 0.0 })?;
            self.film.SetRotationAngleInDegrees(self.turn as f32)?;
            // Not rounded: on its side it may begin between two pixels, and only then ends on one.
            self.film.SetOffset(Vector3 { X: cx - fw / 2.0, Y: cy - fh / 2.0, Z: 0.0 })?;
            // This one may cost something, so only when it is another one.
            if self.surface.replace((fw, fh)) != (fw, fh) {
                self.engine.player.SetSurfaceSize(windows::Foundation::Size { Width: fw, Height: fh })?;
            }
        }
        Ok(())
    }

    /// Paint what has changed.
    pub(super) fn flush(&mut self) {
        if let Some(text) = self.unsaid.take() {
            self.set_note(Some(Note { text, button: None, progress: None, until: Some(Instant::now() + Duration::from_secs(12)) }));
        }
        let mut lost = false;
        for part in PARTS {
            if !std::mem::take(&mut self.dirty[part as usize]) {
                continue;
            }
            let (page, at) = match part {
                Part::Stage => (&self.stage, rect(0.0, 0.0, self.w, self.h)),
                Part::Said => (&self.texts_page, rect(0.0, (self.h - 330.0).max(0.0), self.w, 330.0f32.min(self.h))),
                Part::Top => (&self.top, rect(0.0, 0.0, self.w, TOP + 26.0)),
                Part::Deck => (&self.deck.page, self.deck_at()),
                Part::Side => (&self.side.page, self.side_at()),
                Part::Sound => (&self.sound_page.page, self.sound_at()),
                Part::Peek => (&self.peek_page.page, self.peek_at()),
                Part::Note => (&self.note_page.page, self.note_at()),
                Part::Ask => (&self.ask_page.page, self.ask_at()),
                Part::Menu => (&self.menu.page, self.menu_at()),
            };
            let off = part == Part::Side && !(self.open_side && self.mini.is_none())
                || part == Part::Menu && self.open_menu.is_none()
                || part == Part::Sound && !self.open_sound
                || part == Part::Peek && !self.peeking()
                || part == Part::Note && self.note.is_none()
                || part == Part::Ask && !self.asking();
            let mut spots = vec![];
            let empty = part == Part::Stage && self.film() || part == Part::Said && self.said.is_empty();
            let _ = page.visual.SetIsVisible(!empty);
            if !off && !empty {
                if part == Part::Said {
                    let _ = page.visual.SetOffset(Vector3 { X: 0.0, Y: (at.y * self.scale).round(), Z: 0.0 });
                }
                let hover = self.hover.filter(|h| h.0 == part).map(|h| h.1);
                let done = page.paint(at.w, at.h, self.scale, |p| {
                    let mut g = Page { p, spots: vec![], hover, pal: self.colors() };
                    match part {
                        Part::Stage => self.draw_stage(&mut g),
                        Part::Said => self.draw_said(&mut g),
                        Part::Top => self.draw_top(&mut g),
                        Part::Deck => self.draw_deck(&mut g),
                        Part::Side => self.draw_side(&mut g),
                        Part::Sound => self.draw_sound(&mut g),
                        Part::Peek => self.draw_peek(&mut g),
                        Part::Note => self.draw_note(&mut g),
                        Part::Ask => self.draw_ask(&mut g),
                        Part::Menu => self.draw_menu(&mut g),
                    }
                    spots = g.spots;
                });
                lost |= done.is_err();
            }
            for s in &mut spots {
                s.r = s.r.offset(at.x, at.y);
            }
            self.spots[part as usize] = spots;
        }
        // The driver was restarted: everything has to be painted again, the next time round.
        if lost && self.gfx.recover() {
            self.look();
        }
    }
    pub(super) fn list(&self) -> &[String] {
        match self.tab {
            0 => &self.queue.files,
            1 => self.music.as_deref().unwrap_or(&[]),
            3 => &self.lists,
            _ => self.videos.as_deref().unwrap_or(&[]),
        }
    }
    pub(super) fn list_rows(&mut self) {
        let words: Vec<String> = self.filter.to_lowercase().split_whitespace().map(String::from).collect();
        self.rows = self
            .list()
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                let f = f.to_lowercase();
                words.iter().all(|w| f.contains(w.as_str()))
            })
            .map(|x| x.0)
            .collect();
        self.scroll = self.scroll.min(self.most_scroll());
        self.touch_up(&[Part::Side]);
    }
    pub(super) fn rows_height(&self) -> f32 {
        (self.side_at().h - 104.0).max(0.0)
    }
    pub(super) fn most_scroll(&self) -> f32 {
        (self.rows.len() as f32 * ROW - self.rows_height()).max(0.0)
    }
}
