//! Small pictures out of a film: above the time bar, and behind the timeline for cutting.
//! Windows' own video editing makes them, so it needs nothing that is not there anyway.
use smooth_core::player_peek as plan;
use smooth_platform::image::{self, Pixels};
use smooth_platform::util;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TimeSpan;
use windows::Media::Editing::*;
use windows::Storage::StorageFile;
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{E_ABORT, E_FAIL};
use windows::Win32::System::Threading::*;

const SECOND: f64 = 1e7;
/// Longer than this no file is held open for nothing: it could not be renamed or deleted.
const IDLE: Duration = Duration::from_secs(20);
/// A network drive may be asleep.
const OPENING: Duration = Duration::from_secs(30);
const PICTURE: Duration = Duration::from_secs(10);
/// So many failures in a row, and there is no use in going on.
const TRIES: u32 = 3;

/// Nothing if nobody wants the result any more, or if it takes longer than `most`.
fn receive<T>(rx: &Receiver<T>, most: Duration, wanted: &dyn Fn() -> bool) -> Option<T> {
    let from = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(r) => return Some(r),
            Err(RecvTimeoutError::Timeout) if wanted() && from.elapsed() < most => {}
            Err(_) => return None,
        }
    }
}
/// Handed from the thread that Windows reports in to the one that asked.
struct Handed<T>(T);
// Both threads are in the multithreaded apartment, where an object may be used from any thread.
unsafe impl<T> Send for Handed<T> {}
/// Like `join`, but it can give up. A macro, because the type of these operations is in a crate that is not ours.
macro_rules! wait {
    ($op:expr, $most:expr, $wanted:expr) => {{
        let op = $op;
        let (tx, rx) = channel();
        op.when(move |r| {
            let _ = tx.send(Handed(r));
        })?;
        receive(&rx, $most, $wanted).map_or_else(
            || {
                let _ = op.Cancel();
                Err(E_ABORT.into())
            },
            |r| r.0,
        )
    }};
}

/// A film that pictures are taken from.
struct Film {
    all: MediaComposition,
    length: f64,
}
impl Film {
    fn open(path: &str, wanted: &dyn Fn() -> bool) -> Result<Film> {
        let file = wait!(StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?, OPENING, wanted)?;
        let clip = wait!(MediaClip::CreateFromFileAsync(&file)?, OPENING, wanted)?;
        let v = clip.GetVideoEncodingProperties()?;
        if v.Width()? == 0 || v.Height()? == 0 {
            return Err(E_FAIL.into());
        }
        let all = MediaComposition::new()?;
        all.Clips()?.Append(&clip)?;
        let length = all.Duration()?.Duration as f64 / SECOND;
        Ok(Film { all, length })
    }
    /// The longer side is at most `size`.
    fn picture(&self, at: f64, size: u32, wanted: &dyn Fn() -> bool) -> Result<Pixels> {
        // Past the end there is only an error, and what the player says may be a little longer.
        let at = if self.length > 0.0 { at.min((self.length - 0.1).max(self.length / 2.0)) } else { at };
        let at = TimeSpan { Duration: (at.max(0.0) * SECOND) as i64 };
        // A height of 0: it follows from the width.
        let s = wait!(self.all.GetThumbnailAsync(at, size as i32, 0, VideoFramePrecision::NearestKeyFrame)?, PICTURE, wanted)?;
        let n = s.Size()?;
        if !(1..20_000_000).contains(&n) {
            return Err(E_FAIL.into());
        }
        let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
        r.LoadAsync(n as u32)?.join()?;
        let mut b = vec![0u8; n as usize];
        r.ReadBytes(&mut b)?;
        let _ = s.Close();
        image::decode(&b, size)
    }
}
impl Drop for Film {
    fn drop(&mut self) {
        // The composition would otherwise keep the clip, and that the file, for as long as Windows likes.
        let _ = self.all.Clips().and_then(|c| c.Clear());
    }
}

/// Playing comes first.
fn modest() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[derive(Default)]
struct State {
    turn: u64,
    path: Option<String>,
    /// The number of the picture, and its moment.
    want: Option<(i64, f64)>,
    quit: bool,
}
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    news: Condvar,
}
impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn current(&self, turn: u64) -> bool {
        let s = self.lock();
        !s.quit && s.turn == turn
    }
}

