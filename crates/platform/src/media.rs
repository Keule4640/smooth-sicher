//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::Post;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Debug)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    /// How many apps offer something to play.
    pub sources: usize,
}
impl Track {
    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.can_next, self.can_prev, self.can_seek, self.sources)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.can_next, o.can_prev, o.can_seek, o.sources)
            && (self.now() - o.now()).abs() < 1.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    /// Sessions came or went; look again.
    Sessions,
    /// A player has said something new.
    Changed,
    /// Title or cover changed.
    Song,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    /// Follow the next app that has something to play.
    Other,
    Preview(u64, Button),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Pause,
    Next,
}

/// Window previews need only the transport state, even for players that are not current.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

/// What a player allows, and whether it plays.
#[derive(Clone, Copy, Default)]
struct Playback {
    playing: bool,
    toggle: bool,
    play: bool,
    pause: bool,
    prev: bool,
    next: bool,
    seek: bool,
}
impl Playback {
    fn of(s: &Session) -> Result<Self> {
        let info = s.GetPlaybackInfo()?;
        let c = info.Controls()?;
        Ok(Self {
            playing: info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
            toggle: c.IsPlayPauseToggleEnabled()?,
            play: c.IsPlayEnabled()?,
            pause: c.IsPauseEnabled()?,
            prev: c.IsPreviousEnabled()?,
            next: c.IsNextEnabled()?,
            seek: c.IsPlaybackPositionEnabled()?,
        })
    }
}
/// Where it is, in the units of Windows.
#[derive(Clone, Copy, Default)]
struct Timeline {
    start: i64,
    end: i64,
    position: i64,
    /// When that was so.
    stamp: i64,
}
impl Timeline {
    fn of(s: &Session) -> Result<Self> {
        let t = s.GetTimelineProperties()?;
        Ok(Self { start: t.StartTime()?.Duration, end: t.EndTime()?.Duration, position: t.Position()?.Duration, stamp: t.LastUpdatedTime()?.UniversalTime })
    }
}

