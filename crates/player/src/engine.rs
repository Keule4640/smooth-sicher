//! Playing files. Windows does the decoding, so whatever its own player can play works here too.
use smooth_compose::Bitmap;
use smooth_core::player::{self, Cue};
use smooth_core::player_extra::{whereabouts, Whereabouts};
use smooth_platform::{image, util};
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Core::*;
use windows::Media::MediaPlaybackType;
use windows::Media::Playback::*;
use windows::Storage::FileProperties::{ThumbnailMode, ThumbnailType};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, RandomAccessStreamReference};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub enum Msg {
    Loaded(u64, Box<Loaded>),
    Refused(u64),
    /// These say which file they are about: the last one may still have something to say.
    Opened(u64),
    Ended(u64),
    Failed(u64),
    /// The picture has another size now.
    Sized,
    /// A small picture for a moment of the film.
    Peek(u64, i64, image::Pixels),
    Strip(u64, usize, image::Pixels),
    Work(crate::cut::Progress),
    Frame(std::result::Result<String, String>),
    /// Another folder for music, or for videos.
    Folder(bool, String),
    /// A file that was played some time ago, and is not there any more.
    Gone(String),
    /// It cannot be told whether that file is still there.
    Away,
    /// Whether the file is in the recycle bin now, and what there is where it was.
    Binned(String, bool, Whereabouts),
    Next,
    Previous,
    /// Files to play, and with which one to begin.
    Files(Vec<String>, usize),
    Add(Vec<String>),
    /// What is in the folder for music, or for videos, and which folder that is.
    Library(bool, Option<String>, Vec<String>),
}
/// How other threads talk to the window.
#[derive(Clone)]
pub struct Link {
    pub tx: Sender<Msg>,
    pub win: isize,
}
impl Link {
    pub fn send(&self, m: Msg) {
        if self.tx.send(m).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(util::hwnd(self.win)), WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub struct Loaded {
    item: MediaPlaybackItem,
    pub title: String,
    pub artist: String,
    pub cover: Option<image::Pixels>,
    pub cues: Vec<Cue>,
}

fn load(path: &str) -> Result<Loaded> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let item = MediaPlaybackItem::Create(&MediaSource::CreateFromStorageFile(&file)?)?;
    let video = player::is_video(path);
    let (mut title, mut artist) = (String::new(), String::new());
    if !video {
        if let Ok(m) = file.Properties().and_then(|p| p.GetMusicPropertiesAsync()).and_then(|a| a.join()) {
            title = m.Title().unwrap_or_default().to_string();
            artist = m.Artist().unwrap_or_default().to_string();
        }
    }
    if title.trim().is_empty() {
        title = player::stem(path).to_string();
    }
    let mode = if video { ThumbnailMode::VideosView } else { ThumbnailMode::MusicView };
    let thumb = file.GetThumbnailAsyncOverloadDefaultOptions(mode, 512).and_then(|a| a.join()).ok().filter(|t| t.Type().is_ok_and(|t| t == ThumbnailType::Image));
    // What Windows and the bar of Smooth say about it.
    if let Ok(d) = item.GetDisplayProperties() {
        let _ = (|| -> Result<()> {
            if video {
                d.SetType(MediaPlaybackType::Video)?;
                d.VideoProperties()?.SetTitle(&HSTRING::from(&title))?;
            } else {
                d.SetType(MediaPlaybackType::Music)?;
                d.MusicProperties()?.SetTitle(&HSTRING::from(&title))?;
                d.MusicProperties()?.SetArtist(&HSTRING::from(&artist))?;
            }
            if let Some(t) = &thumb {
                d.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(t)?)?;
            }
            item.ApplyDisplayProperties(&d)
        })();
    }
    let cover = thumb.filter(|_| !video).and_then(|t| {
        let n = t.Size().ok().filter(|n| (1..20_000_000).contains(n))?;
        let r = DataReader::CreateDataReader(&t.GetInputStreamAt(0).ok()?).ok()?;
        r.LoadAsync(n as u32).ok()?.join().ok()?;
        let mut b = vec![0u8; n as usize];
        r.ReadBytes(&mut b).ok()?;
        image::decode(&b, 640).ok()
    });
    let cues = if video { subtitles(path) } else { vec![] };
    Ok(Loaded { item, title, artist, cover, cues })
}
/// `Film.srt` or `Film.de.srt` next to `Film.mkv`.
fn subtitles(path: &str) -> Vec<Cue> {
    let name = player::stem(path).to_lowercase();
    let mut found: Vec<_> = std::fs::read_dir(player::folder(path))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("srt") || e.eq_ignore_ascii_case("vtt")))
        .filter(|p| p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().strip_prefix(&name).is_some_and(|r| r.is_empty() || r.starts_with('.'))))
        .collect();
    // German first, then the shortest name.
    found.sort_by_key(|p| {
        let s = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        (![".de", ".ger", ".deu", ".german"].iter().any(|e| s.ends_with(e)), s.len())
    });
    let small = |p: &std::path::PathBuf| p.metadata().is_ok_and(|m| m.len() < 8_000_000);
    found.iter().filter(|p| small(p)).filter_map(|p| std::fs::read(p).ok()).map(|b| player::subtitles(&player::decode(&b))).find(|c| !c.is_empty()).unwrap_or_default()
}

