//! The window: what it shows, and what happens when somebody touches it.
mod acts;
mod events;
mod g;
mod make;
mod page;
mod paint;
mod place;
mod play;
mod pointer;
mod window;

use crate::cut::{self, Job, Progress, What};
use crate::engine::{self, Choose, Engine, Link, Msg, Track};
use crate::klang;
use crate::peek::{self, Peek};
use crate::{install, NAME};
use page::{middle, put, style, Page};
use serde::{Deserialize, Serialize};
use smooth_compose::glass::{fade, ui_color};
use smooth_compose::{Align, Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Painter, Shape, TextStyle};
use smooth_core::color::{readable, rgb, Color, Palette};
use smooth_core::config::{Config, Theme};
use smooth_core::player::{self, Cue, Misses, Queue, Repeat};
use smooth_core::player_extra::{self as extra, End, Handing, Range, Shelf, Whereabouts};
use smooth_core::player_sound::{self as sound, Sound};
use smooth_core::{rect, store, Rect};
use smooth_platform::clipboard;
use smooth_platform::util::{self, hwnd, id};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use window::{framed, proc};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub const CLASS: PCWSTR = w!("SmoothPlayerWindow");
const PATHS: usize = 0x536d6f6f;

const TOP: f32 = 44.0;
const DECK: f32 = 104.0;
/// With the strip for cutting.
const EDIT_DECK: f32 = 168.0;
/// Pictures on that strip.
const STRIP: usize = 14;
const PEEK: (f32, f32) = (208.0, 142.0);
const SMALL_DECK: f32 = 62.0;
const SIDE: f32 = 330.0;
const ROW: f32 = 46.0;
const LINE: f32 = 34.0;
const EDGE: f32 = 12.0;
/// How long the controls stay after the mouse has come to rest.
const REST: Duration = Duration::from_millis(2600);

/// Explorer starts the program once for each chosen file; this long we wait for more.
const GATHER: Duration = Duration::from_millis(300);

#[derive(Clone, Debug)]
enum Ev {
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Double(i32, i32),
    Up,
    Menu(i32, i32),
    Lost,
    Wheel(i32, i32, i32),
    /// The key, and whether it is only being held down.
    Key(u16, bool),
    /// Windows is being shut down: no time for questions.
    Shutdown,
    Mini,
    Char(char),
    Size,
    /// Windows has put the window somewhere else while it fills the screen.
    Moved,
    Dpi(RECT),
    Tick,
    Posted,
    Open(Vec<String>),
    Look,
    Display,
    Focus,
    Blur,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Texts {
    Off,
    /// From a file next to the film.
    File,
    Track(u32),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Menu {
    Speed,
    Texts,
    More,
    Tools,
    /// How large the new file may be.
    Size,
    /// What to make of the chosen part.
    Save,
    Sleep,
}
/// What somebody is writing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Typing {
    Search,
    ListName,
    Moment,
    /// A question, without a field.
    Bin,
}
/// When it ends by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sleep {
    At(Instant),
    /// With the file that plays now.
    File,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    None,
    Play,
    Next,
    Previous,
    Skip(i32),
    Seek,
    Volume,
    Mute,
    Full,
    List,
    Shuffle,
    Repeat,
    Menu(Menu),
    Speed(u32),
    Texts(Texts),
    Sound(u32),
    OpenFile,
    OpenFolder,
    AddFiles,
    Tab(usize),
    Search,
    PickFolder,
    Row(usize),
    Drop(usize),
    Mini,
    OnTop,
    /// The panel with the equalizer.
    Klang,
    SoundOn,
    Ready(usize),
    /// 0 is the bass, then the bands.
    Band(usize),
    Edit(bool),
    EditEnd,
    Handle(End),
    Here(End),
    Loop,
    Export(What, Option<u32>, bool),
    Frame,
    Turn,
    Fill,
    CopyFile,
    Shift(i32),
    Sleep(i32),
    Ask(Typing),
    AskDone,
    AskEnd,
    Favourite,
    Recent(usize),
    ClearRecent,
    NoteDo,
    NoteEnd,
    Defaults,
    Reveal,
    Minimize,
    Maximize,
    Close,
}
#[derive(Clone, Debug)]
struct Spot {
    r: Rect,
    act: Act,
}

