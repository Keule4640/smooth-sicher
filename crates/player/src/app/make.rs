//! Cutting, saving and the questions asked on the way.
use super::*;

impl App {
    pub(super) fn find(&self, videos: bool) {
        engine::library(&self.link, videos, if videos { self.kept.videos.clone() } else { self.kept.music.clone() });
    }
    pub(super) fn set_note(&mut self, n: Option<Note>) {
        self.note = n;
        self.touch_up(&[Part::Note]);
        self.settle();
    }
    pub(super) fn tell(&mut self, s: &str) {
        self.set_note(Some(Note { text: s.into(), button: None, progress: None, until: Some(Instant::now() + Duration::from_secs(4)) }));
    }
    pub(super) fn saved(&mut self, f: String) {
        let name = f.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        self.set_note(Some(Note { text: format!("Gespeichert: {name}"), button: Some(("Im Ordner", Do::Reveal(f))), progress: None, until: Some(Instant::now() + Duration::from_secs(15)) }));
    }
    pub(super) fn worked(&mut self, p: Progress) {
        match p {
            Progress::At(v) => {
                // Something else that was said can be read first.
                let other = self.note.as_ref().is_some_and(|n| n.progress.is_none() && n.until.is_some_and(|t| Instant::now() < t));
                if self.work.is_some() && !other {
                    let text = format!("Wird gespeichert… {} %", (v.clamp(0.0, 1.0) * 100.0) as u32);
                    self.set_note(Some(Note { text, button: None, progress: Some(v), until: None }));
                }
            }
            Progress::Done(f) => {
                self.work = None;
                self.saved(f);
            }
            Progress::Failed(e) => {
                self.work = None;
                self.set_note(Some(Note { text: e, button: None, progress: None, until: Some(Instant::now() + Duration::from_secs(12)) }));
            }
            Progress::Cancelled => {
                self.work = None;
                self.tell("Abgebrochen");
            }
        }
        self.touch_up(&[Part::Deck]);
    }
    pub(super) fn export(&mut self, what: What, limit: Option<u32>, exact: bool) {
        let Some(source) = self.queue.now().map(String::from) else { return };
        if self.work.is_some() {
            return self.tell("Es wird schon gespeichert. Warte kurz");
        }
        let length = self.engine.length();
        let (from, to) = self.edit.as_ref().filter(|e| !e.range.whole(length)).map_or((0.0, 0.0), |e| (e.range.from, e.range.to));
        let job = Job { source, from, to, what, turn: self.turn, limit: limit.map(|m| m as u64 * 1_000_000), exact, mute: false };
        let link = self.link.clone();
        self.work = Some(cut::export(job, move |p| link.send(Msg::Work(p))));
        self.note = None;
        self.worked(Progress::At(0.0));
    }
    pub(super) fn start_edit(&mut self, repeat: bool) {
        let length = self.engine.length();
        let Some(f) = self.queue.now().map(String::from) else { return };
        if self.loading || self.trouble.is_some() || length <= 0.0 {
            return self.tell("Die Datei ist noch nicht bereit");
        }
        if length < 1.0 {
            return self.tell("Dafür ist die Datei zu kurz");
        }
        if self.mini.is_some() {
            self.toggle_mini();
        }
        if let Some(e) = &mut self.edit {
            e.repeat |= repeat;
        } else {
            self.edits += 1;
            let (turn, link) = (self.edits, self.link.clone());
            let strip = player::is_video(&f).then(|| peek::strip(f, length, STRIP, move |n, p| link.send(Msg::Strip(turn, n, p))));
            self.edit = Some(Editing { range: Range::new(length), repeat, pictures: vec![None; STRIP], _strip: strip });
        }
        self.arrange();
        self.show();
    }
    /// Open the question in the middle, or close it.
    pub(super) fn ask(&mut self, t: Option<Typing>) {
        self.typing = t;
        self.answer.clear();
        self.arrange();
        self.show();
    }
    pub(super) fn answered(&mut self) {
        let text = self.answer.trim().to_string();
        match self.typing {
            Some(Typing::Moment) => match extra::parse_time(&text) {
                Some(t) if self.engine.length() > 0.0 && t >= self.engine.length() => self.tell("So lang ist die Datei nicht"),
                Some(t) => {
                    self.ask(None);
                    self.engine.seek(t);
                }
                None => self.tell("Schreib die Zeit so: 12:30"),
            },
            Some(Typing::ListName) => match extra::safe_name(&text) {
                Some(n) => match engine::save_list(&n, &self.queue.files) {
                    Ok(true) => {
                        self.ask(None);
                        self.mine();
                        self.tell("Liste gespeichert. Du findest sie unter „Meins“");
                    }
                    Ok(false) => self.tell("Eine Liste mit dem Namen gibt es schon"),
                    Err(_) => self.tell("Die Liste lässt sich nicht speichern"),
                },
                None => self.tell("Dieser Name geht nicht"),
            },
            Some(Typing::Bin) => {
                self.ask(None);
                let Some(f) = self.queue.now().map(String::from) else { return };
                if self.work.is_some() {
                    return self.tell("Erst fertig speichern lassen");
                }
                self.queue.remove(self.queue.at);
                self.engine.stop();
                self.list_rows();
                self.begin();
                self.binning += engine::bin(&self.link, f) as usize;
            }
            _ => {}
        }
    }
}