pub fn bitmap(p: image::Pixels) -> Rc<Bitmap> {
    Bitmap::new(p.w, p.h, p.bgra)
}

/// A soundtrack or subtitles inside the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub index: u32,
    pub name: String,
}

pub struct Engine {
    pub player: MediaPlayer,
    session: MediaPlaybackSession,
    item: Option<MediaPlaybackItem>,
    link: Link,
    /// Counts what was asked for, so that a slow file does not replace a later one.
    turn: u64,
    /// The one the player has.
    live: Arc<AtomicU64>,
    /// The sound runs through the equalizer.
    shaped: bool,
}
const SECOND: f64 = 1e7;

impl Engine {
    pub fn new(link: Link) -> Result<Engine> {
        let player = MediaPlayer::new()?;
        player.SetAutoPlay(false)?;
        let say = |f: fn() -> Msg| {
            let l = link.clone();
            move || l.send(f())
        };
        let live = Arc::new(AtomicU64::new(0));
        let tell = |f: fn(u64) -> Msg| {
            let (l, n) = (link.clone(), live.clone());
            move || l.send(f(n.load(SeqCst)))
        };
        let s = tell(Msg::Opened);
        player.MediaOpened(&TypedEventHandler::new(move |_, _| {
            s();
            Ok(())
        }))?;
        let s = tell(Msg::Ended);
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            s();
            Ok(())
        }))?;
        let s = tell(Msg::Failed);
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            s();
            Ok(())
        }))?;
        let s = say(|| Msg::Sized);
        player.PlaybackSession()?.NaturalVideoSizeChanged(&TypedEventHandler::new(move |_, _| {
            s();
            Ok(())
        }))?;
        // The keys on the keyboard and the buttons on Smooth's bar.
        let c = player.CommandManager()?;
        c.NextBehavior()?.SetEnablingRule(MediaCommandEnablingRule::Always)?;
        c.PreviousBehavior()?.SetEnablingRule(MediaCommandEnablingRule::Always)?;
        let s = say(|| Msg::Next);
        c.NextReceived(&TypedEventHandler::new(move |_, a: Ref<MediaPlaybackCommandManagerNextReceivedEventArgs>| {
            s();
            a.ok()?.SetHandled(true)
        }))?;
        let s = say(|| Msg::Previous);
        c.PreviousReceived(&TypedEventHandler::new(move |_, a: Ref<MediaPlaybackCommandManagerPreviousReceivedEventArgs>| {
            s();
            a.ok()?.SetHandled(true)
        }))?;
        Ok(Engine { session: player.PlaybackSession()?, player, item: None, link, turn: 0, live, shaped: false })
    }
    pub fn open(&mut self, path: &str) {
        self.turn += 1;
        let (turn, link, path) = (self.turn, self.link.clone(), path.to_string());
        util::thread("open", move || {
            link.send(match load(&path) {
                Ok(l) => Msg::Loaded(turn, Box::new(l)),
                Err(_) => Msg::Refused(turn),
            })
        });
    }
    /// Send the sound through the equalizer, or not. Counts from the next file on.
    pub fn shape(&mut self, on: bool) -> bool {
        if on != self.shaped {
            let done = if on {
                windows::Foundation::Collections::PropertySet::new().and_then(|p| self.player.AddAudioEffect(&HSTRING::from(crate::klang::CLASS), true, &p))
            } else {
                self.player.RemoveAllEffects()
            };
            if done.is_ok() {
                self.shaped = on;
            }
        }
        self.shaped == on
    }
    pub fn shaped(&self) -> bool {
        self.shaped
    }
    pub fn current(&self, turn: u64) -> bool {
        self.turn == turn
    }
    /// With `play` off it waits: somewhere else is to be gone to first.
    pub fn start(&mut self, l: &Loaded, play: bool) -> Result<()> {
        self.live.store(self.turn, SeqCst);
        self.player.SetSource(&l.item)?;
        self.item = Some(l.item.clone());
        if play {
            self.player.Play()
        } else {
            Ok(())
        }
    }
    pub fn stop(&mut self) {
        self.turn += 1;
        self.live.store(self.turn, SeqCst);
        self.item = None;
        let _ = self.player.SetSource(None);
    }
    pub fn playing(&self) -> bool {
        self.session.PlaybackState().is_ok_and(|s| matches!(s, MediaPlaybackState::Playing | MediaPlaybackState::Buffering | MediaPlaybackState::Opening))
    }
    pub fn play(&self, on: bool) {
        let _ = if on { self.player.Play() } else { self.player.Pause() };
    }
    pub fn position(&self) -> f64 {
        self.session.Position().map_or(0.0, |t| t.Duration as f64 / SECOND)
    }
    pub fn length(&self) -> f64 {
        self.session.NaturalDuration().map_or(0.0, |t| t.Duration as f64 / SECOND).max(0.0)
    }
    pub fn seek(&self, to: f64) {
        let end = self.length();
        let to = to.clamp(0.0, if end > 0.0 { end } else { f64::MAX / SECOND / 1e9 });
        let _ = self.session.SetPosition(TimeSpan { Duration: (to * SECOND) as i64 });
    }
    pub fn speed(&self, v: f64) {
        let _ = self.session.SetPlaybackRate(v);
        // Otherwise the next file begins at the usual speed again.
        let _ = self.player.PlaybackSession().and_then(|s| s.SetPlaybackRate(v));
    }
    pub fn volume(&self, v: f64, muted: bool) {
        let _ = self.player.SetVolume(v.clamp(0.0, 1.0));
        let _ = self.player.SetIsMuted(muted);
    }
    pub fn frame(&self, back: bool) {
        let _ = if back { self.player.StepBackwardOneFrame() } else { self.player.StepForwardOneFrame() };
    }
    /// The kind of picture in the file when Windows has nothing to show it with, such as `HEVC`.
    pub fn undecoded(&self) -> Option<String> {
        let t = self.item.as_ref()?.VideoTracks().ok()?;
        let v = t.GetAt(t.SelectedIndex().ok()?.max(0) as u32).ok()?;
        let s = v.SupportInfo().ok()?.DecoderStatus().ok()?;
        (s == MediaDecoderStatus::UnsupportedSubtype).then(|| v.GetEncodingProperties().and_then(|p| p.Subtype()).unwrap_or_default().to_string())
    }
    /// The size of the picture; `None` for sound.
    pub fn picture(&self) -> Option<(f32, f32)> {
        let (w, h) = (self.session.NaturalVideoWidth().ok()?, self.session.NaturalVideoHeight().ok()?);
        (w > 0 && h > 0).then_some((w as f32, h as f32))
    }

    fn name(label: Result<HSTRING>, language: Result<HSTRING>, n: u32) -> String {
        let (l, g) = (label.unwrap_or_default().to_string(), language.unwrap_or_default().to_string());
        let lang = match g.to_lowercase().split('-').next().unwrap_or("") {
            "de" | "ger" | "deu" => "Deutsch".to_string(),
            "en" | "eng" => "Englisch".to_string(),
            "fr" | "fre" | "fra" => "Französisch".to_string(),
            "es" | "spa" => "Spanisch".to_string(),
            "it" | "ita" => "Italienisch".to_string(),
            "ja" | "jpn" => "Japanisch".to_string(),
            "" | "und" => String::new(),
            _ => g,
        };
        match (l.is_empty(), lang.is_empty()) {
            (false, false) if l != lang => format!("{lang} – {l}"),
            (false, _) => l,
            (true, false) => lang,
            _ => format!("Spur {}", n + 1),
        }
    }
    pub fn sounds(&self) -> (Vec<Track>, u32) {
        let Some(t) = self.item.as_ref().and_then(|i| i.AudioTracks().ok()) else { return Default::default() };
        let v = (0..t.Size().unwrap_or(0)).filter_map(|i| t.GetAt(i).ok().map(|x| Track { index: i, name: Self::name(x.Label(), x.Language(), i) })).collect();
        (v, t.SelectedIndex().unwrap_or(0).max(0) as u32)
    }
    pub fn sound(&self, i: u32) {
        if let Some(t) = self.item.as_ref().and_then(|x| x.AudioTracks().ok()) {
            let _ = t.SetSelectedIndex(i as i32);
        }
    }
    pub fn texts(&self) -> Vec<Track> {
        let Some(t) = self.item.as_ref().and_then(|i| i.TimedMetadataTracks().ok()) else { return vec![] };
        let kind = |x: &TimedMetadataTrack| x.TimedMetadataKind().is_ok_and(|k| matches!(k, TimedMetadataKind::Caption | TimedMetadataKind::Subtitle));
        (0..t.Size().unwrap_or(0)).filter_map(|i| t.GetAt(i).ok().filter(kind).map(|x| Track { index: i, name: Self::name(x.Label(), x.Language(), i) })).collect()
    }
    /// Only these subtitles are read from the file.
    pub fn read_text(&self, which: Option<u32>) {
        let Some(t) = self.item.as_ref().and_then(|i| i.TimedMetadataTracks().ok()) else { return };
        for i in 0..t.Size().unwrap_or(0) {
            let _ = t.SetPresentationMode(i, if which == Some(i) { TimedMetadataTrackPresentationMode::ApplicationPresented } else { TimedMetadataTrackPresentationMode::Disabled });
        }
    }
    pub fn said(&self, which: u32) -> String {
        let all = || -> Result<Vec<String>> {
            let t = self.item.as_ref().ok_or(Error::empty())?.TimedMetadataTracks()?.GetAt(which)?;
            let mut out = vec![];
            for c in t.ActiveCues()? {
                if let Ok(c) = c.cast::<TimedTextCue>() {
                    for l in c.Lines()? {
                        out.push(player::plain(&l.Text()?.to_string()));
                    }
                }
            }
            Ok(out)
        };
        all().unwrap_or_default().join("\n")
    }
}