/// The parts that are painted separately, from the lowest to the highest.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Stage,
    Said,
    Top,
    Deck,
    Side,
    Sound,
    Peek,
    Note,
    Ask,
    Menu,
}
const PARTS: [Part; 10] = [Part::Stage, Part::Said, Part::Top, Part::Deck, Part::Side, Part::Sound, Part::Peek, Part::Note, Part::Ask, Part::Menu];

/// What is remembered from one time to the next.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    volume: f64,
    muted: bool,
    repeat: Repeat,
    shuffle: bool,
    texts: bool,
    /// The picture fills the window, even if much of it is cut off.
    fill: bool,
    window: Option<[i32; 4]>,
    sound: Sound,
    music: Option<String>,
    videos: Option<String>,
    /// What was played, and what is dear to the user.
    shelf: Shelf,
    /// How 1.0 kept where films were left.
    #[serde(skip_serializing)]
    seen: Vec<(String, f64)>,
}
impl Default for Kept {
    fn default() -> Self {
        Kept {
            volume: 0.8,
            muted: false,
            repeat: Repeat::Off,
            shuffle: false,
            texts: true,
            fill: false,
            window: None,
            music: None,
            videos: None,
            sound: Sound::default(),
            shelf: Shelf::default(),
            seen: vec![],
        }
    }
}
pub fn memory() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"SmoothPlayer\player.json")
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
    static FRAMELESS: Cell<bool> = const { Cell::new(false) };
    /// The window is about to go and takes no more files.
    static LEAVING: Cell<bool> = const { Cell::new(false) };
    static MINI: Cell<bool> = const { Cell::new(false) };
    /// We are putting the window somewhere ourselves; Windows need not suggest a size.
    static PLACING: Cell<bool> = const { Cell::new(false) };
}
fn push(e: Ev) {
    QUEUE.with_borrow_mut(|q| {
        if matches!((&e, q.back()), (Ev::Move(..), Some(Ev::Move(..))) | (Ev::Tick, Some(Ev::Tick)) | (Ev::Size, Some(Ev::Size))) {
            q.pop_back();
        }
        q.push_back(e);
    });
}
/// Deal with what has happened. While that goes on Windows may send more; it waits in the queue.
fn pump() {
    APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return };
        let Some(app) = a.as_mut() else { return };
        while let Some(e) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            app.event(e);
        }
        app.flush();
    });
}

struct Panel {
    glass: Glass,
    page: Layer,
}
impl Panel {
    fn new(gfx: &Rc<Gfx>, all: &ContainerVisual) -> Result<Panel> {
        let glass = Glass::new(gfx, (1.0, 1.0))?;
        glass.over()?;
        let page = gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        all.Children()?.InsertAtTop(&glass.root)?;
        Ok(Panel { glass, page })
    }
}

