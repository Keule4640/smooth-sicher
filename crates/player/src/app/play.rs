//! Beginning and ending a file, and how it sounds.
use super::*;

/// Files that were sent wait to be opened.
fn sent() -> bool {
    QUEUE.with_borrow(|q| q.iter().any(|e| matches!(e, Ev::Open(_))))
}

impl App {
    pub(super) fn at(&self) -> f64 {
        if self.drag == Some(Act::Seek) {
            self.dragged
        } else {
            self.engine.position()
        }
    }
    pub(super) fn fail(&mut self, why: &'static str) {
        self.engine.stop();
        self.trouble = Some(why);
        self.name();
        // The rest of the list is not to suffer, but it ends when nothing in it can be played.
        if self.skip.1.missed(self.queue.files.len()) {
            self.skip.0 = Some(Instant::now() + Duration::from_millis(2500));
        }
        self.restyle();
    }
    /// What the taskbar says.
    pub(super) fn name(&self) {
        unsafe {
            let _ = SetWindowTextW(hwnd(self.win), &HSTRING::from(format!("{} – {NAME}", self.title)));
        }
    }
    /// The colours differ between a film and everything else.
    pub(super) fn restyle(&mut self) {
        self.look();
        self.arrange();
        self.show();
    }
    pub(super) fn find_tracks(&mut self) {
        self.tracks = self.engine.texts();
        self.sounds = self.engine.sounds();
        self.touch_up(&[Part::Deck, Part::Menu]);
    }