// Finding files.

const MOST: usize = 20_000;
/// `dates` is for who wants to know how old they are: with the folder Windows tells that anyway.
fn collect(dir: &Path, depth: u8, out: &mut Vec<String>, dates: &mut Option<Dates>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if out.len() >= MOST {
            return;
        }
        // Links are not followed, so nothing goes round in circles.
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => collect(&e.path(), depth - 1, out, dates),
            Ok(t) if t.is_file() => {
                let p = e.path().to_string_lossy().into_owned();
                if player::is_media(&p) {
                    if let (Some(d), Ok(t)) = (dates.as_mut(), e.metadata().and_then(|m| m.modified())) {
                        d.insert(p.clone(), t);
                    }
                    out.push(p);
                }
            }
            _ => {}
        }
    }
}
pub fn is_list(path: &str) -> bool {
    let p = path.to_lowercase();
    p.ends_with(".m3u8") || p.ends_with(".m3u")
}
fn read_list(path: &str) -> Vec<String> {
    let ok = std::fs::metadata(path).is_ok_and(|m| m.len() < 20_000_000);
    let text = if ok { std::fs::read(path).map(|b| player::decode(&b)).unwrap_or_default() } else { String::new() };
    let mut v = smooth_core::player_extra::m3u_read(&text, player::folder(path));
    // Even asking for a file on another computer tells that one who is asking, so a list from
    // somewhere may only name such places when it comes from there itself.
    let far = |p: &str| p.starts_with(r"\\") || p.starts_with("//");
    v.retain(|p| (!far(p) || far(path)) && Path::new(p).is_file());
    v
}
/// Where Windows keeps lists of music.
fn list_folder() -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(&FOLDERID_Playlists, KF_FLAG_CREATE, None) }.ok().map(|p| PathBuf::from(util::take(p)))
}
pub fn lists() -> Vec<String> {
    let mut v: Vec<String> =
        list_folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path().to_string_lossy().into_owned()).filter(|p| is_list(p)).take(500).collect();
    v.sort_by(|a, b| player::natural(a, b));
    v
}
/// `false` when there is one of this name already.
pub fn save_list(name: &str, files: &[String]) -> std::io::Result<bool> {
    let p = list_folder().ok_or(std::io::ErrorKind::NotFound)?.join(format!("{name}.m3u8"));
    create(&p, |f| f.write_all(smooth_core::player_extra::m3u_write(files).as_bytes()))
}
/// A new file, whole or not at all. `false` when there is one already; that one stays as it is.
fn create(p: &Path, write: impl FnOnce(&mut File) -> std::io::Result<()>) -> std::io::Result<bool> {
    let mut f = match File::create_new(p) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        f => f?,
    };
    let done = write(&mut f);
    drop(f);
    if done.is_err() {
        let _ = std::fs::remove_file(p);
    }
    done.map(|_| true)
}
/// Watches Windows at the recycle bin: what would be gone for good stays where it is.
#[implement(IFileOperationProgressSink)]
struct OnlyBin(Arc<AtomicBool>);
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for OnlyBin_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            Err(windows::Win32::Foundation::E_ABORT.into())
        } else {
            Ok(())
        }
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        // Only what lies in the bin now has a new place.
        self.0.store(how.is_ok() && !new.is_null(), SeqCst);
        Ok(())
    }
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
/// Into the recycle bin, never gone for good. The player has just let go of the file, so it may take a moment.
/// `true` when `Msg::Binned` will follow.
pub fn bin(link: &Link, path: String) -> bool {
    let link = link.clone();
    let started = std::thread::Builder::new().name("bin".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let gone = Arc::new(AtomicBool::new(false));
        let go = || -> Result<()> {
            let f: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            f.SetOperationFlags(FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING)?;
            // Should Windows have a question, it is not to be behind the player.
            f.SetOwnerWindow(util::hwnd(link.win))?;
            let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&path), None)?;
            let watch: IFileOperationProgressSink = OnlyBin(gone.clone()).into();
            f.DeleteItem(&i, &watch)?;
            f.PerformOperations()
        };
        // Asks for the right to delete it, without doing so.
        let free = || std::fs::OpenOptions::new().access_mode(0x10000).share_mode(7).open(&path).is_ok();
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if free() {
                let _ = go();
                break;
            }
        }
        CoUninitialize();
        let left = whereabouts(&path);
        link.send(Msg::Binned(path, gone.load(SeqCst), left));
    });
    started.is_ok()
}
/// One file brings its neighbours along, folders what is in them.
pub fn gather(link: &Link, paths: Vec<String>, add: bool) {
    let link = link.clone();
    util::thread("files", move || {
        let mut out = vec![];
        let mut first = None;
        // A list keeps its order.
        let mut lists = vec![];
        if let ([one], false) = (&paths[..], add) {
            if Path::new(one).is_file() && player::is_media(one) {
                collect(Path::new(player::folder(one)), 0, &mut out, &mut None);
                // A video goes on with videos, a song with songs.
                out.retain(|p| player::is_video(p) == player::is_video(one));
                first = Some(one.clone());
                if !out.iter().any(|p| p.eq_ignore_ascii_case(one)) {
                    out.push(one.clone());
                }
            }
        }
        if first.is_none() {
            for p in &paths {
                if is_list(p) {
                    lists.extend(read_list(p));
                } else if Path::new(p).is_dir() {
                    collect(Path::new(p), 8, &mut out, &mut None);
                } else if player::is_media(p) {
                    out.push(p.clone());
                }
            }
        }
        out.sort_by(|a, b| player::natural(a, b));
        out.extend(lists);
        let at = first.and_then(|f| out.iter().position(|p| p.eq_ignore_ascii_case(&f))).unwrap_or(0);
        link.send(if add { Msg::Add(out) } else { Msg::Files(out, at) });
    });
}
type Dates = std::collections::HashMap<String, std::time::SystemTime>;
/// `folder`: another one than Windows has for it.
pub fn library(link: &Link, videos: bool, folder: Option<String>) {
    let link = link.clone();
    util::thread("library", move || {
        let id = if videos { FOLDERID_Videos } else { FOLDERID_Music };
        let mut out = vec![];
        let mut dates = videos.then(Dates::new);
        if let Some(p) = folder.clone().or_else(|| unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) }.ok().map(util::take)) {
            collect(Path::new(&p), 8, &mut out, &mut dates);
        }
        out.retain(|p| player::is_video(p) == videos);
        if let Some(d) = dates {
            // The latest clip first.
            out.sort_by_key(|p| std::cmp::Reverse(d.get(p).copied()));
        } else {
            out.sort_by(|a, b| player::natural(player::stem(a), player::stem(b)));
        }
        link.send(Msg::Library(videos, folder, out));
    });
}
#[derive(Clone, Copy, PartialEq)]
pub enum Choose {
    Files,
    Folder,
    Add,
    /// The folder for music, or for videos.
    Library(bool),
}
/// The dialog of Windows, in a thread of its own: the film goes on behind it.
pub fn choose(link: &Link, what: Choose) {
    let folder = matches!(what, Choose::Folder | Choose::Library(_));
    let link = link.clone();
    let _ = std::thread::Builder::new().name("choose".into()).spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return;
        }
        let ask = || -> Result<Vec<String>> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut o = d.GetOptions()? | FOS_FORCEFILESYSTEM;
            if folder {
                o |= FOS_PICKFOLDERS;
            } else {
                o |= FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST;
                let all: Vec<String> = player::VIDEO.iter().chain(player::AUDIO).chain(&["m3u8", "m3u"]).map(|e| format!("*.{e}")).collect();
                let all = HSTRING::from(all.join(";"));
                d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Videos und Musik"), pszSpec: PCWSTR(all.as_ptr()) }])?;
            }
            d.SetOptions(o)?;
            d.Show(Some(util::hwnd(link.win)))?;
            let r = d.GetResults()?;
            (0..r.GetCount()?).map(|i| Ok(util::take(r.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?))).collect()
        };
        if let Ok(mut v) = ask() {
            match what {
                Choose::Library(videos) => {
                    if let Some(p) = v.pop() {
                        link.send(Msg::Folder(videos, p));
                    }
                }
                _ => gather(&link, v, what == Choose::Add),
            }
        }
        CoUninitialize();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_half_lists() {
        let p = std::env::temp_dir().join(format!("smooth-list-{}.m3u8", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let full = |f: &mut File| f.write_all(b"half").and(Err(std::io::ErrorKind::StorageFull.into()));
        let (failed, left) = (create(&p, full), p.exists());
        let (made, again) = (create(&p, |f| f.write_all(b"whole")), create(&p, full));
        let text = std::fs::read(&p);
        let _ = std::fs::remove_file(&p);
        assert!(failed.is_err() && !left);
        // One that is there already is neither written to nor deleted.
        assert_eq!((made.unwrap(), again.unwrap(), text.unwrap()), (true, false, b"whole".to_vec()));
    }
}