/// A player, and what it said last.
///
/// Windows keeps both of these for us and exchanges them on a thread of its own, without a lock: whoever asks at that moment
/// gets one that has just been freed, and the program ends. While it tells us about a change it exchanges nothing, so that is
/// when they are read, and everybody else looks at `said`.
struct Live {
    key: u64,
    app: String,
    session: Session,
    said: Arc<Mutex<(Option<Playback>, Option<Timeline>)>>,
    playback: i64,
    timeline: i64,
    song: Option<i64>,
}
impl Live {
    /// `song`: also say when the title changes.
    fn new(key: u64, session: Session, song: bool, tx: &Sender<Cmd>) -> Result<Self> {
        let said: Arc<Mutex<(Option<Playback>, Option<Timeline>)>> = Default::default();
        let app = session.SourceAppUserModelId()?.to_string();
        let hear = || {
            let (to, all) = (tx.clone(), said.clone());
            move |s: &Session| {
                let (p, t) = (Playback::of(s).ok(), Timeline::of(s).ok());
                let mut said = all.lock().unwrap_or_else(PoisonError::into_inner);
                *said = (p.or(said.0), t.or(said.1));
                let _ = to.send(Cmd::Changed);
            }
        };
        let (a, b) = (hear(), hear());
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |s: Ref<Session>, _| s.ok().map(&a)))?;
        // From here on dropping it takes back what has been asked for.
        let mut live = Self { key, app, session, said: said.clone(), playback, timeline: 0, song: None };
        live.timeline = live.session.TimelinePropertiesChanged(&TypedEventHandler::new(move |s: Ref<Session>, _| s.ok().map(&b)))?;
        if song {
            let to = tx.clone();
            live.song = Some(live.session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = to.send(Cmd::Song);
                Ok(())
            }))?);
        }
        // How it is now, once. Should it change meanwhile, what was said is newer.
        let (p, t) = (Playback::of(&live.session).ok(), Timeline::of(&live.session).ok());
        {
            let mut said = live.said.lock().unwrap_or_else(PoisonError::into_inner);
            said.0 = said.0.or(p);
            said.1 = said.1.or(t);
        }
        Ok(live)
    }
    fn said(&self) -> (Option<Playback>, Option<Timeline>) {
        *self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> Option<Player> {
        let p = self.said().0?;
        Some(Player { key: self.key, app: self.app.clone(), playing: p.playing, can_play_pause: p.toggle || if p.playing { p.pause } else { p.play }, can_prev: p.prev, can_next: p.next })
    }

    fn press(&self, button: Button) -> Result<()> {
        let s = &self.session;
        let c = self.said().0.unwrap_or_default();
        match button {
            Button::Previous if c.prev => {
                s.TrySkipPreviousAsync()?;
            }
            Button::Next if c.next => {
                s.TrySkipNextAsync()?;
            }
            Button::Pause if c.playing && c.pause => {
                s.TryPauseAsync()?;
            }
            Button::Play if !c.playing && c.play => {
                s.TryPlayAsync()?;
            }
            Button::Play | Button::Pause if c.playing == (button == Button::Pause) && c.toggle => {
                s.TryTogglePlayPauseAsync()?;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.timeline);
        if let Some(t) = self.song {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
    }
}

const TICKS: f64 = 1e7;

fn cover(r: &IRandomAccessStreamReference) -> Option<Pixels> {
    let s = r.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok()?;
    if n == 0 || n > 20_000_000 {
        return None;
    }
    let rd = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    rd.LoadAsync(n as u32).ok()?.join().ok()?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b).ok()?;
    image::decode(&b, 400).ok()
}

fn track(w: &Live, song: &(String, String, Option<Arc<Pixels>>), sources: usize) -> Option<Track> {
    let (c, t) = w.said();
    // Not every player says where it is.
    let (c, t) = (c?, t.unwrap_or_default());
    let end = t.end as f64 / TICKS - t.start as f64 / TICKS;
    // The position is as old as its timestamp says.
    let stamp = t.stamp as f64 / TICKS - 11_644_473_600.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if c.playing && stamp > 1e9 { (now - stamp).clamp(0.0, 6.0 * 3600.0) } else { 0.0 };
    Some(Track {
        app: w.app.clone(),
        title: song.0.clone(),
        artist: song.1.clone(),
        cover: song.2.clone(),
        playing: c.playing,
        position: (t.position as f64 / TICKS + age).max(0.0),
        duration: end.max(0.0),
        at: Instant::now(),
        can_next: c.next,
        can_prev: c.prev,
        can_seek: c.seek && end > 0.0,
        sources,
    })
}

/// Whose turn it is after the one at `at`: the next with another name.
fn other(names: &[String], at: usize) -> String {
    let now = &names[at];
    names[at..].iter().chain(&names[..at]).find(|n| *n != now).unwrap_or(now).clone()
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
        let Ok(m) = Manager::RequestAsync().and_then(|a| a.join()) else { return };
        let send = own.clone();
        let _ = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let send = own.clone();
        let _ = m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = send.send(Cmd::Sessions);
            Ok(())
        }));
        let mut watch: Option<Live> = None;
        let mut picked: Option<String> = None;
        let mut song = (String::new(), String::new(), None);
        let mut last: Option<Track> = None;
        let mut cmd = Cmd::Sessions;
        let mut transports: Vec<Live> = vec![];
        let mut players = Vec::new();
        let mut sequence = 0;
        loop {
            if cmd == Cmd::Sessions {
                // Windows mostly makes new objects for all of them, even if only one has changed. A stale preview click must never control a replacement session.
                let mut old = std::mem::take(&mut transports);
                transports = m
                    .GetSessions()
                    .map(|v| v.into_iter().collect::<Vec<_>>())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|s| match old.iter().position(|o| o.session == s) {
                        Some(n) => Some(old.swap_remove(n)),
                        None => {
                            sequence += 1;
                            Live::new(sequence, s, false, &own).ok()
                        }
                    })
                    .collect();
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = p.press(button);
                }
            }
            let next: Vec<_> = transports.iter().filter_map(Live::state).collect();
            if players != next {
                players = next;
                post_players(players.clone());
            }
            if cmd == Cmd::Other && transports.len() > 1 {
                let names: Vec<String> = transports.iter().map(|t| t.app.clone()).collect();
                let at = watch.as_ref().and_then(|w| names.iter().position(|n| *n == w.app)).unwrap_or(0);
                picked = Some(other(&names, at));
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Other) || watch.is_none() {
                let chosen = picked.as_ref().and_then(|p| transports.iter().find(|t| t.app == *p).map(|t| t.session.clone())).or_else(|| m.GetCurrentSession().ok());
                let same = matches!((&watch, &chosen), (Some(w), Some(c)) if w.session == *c);
                if !same {
                    watch = chosen.and_then(|c| Live::new(0, c, true, &own).ok());
                    cmd = Cmd::Song;
                }
            }
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match cmd {
                    Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
                    Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                    Cmd::Seek(t) => s.TryChangePlaybackPositionAsync((t * TICKS) as i64).map(|_| ()),
                    _ => Ok(()),
                };
                if cmd == Cmd::Song {
                    if let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|a| a.join()) {
                        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
                        let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
                        let new = p.Thumbnail().ok().and_then(|t| cover(&t));
                        // Keep the same picture object when nothing changed, so nothing is redrawn.
                        let keep = song.0 == title && song.1 == artist && song.2.as_deref() == new.as_ref();
                        if !keep {
                            song = (title, artist, new.map(Arc::new));
                        }
                    }
                }
            } else {
                song = Default::default();
            }
            let now = watch.as_ref().and_then(|w| track(w, &song, transports.len())).filter(|t| !t.title.is_empty());
            if now != last {
                last = now.clone();
                post(now);
            }
            cmd = match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            };
            // Players announce every change several times over.
            while cmd == Cmd::Changed {
                match rx.try_recv() {
                    Ok(c) => cmd = c,
                    Err(_) => break,
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_program_gets_its_turn() {
        let next = |all: &[&str], at| other(&all.iter().map(|n| n.to_string()).collect::<Vec<_>>(), at);
        // One program may have two.
        assert_eq!((next(&["a", "a", "b"], 0), next(&["a", "a", "b"], 2)), ("b".into(), "a".into()));
        assert_eq!((next(&["a", "b"], 0), next(&["a", "b"], 1)), ("b".into(), "a".into()));
        assert_eq!((next(&["a", "b", "c"], 1), next(&["a", "b", "c"], 2)), ("c".into(), "a".into()));
        assert_eq!(next(&["a", "a"], 0), "a");
    }
}