/// Choosing a part of the file: to keep it, or to hear it again and again.
struct Editing {
    range: Range,
    repeat: bool,
    pictures: Vec<Option<Rc<Bitmap>>>,
    _strip: Option<peek::Stop>,
}
#[derive(Clone, Debug)]
enum Do {
    Reveal(String),
    Open(&'static str),
}
/// A line that says what is going on.
struct Note {
    text: String,
    button: Option<(&'static str, Do)>,
    progress: Option<f32>,
    until: Option<Instant>,
}

struct App {
    win: isize,
    gfx: Rc<Gfx>,
    _target: windows::UI::Composition::Desktop::DesktopWindowTarget,
    base: Glass,
    black: SpriteVisual,
    film: SpriteVisual,
    stage: Layer,
    texts_page: Layer,
    top: Layer,
    deck: Panel,
    side: Panel,
    menu: Panel,
    peek_page: Panel,
    note_page: Panel,
    ask_page: Panel,
    sound_page: Panel,
    open_sound: bool,
    /// This file is tried without the equalizer, to see whether that was the trouble.
    bare: bool,
    /// The file was only opened again, and stood still before.
    hush: bool,
    /// The subtitles and the soundtrack it had before it was opened again.
    back: Option<(Texts, u32)>,
    /// Sound of this file has run through the equalizer, so that is not to blame.
    ran: bool,
    /// When was last written down how far a film is.
    kept_at: Instant,
    /// How much sound had run through the equalizer when, and whether none does.
    heard: (u32, Option<Instant>, bool),
    peek: Peek,
    peek_turn: u64,
    pictures: HashMap<i64, Rc<Bitmap>>,
    edit: Option<Editing>,
    work: Option<cut::Running>,
    /// Files on their way into the recycle bin.
    binning: usize,
    note: Option<Note>,
    /// What is remembered could not be written the last time, and what to say about it.
    unsaved: bool,
    unsaid: Option<String>,
    /// Quarter turns of the picture, in degrees.
    turn: u32,
    shift: f64,
    sleep: Option<Sleep>,
    lists: Vec<String>,
    /// Where a handle has been dragged to; the film follows a little later.
    chase: Option<f64>,
    /// Files other programs have sent; there may be more in a moment.
    waiting: (Vec<String>, Option<Instant>),
    /// After a file that cannot be played: when to go on, and how many there were in a row.
    skip: (Option<Instant>, Misses),
    peeked: bool,
    menu_scroll: f32,
    /// How far beside its line a handle was taken.
    grab: f32,
    surface: Cell<(f32, f32)>,
    /// Until when closing the window ends a file that is being written.
    closing: Option<Instant>,
    edits: u64,
    engine: Engine,
    link: Link,
    rx: Receiver<Msg>,
    pal: Palette,
    /// Text on a film is white whatever the theme.
    light: Palette,
    kept: Kept,
    queue: Queue,
    scale: f32,
    /// The window in units of the interface.
    w: f32,
    h: f32,

    title: String,
    artist: String,
    cover: Option<Rc<Bitmap>>,
    trouble: Option<&'static str>,
    cues: Vec<Cue>,
    tracks: Vec<Track>,
    sounds: (Vec<Track>, u32),
    texts: Texts,
    said: String,
    speed: u32,
    resume: Option<f64>,
    /// The next file is on its way; until then the engine still speaks of the last one.
    loading: bool,

    tab: usize,
    music: Option<Vec<String>>,
    videos: Option<Vec<String>>,
    typing: Option<Typing>,
    /// What is being written into the field in the middle.
    answer: String,
    filter: String,
    /// What the list shows: numbers in the list it comes from.
    rows: Vec<usize>,
    scroll: f32,

    open_side: bool,
    open_menu: Option<Menu>,
    full: Option<WINDOWPLACEMENT>,
    mini: Option<WINDOWPLACEMENT>,
    on_top: bool,
    /// It has the keyboard.
    active: bool,