    /// Play what the list is at.
    pub(super) fn begin(&mut self) {
        let Some(f) = self.queue.now().map(String::from) else { return self.clear() };
        (self.hush, self.back, self.ran) = (false, None, false);
        if std::mem::take(&mut self.bare) && self.kept.sound.on {
            // The one tried without the equalizer is not wanted any more.
            self.engine.stop();
            self.engine.shape(true);
        }
        self.title = player::stem(&f).to_string();
        self.artist.clear();
        self.said.clear();
        (self.cover, self.trouble) = (None, None);
        (self.cues, self.tracks, self.sounds) = (vec![], vec![], Default::default());
        self.resume = self.kept.shelf.recent.iter().find(|r| r.path.eq_ignore_ascii_case(&f) && player::worth_keeping(r.at, r.length)).map(|r| r.at);
        self.fresh();
        self.peek_turn = self.peek.open(Some(f.clone()).filter(|f| player::is_video(f)));
        self.loading = true;
        self.engine.open(&f);
        self.awake = Instant::now() + REST;
        self.restyle();
    }
    /// Nothing of the last file is to be left.
    fn fresh(&mut self) {
        self.edit = None;
        // The question was about the file before.
        if self.typing == Some(Typing::Bin) {
            self.typing = None;
        }
        self.edits += 1;
        // A place somebody is just dragging to belongs to the file before.
        if matches!(self.drag, Some(Act::Seek | Act::Handle(_))) {
            self.drag = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        (self.turn, self.shift, self.chase, self.skip.0) = (0, 0.0, None, None);
        self.pictures.clear();
        self.surface.set((0.0, 0.0));
    }
    fn clear(&mut self) {
        self.fresh();
        self.peek_turn = self.peek.open(None);
        self.engine.stop();
        (self.title, self.artist, self.said) = Default::default();
        (self.cover, self.trouble) = (None, None);
        (self.cues, self.tracks, self.sounds) = (vec![], vec![], Default::default());
        unsafe {
            let _ = SetWindowTextW(hwnd(self.win), &HSTRING::from(NAME));
        }
        self.restyle();
    }
    /// Keep the place in a long film.
    pub(super) fn remember(&mut self) {
        let Some(f) = self.queue.now().map(String::from) else { return };
        let (at, length) = (self.engine.position(), self.engine.length());
        // Not while the next one is still being opened.
        if length <= 0.0 || self.loading {
            return;
        }
        let at = if player::is_video(&f) && player::worth_keeping(at, length) { at } else { 0.0 };
        self.kept.shelf.played(&f, at, length, util::now());
        self.save();
    }
    /// It was seen to the end: next time from the beginning.
    pub(super) fn forget(&mut self) {
        self.skip.1 = Misses::default();
        if let Some(f) = self.queue.now().map(String::from) {
            self.kept.shelf.played(&f, 0.0, self.engine.length(), util::now());
            self.save();
        }
    }
    pub(super) fn save(&mut self) {
        let done = store::save(&memory(), &self.kept);
        // Told once, until it works again. `flush` says it, after whatever else there is to say now.
        let before = std::mem::replace(&mut self.unsaved, done.is_err());
        if let Err(e) = done {
            if !before {
                self.unsaid = Some(format!("Verlauf und Einstellungen lassen sich nicht speichern: {e}"));
            }
        }
    }
    /// While a file is written the first click only says so.
    pub(super) fn close(&mut self) {
        let now = Instant::now();
        if self.work.is_some() && !self.closing.is_some_and(|t| now < t) {
            self.closing = Some(now + Duration::from_secs(8));
            return self.tell("Es wird noch gespeichert. Noch einmal schließen bricht ab");
        }
        self.leave(false);
    }
    /// What is still under way is finished first, out of sight. `false`: meanwhile somebody has opened
    /// the player again. In a `hurry`, when Windows is being shut down, there is less time for it.
    fn finish(&mut self, mut hurry: bool) -> bool {
        let start = Instant::now();
        loop {
            let m = if hurry {
                self.rx.recv_timeout(Duration::from_millis(50)).ok()
            } else {
                // The window goes on answering: Windows may need it while it deletes a file.
                unsafe {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
                self.rx.try_recv().ok()
            };
            let none = m.is_none();
            match m {
                // Nothing is to begin any more.
                None | Some(Msg::Files(..) | Msg::Add(_) | Msg::Next | Msg::Previous) => {}
                Some(m) => self.message(m),
            }
            // Windows has its answer already, and may end us with the next message.
            hurry |= QUEUE.with_borrow(|q| q.iter().any(|e| matches!(e, Ev::Shutdown)));
            // A file that was sent is opened, even if there is nothing left to wait for.
            if !hurry && sent() {
                return false;
            }
            let bin = Duration::from_secs(if hurry { 2 } else { 5 });
            if !(self.work.is_some() && start.elapsed() < Duration::from_secs(16) || self.binning > 0 && start.elapsed() < bin) {
                return true;
            }
            if none && !hurry {
                unsafe { MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT) };
            }
        }
    }
    pub(super) fn leave(&mut self, hurry: bool) {
        self.remember();
        if self.work.is_some() || self.binning > 0 {
            // A file that is being written is not to be left behind in pieces.
            if let Some(w) = &self.work {
                w.cancel();
            }
            self.engine.stop();
            unsafe {
                let _ = ShowWindow(hwnd(self.win), SW_HIDE);
            }
            if !self.finish(hurry) {
                self.closing = None;
                // What was there before waits; the files that were sent come next.
                self.begin();
                self.hush = true;
                unsafe {
                    let _ = ShowWindow(hwnd(self.win), SW_SHOW);
                }
                return;
            }
        } else if !hurry && sent() {
            // A file came in just now, and whoever sent it has been told that it is taken.
            return;
        }
        LEAVING.set(true);
        unsafe {
            let w = hwnd(self.win);
            let mut p = self.full.or(self.mini).unwrap_or_default();
            if p.length == 0 {
                p.length = size_of::<WINDOWPLACEMENT>() as u32;
                let _ = GetWindowPlacement(w, &mut p);
            }
            let r = p.rcNormalPosition;
            if r.right > r.left {
                let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut m);
                let (screen, work) = ((m.rcMonitor.left, m.rcMonitor.top), (m.rcWork.left, m.rcWork.top));
                self.kept.window = Some(extra::on_screen([r.left, r.top, r.right - r.left, r.bottom - r.top], screen, work));
            }
            self.save();
            self.engine.stop();
            SetThreadExecutionState(ES_CONTINUOUS);
            let _ = DestroyWindow(w);
        }
        // What has come in meanwhile was for a window that is gone.
        QUEUE.with_borrow_mut(|q| q.clear());
    }
    pub(super) fn set_sound(&mut self, s: Sound) {
        self.touch_up(&[Part::Sound, Part::Deck]);
        if !klang::there() {
            return self.tell("Der Equalizer fehlt: smooth_player_klang.dll gehört neben den Player");
        }
        self.kept.sound = s;
        klang::set(&s);
        // From the first time on the sound runs through it, and it answers at once. Only getting it
        // there needs the file to begin anew, at the same place.
        if s.on && !self.engine.shaped() && !self.bare {
            self.remember();
            self.again(true);
        }
    }
    /// Open the same file once more, with the equalizer or without, and go on where it was.
    pub(super) fn again(&mut self, shaped: bool) {
        let ready = !self.loading && self.trouble.is_none();
        let now = self.queue.now().is_some() && self.trouble.is_none();
        let (at, length) = (self.engine.position(), self.engine.length());
        // At the very end it would be over at once.
        let at = if length > 0.0 { at.min((length - 0.5).max(0.0)) } else { at };
        let hush = if ready { !self.engine.playing() } else { self.hush };
        let back = if ready { Some((self.texts, self.sounds.1)) } else { self.back };
        let (turn, shift, resume, skipped, edits) = (self.turn, self.shift, self.resume, self.skip.1, self.edits);
        let edit = self.edit.take();
        if now {
            self.engine.stop();
        }
        if !self.engine.shape(shaped) {
            self.refused();
        }
        self.heard = (klang::heard(), None, false);
        if !now {
            return;
        }
        self.begin();
        (self.turn, self.shift, self.skip.1) = (turn, shift, skipped);
        self.resume = if ready { Some(at) } else { resume };
        (self.hush, self.back) = (hush, back);
        // The length stays the same, so what was chosen to be cut out does too, and its pictures still come.
        (self.edit, self.edits) = (edit, edits);
        self.arrange();
    }
    fn refused(&mut self) {
        self.kept.sound.on = false;
        self.drag = None;
        klang::set(&self.kept.sound);
        self.tell("Windows nimmt den Equalizer nicht an");
    }
    pub(super) fn set_volume(&mut self, v: f64) {
        self.kept.volume = v.clamp(0.0, 1.0);
        self.kept.muted = false;
        self.engine.volume(self.kept.volume, false);
        self.touch_up(&[Part::Deck]);
    }
    pub(super) fn set_menu(&mut self, m: Option<Menu>) {
        if self.open_menu != m {
            self.open_menu = m;
            self.menu_scroll = 0.0;
            self.touch_up(&[Part::Deck]);
            self.flush();
            self.arrange();
        }
    }
    pub(super) fn set_texts(&mut self, t: Texts) {
        self.texts = t;
        self.kept.texts = t != Texts::Off;
        self.engine.read_text(if let Texts::Track(i) = t { Some(i) } else { None });
        self.said.clear();
        self.touch_up(&[Part::Said, Part::Deck, Part::Menu]);
    }
    pub(super) fn set_side(&mut self, on: bool) {
        self.open_side = on;
        self.typing = None;
        if on {
            self.list_rows();
        }
        self.arrange();
    }
}
