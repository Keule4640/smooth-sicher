//! What the buttons do.
use super::*;

impl App {
    /// The lists that were saved, then the favourites.
    pub(super) fn mine(&mut self) {
        self.lists = engine::lists();
        self.lists.extend(self.kept.shelf.favourites.iter().cloned());
        self.list_rows();
    }

    pub(super) fn act(&mut self, a: Act) {
        self.wake();
        if !matches!(a, Act::None | Act::Menu(_)) {
            self.set_menu(None);
        }
        match a {
            Act::None | Act::Seek | Act::Volume | Act::Handle(_) | Act::Band(_) => {}
            Act::Klang => {
                if self.mini.is_some() {
                    self.toggle_mini();
                }
                self.open_sound ^= true;
                self.arrange();
                self.show();
            }
            Act::SoundOn => {
                let mut s = self.kept.sound;
                s.on ^= true;
                self.set_sound(s);
                self.save();
            }
            Act::Ready(n) => {
                if let Some((_, bass, bands)) = sound::READY.get(n).copied() {
                    self.set_sound(Sound { on: true, bass, bands });
                    self.save();
                }
            }
            Act::Play => {
                if self.queue.now().is_none() {
                    return engine::choose(&self.link, Choose::Files);
                }
                let on = !self.engine.playing();
                self.engine.play(on);
                if !on {
                    self.remember();
                }
                self.touch_up(&[Part::Deck]);
            }
            Act::Next | Act::Previous => {
                let by = if a == Act::Next { 1 } else { -1 };
                // Back means first of all: from the beginning.
                if by < 0 && self.engine.position() > 4.0 {
                    return self.engine.seek(0.0);
                }
                self.remember();
                if self.queue.go(by) {
                    self.begin();
                } else if by < 0 {
                    self.engine.seek(0.0);
                }
                self.touch_up(&[Part::Side]);
            }
            Act::Skip(s) => {
                self.engine.seek(self.engine.position() + s as f64);
                self.touch_up(&[Part::Deck]);
            }
            Act::Mute => {
                self.kept.muted ^= true;
                self.engine.volume(self.kept.volume, self.kept.muted);
                self.touch_up(&[Part::Deck]);
            }
            Act::Full => self.toggle_full(),
            Act::List => self.set_side(!self.open_side),
            Act::Shuffle => {
                self.kept.shuffle = !self.queue.shuffled();
                self.queue.shuffle(self.kept.shuffle, seed());
                self.touch_up(&[Part::Deck]);
            }
            Act::Repeat => {
                self.queue.repeat = match self.queue.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.kept.repeat = self.queue.repeat;
                self.touch_up(&[Part::Deck]);
            }
            Act::Menu(m) => self.set_menu((self.open_menu != Some(m)).then_some(m)),
            Act::Speed(v) => {
                self.speed = v;
                self.engine.speed(v as f64 / 100.0);
                self.touch_up(&[Part::Deck]);
            }
            Act::Texts(t) => self.set_texts(t),
            Act::Sound(i) => {
                self.engine.sound(i);
                self.sounds.1 = i;
            }
            Act::OpenFile => engine::choose(&self.link, Choose::Files),
            Act::OpenFolder => engine::choose(&self.link, Choose::Folder),
            Act::AddFiles => engine::choose(&self.link, Choose::Add),
            Act::Tab(t) => {
                self.tab = t;
                self.scroll = 0.0;
                match t {
                    1 if self.music.is_none() => self.find(false),
                    2 if self.videos.is_none() => self.find(true),
                    3 => self.mine(),
                    _ => {}
                }
                self.list_rows();
            }
            Act::Search => {
                self.typing = Some(Typing::Search);
                self.touch_up(&[Part::Side]);
            }
            Act::Row(n) => {
                let Some(i) = self.rows.get(n).copied() else { return };
                self.remember();
                if self.tab == 0 {
                    self.queue.at = i;
                    // A shuffled list goes on from here, with all the others still to come.
                    if self.queue.shuffled() {
                        self.queue.shuffle(true, seed());
                    }
                } else if let Some(l) = self.list().get(i).filter(|f| engine::is_list(f)).cloned() {
                    return engine::gather(&self.link, vec![l], false);
                } else {
                    let files: Vec<String> = self.rows.iter().filter_map(|i| self.list().get(*i).cloned()).filter(|f| !engine::is_list(f)).collect();
                    let one = self.list().get(i).cloned();
                    let at = files.iter().position(|f| Some(f) == one.as_ref()).unwrap_or(0);
                    self.queue.set(files, at, seed());
                }
                // Somebody has chosen: the ones before do not count any more.
                self.skip = Default::default();
                self.begin();
            }
            Act::Drop(n) => {
                let Some(i) = self.rows.get(n).copied() else { return };
                if self.tab == 3 {
                    if let Some(f) = self.lists.get(i).cloned() {
                        self.kept.shelf.toggle(&f);
                        self.save();
                        self.mine();
                    }
                    return;
                }
                let now = i == self.queue.at;
                if now {
                    self.remember();
                }
                self.queue.remove(i);
                self.list_rows();
                if now {
                    self.begin();
                }
            }
            Act::Mini => self.toggle_mini(),
            Act::OnTop => {
                self.on_top ^= true;
                self.raise();
            }
            Act::Edit(repeat) => self.start_edit(repeat),
            Act::EditEnd => {
                self.edit = None;
                self.chase = None;
                self.edits += 1;
                self.arrange();
            }
            Act::Here(end) => {
                let (at, length) = (self.engine.position(), self.engine.length());
                if let Some(e) = &mut self.edit {
                    // Behind the other end that one makes room.
                    if end == End::From {
                        if at + extra::GAP > e.range.to {
                            e.range.to = length;
                        }
                        e.range.set_from(at, length);
                    } else {
                        if at < e.range.from + extra::GAP {
                            e.range.from = 0.0;
                        }
                        e.range.set_to(at, length);
                    }
                }
                self.touch_up(&[Part::Deck]);
            }
            Act::Loop => {
                if let Some(e) = &mut self.edit {
                    e.repeat ^= true;
                    if e.repeat {
                        self.engine.seek(e.range.from);
                        self.engine.play(true);
                    }
                }
                self.touch_up(&[Part::Deck]);
            }
            Act::Export(what, limit, exact) => self.export(what, limit, exact),
            Act::Frame => {
                if let Some(f) = self.queue.now().filter(|_| self.film() && !self.loading).map(String::from) {
                    let link = self.link.clone();
                    cut::frame(f, self.engine.position(), self.turn, move |r| link.send(Msg::Frame(r)));
                }
            }
            Act::Turn => {
                self.turn = extra::rotate(self.turn / 90) * 90;
                self.settle();
                self.touch_up(&[Part::Deck]);
            }
            Act::Fill => {
                self.kept.fill ^= true;
                self.save();
                self.settle();
                self.touch_up(&[Part::Deck]);
                let still = !self.kept.fill && self.view().is_some_and(|v| v.cropped);
                self.tell(match self.kept.fill {
                    true => "Bild füllt das Fenster, Überstehendes wird abgeschnitten",
                    false if still => "Ganzes Bild. Schmale Ränder werden im Vollbild trotzdem gefüllt",
                    false => "Ganzes Bild",
                });
            }
            Act::CopyFile => {
                if let Some(f) = self.queue.now().map(String::from) {
                    clipboard::write(self.win, &clipboard::Clip::Files(vec![f]));
                    self.tell("Datei kopiert. Mit Strg+V fügst du sie ein");
                }
            }
            Act::Shift(n) => {
                self.shift = extra::later(self.shift, n as f64 * 0.25);
                self.tell(&format!("Untertitel {}", extra::shift_label(self.shift)));
            }
            Act::Sleep(m) => {
                self.sleep = match m {
                    0 => None,
                    -1 => Some(Sleep::File),
                    m => Some(Sleep::At(Instant::now() + Duration::from_secs(m as u64 * 60))),
                };
                match m {
                    0 => self.tell("Einschlaf-Timer aus"),
                    -1 => self.tell("Hält am Ende dieser Datei an"),
                    m => self.tell(&format!("Hält in {m} Minuten an")),
                }
                self.touch_up(&[Part::Deck]);
            }
            Act::Ask(t) => self.ask(Some(t)),
            Act::AskDone => self.answered(),
            Act::AskEnd => self.ask(None),
            Act::Favourite => {
                if let Some(f) = self.queue.now().map(String::from) {
                    let on = self.kept.shelf.toggle(&f);
                    self.save();
                    self.tell(if on { "Zu den Favoriten hinzugefügt" } else { "Kein Favorit mehr" });
                    if self.tab == 3 {
                        self.mine();
                    }
                }
            }
            Act::Recent(n) => {
                if let Some(f) = self.kept.shelf.recent.get(n).map(|r| r.path.clone()) {
                    // A drive that is not there keeps one waiting.
                    let link = self.link.clone();
                    util::thread("recent", move || match extra::whereabouts(&f) {
                        Whereabouts::There => engine::gather(&link, vec![f], false),
                        Whereabouts::Gone => link.send(Msg::Gone(f)),
                        Whereabouts::Unknown => link.send(Msg::Away),
                    });
                }
            }
            Act::ClearRecent => {
                self.kept.shelf.clear_recent();
                self.save();
                self.touch_up(&[Part::Stage]);
                self.tell("Verlauf gelöscht");
            }
            Act::NoteDo => match self.note.take().and_then(|n| n.button).map(|b| b.1) {
                Some(Do::Reveal(f)) => {
                    util::reveal(&f);
                    self.set_note(None);
                }
                Some(Do::Open(u)) => {
                    util::open(u);
                    self.set_note(None);
                }
                None => {}
            },
            Act::NoteEnd => match &self.work {
                Some(w) if self.note.as_ref().is_some_and(|n| n.progress.is_some()) => w.cancel(),
                _ => self.set_note(None),
            },
            Act::PickFolder => engine::choose(&self.link, Choose::Library(self.tab == 2)),
            Act::Defaults => install::defaults(),
            Act::Reveal => {
                if let Some(f) = self.queue.now() {
                    util::reveal(f);
                }
            }
            Act::Minimize => unsafe {
                let _ = ShowWindow(hwnd(self.win), SW_MINIMIZE);
            },
            Act::Maximize => unsafe {
                let w = hwnd(self.win);
                let _ = ShowWindow(w, if IsZoomed(w).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Act::Close => self.close(),
        }
    }
}