    spots: [Vec<Spot>; 10],
    hover: Option<(Part, Act)>,
    mouse: (i32, i32),
    drag: Option<Act>,
    dragged: f64,
    /// A click on the film waits: it could become a double click.
    click: Option<Instant>,
    awake: Instant,
    shown: bool,
    dirty: [bool; 10],
    clock: (String, i32),
    was_playing: bool,
    keep_on: bool,
}

/// Sends the names to the window that is there already. Whether it took them; `None` without one.
/// What it has not taken in time does not reach it later either, so it can be sent again.
unsafe fn hand(text: &[u16]) -> Option<bool> {
    unsafe {
        let h = FindWindowW(CLASS, None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let c = COPYDATASTRUCT { dwData: PATHS, cbData: size_of_val(text) as u32, lpData: text.as_ptr() as _ };
        let mut taken = 0;
        let answered = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&c as *const _ as isize), SMTO_ABORTIFHUNG, 3000, Some(&mut taken));
        Some(answered.0 != 0 && taken == 1)
    }
}

pub fn run(args: Vec<String>) -> Result<()> {
    unsafe {
        let files: Vec<String> =
            args.iter().filter_map(|a| std::path::absolute(a).ok()).filter(|p| p.as_os_str().to_string_lossy().starts_with(r"\\") || p.exists()).map(|p| p.to_string_lossy().into_owned()).collect();
        // One window for everything: a second start hands its files to the first.
        let start = Instant::now();
        let text: Vec<u16> = files.join("\n").encode_utf16().collect();
        let _one = loop {
            let one = CreateMutexW(None, false, w!("SmoothPlayerOnlyOne"))?;
            if GetLastError() != ERROR_ALREADY_EXISTS {
                break one;
            }
            match extra::handing(hand(&text), start.elapsed()) {
                Handing::Done => return Ok(()),
                Handing::Alone => break one,
                Handing::Again => {}
            }
            // Let go of it, or the end of the first one would not be noticed.
            let _ = CloseHandle(one);
            std::thread::sleep(Duration::from_millis(75));
        };
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        let hi = GetModuleHandleW(None)?;
        // Inside of Smooth the first one is that of Smooth, and the second one ours.
        let icon = |n: usize| LoadImageW(Some(hi.into()), PCWSTR(n as _), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED).map(|h| HICON(h.0));
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: hi.into(),
            lpszClassName: CLASS,
            hIcon: icon(2).or_else(|_| icon(1)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        let app = App::new(files)?;
        let win = hwnd(app.win);
        APP.set(Some(app));
        let _ = ShowWindow(win, SW_SHOW);
        let _ = SetForegroundWindow(win);
        pump();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            pump();
        }
        APP.set(None);
        Ok(())
    }
}

impl App {
    fn new(files: Vec<String>) -> Result<App> {
        unsafe {
            let mut kept: Kept = store::load(&memory());
            // How long they are nobody wrote down; it is corrected as soon as one is played again.
            for (f, at) in std::mem::take(&mut kept.seen) {
                if !kept.shelf.recent.iter().any(|r| r.path.eq_ignore_ascii_case(&f)) {
                    kept.shelf.played(&f, at, (at * 2.0).max(600.0), 0);
                }
            }
            let hi = GetModuleHandleW(None)?;
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW;
            let win = CreateWindowExW(ex, CLASS, &HSTRING::from(NAME), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1000, 640, None, None, Some(hi.into()), None)?;
            // To its screen first: the size depends on how that one is scaled.
            PLACING.set(true);
            if let Some([x, y, kw, _]) = kept.window {
                // Only where there still is a screen.
                if !MonitorFromRect(&RECT { left: x, top: y, right: x + kw, bottom: y + 60 }, MONITOR_DEFAULTTONULL).is_invalid() {
                    SetWindowPos(win, None, x, y, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE)?;
                }
            }
            let scale = GetDpiForWindow(win).max(96) as f32 / 96.0;
            let (w, h) = kept.window.map_or(((1000.0 * scale) as i32, (640.0 * scale) as i32), |k| (k[2].max(300), k[3].max(200)));
            SetWindowPos(win, None, 0, 0, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE)?;
            PLACING.set(false);
            let yes = BOOL(1);
            for a in [DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_USE_IMMERSIVE_DARK_MODE] {
                let _ = DwmSetWindowAttribute(win, a, &yes as *const _ as _, 4);
            }
            framed(win, true);
            DragAcceptFiles(win, true);

            let gfx = Gfx::new()?;
            let c = &gfx.compositor;
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(win, false)?;
            let root = c.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let base = Glass::new(&gfx, (1.0, 1.0))?;
            root.Children()?.InsertAtTop(&base.root)?;
            let (black, film) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
            black.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK))?)?;
            let (stage, texts_page, top) = (gfx.layer()?, gfx.layer()?, gfx.layer()?);
            for v in [&black, &film, &stage.visual, &texts_page.visual, &top.visual] {
                root.Children()?.InsertAtTop(v)?;
            }
            for v in [&black, &film] {
                v.SetIsVisible(false)?;
            }
            let [deck, side, sound_page, peek_page, note_page, ask_page, menu] = [0; 7].map(|_| Panel::new(&gfx, &root));
            let (deck, side, menu) = (deck?, side?, menu?);
            let (sound_page, peek_page, note_page, ask_page) = (sound_page?, peek_page?, note_page?, ask_page?);

