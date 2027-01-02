//! Saving a piece of a video or a song, turned, smaller or as sound only, and single pictures.
//! Windows does the work (`MediaTranscoder`). The source is only ever read; the new file has a name of
//! its own while it is written and gets the real one when it is complete.
#![allow(non_snake_case)]
use crate::recode;
use smooth_core::player;
use smooth_core::player_export::{self as sums, Plan};
use smooth_platform::{image, util};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{Size, TimeSpan};
use windows::Media::Core::MediaSource;
use windows::Media::Editing::{MediaClip, MediaComposition, VideoFramePrecision};
use windows::Media::Effects::VideoTransformEffectDefinition;
use windows::Media::MediaProperties::*;
use windows::Media::Transcoding::{MediaTranscoder, TranscodeFailureReason};
use windows::Storage::FileProperties::VideoOrientation;
use windows::Storage::StorageFile;
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::Shell::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Video,
    /// As `.m4a`.
    Audio,
    Mp3,
}
#[derive(Clone, Debug)]
pub struct Job {
    pub source: String,
    /// Seconds. A `to` of 0 or less means the end.
    pub from: f64,
    pub to: f64,
    pub what: What,
    /// 0, 90, 180 or 270, clockwise.
    pub turn: u32,
    /// The most bytes the file may have; only for videos.
    pub limit: Option<u64>,
    /// Cut at exactly these moments, even if everything has to be encoded again.
    pub exact: bool,
    pub mute: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// 0 to 1. Begins again when a second try is needed.
    At(f32),
    /// Where the new file is.
    Done(String),
    /// A sentence for the user.
    Failed(String),
    Cancelled,
}
/// Letting go of it does not stop the work.
pub struct Running {
    stop: Arc<AtomicBool>,
}
impl Running {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Why there is no file.
pub enum Stop {
    Cancelled,
    Say(String),
    Win(Error),
}
impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Win(e)
    }
}
pub type Made<T> = std::result::Result<T, Stop>;
fn say<T>(s: &str) -> Made<T> {
    Err(Stop::Say(s.into()))
}

/// Works on a thread of its own and tells from there; the last message is never `At`.
pub fn export(job: Job, tell: impl Fn(Progress) + Send + Sync + 'static) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    util::thread("export", move || {
        // The computer does not fall asleep over it. Ends with the thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        let end = match work(&job, &s, &tell) {
            Ok(p) => Progress::Done(p.to_string_lossy().into_owned()),
            Err(Stop::Cancelled) => Progress::Cancelled,
            Err(Stop::Say(m)) => Progress::Failed(m),
            Err(Stop::Win(e)) => Progress::Failed(why(&e)),
        };
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        tell(end);
    });
    Running { stop }
}

fn why(e: &Error) -> String {
    match e.code().0 as u32 {
        0x8007_0002 | 0x8007_0003 => "Die Datei ist nicht mehr da. Wurde sie verschoben oder gelöscht?".into(),
        0x8007_0005 => "Windows erlaubt den Zugriff nicht. Kopiere die Datei in einen eigenen Ordner und versuche es noch einmal.".into(),
        0x8007_0020 | 0x8007_0021 => "Die Datei wird gerade von einem anderen Programm benutzt. Schließe es und versuche es noch einmal.".into(),
        0x8007_0027 | 0x8007_0070 => "Auf dem Laufwerk ist nicht genug Platz. Mach etwas Platz frei und versuche es noch einmal.".into(),
        0x8007_000e => "Der Arbeitsspeicher reicht nicht. Schließe andere Programme und versuche es noch einmal.".into(),
        // MF_E_UNSUPPORTED_BYTESTREAM_TYPE, MF_E_INVALIDMEDIATYPE, MF_E_TOPO_CODEC_NOT_FOUND
        0xc00d_36c4 | 0xc00d_36b4 | 0xc00d_5212 => refused(TranscodeFailureReason::CodecNotFound),
        c => format!("Das Speichern hat nicht geklappt (Fehler {c:08X}). Versuche es noch einmal."),
    }
}
fn refused(r: TranscodeFailureReason) -> String {
    match r {
        TranscodeFailureReason::CodecNotFound => "Windows kann dieses Format nicht umwandeln. Vielleicht fehlt eine Erweiterung aus dem Microsoft Store, zum Beispiel für HEVC.",
        TranscodeFailureReason::InvalidProfile => "Mit diesen Einstellungen kann Windows die Datei nicht speichern. Versuche es mit einer anderen Größe.",
        _ => "Windows kann diese Datei nicht umwandeln.",
    }
    .into()
}

