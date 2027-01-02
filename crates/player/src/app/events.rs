//! What happens: messages of the window and the engine, time, and keys.
use super::*;

impl App {
    // What happens.

    pub(super) fn event(&mut self, e: Ev) {
        match e {
            Ev::Move(x, y) => {
                // Windows reports a mouse that has not moved whenever something changes below it.
                if self.mouse == (x, y) {
                    return;
                }
                self.mouse = (x, y);
                self.wake();
                if self.drag.is_some() {
                    self.follow();
                } else {
                    self.point(x, y);
                }
            }
            Ev::Leave => {
                self.mouse = (-1, -1);
                if self.drag.is_none() {
                    self.point(-1, -1);
                }
            }
            Ev::Down(x, y) | Ev::Double(x, y) => {
                self.mouse = (x, y);
                self.wake();
                let at = self.spot_at(x as f32 / self.scale, y as f32 / self.scale);
                // The second half of a double click is no answer to what the first one brought up.
                if matches!(e, Ev::Double(..)) && at.is_some_and(|a| matches!(a.1, Act::Close | Act::AskDone)) {
                    return;
                }
                let in_menu = at.is_some_and(|a| a.0 == Part::Menu);
                if self.open_menu.is_some() && !in_menu {
                    // A click elsewhere closes it; on its own button that is all.
                    let own = at.map(|a| a.1) == self.menu_button();
                    self.set_menu(None);
                    if own || at.is_none() {
                        return;
                    }
                }
                if self.typing == Some(Typing::Search) && at.map(|a| a.1) != Some(Act::Search) {
                    self.typing = None;
                    self.touch_up(&[Part::Side]);
                }
                // A question is answered first.
                if self.asking() && !at.is_some_and(|a| a.0 == Part::Ask) {
                    return self.ask(None);
                }
                match at {
                    Some((_, Act::Band(n))) if matches!(e, Ev::Double(..)) => {
                        let mut s = self.kept.sound;
                        s.set(n, 0.0);
                        self.set_sound(s);
                        self.save();
                    }
                    Some((_, a @ (Act::Seek | Act::Volume | Act::Handle(_) | Act::Band(_)))) => {
                        if let (Act::Handle(end), Some(e)) = (a, &self.edit) {
                            if let Some(q) = self.spots[Part::Deck as usize].iter().find(|q| q.act == Act::Seek) {
                                let t = if end == End::From { e.range.from } else { e.range.to };
                                self.grab = self.mouse.0 as f32 / self.scale - q.r.x - q.r.w * (t / self.engine.length().max(0.001)) as f32;
                            }
                        }
                        self.drag = Some(a);
                        unsafe { SetCapture(hwnd(self.win)) };
                        self.follow();
                    }
                    Some((_, a)) => self.act(a),
                    None if matches!(e, Ev::Double(..)) => {
                        self.click = None;
                        self.act(Act::Full);
                    }
                    None if self.queue.now().is_some() => self.click = Some(Instant::now() + Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)),
                    None => {}
                }
            }
            Ev::Up => {
                if let Some(d) = self.drag.take() {
                    if d == Act::Seek {
                        self.engine.seek(self.dragged);
                    }
                    if let Some(t) = self.chase.take() {
                        self.engine.seek(t);
                    }
                    if matches!(d, Act::Band(_)) {
                        self.save();
                    }
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.touch_up(&[Part::Deck]);
                }
            }
            Ev::Lost => {
                if matches!(self.drag.take(), Some(Act::Band(_))) {
                    self.save();
                }
                self.touch_up(&[Part::Deck, Part::Sound]);
            }
            Ev::Menu(..) if self.asking() => {}
            Ev::Menu(x, y) => {
                self.mouse = (x, y);
                self.wake();
                self.set_menu(self.open_menu.is_none().then_some(Menu::More));
            }
            Ev::Wheel(d, x, y) => {
                let over = self.spot_at(x as f32 / self.scale, y as f32 / self.scale).map(|s| s.0);
                if over == Some(Part::Menu) {
                    let most = (self.menu_length() - self.menu_at().h).max(0.0);
                    self.menu_scroll = (self.menu_scroll - d as f32 / 120.0 * LINE).clamp(0.0, most);
                    self.touch_up(&[Part::Menu]);
                } else if over == Some(Part::Side) {
                    self.wake();
                    self.scroll = (self.scroll - d as f32 / 120.0 * ROW * 1.5).clamp(0.0, self.most_scroll());
                    self.touch_up(&[Part::Side]);
                } else {
                    self.set_volume(self.kept.volume + d as f64 / 120.0 * 0.05);
                    self.wake();
                }
            }
            Ev::Key(k, held) => self.key(VIRTUAL_KEY(k), held),
            Ev::Mini => self.toggle_mini(),
            Ev::Char(c) => match self.typing {
                Some(Typing::Search) if self.filter.chars().count() < 80 => {
                    self.filter.push(c);
                    self.scroll = 0.0;
                    self.list_rows();
                }
                Some(Typing::ListName | Typing::Moment) if self.answer.chars().count() < 60 => {
                    self.answer.push(c);
                    self.touch_up(&[Part::Ask]);
                }
                _ => {}
            },
            Ev::Moved => self.refit(),
            Ev::Size => {
                self.refit();
                // Its button is somewhere else now.
                self.set_menu(None);
                self.arrange();
                self.wake();
            }
            Ev::Dpi(r) => {
                unsafe {
                    self.scale = GetDpiForWindow(hwnd(self.win)).max(96) as f32 / 96.0;
                    // The size suggested keeps the size for the eye; a full screen has its own.
                    if self.full.is_none() {
                        let _ = SetWindowPos(hwnd(self.win), None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                self.refit();
                self.look();
                self.arrange();
            }
            Ev::Tick => self.tick(),
            Ev::Posted => {
                while let Ok(m) = self.rx.try_recv() {
                    self.message(m);
                }
            }
            Ev::Open(v) => {
                if !v.is_empty() {
                    self.waiting.0.extend(v);
                    self.waiting.1 = Some(Instant::now() + GATHER);
                }
                unsafe {
                    let w = hwnd(self.win);
                    if IsIconic(w).as_bool() {
                        let _ = ShowWindow(w, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(w);
                }
            }
            Ev::Look => {
                self.look();
                self.arrange();
            }
            Ev::Display => {
                if self.gfx.recover() {
                    self.look();
                }
                self.refit();
                self.arrange();
            }
            Ev::Focus => {
                self.active = true;
                if self.full.is_some() {
                    self.raise();
                }
            }
            Ev::Blur => {
                self.active = false;
                self.set_menu(None);
                if self.full.is_some() {
                    self.raise();
                }
            }
            Ev::Close => self.close(),
            Ev::Shutdown => self.leave(true),
        }
    }

    pub(super) fn message(&mut self, m: Msg) {
        if matches!(m, Msg::Binned(..)) {
            self.binning = self.binning.saturating_sub(1);
        }
        match m {
            Msg::Files(v, at) => {
                if v.is_empty() {
                    return self.tell("Darin ist nichts, was sich abspielen lässt");
                }
                self.skip = Default::default();
                self.remember();
                self.queue.set(v, at, seed());
                self.tab = 0;
                // What was looked for elsewhere is not to hide them.
                self.filter.clear();
                if self.typing == Some(Typing::Search) {
                    self.typing = None;
                }
                self.scroll = (at as f32 * ROW - self.rows_height() / 3.0).max(0.0);
                self.list_rows();
                self.begin();
            }
            Msg::Add(v) => {
                let first = self.queue.files.is_empty();
                self.queue.add(v, seed());
                self.list_rows();
                if first && !self.queue.files.is_empty() {
                    self.skip = Default::default();
                    self.begin();
                }
            }
            // Another folder was chosen while this one was still being looked through.
            Msg::Library(videos, folder, _) if folder != *(if videos { &self.kept.videos } else { &self.kept.music }) => {}
            Msg::Library(videos, _, v) => {
                *(if videos { &mut self.videos } else { &mut self.music }) = Some(v);
                self.list_rows();
            }
            Msg::Loaded(turn, l) => {
                if !self.engine.current(turn) {
                    return;
                }
                self.title = l.title.clone();
                self.artist = l.artist.clone();
                if self.engine.start(&l, !self.hush && self.resume.is_none()).is_err() {
                    return self.fail(BROKEN);
                }
                self.trouble = None;
                self.engine.speed(self.speed as f64 / 100.0);
                let l = *l;
                self.cues = l.cues;
                self.cover = l.cover.map(engine::bitmap);
                self.texts = if self.kept.texts && !self.cues.is_empty() { Texts::File } else { Texts::Off };
                self.name();
                self.restyle();
            }
            Msg::Refused(turn) if !self.engine.current(turn) => {}
            Msg::Refused(_) => self.fail("Die Datei lässt sich nicht öffnen."),
            Msg::Opened(turn) | Msg::Ended(turn) | Msg::Failed(turn) if !self.engine.current(turn) => {}
            // Perhaps it is only the equalizer: once more without it.
            Msg::Failed(_) if self.engine.shaped() && !self.bare && !self.ran => {
                let going = !self.loading && self.was_playing;
                self.again(false);
                self.bare = true;
                if going {
                    self.hush = false;
                }
            }
            Msg::Failed(_) => {
                // It was the file. The others are to have their equalizer.
                self.fail(BROKEN);
                if std::mem::take(&mut self.bare) && self.kept.sound.on {
                    self.engine.shape(true);
                }
            }
            Msg::Sized => {
                self.settle();
                self.touch_up(&[Part::Deck]);
            }
            Msg::Peek(turn, bucket, p) if turn == self.peek_turn => {
                if self.pictures.len() > 200 {
                    self.pictures.clear();
                }
                self.pictures.insert(bucket, engine::bitmap(p));
                self.look_ahead();
            }
            Msg::Peek(..) => {}
            Msg::Strip(edit, n, p) => {
                if let Some(e) = self.edit.as_mut().filter(|_| edit == self.edits) {
                    if let Some(x) = e.pictures.get_mut(n) {
                        *x = Some(engine::bitmap(p));
                    }
                    self.touch_up(&[Part::Deck]);
                }
            }
            Msg::Work(p) => self.worked(p),
            Msg::Frame(r) => match r {
                Ok(f) => self.saved(f),
                Err(e) => self.tell(&e),
            },
            Msg::Gone(f) => {
                self.kept.shelf.forget(&f);
                self.save();
                self.touch_up(&[Part::Stage]);
                self.tell("Diese Datei gibt es nicht mehr");
            }
            // Perhaps only until the drive is connected again: the place in the film is kept.
            Msg::Away => self.tell("Laufwerk oder Ordner ist gerade nicht erreichbar"),
            Msg::Folder(videos, p) => {
                *(if videos { &mut self.kept.videos } else { &mut self.kept.music }) = Some(p);
                *(if videos { &mut self.videos } else { &mut self.music }) = None;
                self.save();
                self.find(videos);
                self.list_rows();
            }
            Msg::Binned(f, binned, left) if binned || left == Whereabouts::Gone => {
                self.kept.shelf.forget(&f);
                if self.kept.shelf.is_favourite(&f) {
                    self.kept.shelf.toggle(&f);
                }
                self.lists.retain(|x| *x != f);
                for v in [&mut self.videos, &mut self.music].into_iter().flatten() {
                    v.retain(|x| *x != f);
                }
                self.save();
                self.list_rows();
                self.tell(if binned { "Liegt jetzt im Papierkorb" } else { "Die Datei ist nicht mehr da" });
                self.touch_up(&[Part::Stage]);
            }
            Msg::Binned(.., Whereabouts::Unknown) => self.tell("Laufwerk oder Ordner ist gerade nicht erreichbar"),
            Msg::Binned(..) => self.tell("Ging nicht in den Papierkorb, die Datei ist noch da"),
            Msg::Opened(_) => {
                if std::mem::take(&mut self.bare) {
                    self.kept.sound.on = false;
                    klang::set(&self.kept.sound);
                    self.save();
                    self.tell("Mit dem Equalizer ging es nicht, darum ist er jetzt aus");
                    self.touch_up(&[Part::Sound]);
                }
                let hush = std::mem::take(&mut self.hush);
                self.heard = (klang::heard(), None, false);
                self.loading = false;
                self.engine.speed(self.speed as f64 / 100.0);
                if let Some(t) = self.resume.take() {
                    self.engine.seek(t);
                    if !hush {
                        self.engine.play(true);
                    }
                }
                self.find_tracks();
                if let Some((texts, sound)) = self.back.take() {
                    if sound != self.sounds.1 {
                        self.engine.sound(sound);
                        self.sounds.1 = sound;
                    }
                    if let Texts::Track(i) = texts {
                        self.engine.read_text(Some(i));
                    }
                    self.texts = texts;
                }
                self.arrange();
                self.wake();
                self.remember();
                if let Some(kind) = self.engine.undecoded() {
                    let k = kind.to_uppercase();
                    let (name, at) =
                        if k.contains("AV1") || k.contains("AV01") { ("AV1", "ms-windows-store://search/?query=AV1%20Video%20Extension") } else { ("HEVC", "ms-windows-store://search/?query=HEVC") };
                    let known = name == "AV1" || k.contains("HEVC") || k.contains("H265") || k.contains("HVC");
                    self.set_note(Some(Note {
                        text: if known { format!("Kein Bild: Windows fehlt die {name}-Erweiterung") } else { "Kein Bild: Windows kennt dieses Videoformat nicht".into() },
                        button: known.then_some(("Im Store", Do::Open(at))),
                        progress: None,
                        until: Some(Instant::now() + Duration::from_secs(20)),
                    }));
                }
            }
            Msg::Ended(_) if self.loading => {}
            Msg::Ended(_) if self.edit.as_ref().is_some_and(|e| e.repeat) => {
                let from = self.edit.as_ref().map_or(0.0, |e| e.range.from);
                self.engine.seek(from);
                self.engine.play(true);
            }
            // Somebody is about to cut this one.
            Msg::Ended(_) if self.edit.is_some() => {
                self.engine.play(false);
                self.touch_up(&[Part::Deck]);
            }
            Msg::Ended(_) if self.sleep == Some(Sleep::File) => {
                self.sleep = None;
                self.forget();
                self.engine.play(false);
                self.touch_up(&[Part::Deck]);
            }
            Msg::Ended(_) if self.queue.repeat == Repeat::One => {
                self.forget();
                self.engine.seek(0.0);
                self.engine.play(true);
            }
            Msg::Ended(_) => {
                self.forget();
                if self.queue.ended() {
                    self.begin();
                } else {
                    // At the end of the list: back to the beginning of the last one, and wait.
                    self.engine.play(false);
                    self.engine.seek(0.0);
                    self.show();
                    self.touch_up(&[Part::Deck]);
                }
            }
            Msg::Next => self.act(Act::Next),
            Msg::Previous => self.act(Act::Previous),
        }
    }
    fn tick(&mut self) {
        if self.click.is_some_and(|t| Instant::now() >= t) {
            self.click = None;
            self.act(Act::Play);
        }
        let now = Instant::now();
        if self.waiting.1.is_some_and(|t| now >= t) {
            let (files, _) = std::mem::take(&mut self.waiting);
            engine::gather(&self.link, files, false);
        }
        if self.skip.0.is_some_and(|t| now >= t) && !self.asking() {
            self.skip.0 = None;
            if self.queue.go(1) {
                self.begin();
            }
        }
        if self.note.as_ref().is_some_and(|n| n.until.is_some_and(|t| now >= t)) {
            self.set_note(None);
        }
        if matches!(self.sleep, Some(Sleep::At(t)) if now >= t) {
            self.sleep = None;
            self.remember();
            self.engine.play(false);
            self.tell("Einschlaf-Timer: angehalten");
        }
        if let Some(t) = self.chase.take() {
            self.engine.seek(t);
        } else if let Some(t) = self.edit.as_ref().filter(|e| e.repeat && self.drag.is_none()).and_then(|e| e.range.loop_at(self.engine.position())) {
            if self.engine.playing() {
                self.engine.seek(t);
            }
        }
        let playing = self.engine.playing();
        self.skip.1.at((playing && !self.loading).then(|| self.engine.position()));
        // Smooth or a key may have stopped it, or the power may fail.
        if playing && self.film() && now >= self.kept_at + Duration::from_secs(60) {
            self.kept_at = now;
            self.remember();
        }
        // Does the sound really run through the equalizer? Better said than wondered about.
        if self.engine.shaped() && playing && !self.loading {
            let n = klang::heard();
            if n != self.heard.0 {
                if std::mem::take(&mut self.heard.2) {
                    self.touch_up(&[Part::Sound]);
                }
                (self.heard.0, self.heard.1, self.ran) = (n, Some(now), true);
            } else if !self.heard.2 && now >= *self.heard.1.get_or_insert(now) + Duration::from_secs(5) {
                self.heard.2 = true;
                self.touch_up(&[Part::Sound]);
            }
        } else {
            self.heard.1 = None;
        }
        if playing != self.was_playing {
            self.was_playing = playing;
            self.touch_up(&[Part::Deck]);
        }
        self.show();
        // The screen must not go dark in the middle of a film.
        let on = playing && self.film();
        if on != self.keep_on {
            self.keep_on = on;
            unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
        }
        if self.film() {
            if self.tracks.is_empty() && self.engine.picture().is_some() {
                let t = self.engine.texts();
                if !t.is_empty() {
                    self.find_tracks();
                    if let Texts::Track(i) = self.texts {
                        self.engine.read_text(Some(i));
                    }
                }
            }
            let said = match self.texts {
                Texts::Off => String::new(),
                Texts::File => player::said(&self.cues, self.engine.position() - self.shift),
                Texts::Track(i) => self.engine.said(i),
            };
            if said != self.said {
                self.said = said;
                self.touch_up(&[Part::Said]);
            }
        }
        if self.shown && !unsafe { IsIconic(hwnd(self.win)) }.as_bool() {
            // Only when somebody could see a difference.
            let length = self.engine.length();
            let at = self.at();
            let px = if length > 0.0 { (at / length * (self.deck_at().w * self.scale) as f64) as i32 } else { 0 };
            let now = (format!("{}{}", player::clock(at), player::clock(length)), px);
            if now != self.clock {
                self.clock = now;
                self.touch_up(&[Part::Deck]);
            }
        }
    }
    fn key(&mut self, k: VIRTUAL_KEY, again: bool) {
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
        if self.asking() {
            match k {
                VK_ESCAPE => self.ask(None),
                VK_RETURN if !again => self.answered(),
                VK_BACK => {
                    self.answer.pop();
                    self.touch_up(&[Part::Ask]);
                }
                _ => {}
            }
            return;
        }
        if self.typing.is_some() {
            match k {
                VK_ESCAPE | VK_RETURN => {
                    self.typing = None;
                    if k == VK_ESCAPE {
                        self.filter.clear();
                        self.list_rows();
                    } else if !self.rows.is_empty() {
                        self.act(Act::Row(0));
                    }
                    self.touch_up(&[Part::Side]);
                }
                VK_BACK => {
                    if ctrl {
                        self.filter.clear();
                    } else {
                        self.filter.pop();
                    }
                    self.list_rows();
                }
                _ => {}
            }
            return;
        }
        // Held down, only these make sense again and again.
        if again && !matches!(k, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_OEM_PERIOD | VK_OEM_COMMA) {
            return;
        }
        self.wake();
        match k {
            VK_O if ctrl => self.act(if shift { Act::OpenFolder } else { Act::OpenFile }),
            VK_F if ctrl => {
                if self.mini.is_some() {
                    self.toggle_mini();
                }
                self.set_side(true);
                self.act(Act::Search);
            }
            VK_C if ctrl => self.act(Act::CopyFile),
            VK_G if ctrl && self.queue.now().is_some() => self.act(Act::Ask(Typing::Moment)),
            _ if ctrl => {}
            VK_SPACE | VK_K => self.act(Act::Play),
            VK_LEFT => self.act(Act::Skip(if shift { -30 } else { -5 })),
            VK_RIGHT => self.act(Act::Skip(if shift { 30 } else { 5 })),
            VK_UP => self.set_volume(self.kept.volume + 0.05),
            VK_DOWN => self.set_volume(self.kept.volume - 0.05),
            VK_F | VK_F11 | VK_RETURN => self.act(Act::Full),
            VK_ESCAPE => {
                if self.open_menu.is_some() {
                    self.set_menu(None);
                } else if self.open_sound {
                    self.act(Act::Klang);
                } else if self.edit.is_some() {
                    self.act(Act::EditEnd);
                } else if self.full.is_some() {
                    self.toggle_full();
                } else if self.mini.is_some() {
                    self.toggle_mini();
                }
            }
            VK_M => self.act(Act::Mute),
            VK_Q => self.act(Act::Klang),
            VK_N | VK_NEXT => self.act(Act::Next),
            VK_P | VK_PRIOR => self.act(Act::Previous),
            VK_L => self.act(Act::List),
            VK_I => self.act(Act::Mini),
            VK_U => {
                let t = match self.texts {
                    Texts::Off if !self.cues.is_empty() => Texts::File,
                    Texts::Off => self.tracks.first().map_or(Texts::Off, |t| Texts::Track(t.index)),
                    _ => Texts::Off,
                };
                self.set_texts(t);
            }
            VK_HOME => self.engine.seek(0.0),
            VK_OEM_PERIOD if !self.engine.playing() => self.engine.frame(false),
            VK_OEM_COMMA if !self.engine.playing() => self.engine.frame(true),
            VK_C if self.queue.now().is_some() => self.act(if self.edit.is_some() { Act::EditEnd } else { Act::Edit(false) }),
            VK_A if self.edit.is_some() => self.act(Act::Here(End::From)),
            VK_E if self.edit.is_some() => self.act(Act::Here(End::To)),
            VK_S => self.act(Act::Frame),
            VK_R if self.film() => self.act(Act::Turn),
            VK_Z if self.film() => self.act(Act::Fill),
            VK_G if self.texts == Texts::File => self.act(Act::Shift(-1)),
            VK_H if self.texts == Texts::File => self.act(Act::Shift(1)),
            VK_DELETE if self.queue.now().is_some() => self.act(Act::Ask(Typing::Bin)),
            VK_OEM_PLUS | VK_ADD => self.act(Act::Speed((self.speed + 25).min(200))),
            VK_OEM_MINUS | VK_SUBTRACT => self.act(Act::Speed(self.speed.saturating_sub(25).max(50))),
            _ if (VK_0.0..=VK_9.0).contains(&k.0) => self.engine.seek(self.engine.length() * (k.0 - VK_0.0) as f64 / 10.0),
            _ => {}
        }
    }
}