            let (tx, rx) = channel();
            let link = Link { tx, win: id(win) };
            let mut engine = Engine::new(link.clone())?;
            kept.sound = kept.sound.sane();
            // Only who uses it has it on the way of the sound.
            if kept.sound.on {
                klang::set(&kept.sound);
                engine.shape(klang::there());
            }
            let l = link.clone();
            let peek = Peek::new(move |turn, bucket, p| l.send(Msg::Peek(turn, bucket, p)));
            let surface = engine.player.GetSurface(c)?;
            let brush = c.CreateSurfaceBrushWithSurface(&surface.CompositionSurface()?)?;
            brush.SetStretch(CompositionStretch::Fill)?;
            film.SetBrush(&brush)?;
            engine.volume(kept.volume, kept.muted);

            let mut queue = Queue::default();
            queue.repeat = kept.repeat;
            queue.shuffle(kept.shuffle, 1);
            let light = Palette::new(true, rgb(0x8b7cf6), 0.6);
            let mut a = App {
                win: id(win),
                _target: target,
                base,
                black,
                film,
                stage,
                texts_page,
                top,
                deck,
                side,
                menu,
                peek_page,
                note_page,
                ask_page,
                sound_page,
                open_sound: false,
                bare: false,
                hush: false,
                back: None,
                ran: false,
                kept_at: Instant::now(),
                heard: (0, None, false),
                peek,
                peek_turn: 0,
                pictures: HashMap::new(),
                edit: None,
                work: None,
                binning: 0,
                note: None,
                unsaved: false,
                unsaid: None,
                turn: 0,
                shift: 0.0,
                sleep: None,
                lists: vec![],
                chase: None,
                waiting: Default::default(),
                skip: Default::default(),
                peeked: false,
                menu_scroll: 0.0,
                grab: 0.0,
                surface: Cell::new((0.0, 0.0)),
                closing: None,
                edits: 0,
                engine,
                link,
                rx,
                pal: light,
                light,
                kept,
                queue,
                scale,
                w: 0.0,
                h: 0.0,
                title: String::new(),
                artist: String::new(),
                cover: None,
                trouble: None,
                cues: vec![],
                tracks: vec![],
                sounds: Default::default(),
                texts: Texts::Off,
                said: String::new(),
                speed: 100,
                resume: None,
                loading: false,
                tab: 0,
                music: None,
                videos: None,
                typing: None,
                answer: String::new(),
                filter: String::new(),
                rows: vec![],
                scroll: 0.0,
                open_side: false,
                open_menu: None,
                full: None,
                mini: None,
                on_top: false,
                active: false,
                spots: Default::default(),
                hover: None,
                mouse: (-1, -1),
                drag: None,
                dragged: 0.0,
                click: None,
                awake: Instant::now() + REST,
                shown: true,
                dirty: [true; 10],
                clock: Default::default(),
                was_playing: false,
                keep_on: false,
                gfx,
            };
            a.look();
            a.arrange();
            SetTimer(Some(win), 1, 100, None);
            if !files.is_empty() {
                a.waiting = (files, Some(Instant::now() + GATHER));
            }
            Ok(a)
        }
    }
}
const BROKEN: &str = "Windows kann dieses Format nicht abspielen.";
/// The part of `r` that can be seen in `a`.
fn within(r: Rect, a: Rect) -> Rect {
    let (x, y) = (r.x.max(a.x), r.y.max(a.y));
    rect(x, y, (r.right().min(a.right()) - x).max(0.0), (r.bottom().min(a.bottom()) - y).max(0.0))
}
fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}