/// The transcoder cannot begin in the middle of these: with VP9 it gives up, with AV1 it says nothing at
/// all and shows what comes before. `recode` can. This is what there is to say should that fail too.
fn wrong_start(video: &str, starts: bool) -> Option<&'static str> {
    (starts && ["VP9", "AV1", "AV01"].iter().any(|k| video.starts_with(k))).then_some("Bei diesem Video kann Windows den Anfang nicht wegschneiden. Lass ihn stehen und kürze nur das Ende.")
}
/// Whether `why` has something better to say about an error: about the file, the drive or the memory.
fn telling(e: &Error) -> bool {
    matches!(e.code().0 as u32, 0x8007_0002 | 0x8007_0003 | 0x8007_0005 | 0x8007_000e | 0x8007_0020 | 0x8007_0021 | 0x8007_0027 | 0x8007_0070)
}

// Names and files.

fn known(id: &GUID) -> Option<PathBuf> {
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    Some(PathBuf::from(util::take(p))).filter(|p| !p.as_os_str().is_empty())
}
fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or("Datei".into())
}
/// Only trying it out tells: drives, rights and protected folders all have a say.
fn writable(dir: &Path) -> bool {
    static N: AtomicU64 = AtomicU64::new(0);
    let p = dir.join(format!("~smooth-{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let ok = std::fs::File::create_new(&p).is_ok();
    if ok {
        let _ = std::fs::remove_file(&p);
    }
    ok
}
fn free(dir: &Path, stem: &str, tag: &str, ext: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let p = dir.join(sums::named(stem, tag, n, ext));
        // Links that lead nowhere take up a name too.
        if n > 9999 || std::fs::symlink_metadata(&p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return p;
        }
        n += 1;
    }
}
/// A free name next to the source, or in the folder for videos when nothing can be written there.
pub fn target(source: &str, tag: &str, ext: &str) -> PathBuf {
    let source = std::path::absolute(source).unwrap_or_else(|_| source.into());
    let mut dir = source.parent().map(PathBuf::from).unwrap_or_default();
    if !writable(&dir) {
        if let Some(v) = known(&FOLDERID_Videos) {
            let _ = std::fs::create_dir_all(&v);
            dir = v;
        }
    }
    free(&dir, &stem(&source), tag, ext)
}

/// A file that is not complete. It goes away with this, unless it got its real name before.
struct Part(PathBuf);
impl Part {
    fn new(goal: &Path) -> Made<Part> {
        let (dir, name) = (goal.parent().unwrap_or(Path::new("")), stem(goal));
        let ext = goal.extension().unwrap_or_default().to_string_lossy();
        for n in 1..100 {
            let p = dir.join(format!("{name}.teil{n}.{ext}"));
            match std::fs::File::create_new(&p) {
                Ok(_) => return Ok(Part(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => break,
                Err(e) => return Err(Stop::Win(e.into())),
            }
        }
        say("In diesen Ordner darf Smooth Player nichts schreiben. Kopiere die Datei in einen anderen Ordner und versuche es noch einmal.")
    }
    /// Give it the real name. Nothing is replaced: whoever took the name meanwhile keeps it.
    fn finish(self, goal: &Path, tag: &str, source: &Path) -> Made<PathBuf> {
        let ext = goal.extension().unwrap_or_default().to_string_lossy();
        let mut to = goal.to_path_buf();
        let mut last = Error::from(E_FAIL);
        for _ in 0..40 {
            match unsafe { MoveFileExW(&HSTRING::from(self.0.as_os_str()), &HSTRING::from(to.as_os_str()), MOVE_FILE_FLAGS(0)) } {
                Ok(()) => return Ok(to),
                Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() || e.code() == ERROR_FILE_EXISTS.to_hresult() => {
                    to = free(goal.parent().unwrap_or(Path::new("")), &stem(source), tag, &ext);
                    last = e;
                }
                // Windows or a virus scanner still holds it for a moment.
                Err(e) if [ERROR_SHARING_VIOLATION, ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION].iter().any(|c| c.to_hresult() == e.code()) => {
                    last = e;
                    std::thread::sleep(Duration::from_millis(150));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(last.into())
    }
}
impl Drop for Part {
    fn drop(&mut self) {
        for _ in 0..25 {
            match std::fs::remove_file(&self.0) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(150)),
                _ => return,
            }
        }
    }
}

// Waiting for Windows.

/// `IAsyncActionProgressHandler<f64>`. The crate that names this type is not among ours, so it is spelled out here.
#[interface("44825c7c-0da9-5691-b2b4-914f231eeced")]
unsafe trait IPercent: IUnknown {
    fn Invoke(&self, sender: *mut c_void, percent: f64) -> HRESULT;
}
#[implement(IPercent)]
struct Percent(Arc<AtomicU64>);
impl IPercent_Impl for Percent_Impl {
    unsafe fn Invoke(&self, _: *mut c_void, percent: f64) -> HRESULT {
        self.0.store(percent.to_bits(), Ordering::Relaxed);
        S_OK
    }
}

/// Waits for something Windows does in the background, and calls it off when the user wants that.
fn wait<T>(stop: &AtomicBool, start: impl FnOnce(Sender<Result<T>>) -> Result<()>, cancel: impl Fn(), mut step: impl FnMut()) -> Made<T> {
    let (tx, rx) = channel();
    start(tx)?;
    let mut asked: Option<Instant> = None;
    loop {
        let r = rx.recv_timeout(Duration::from_millis(100));
        let off = stop.load(Ordering::Acquire);
        match (r, asked) {
            (Ok(_), _) if off => return Err(Stop::Cancelled),
            (Ok(r), _) => return Ok(r?),
            (Err(RecvTimeoutError::Disconnected), _) => return Err(if off { Stop::Cancelled } else { Error::from(E_ABORT).into() }),
            (_, None) if off => {
                cancel();
                asked = Some(Instant::now());
            }
            // An encoder that does not listen must not keep the user waiting.
            (_, Some(t)) if t.elapsed() > Duration::from_secs(10) => return Err(Stop::Cancelled),
            (_, Some(_)) => {}
            _ => step(),
        }
    }
}

// The source.

struct Source {
    path: PathBuf,
    file: StorageFile,
    /// How the file itself is encoded, as far as Windows can tell.
    profile: Option<MediaEncodingProfile>,
    /// The picture as it is shown: upright and with square points. 0 without one.
    w: u32,
    h: u32,
    /// How the file says it has to be held: differently at all, and on its side.
    marked: bool,
    lying: bool,
    fps: (u32, u32),
    /// Seconds, 0 when unknown.
    length: f64,
    video: String,
    audio: Option<String>,
    /// Bits per second of the picture, 0 when unknown.
    rate: u64,
    hertz: u32,
}
const SECOND: f64 = 1e7;
fn seconds(t: TimeSpan) -> f64 {
    (t.Duration as f64 / SECOND).max(0.0)
}
fn span(s: f64) -> TimeSpan {
    TimeSpan { Duration: (s * SECOND).round() as i64 }
}
fn ratio(r: Result<MediaRatio>) -> Option<(u32, u32)> {
    let r = r.ok()?;
    Some((r.Numerator().ok()?, r.Denominator().ok()?)).filter(|r| r.0 > 0 && r.1 > 0)
}
fn length(file: &StorageFile) -> f64 {
    let known = file.Properties().and_then(|p| p.GetVideoPropertiesAsync()).and_then(|a| a.join()).and_then(|v| v.Duration()).map_or(0.0, seconds);
    if known > 0.0 {
        return known;
    }
    // Explorer does not know every format. Opening it as for playing does.
    let ask = || -> Result<f64> {
        let s = MediaSource::CreateFromStorageFile(file)?;
        let r = s.OpenAsync().and_then(|a| a.join()).and_then(|_| s.Duration()).and_then(|d| d.Value()).map(seconds);
        let _ = s.Close();
        r
    };
    ask().unwrap_or(0.0)
}
fn look(path: &str) -> Made<Source> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let length = length(&file);
    // Missing parts come back as errors, and that is fine.
    let profile = MediaEncodingProfile::CreateFromFileAsync(&file).and_then(|a| a.join()).ok();
    let shown = file.Properties().and_then(|p| p.GetVideoPropertiesAsync()).and_then(|a| a.join()).ok();
    let picture = profile.as_ref().and_then(|p| p.Video().ok());
    let sound = profile.as_ref().and_then(|p| p.Audio().ok());

    let (mut w, mut h) = picture.as_ref().map_or((0, 0), |v| (v.Width().unwrap_or(0), v.Height().unwrap_or(0)));
    if w == 0 || h == 0 {
        (w, h) = shown.as_ref().map_or((0, 0), |v| (v.Width().unwrap_or(0), v.Height().unwrap_or(0)));
    }
    if let Some((a, b)) = picture.as_ref().and_then(|v| ratio(v.PixelAspectRatio())) {
        let k = a as f64 / b as f64;
        if (0.3..3.0).contains(&k) {
            w = (w as f64 * k).round() as u32;
        }
    }
    // Phones film lying down and write next to it how to hold the picture.
    let held = shown.and_then(|v| v.Orientation().ok()).unwrap_or(VideoOrientation::Normal);
    let lying = held == VideoOrientation::Rotate90 || held == VideoOrientation::Rotate270;
    if lying {
        (w, h) = (h, w);
    }
    if w == 0 || h == 0 {
        (w, h) = (0, 0);
    }
    let sane = |r: &(u32, u32)| (5.0..=240.0).contains(&(r.0 as f64 / r.1 as f64));
    let said = picture.as_ref().and_then(|v| ratio(v.FrameRate())).filter(sane);
    let told = std::fs::File::open(&path).ok().and_then(sums::matroska_rate).filter(sane);
    if let (Some(r), Some(v)) = (told, &picture) {
        // What is taken over takes its rate from here.
        let _ = v.FrameRate().and_then(|f| f.SetNumerator(r.0).and_then(|_| f.SetDenominator(r.1)));
    }
    let mut rate = picture.as_ref().and_then(|v| v.Bitrate().ok()).unwrap_or(0) as u64;
    if rate == 0 && length > 0.0 {
        let all = path.metadata().map_or(0, |m| m.len()) as f64 * 8.0 / length;
        rate = (all - 128_000.0).max(0.0) as u64;
    }
    let kind = |r: Result<HSTRING>| r.unwrap_or_default().to_string().to_uppercase();
    Ok(Source {
        w,
        h,
        marked: held != VideoOrientation::Normal,
        lying,
        fps: told.or(said).unwrap_or((30, 1)),
        length,
        video: picture.map_or(String::new(), |v| kind(v.Subtype())),
        // When Windows says nothing at all, there is probably sound.
        audio: if profile.is_some() { sound.as_ref().map(|a| kind(a.Subtype())) } else { Some(String::new()) },
        rate,
        hertz: sound.and_then(|a| a.SampleRate().ok()).unwrap_or(48_000),
        profile,
        file,
        path,
    })
}
impl Source {
    /// The encoders for sound take two rates only.
    fn hertz(&self) -> u32 {
        if self.hertz > 0 && self.hertz.is_multiple_of(11_025) {
            44_100
        } else {
            48_000
        }
    }
    fn modern(&self) -> bool {
        ["HEVC", "HVC1", "HEV1", "VP9", "VP90", "AV1", "AV01"].iter().any(|k| self.video.starts_with(k))
    }
}

// The work.

/// One way to do it.
#[derive(Clone, Copy)]
enum Way {
    /// Take the pictures over as they are.
    Copy,
    /// Encode again, by the graphics card or by the processor.
    Encode { plan: Plan, card: bool },
}

fn profile(src: &Source, job: &Job, way: Way) -> Result<MediaEncodingProfile> {
    let sound = |bits: u32| AudioEncodingProperties::CreateAac(src.hertz(), 2, bits);
    match (job.what, way) {
        (What::Mp3, _) => {
            let p = MediaEncodingProfile::CreateMp3(AudioEncodingQuality::High)?;
            p.SetAudio(&AudioEncodingProperties::CreateMp3(src.hertz(), 2, 192_000)?)?;
            Ok(p)
        }
        (What::Audio, _) => {
            let p = MediaEncodingProfile::CreateM4a(AudioEncodingQuality::High)?;
            p.SetAudio(&sound(192_000)?)?;
            Ok(p)
        }
        (What::Video, Way::Copy) => {
            let p = src.profile.clone().ok_or(Error::from(E_FAIL))?;
            p.SetContainer(&MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?.Container()?)?;
            Ok(p)
        }
        (What::Video, Way::Encode { plan, .. }) => {
            let p = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?;
            let v = VideoEncodingProperties::CreateH264()?;
            let (w, h) = sums::sizes(plan.w, plan.h, job.turn, src.lying).0;
            v.SetWidth(w)?;
            v.SetHeight(h)?;
            v.SetBitrate(plan.video)?;
            let r = v.FrameRate()?;
            r.SetNumerator(src.fps.0)?;
            r.SetDenominator(src.fps.1)?;
            let r = v.PixelAspectRatio()?;
            r.SetNumerator(1)?;
            r.SetDenominator(1)?;
            v.SetProfileId(H264ProfileIds::High()?)?;
            p.SetVideo(&v)?;
            if plan.audio > 0 {
                p.SetAudio(&sound(plan.audio)?)?;
            } else {
                p.SetAudio(None)?;
            }
            Ok(p)
        }
    }
}

/// Writes one file. `from` and `to` in seconds; `None` where nothing is cut off.
fn write(src: &Source, job: &Job, way: Way, cut: (Option<f64>, Option<f64>), out: &Path, stop: &AtomicBool, tell: &dyn Fn(Progress)) -> Made<()> {
    if let Some(m) = wrong_start(&src.video, job.what == What::Video && cut.0.is_some()) {
        let (Way::Encode { plan, card }, Some(from)) = (way, cut.0) else { return say(m) };
        let (w, h) = sums::sizes(plan.w, plan.h, job.turn, src.lying).1;
        let o = recode::Order { from, to: cut.1, w, h, turn: job.turn, fps: src.fps, video: plan.video, audio: plan.audio, hertz: src.hertz(), card };
        return recode::write(&src.path, out, &o, stop, tell);
    }
    let to = StorageFile::GetFileFromPathAsync(&HSTRING::from(out.as_os_str()))?.join()?;
    let t = MediaTranscoder::new()?;
    t.SetHardwareAccelerationEnabled(!matches!(way, Way::Encode { card: false, .. }))?;
    // Otherwise Windows may take over pictures that were meant to become smaller.
    t.SetAlwaysReencode(!matches!(way, Way::Copy))?;
    if let Some(s) = cut.0 {
        t.SetTrimStartTime(span(s))?;
    }
    // Both are moments of the source.
    if let Some(s) = cut.1 {
        t.SetTrimStopTime(span(s))?;
    }
    let p = profile(src, job, way)?;
    let plan = if let Way::Encode { plan, .. } = way { Some(plan) } else { None };
    let turn = match job.turn % 360 {
        90 => MediaRotation::Clockwise90Degrees,
        180 => MediaRotation::Clockwise180Degrees,
        270 => MediaRotation::Clockwise270Degrees,
        _ => MediaRotation::None,
    };
    // Without the effect a film that is upside down would stay so, or come out lying.
    if let Some(plan) = plan.filter(|_| job.what == What::Video && (turn != MediaRotation::None || src.marked)) {
        let e = VideoTransformEffectDefinition::new()?;
        e.SetRotation(turn)?;
        let (w, h) = sums::sizes(plan.w, plan.h, job.turn, src.lying).1;
        e.SetOutputSize(Size { Width: w as f32, Height: h as f32 })?;
        t.AddVideoEffectWithSettings(&e.ActivatableClassId()?, true, &e.Properties()?)?;
    }
    let ready = t.PrepareFileTranscodeAsync(&src.file, &to, &p)?;
    let ready = wait(
        stop,
        |tx| {
            ready.when(move |r| {
                let _ = tx.send(r);
            })
        },
        // Called off while it prepares, Windows often never says that it is done. That it is stopped
        // counts as soon as it has got ready, which takes a moment only.
        || {},
        || {},
    )?;
    if !ready.CanTranscode()? {
        return Err(Stop::Say(refused(ready.FailureReason().unwrap_or(TranscodeFailureReason::Unknown))));
    }
    let run = ready.TranscodeAsync()?;
    let at = Arc::new(AtomicU64::new(0));
    let hear: IPercent = Percent(at.clone()).into();
    // Without news about the progress it still works.
    let _ = unsafe { (Interface::vtable(&run).SetProgress)(run.as_raw(), hear.as_raw()) };
    let mut last = -1.0;
    let r = wait(
        stop,
        |tx| {
            run.when(move |r| {
                let _ = tx.send(r);
            })
        },
        || {
            let _ = run.Cancel();
        },
        || {
            let v = f64::from_bits(at.load(Ordering::Relaxed)) as f32 / 100.0;
            if v.is_finite() && (v - last).abs() >= 0.002 {
                last = v;
                tell(Progress::At(v.clamp(0.0, 1.0)));
            }
        },
    );
    // Lets go of both files. Refused while it still runs, which is no harm.
    let _ = run.Close();
    r
}

fn work(job: &Job, stop: &AtomicBool, tell: &dyn Fn(Progress)) -> Made<PathBuf> {
    tell(Progress::At(0.0));
    let src = look(&job.source)?;
    let video = job.what == What::Video;
    if video && src.w == 0 {
        return say("In dieser Datei ist kein Bild. Speichere sie als Musik.");
    }
    if !video && src.audio.is_none() {
        return say("In diesem Video ist kein Ton.");
    }

    let from = if job.from.is_finite() { job.from.max(0.0) } else { 0.0 };
    let mut to = if job.to.is_finite() && job.to > 0.0 { job.to } else { src.length };
    if src.length > 0.0 {
        to = to.min(src.length);
    }
    // An unknown end is only possible when nobody asked for one.
    let open = to <= 0.0;
    let want = if open { 0.0 } else { to - from };
    if !open && want < 0.1 {
        return say("Der Ausschnitt ist zu kurz. Setze Anfang und Ende weiter auseinander.");
    }
    let (starts, ends) = (from > 0.01, !open && (src.length <= 0.0 || to < src.length - 0.05));
    let mut cut = (starts.then_some(from), (!open && (starts || ends)).then_some(to));
    let trimmed = starts || ends;
    let special = wrong_start(&src.video, video && starts);
    let sound = src.audio.is_some() && !job.mute;
    let fps = src.fps.0 as f64 / src.fps.1 as f64;
    let (w, h) = sums::fit(src.w, src.h, u32::MAX);
    let usual = sums::usual(w, h, fps, src.rate, src.modern());
    let limit = job.limit.filter(|_| video);
    let plan = match limit {
        None => Plan { video: usual, audio: if sound { 160_000 } else { 0 }, w, h },
        Some(_) if open => return say("Bei dieser Datei lässt sich die Länge nicht feststellen. Speichere sie ohne feste Größe."),
        Some(most) => match sums::plan_with(want, most, src.w, src.h, fps, sound) {
            // More than the source has would only make the file bigger.
            Some(p) => Plan { video: p.video.min(usual), ..p },
            None => return say(TOO_LONG),
        },
    };

    let turned = !job.turn.is_multiple_of(360);
    let (tag, ext) = match job.what {
        What::Audio | What::Mp3 => (if trimmed { "geschnitten" } else { "Ton" }, if job.what == What::Mp3 { "mp3" } else { "m4a" }),
        What::Video if trimmed => ("geschnitten", "mp4"),
        What::Video if limit.is_some() => ("klein", "mp4"),
        What::Video if turned => ("gedreht", "mp4"),
        What::Video if job.mute => ("ohne Ton", "mp4"),
        What::Video => ("Kopie", "mp4"),
    };
    let goal = target(&job.source, tag, ext);

    let mut ways = vec![Way::Encode { plan, card: true }, Way::Encode { plan, card: false }];
    // Taking over works for what an MP4 may hold anyway.
    let fits = matches!(src.video.as_str(), "H264" | "HEVC") && src.audio.as_deref().is_none_or(|a| a == "AAC");
    if video && !job.exact && !turned && !job.mute && limit.is_none() && src.profile.is_some() && fits {
        ways.insert(0, Way::Copy);
    }
    let mut made = None;
    let mut last = Stop::Win(E_FAIL.into());
    for way in ways {
        let mut part = Part::new(&goal)?;
        // The whole file is as long as it is, whatever it says about itself.
        let long = if trimmed { want } else { 0.0 };
        let mut done = write(&src, job, way, cut, &part.0, stop, tell);
        let mut good = done.is_ok() && right_length(way, &part.0, long);
        // Microsoft describes the end in two ways: as a moment, and as counted from the end.
        // The new file tells which one is true here.
        let full = matches!(&done, Err(Stop::Win(e)) if e.code() == ERROR_DISK_FULL.to_hresult() || e.code() == ERROR_HANDLE_DISK_FULL.to_hresult());
        if let (false, false, Some(end)) = (good || full, matches!(done, Err(Stop::Cancelled)), cut.1.filter(|_| src.length > 0.0 && special.is_none())) {
            let other = (cut.0, Some(src.length - end).filter(|s| *s > 0.01));
            drop(part);
            part = Part::new(&goal)?;
            let second = write(&src, job, way, other, &part.0, stop, tell);
            good = second.is_ok() && right_length(way, &part.0, long);
            if good {
                cut = other;
            }
            if good || matches!(second, Err(Stop::Cancelled)) {
                done = second;
            }
        }
        match done {
            Ok(()) if good => {
                made = Some(part);
                break;
            }
            Ok(()) => last = Stop::Say("Windows hat keine brauchbare Datei geliefert. Versuche es noch einmal.".into()),
            Err(Stop::Cancelled) => return Err(Stop::Cancelled),
            // Another way would not find more room either.
            Err(Stop::Win(e)) if e.code() == ERROR_DISK_FULL.to_hresult() || e.code() == ERROR_HANDLE_DISK_FULL.to_hresult() => return Err(e.into()),
            Err(e) => last = e,
        }
    }
    let Some(mut part) = made else {
        return Err(match (last, special) {
            (Stop::Win(e), Some(s)) if !telling(&e) => Stop::Say(s.into()),
            (e, _) => e,
        });
    };

    if let Some(most) = limit {
        let size = weight(&part.0);
        if size > most {
            let Some(bits) = sums::again(plan.video, (plan.audio as f64 * want / 8.0) as u64, size, most) else { return say(TOO_LONG) };
            drop(part);
            part = Part::new(&goal)?;
            // The processor keeps to a bitrate better than most graphics cards.
            write(&src, job, Way::Encode { plan: Plan { video: bits, ..plan }, card: false }, cut, &part.0, stop, tell)?;
            let size = weight(&part.0);
            if size == 0 || size > most {
                return say("So klein bekommt Windows das Video nicht. Wähle ein kürzeres Stück oder erlaube eine größere Datei.");
            }
        }
    }
    if stop.load(Ordering::Acquire) {
        return Err(Stop::Cancelled);
    }
    part.finish(&goal, tag, &src.path)
}
const TOO_LONG: &str = "Für diese Größe ist das Video zu lang. Wähle ein kürzeres Stück oder erlaube eine größere Datei.";

fn weight(p: &Path) -> u64 {
    p.metadata().map_or(0, |m| m.len())
}
/// Did it work? Something taken over begins at a whole picture some seconds earlier, but it must not be far off.
fn right_length(way: Way, p: &Path, want: f64) -> bool {
    if weight(p) < 200 {
        return false;
    }
    if want <= 0.0 {
        return true;
    }
    let got = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_os_str())).and_then(|a| a.join()).map_or(0.0, |f| length(&f));
    match way {
        Way::Copy => got > want * 0.8 - 1.0 && got > 0.0 && got < want + 15.0,
        Way::Encode { .. } => got <= 0.0 || (got - want).abs() < 1.0 + want * 0.02,
    }
}

// Single pictures.

/// Saves the picture at this moment, as large as the video is.
pub fn frame(source: String, at: f64, turn: u32, tell: impl FnOnce(std::result::Result<String, String>) + Send + 'static) {
    util::thread("frame", move || {
        tell(match snap(&source, at, turn) {
            Ok(p) => Ok(p.to_string_lossy().into_owned()),
            Err(Stop::Say(m)) => Err(m),
            Err(Stop::Win(e)) => Err(why(&e)),
            Err(Stop::Cancelled) => Err("Abgebrochen.".into()),
        })
    });
}
fn snap(source: &str, at: f64, turn: u32) -> Made<PathBuf> {
    let path = std::path::absolute(source).unwrap_or_else(|_| source.into());
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let clip = MediaClip::CreateFromFileAsync(&file)?.join()?;
    let (w, h) = clip.GetVideoEncodingProperties().map_or((0, 0), |v| (v.Width().unwrap_or(0), v.Height().unwrap_or(0)));
    let film = MediaComposition::new()?;
    film.Clips()?.Append(&clip)?;
    // At the very end there is no picture any more.
    let end = (seconds(film.Duration()?) - 0.05).max(0.0);
    let at = if at.is_finite() { at.clamp(0.0, end) } else { 0.0 };
    let take = |w: i32, h: i32| -> Result<image::Pixels> {
        let s = film.GetThumbnailAsync(span(at), w, h, VideoFramePrecision::NearestFrame)?.join()?;
        let n = u32::try_from(s.Size()?).ok().filter(|n| (1..500_000_000).contains(n)).ok_or(Error::from(E_FAIL))?;
        let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
        let n = r.LoadAsync(n)?.join()?;
        let mut b = vec![0u8; n as usize];
        r.ReadBytes(&mut b)?;
        image::decode(&b, 0)
    };
    // 0 stands for the size of the video. Should Windows see that differently, it is told the height.
    let mut p = take(0, 0);
    if h > 0 && p.as_ref().map_or(true, |p| p.w.max(p.h) < w.max(h)) {
        let tall = p.as_ref().is_ok_and(|p| p.h > p.w) == (h > w);
        p = take(0, if tall { h } else { w } as i32).or(p);
    }
    let p = p?;
    let (w, h, bgra) = sums::turned(p.w, p.h, &p.bgra, turn);

    let Some(dir) = known(&FOLDERID_Pictures).map(|d| d.join(crate::NAME)) else { return say("Windows findet deinen Ordner für Bilder nicht.") };
    if std::fs::create_dir_all(&dir).is_err() || !writable(&dir) {
        return say("In deinen Ordner für Bilder darf Smooth Player nichts schreiben.");
    }
    let tag = player::clock(at).replace(':', "-");
    let goal = free(&dir, &stem(&path), &tag, "png");
    let part = Part::new(&goal)?;
    image::save_png(&part.0, &image::Pixels { w, h, bgra })?;
    part.finish(&goal, &tag, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_some_cannot_begin_later() {
        for v in ["VP90", "VP9", "AV01", "AV1"] {
            assert!(wrong_start(v, true).is_some() && wrong_start(v, false).is_none(), "{v}");
        }
        assert!(["H264", "HEVC", "VP80", ""].iter().all(|v| wrong_start(v, true).is_none()));
        assert!(telling(&ERROR_DISK_FULL.into()) && !telling(&Error::from(HRESULT(0xc00d_36b4_u32 as i32))) && !telling(&E_FAIL.into()));
    }
    /// Little films of 71 pictures, 30 a second: picture `n` has the brightness 16 + 3 n, whole ones are
    /// 0 and 40, and a tone begins after one and a half seconds.
    #[test]
    fn vp9_and_av1_begin_where_they_should() {
        let films: [(&str, &[u8]); 2] = [("vp9", include_bytes!("../test/vp9.webm")), ("av1", include_bytes!("../test/av1.webm"))];
        for (name, film) in films {
            let dir = std::env::temp_dir().join(format!("smooth-cut-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let source = dir.join("film.webm");
            std::fs::write(&source, film).unwrap();
            let files = || std::fs::read_dir(&dir).unwrap().count();
            // Not every Windows can play these.
            if recode::tests::watch(&source, 30).is_err() {
                eprintln!("{name}: no decoder");
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
            let job = |from, to| Job { source: source.to_string_lossy().into_owned(), from, to, what: What::Video, turn: 0, limit: None, exact: true, mute: false };
            // In the middle before and after a whole picture, on one, and up to the end.
            for (from, to, first, last) in [(0.45, 1.9, 13, 56), (1.1, 2.0, 33, 59), (40.0 / 30.0, 2.0, 40, 59), (1.42, 0.0, 42, 70)] {
                let at = std::cell::Cell::new(0.0);
                let tell = |p| {
                    if let Progress::At(v) = p {
                        at.set(v)
                    }
                };
                let Ok(new) = work(&job(from, to), &AtomicBool::new(false), &tell) else { panic!("{name} {from}: no file") };
                assert!(at.get() > 0.9 && files() == 2, "{name} {from}: {} {}", at.get(), files());
                let (pictures, tone) = recode::tests::watch(&new, 30).unwrap();
                assert_eq!(pictures.len(), last - first + 1, "{name} {from}");
                for (i, (at, bright)) in pictures.iter().enumerate() {
                    assert!((at - i as f64 / 30.0).abs() < 0.003 && (bright - (16 + 3 * (first + i)) as f64).abs() < 2.0, "{name} {from}: {i} {at} {bright}");
                }
                let hoped = 1.5 - first as f64 / 30.0;
                assert!((tone.unwrap() - hoped).abs() < 0.02, "{name} {from}: {tone:?} {hoped}");
                std::fs::remove_file(new).unwrap();
            }
            // Called off on the way, nothing is left behind.
            let stop = AtomicBool::new(false);
            let tell = |p| {
                if matches!(p, Progress::At(v) if v > 0.3) {
                    stop.store(true, Ordering::Release)
                }
            };
            assert!(matches!(work(&job(0.5, 2.0), &stop, &tell), Err(Stop::Cancelled)) && files() == 1, "{name}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