/// The picture above the time bar. Nothing is opened before the first one is wanted.
pub struct Peek {
    shared: Arc<Shared>,
}
impl Peek {
    /// `tell` gets the number from `open`, that from `bucket`, and the picture. It runs in the worker.
    pub fn new(tell: impl Fn(u64, i64, Pixels) + Send + Sync + 'static) -> Peek {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        util::thread("peek", move || {
            modest();
            work(&s, &tell);
        });
        Peek { shared }
    }
    /// Another video, or none. What was wanted from the one before is forgotten.
    pub fn open(&self, path: Option<String>) -> u64 {
        let mut s = self.shared.lock();
        s.turn += 1;
        s.path = path;
        s.want = None;
        self.shared.news.notify_one();
        s.turn
    }
    /// Only the newest wish counts. `length` must be the one given to `bucket`, so that both mean the same picture.
    pub fn want(&self, length: f64, seconds: f64) {
        if !seconds.is_finite() {
            return;
        }
        let mut s = self.shared.lock();
        if s.path.is_some() {
            let b = plan::bucket(length, seconds);
            s.want = Some((b, plan::moment(length, b)));
            self.shared.news.notify_one();
        }
    }
    /// Which picture stands for this moment.
    pub fn bucket(length: f64, seconds: f64) -> i64 {
        plan::bucket(length, seconds)
    }
}
impl Drop for Peek {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.news.notify_one();
    }
}

fn work(shared: &Shared, tell: &dyn Fn(u64, i64, Pixels)) {
    let mut film: Option<Film> = None;
    // Which video this is about, and how often it failed in a row.
    let (mut turn, mut failed) = (0, 0);
    loop {
        let mut s = shared.lock();
        if s.quit {
            return;
        }
        if s.turn != turn {
            (turn, failed) = (s.turn, 0);
            if film.is_some() {
                // Letting go may take a moment; the window must not wait for the lock meanwhile.
                drop(s);
                film = None;
                continue;
            }
        }
        let Some((bucket, at)) = s.want.take().filter(|_| failed < TRIES) else {
            if film.is_none() {
                drop(shared.news.wait(s).unwrap_or_else(PoisonError::into_inner));
            } else {
                let (s, t) = shared.news.wait_timeout(s, IDLE).unwrap_or_else(PoisonError::into_inner);
                let idle = t.timed_out() && s.want.is_none();
                drop(s);
                if idle {
                    film = None;
                }
            }
            continue;
        };
        let path = s.path.clone().unwrap_or_default();
        drop(s);
        let wanted = || shared.current(turn);
        if film.is_none() {
            film = Film::open(&path, &wanted).ok();
        }
        let Some(f) = &film else {
            // No picture in it, or not readable: asking again with every move of the mouse would not help.
            failed = TRIES;
            continue;
        };
        match f.picture(at, 320, &wanted) {
            Ok(p) => {
                failed = 0;
                if wanted() {
                    tell(turn, bucket, p);
                    // Wished for again while it was being made.
                    let mut s = shared.lock();
                    if s.turn == turn && s.want.is_some_and(|w| w.0 == bucket) {
                        s.want = None;
                    }
                }
            }
            Err(_) => {
                failed += 1;
                // Whatever it hangs on, the next one begins afresh.
                film = None;
            }
        }
    }
}

/// Ends `strip`, also when it is dropped.
pub struct Stop(Arc<AtomicBool>);
impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}
impl Drop for Stop {
    fn drop(&mut self) {
        self.stop();
    }
}

/// `count` small pictures spread over the film, one after the other, for behind the timeline.
pub fn strip(path: String, length: f64, count: usize, tell: impl Fn(usize, Pixels) + Send + 'static) -> Stop {
    let off = Arc::new(AtomicBool::new(false));
    let stop = Stop(off.clone());
    if count == 0 {
        return stop;
    }
    util::thread("strip", move || {
        modest();
        let wanted = || !off.load(Ordering::Relaxed);
        let Ok(film) = Film::open(&path, &wanted) else { return };
        let length = if length.is_finite() && length > 0.0 { length } else { film.length };
        let mut failed = 0;
        for (i, at) in plan::spread(length, count).enumerate() {
            let from = Instant::now();
            match film.picture(at, 160, &wanted) {
                Ok(p) if wanted() => {
                    failed = 0;
                    tell(i, p);
                }
                Ok(_) => return,
                Err(_) => failed += 1,
            }
            if !wanted() || failed >= TRIES {
                return;
            }
            // Windows decodes in threads of its own, at its own priority: leave room for the film that plays.
            std::thread::sleep((from.elapsed() / 2).min(Duration::from_millis(200)));
        }
    });
    stop
}
