//! The window: what it shows, and what happens when somebody touches it.
use crate::cut::{self, Job, Progress, What};
use crate::engine::{self, Choose, Engine, Link, Msg, Track};
use crate::klang;
use crate::peek::{self, Peek};
use crate::{install, NAME};
use serde::{Deserialize, Serialize};
use smooth_compose::glass::{fade, ui_color};
use smooth_compose::{Align, Backdrop, Bitmap, Gfx, Glass, GlassStyle, Layer, Painter, Shape, TextStyle};
use smooth_core::color::{readable, rgb, Color, Palette};
use smooth_core::config::{Config, Theme};
use smooth_core::player::{self, Cue, Queue, Repeat};
use smooth_core::player_extra::{self as extra, End, Range, Shelf};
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

mod g {
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const NEXT: char = '\u{F8AD}';
    pub const PREV: char = '\u{F8AC}';
    pub const BACK10: char = '\u{ED3C}';
    pub const FORTH30: char = '\u{ED3D}';
    pub const SHUFFLE: char = '\u{E8B1}';
    pub const REPEAT: char = '\u{E8EE}';
    pub const REPEAT_ONE: char = '\u{E8ED}';
    pub const VOLUME: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
    pub const MUTE: char = '\u{E74F}';
    pub const FULL: char = '\u{E740}';
    pub const NOT_FULL: char = '\u{E73F}';
    pub const LIST: char = '\u{E8FD}';
    pub const TEXTS: char = '\u{E7F0}';
    pub const MORE: char = '\u{E712}';
    pub const MINI: char = '\u{E8A7}';
    pub const SEARCH: char = '\u{E721}';
    pub const CHECK: char = '\u{E73E}';
    pub const CLOSE: char = '\u{E8BB}';
    pub const MIN: char = '\u{E921}';
    pub const MAX: char = '\u{E922}';
    pub const NOT_MAX: char = '\u{E923}';
    pub const REMOVE: char = '\u{E711}';
    pub const MUSIC: char = '\u{E8D6}';
    pub const VIDEO: char = '\u{E714}';
    pub const CUT: char = '\u{E8C6}';
    pub const STAR: char = '\u{E735}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const SOUND: char = '\u{E9E9}';
    pub const LOOP: char = '\u{E895}';
    pub const FILL: char = '\u{E799}';
}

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

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let (x, y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32);
        let mut out = LRESULT(0);
        match m {
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                push(Ev::Move(x, y));
            }
            WM_NCMOUSEMOVE => {
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                push(Ev::Move(p.x, p.y));
                out = DefWindowProcW(h, m, w, l);
            }
            // WM_MOUSELEAVE
            0x02A3 => push(Ev::Leave),
            WM_LBUTTONDOWN => push(Ev::Down(x, y)),
            WM_LBUTTONDBLCLK => push(Ev::Double(x, y)),
            WM_LBUTTONUP => push(Ev::Up),
            WM_RBUTTONUP => push(Ev::Menu(x, y)),
            WM_CAPTURECHANGED => push(Ev::Lost),
            WM_MOUSEWHEEL => {
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                push(Ev::Wheel((w.0 >> 16) as i16 as i32, p.x, p.y));
            }
            WM_KEYDOWN => push(Ev::Key(w.0 as u16, l.0 & 1 << 30 != 0)),
            WM_CHAR => {
                if let Some(c) = char::from_u32(w.0 as u32).filter(|c| !c.is_control()) {
                    push(Ev::Char(c));
                }
            }
            WM_SIZE => push(Ev::Size),
            WM_MOVE if FRAMELESS.get() && !PLACING.get() => push(Ev::Moved),
            // A double click on the small window makes it large again, not huge.
            WM_NCLBUTTONDBLCLK if MINI.get() => push(Ev::Mini),
            WM_DPICHANGED if PLACING.get() => {}
            WM_DPICHANGED => push(Ev::Dpi(*(l.0 as *const RECT))),
            WM_TIMER => push(Ev::Tick),
            WM_APP => push(Ev::Posted),
            WM_ACTIVATE => {
                push(if w.0 & 0xffff == WA_INACTIVE as usize { Ev::Blur } else { Ev::Focus });
                out = DefWindowProcW(h, m, w, l);
            }
            WM_SETTINGCHANGE => push(Ev::Look),
            WM_DISPLAYCHANGE => push(Ev::Display),
            WM_DROPFILES => {
                let d = HDROP(w.0 as *mut _);
                let n = DragQueryFileW(d, u32::MAX, None);
                let mut v = vec![];
                for i in 0..n {
                    let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                    DragQueryFileW(d, i, Some(&mut b));
                    v.push(util::text(&b));
                }
                DragFinish(d);
                push(Ev::Open(v));
            }
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == PATHS && c.cbData < 1 << 20 {
                    let raw: &[u8] = if c.lpData.is_null() || c.cbData == 0 { &[] } else { std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize) };
                    let b: Vec<u16> = raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
                    push(Ev::Open(String::from_utf16_lossy(&b).lines().map(String::from).collect()));
                    out = LRESULT(1);
                }
            }
            WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
                SetCursor(if HIDDEN.get() { None } else { LoadCursorW(None, IDC_ARROW).ok() });
                return LRESULT(1);
            }
            WM_ERASEBKGND => return LRESULT(1),
            // The whole window is ours, but Windows goes on treating it as one with a frame:
            // shadow, round corners, and arranging it at the edges of the screen.
            WM_NCCALCSIZE if w.0 != 0 => {
                if IsZoomed(h).as_bool() && !FRAMELESS.get() {
                    let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                    let dpi = GetDpiForWindow(h);
                    let f = |i| GetSystemMetricsForDpi(i, dpi);
                    let pad = f(SM_CXPADDEDBORDER);
                    let (x, y) = (f(SM_CXSIZEFRAME) + pad, f(SM_CYSIZEFRAME) + pad);
                    let r = &mut p.rgrc[0];
                    (r.left, r.top, r.right, r.bottom) = (r.left + x, r.top + y, r.right - x, r.bottom - y);
                }
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                let hit = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.touch(p.x, p.y))));
                return LRESULT(hit.unwrap_or(HTCLIENT) as isize);
            }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(h).max(96) as f32 / 96.0;
                let i = &mut *(l.0 as *mut MINMAXINFO);
                i.ptMinTrackSize = POINT { x: (380.0 * k) as i32, y: (214.0 * k) as i32 };
            }
            WM_CLOSE => push(Ev::Close),
            WM_QUERYENDSESSION => {
                push(Ev::Shutdown);
                out = LRESULT(1);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
        pump();
        out
    }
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
    note: Option<Note>,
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
    skip: (Option<Instant>, usize),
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

pub fn run(args: Vec<String>) -> Result<()> {
    unsafe {
        let files: Vec<String> =
            args.iter().filter_map(|a| std::path::absolute(a).ok()).filter(|p| p.as_os_str().to_string_lossy().starts_with(r"\\") || p.exists()).map(|p| p.to_string_lossy().into_owned()).collect();
        // One window for everything: a second start hands its files to the first.
        let _one = CreateMutexW(None, false, w!("SmoothPlayerOnlyOne"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            for _ in 0..40 {
                if let Ok(h) = FindWindowW(CLASS, None) {
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    let _ = AllowSetForegroundWindow(pid);
                    let text: Vec<u16> = files.join("\n").encode_utf16().collect();
                    let c = COPYDATASTRUCT { dwData: PATHS, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as _ };
                    let _ = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&c as *const _ as isize), SMTO_ABORTIFHUNG, 3000, None);
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(75));
            }
        }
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

/// What Windows adds around the window: round corners, a thin line and a shadow. Over a whole screen
/// all of that would be a margin.
unsafe fn framed(w: HWND, on: bool) {
    unsafe {
        let round = if on { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
        let _ = DwmSetWindowAttribute(w, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
        let line = if on { DWMWA_COLOR_DEFAULT } else { DWMWA_COLOR_NONE };
        let _ = DwmSetWindowAttribute(w, DWMWA_BORDER_COLOR, &line as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(w, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: on as i32 });
    }
}

fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
    TextStyle { size, weight, align, color, wrap: false }
}
fn put(p: &Painter, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
    p.text(s, r, style(size, weight, color, Align::Left));
}
fn middle(p: &Painter, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
    p.text(s, r, style(size, weight, color, Align::Center));
}

/// What a page is painted with: the painter, the places to click, and what the mouse is on.
struct Page<'p, 'a> {
    p: &'p mut Painter<'a>,
    spots: Vec<Spot>,
    hover: Option<Act>,
    pal: Palette,
}
impl Page<'_, '_> {
    fn on(&self, a: Act) -> bool {
        self.hover == Some(a)
    }
    fn spot(&mut self, r: Rect, act: Act) {
        self.spots.push(Spot { r, act });
    }
    fn button(&mut self, r: Rect, glyph: char, size: f32, act: Act, active: bool) {
        if self.on(act) {
            self.p.fill(r, r.h / 2.0, self.pal.track);
        }
        self.p.icon(glyph, r, size, if active { self.pal.accent } else { self.pal.text });
        self.spot(r, act);
    }
    fn word(&mut self, r: Rect, label: &str, act: Act, strong: bool) {
        let c = self.pal;
        let on = self.on(act);
        self.p.fill(
            r,
            12.0,
            if strong {
                c.accent
            } else if on {
                c.raised
            } else {
                c.track
            },
        );
        middle(self.p, label, r, 13.0, 600, if strong { c.on_accent } else { c.text });
        self.spot(r, act);
    }
    fn slider(&mut self, r: Rect, v: f32, act: Act, big: bool) {
        let on = self.on(act) || big;
        let h = if on { 6.0 } else { 4.0 };
        let v = v.clamp(0.0, 1.0);
        self.p.fill(rect(r.x, r.cy() - h / 2.0, r.w, h), h / 2.0, self.pal.track);
        self.p.fill(rect(r.x, r.cy() - h / 2.0, (r.w * v).max(h), h), h / 2.0, self.pal.accent);
        if on {
            self.p.circle(r.x + r.w * v, r.cy(), 7.0, Color::WHITE);
        }
        self.spot(r.inset(-6.0, 0.0), act);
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
                note: None,
                turn: 0,
                shift: 0.0,
                sleep: None,
                lists: vec![],
                chase: None,
                waiting: Default::default(),
                skip: (None, 0),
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

    // How it looks.

    /// Colours, glass and typeface as chosen in Smooth, or as in Windows where it is not used.
    fn look(&mut self) {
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
    fn film(&self) -> bool {
        self.queue.now().is_some_and(player::is_video) && self.trouble.is_none()
    }
    fn colors(&self) -> Palette {
        if self.film() {
            self.light
        } else {
            self.pal
        }
    }
    fn touch_up(&mut self, parts: &[Part]) {
        for p in parts {
            self.dirty[*p as usize] = true;
        }
    }

    fn deck_height(&self) -> f32 {
        match () {
            _ if self.mini.is_some() => SMALL_DECK,
            _ if self.edit.is_some() => EDIT_DECK,
            _ => DECK,
        }
    }
    fn note_at(&self) -> Rect {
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
    fn ask_at(&self) -> Rect {
        let w = 360.0f32.min(self.w - 2.0 * EDGE);
        rect((self.w - w) / 2.0, ((self.h - 150.0) / 2.0 - 20.0).max(TOP), w, 150.0)
    }
    /// Which moment the mouse is on, along the bar.
    fn pointed(&self) -> Option<(f32, f64)> {
        let length = self.engine.length();
        let on = self.hover.is_some_and(|h| h.1 == Act::Seek) || self.drag == Some(Act::Seek);
        if !on || length <= 0.0 || !self.film() || self.edit.is_some() || self.mini.is_some() {
            return None;
        }
        Some((self.mouse.0 as f32 / self.scale, self.along(Act::Seek)? * length))
    }
    fn sound_at(&self) -> Rect {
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
    fn peeking(&self) -> bool {
        self.shown && self.pointed().is_some_and(|p| self.pictures.contains_key(&Peek::bucket(self.engine.length(), p.1)))
    }
    fn deck_at(&self) -> Rect {
        let h = self.deck_height();
        let w = (self.w - EDGE * 2.0).min(888.0);
        rect((self.w - w) / 2.0, self.h - h - EDGE, w, h)
    }
    fn side_at(&self) -> Rect {
        let w = SIDE.min(self.w - EDGE * 2.0);
        rect(self.w - w - EDGE, TOP + 4.0, w, (self.h - TOP - self.deck_height() - EDGE * 2.0 - 4.0).max(60.0))
    }
    /// Entries of the open menu: a name, whether it is chosen, and what it does. `None` is a line.
    fn entries(&self) -> Vec<Option<(String, bool, Act)>> {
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
    fn menu_button(&self) -> Option<Act> {
        Some(Act::Menu(match self.open_menu? {
            Menu::Size | Menu::Sleep => Menu::Tools,
            m => m,
        }))
    }
    fn menu_at(&self) -> Rect {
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
    fn menu_length(&self) -> f32 {
        12.0 + self.entries().iter().map(|e| if e.is_some() { LINE } else { 9.0 }).sum::<f32>()
    }

    /// Everything to its place.
    fn arrange(&mut self) {
        unsafe {
            // Minimized there is nothing to arrange.
            if IsIconic(hwnd(self.win)).as_bool() {
                return;
            }
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd(self.win), &mut r);
            let (w, h) = ((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32);
            (self.w, self.h) = (w / self.scale, h / self.scale);
            let _ = self.place(w, h);
        }
        self.dirty = [true; 10];
    }
    fn settle(&self) {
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
    fn view(&self) -> Option<extra::View> {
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
    fn flush(&mut self) {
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

    fn draw_stage(&self, g: &mut Page) {
        let c = g.pal;
        let mut a = g.p.area();
        a.cut_top(TOP);
        a.cut_bottom(self.deck_height() + EDGE * 2.0);
        if self.open_side && self.mini.is_none() && a.w > SIDE + 320.0 {
            a.cut_right(SIDE + EDGE);
        }
        if let (true, Some(why)) = (self.queue.now().is_some(), self.trouble) {
            let r = a.center(a.w - 40.0, 110.0);
            middle(g.p, &self.title, rect(r.x, r.y, r.w, 28.0), 18.0, 600, c.text);
            middle(g.p, why, rect(r.x, r.y + 34.0, r.w, 22.0), 13.5, 400, c.dim);
            if why == BROKEN && self.queue.now().is_some_and(player::is_video) {
                middle(g.p, "Bei HEVC- oder AV1-Videos fehlt oft die passende Erweiterung aus dem Microsoft Store.", rect(r.x, r.y + 58.0, r.w, 20.0), 12.5, 400, c.faint);
            }
            return;
        }
        if self.queue.now().is_none() {
            let recent: Vec<_> = self.kept.shelf.recent.iter().enumerate().take(4).collect();
            let room = a.h > 250.0 + recent.len() as f32 * 48.0 && !recent.is_empty() && self.mini.is_none();
            let all = 190.0 + if room { 44.0 + recent.len() as f32 * 48.0 } else { 0.0 };
            let mut r = a.center(400.0f32.min(a.w - 24.0), all.min(a.h));
            if a.h > 170.0 {
                let t = r.cut_top(136.0);
                g.p.icon(g::PLAY, rect(t.x, t.y, t.w, 60.0), 44.0, c.accent);
                middle(g.p, "Zieh ein Video oder Musik hierher", rect(t.x, t.y + 74.0, t.w, 26.0), 17.0, 600, c.text);
                middle(g.p, "oder öffne etwas von deinem PC", rect(t.x, t.y + 100.0, t.w, 20.0), 13.0, 400, c.dim);
            }
            r.cut_top(8.0);
            let b = r.cut_top(38.0).center(292.0f32.min(r.w), 38.0).columns(2, 10.0);
            g.word(b[0], "Datei öffnen", Act::OpenFile, true);
            g.word(b[1], "Ordner öffnen", Act::OpenFolder, false);
            if room {
                r.cut_top(20.0);
                put(g.p, "Zuletzt gespielt", r.cut_top(24.0), 12.5, 600, c.dim);
                for (n, x) in recent {
                    let q = r.cut_top(48.0).inset(0.0, 2.0);
                    g.p.fill(q, 12.0, if g.on(Act::Recent(n)) { c.track } else { c.card });
                    let video = player::is_video(&x.path);
                    g.p.icon(if video { g::VIDEO } else { g::MUSIC }, rect(q.x + 8.0, q.y, 26.0, q.h), 15.0, c.dim);
                    let t = rect(q.x + 44.0, q.y, q.w - 56.0, q.h);
                    let share = extra::Shelf::share(x);
                    let bar = video && share > 0.0;
                    put(g.p, player::stem(&x.path), rect(t.x, t.y + if bar { 4.0 } else { 0.0 }, t.w, if bar { 24.0 } else { t.h }), 13.0, 400, c.text);
                    if bar {
                        g.p.fill(rect(t.x, t.bottom() - 13.0, t.w, 3.0), 1.5, c.track);
                        g.p.fill(rect(t.x, t.bottom() - 13.0, (t.w * share).max(3.0), 3.0), 1.5, c.accent);
                    }
                    g.spot(q, Act::Recent(n));
                }
            }
            return;
        }
        let low = self.mini.is_some() || a.h < 190.0;
        let side = if low { a.h } else { (a.h - 86.0).min(a.w - 48.0) }.clamp(40.0, 420.0);
        let picture = if low { rect(a.x + 16.0, a.cy() - side / 2.0, side, side) } else { rect(a.cx() - side / 2.0, a.y + ((a.h - side - 80.0) / 2.0).max(0.0), side, side) };
        match &self.cover {
            Some(b) => g.p.image(b, picture, 22.0f32.min(side / 6.0), 1.0),
            None => {
                g.p.fill_gradient(picture, 22.0f32.min(side / 6.0), &[(0.0, c.accent.alpha(0.55)), (1.0, c.accent.alpha(0.18))], false);
                g.p.icon(g::MUSIC, picture, side * 0.32, Color::WHITE.alpha(0.9));
            }
        }
        g.p.stroke(picture, 22.0f32.min(side / 6.0), 1.0, c.rim);
        if low {
            let x = picture.right() + 14.0;
            let r = rect(x, a.cy() - 22.0, a.right() - x - 14.0, 44.0);
            put(g.p, &self.title, rect(r.x, r.y, r.w, 22.0), 14.5, 600, c.text);
            put(g.p, &self.artist, rect(r.x, r.y + 22.0, r.w, 20.0), 12.5, 400, c.dim);
        } else {
            let y = picture.bottom() + 18.0;
            middle(g.p, &self.title, rect(a.x + 24.0, y, a.w - 48.0, 30.0), 21.0, 600, c.text);
            middle(g.p, &self.artist, rect(a.x + 24.0, y + 31.0, a.w - 48.0, 22.0), 14.0, 400, c.dim);
        }
    }

    fn draw_peek(&self, g: &mut Page) {
        let Some((_, t)) = self.pointed() else { return };
        let Some(b) = self.pictures.get(&Peek::bucket(self.engine.length(), t)) else { return };
        let a = g.p.area().inset(6.0, 6.0);
        let r = rect(a.x, a.y, a.w, a.h - 20.0);
        g.p.fill(r, 9.0, Color::BLACK);
        g.p.image_fit(b, r, 1.0);
        middle(g.p, &player::clock(t), rect(a.x, a.bottom() - 18.0, a.w, 18.0), 12.0, 600, g.pal.text);
    }
    fn draw_sound(&self, g: &mut Page) {
        let c = g.pal;
        let s = &self.kept.sound;
        let mut a = g.p.area().inset(16.0, 12.0);
        let mut t = a.cut_top(30.0);
        g.button(t.cut_right(30.0), g::REMOVE, 10.0, Act::Klang, false);
        t.cut_right(8.0);
        let r = t.cut_right(64.0).center(64.0, 28.0);
        g.word(r, if s.on { "An" } else { "Aus" }, Act::SoundOn, s.on);
        put(g.p, "Equalizer", t, 14.5, 600, c.text);
        a.cut_top(8.0);
        // In a low window the sliders are more important.
        if a.h > 190.0 {
            let row = a.cut_top(28.0);
            let n = ((row.w + 6.0) / 70.0).floor().clamp(1.0, sound::READY.len() as f32) as usize;
            for (i, r) in row.columns(n, 6.0).into_iter().enumerate() {
                g.word(r, sound::READY[i].0, Act::Ready(i), s.on && s.ready() == Some(i));
            }
            a.cut_top(8.0);
        }
        if a.h > 150.0 {
            let r = a.cut_bottom(18.0);
            let say = match () {
                _ if s.on && !klang::there() => "Die Datei smooth_player_klang.dll fehlt neben dem Player",
                _ if self.heard.2 => "Bei dieser Datei wirkt der Equalizer nicht",
                _ if !s.on => "Aus. Ein Regler oder eine Vorlage schaltet ihn ein",
                _ => "Doppelklick setzt einen Regler zurück",
            };
            middle(g.p, say, r, 12.0, 400, c.dim);
        }
        let names = ["Bass", "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
        // The bass stands a little apart.
        let first = a.cut_left(a.w / 9.0);
        a.cut_left(8.0);
        let all = std::iter::once(first).chain(a.columns(10, 0.0));
        for (n, (r, name)) in all.zip(names).enumerate() {
            let v = s.get(n);
            let mut q = r;
            let top = q.cut_top(18.0);
            let low = q.cut_bottom(18.0);
            let act = Act::Band(n);
            let on = g.on(act) || self.drag == Some(act);
            middle(g.p, &sound::label(v), top, 11.5, 600, if s.on && v != 0.0 { c.text } else { c.dim });
            middle(g.p, name, low, 11.5, if n == 0 { 600 } else { 400 }, if n == 0 { c.text } else { c.dim });
            let way = q.inset(0.0, 9.0);
            let part = if n == 0 { v / sound::MOST } else { (v / sound::MOST + 1.0) / 2.0 };
            let (y, zero) = (way.bottom() - way.h * part, if n == 0 { way.bottom() } else { way.cy() });
            let w = if n == 0 { 6.0 } else { 4.0 };
            g.p.fill(rect(way.cx() - w / 2.0, way.y, w, way.h), w / 2.0, c.track);
            let color = if s.on { c.accent } else { c.faint };
            g.p.fill(rect(way.cx() - w / 2.0, y.min(zero), w, (y - zero).abs().max(1.0)), w / 2.0, color);
            g.p.circle(way.cx(), y, if on { 8.0 } else { 6.5 }, if s.on { Color::WHITE } else { c.dim });
            g.spot(q, act);
        }
    }
    fn draw_note(&self, g: &mut Page) {
        let Some(n) = &self.note else { return };
        let c = g.pal;
        let mut a = g.p.area().inset(8.0, 0.0);
        let r = a.cut_right(34.0).center(30.0, 30.0);
        g.button(r, g::REMOVE, 10.0, Act::NoteEnd, false);
        if let Some((name, _)) = &n.button {
            let r = a.cut_right(112.0).center(106.0, 28.0);
            g.word(r, name, Act::NoteDo, true);
        }
        if let Some(v) = n.progress {
            let r = a.cut_right(124.0).center(112.0, 5.0);
            g.p.fill(r, 2.5, c.track);
            g.p.fill(rect(r.x, r.y, (r.w * v.clamp(0.0, 1.0)).max(5.0), r.h), 2.5, c.accent);
        }
        a.cut_left(8.0);
        let h = g.p.height(&n.text, 13.0, 600, a.w).min(a.h);
        g.p.text(&n.text, rect(a.x, a.cy() - h / 2.0, a.w, h + 2.0), TextStyle { size: 13.0, weight: 600, align: Align::Left, color: c.text, wrap: true });
    }
    fn asking(&self) -> bool {
        matches!(self.typing, Some(Typing::ListName | Typing::Moment | Typing::Bin))
    }
    fn draw_ask(&self, g: &mut Page) {
        let c = g.pal;
        let list = self.typing == Some(Typing::ListName);
        let mut a = g.p.area().inset(18.0, 14.0);
        if self.typing == Some(Typing::Bin) {
            let r = a.cut_top(26.0);
            put(g.p, "In den Papierkorb legen?", r, 14.5, 600, c.text);
            let r = a.cut_top(42.0);
            let name = self.queue.now().and_then(|f| f.rsplit(['\\', '/']).next()).unwrap_or("");
            put(g.p, name, r, 13.0, 400, c.dim);
            a.cut_top(10.0);
            let b = a.cut_top(32.0).columns(2, 10.0);
            g.word(b[0], "Abbrechen", Act::AskEnd, false);
            g.word(b[1], "In den Papierkorb", Act::AskDone, true);
            return;
        }
        let r = a.cut_top(26.0);
        put(g.p, if list { "Liste speichern als" } else { "Zu welcher Zeit?" }, r, 14.5, 600, c.text);
        a.cut_top(6.0);
        let f = a.cut_top(36.0);
        g.p.fill(f, 12.0, c.raised);
        let t = f.inset(12.0, 0.0);
        if self.answer.is_empty() {
            put(g.p, if list { "z. B. Autofahrt" } else { "z. B. 1:25:00 oder 12:30" }, t.offset(4.0, 0.0), 13.5, 400, c.faint);
        }
        put(g.p, &self.answer, t, 13.5, 400, c.text);
        let x = g.p.measure(&self.answer, 13.5, 400).min(t.w - 2.0);
        g.p.fill(rect(t.x + x + 1.0, t.cy() - 9.0, 1.5, 18.0), 0.7, c.accent);
        a.cut_top(10.0);
        let b = a.cut_top(32.0).columns(2, 10.0);
        g.word(b[0], "Abbrechen", Act::AskEnd, false);
        g.word(b[1], if list { "Speichern" } else { "Springen" }, Act::AskDone, true);
    }
    /// The strip with the pictures and the two handles, instead of the usual bar.
    fn draw_edit(&self, g: &mut Page, e: &Editing) {
        let c = g.pal;
        let length = self.engine.length().max(0.001);
        let mut a = g.p.area().inset(18.0, 0.0);
        a.cut_top(12.0);
        let strip = a.cut_top(58.0).inset(12.0, 0.0);
        g.p.fill(strip, 8.0, Color::BLACK.alpha(0.4));
        let cells = strip.columns(STRIP, 0.0);
        g.p.clip(strip);
        for (r, b) in cells.iter().zip(&e.pictures) {
            if let Some(b) = b {
                g.p.image(b, *r, 0.0, 0.9);
            }
        }
        let x = |t: f64| strip.x + strip.w * (t / length).clamp(0.0, 1.0) as f32;
        let (l, r) = (x(e.range.from), x(e.range.to));
        for q in [rect(strip.x, strip.y, l - strip.x, strip.h), rect(r, strip.y, strip.right() - r, strip.h)] {
            g.p.fill(q, 0.0, Color::BLACK.alpha(0.66));
        }
        g.p.unclip();
        g.spot(strip, Act::Seek);
        g.p.stroke(rect(l - 2.0, strip.y - 2.0, r - l + 4.0, strip.h + 4.0), 8.0, 2.5, c.accent);
        for (at, end) in [(l, End::From), (r, End::To)] {
            let w = 12.0;
            let h = rect(if end == End::From { at - w } else { at }, strip.y - 2.0, w, strip.h + 4.0);
            let on = g.on(Act::Handle(end)) || self.drag == Some(Act::Handle(end));
            g.p.fill(h, 6.0, if on { c.accent.mix(Color::WHITE, 0.25) } else { c.accent });
            g.p.fill(h.center(2.5, 18.0), 1.2, c.on_accent);
            // Easier to hit than it looks, but never over the other one.
            let wide = if end == End::From { rect(h.x - 8.0, h.y, w + 8.0, h.h) } else { rect(h.x, h.y, w + 8.0, h.h) };
            g.spot(wide, Act::Handle(end));
        }
        let now = x(self.at());
        g.p.fill(rect(now - 1.0, strip.y - 4.0, 2.0, strip.h + 8.0), 1.0, Color::WHITE);
        a.cut_top(8.0);
        let t = a.cut_top(20.0);
        put(g.p, &extra::precise(e.range.from), t.inset(12.0, 0.0), 12.0, 500, c.dim);
        g.p.text(&extra::precise(e.range.to), t.inset(12.0, 0.0), style(12.0, 500, c.dim, Align::Right));
        middle(g.p, &format!("Ausschnitt: {}", extra::precise(e.range.len())), t, 12.5, 600, c.text);
        a.cut_top(8.0);
        let mut b = a.cut_top(40.0);
        let play = if self.engine.playing() { g::PAUSE } else { g::PLAY };
        let r = b.cut_left(44.0).center(40.0, 40.0);
        g.p.fill(r, 20.0, c.accent);
        g.p.icon(play, r, 16.0, c.on_accent);
        g.spot(r, Act::Play);
        let r = b.cut_left(42.0).center(36.0, 36.0);
        g.button(r, g::LOOP, 15.0, Act::Loop, e.repeat);
        let wide = b.w > 460.0;
        if wide {
            b.cut_left(8.0);
            for (s, end) in [("Anfang hier", End::From), ("Ende hier", End::To)] {
                let r = b.cut_left(104.0).center(98.0, 32.0);
                g.word(r, s, Act::Here(end), false);
            }
        }
        let r = b.cut_right(112.0).center(108.0, 34.0);
        let busy = self.work.is_some();
        g.word(r, "Speichern…", Act::Menu(Menu::Save), !busy);
        b.cut_right(6.0);
        let r = b.cut_right(92.0).center(90.0, 34.0);
        g.word(r, "Fertig", Act::EditEnd, false);
    }

    fn draw_said(&self, g: &mut Page) {
        let a = g.p.area();
        let size = (self.h / 24.0).clamp(15.0, 44.0);
        let w = a.w * 0.86;
        let h = g.p.height(&self.said, size, 600, w).min(a.h);
        let up = if self.shown { self.h - self.deck_at().y + 14.0 } else { self.h * 0.05 };
        let r = rect((a.w - w) / 2.0, (a.h - up - h).max(0.0), w, h + 4.0);
        let t = |x: f32, y: f32, color| g.p.text(&self.said, r.offset(x, y), TextStyle { size, weight: 600, align: Align::Center, color, wrap: true });
        let d = (size / 16.0).max(1.0);
        for (x, y) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d), (d, d), (-d, d)] {
            t(x, y, Color::BLACK.alpha(0.75));
        }
        t(0.0, 0.0, Color::WHITE);
    }

    fn draw_top(&self, g: &mut Page) {
        let c = g.pal;
        let all = g.p.area();
        if self.film() {
            g.p.fill_gradient(all, 0.0, &[(0.0, Color::BLACK.alpha(0.62)), (1.0, Color::BLACK.alpha(0.0))], false);
        }
        let mut a = rect(0.0, 0.0, all.w, TOP);
        if self.full.is_none() {
            let zoomed = unsafe { IsZoomed(hwnd(self.win)).as_bool() };
            for (glyph, act) in [(g::CLOSE, Act::Close), (if zoomed { g::NOT_MAX } else { g::MAX }, Act::Maximize), (g::MIN, Act::Minimize)] {
                if self.mini.is_some() && act != Act::Close {
                    continue;
                }
                let r = a.cut_right(46.0);
                if g.on(act) {
                    g.p.fill(r.inset(5.0, 7.0), 9.0, if act == Act::Close { c.bad } else { c.track });
                }
                g.p.icon(glyph, r, 10.0, c.text);
                g.spot(r, act);
            }
        }
        a.cut_right(6.0);
        let r = a.cut_right(36.0).center(34.0, 30.0);
        g.button(r, if self.mini.is_some() { g::MAX } else { g::MINI }, 14.0, Act::Mini, false);
        a.cut_left(18.0);
        let film = self.film();
        put(g.p, if film { &self.title } else { NAME }, a, 13.0, 600, if film { c.text } else { c.dim });
    }

    fn at(&self) -> f64 {
        if self.drag == Some(Act::Seek) {
            self.dragged
        } else {
            self.engine.position()
        }
    }
    fn draw_deck(&self, g: &mut Page) {
        let c = g.pal;
        let all = g.p.area();
        let small = self.mini.is_some();
        let length = self.engine.length();
        let part = if length > 0.0 { (self.at() / length) as f32 } else { 0.0 };
        let play = if self.engine.playing() { g::PAUSE } else { g::PLAY };
        let bar = |g: &mut Page, r: Rect| {
            let long = length >= 3600.0;
            let w = if long { 58.0 } else { 44.0 };
            let mut r = r;
            let (l, e) = (r.cut_left(w), r.cut_right(w));
            put(g.p, &player::clock(self.at()), l, 12.0, 500, c.dim);
            g.p.text(&player::clock(length), e, style(12.0, 500, c.dim, Align::Right));
            let r = r.inset(8.0, 0.0);
            g.slider(r, part, Act::Seek, self.drag == Some(Act::Seek));
            // The time under the mouse.
            if g.on(Act::Seek) && length > 0.0 && self.drag.is_none() && !self.peeking() {
                let d = self.deck_at();
                let x = (self.mouse.0 as f32 / self.scale - d.x).clamp(r.x, r.right());
                let t = player::clock(((x - r.x) / r.w) as f64 * length);
                let w = g.p.measure(&t, 11.0, 600) + 12.0;
                let b = rect(x - w / 2.0, r.y - 7.0, w, 16.0);
                g.p.fill(b, 8.0, c.solid);
                middle(g.p, &t, b, 11.0, 600, c.text);
            }
        };
        if small {
            let mut a = all.inset(12.0, 0.0);
            let r = a.cut_left(40.0).center(38.0, 38.0);
            g.button(r, play, 17.0, Act::Play, false);
            let r = a.cut_left(34.0).center(32.0, 32.0);
            g.button(r, g::NEXT, 13.0, Act::Next, false);
            a.cut_left(8.0);
            bar(g, a);
            return;
        }
        if let Some(e) = &self.edit {
            return self.draw_edit(g, e);
        }
        let mut a = all.inset(18.0, 0.0);
        a.cut_top(8.0);
        let r = a.cut_top(30.0);
        bar(g, r);
        a.cut_bottom(10.0);
        // The middle first; the sides get what is left.
        let mid = a.center(236.0, 48.0);
        let mut m = mid;
        for (w, glyph, size, act) in
            [(44.0, g::PREV, 15.0, Act::Previous), (44.0, g::BACK10, 17.0, Act::Skip(-10)), (60.0, play, 20.0, Act::Play), (44.0, g::FORTH30, 17.0, Act::Skip(30)), (44.0, g::NEXT, 15.0, Act::Next)]
        {
            let r = m.cut_left(w);
            if act == Act::Play {
                let r = r.center(48.0, 48.0);
                g.p.fill(r, 24.0, if g.on(act) { c.accent.mix(Color::WHITE, 0.12) } else { c.accent });
                g.p.icon(glyph, r, size, c.on_accent);
                g.spot(r, act);
            } else {
                g.button(r.center(40.0, 40.0), glyph, size, act, false);
            }
        }
        let mut l = rect(a.x, a.y, mid.x - a.x - 6.0, a.h);
        let level = if self.kept.muted || self.kept.volume <= 0.0 { g::MUTE } else { g::VOLUME[(self.kept.volume * 3.99).min(3.0) as usize] };
        let one = |l: &mut Rect| l.cut_left(36.0).center(34.0, 34.0);
        if l.w >= 36.0 {
            let r = one(&mut l);
            g.button(r, level, 15.0, Act::Mute, false);
        }
        if l.w >= 72.0 {
            l.cut_left(8.0);
            let w = (l.w - if l.w > 160.0 { 80.0 } else { 0.0 }).min(96.0);
            let r = l.cut_left(w).center(w, 30.0);
            g.slider(r, if self.kept.muted { 0.0 } else { self.kept.volume as f32 }, Act::Volume, self.drag == Some(Act::Volume));
            l.cut_left(8.0);
        }
        if l.w >= 72.0 {
            let r = one(&mut l);
            g.button(r, g::SHUFFLE, 14.0, Act::Shuffle, self.queue.shuffled());
            let r = one(&mut l);
            g.button(r, if self.queue.repeat == Repeat::One { g::REPEAT_ONE } else { g::REPEAT }, 14.0, Act::Repeat, self.queue.repeat != Repeat::Off);
        }
        let mut r = rect(mid.right() + 6.0, a.y, a.right() - mid.right() - 6.0, a.h);
        // The most important ones at the edge, so that they stay in a narrow window.
        let texts = !self.tracks.is_empty() || !self.cues.is_empty() || self.sounds.0.len() > 1;
        let open = |m: Menu| self.open_menu == Some(m);
        for (glyph, act, on, wanted) in [
            (if self.full.is_some() { g::NOT_FULL } else { g::FULL }, Act::Full, false, true),
            (g::LIST, Act::List, self.open_side, true),
            (g::MORE, Act::Menu(Menu::More), open(Menu::More), true),
            (g::CUT, Act::Menu(Menu::Tools), open(Menu::Tools) || open(Menu::Size) || open(Menu::Sleep) || self.sleep.is_some(), self.queue.now().is_some() && self.trouble.is_none()),
            (g::TEXTS, Act::Menu(Menu::Texts), open(Menu::Texts) || self.texts != Texts::Off, texts),
            (g::FILL, Act::Fill, self.kept.fill, self.view().is_some_and(|v| v.choice)),
        ] {
            if wanted && r.w >= 36.0 {
                let b = r.cut_right(36.0).center(34.0, 34.0);
                g.button(b, glyph, 14.0, act, on);
            }
        }
        if r.w >= 48.0 {
            let b = r.cut_right(48.0).center(44.0, 28.0);
            let act = Act::Menu(Menu::Speed);
            if g.on(act) {
                g.p.fill(b, 14.0, c.track);
            }
            let s = format!("{}×", (self.speed as f32 / 100.0).to_string().replace('.', ","));
            middle(g.p, &s, b, 12.5, 600, if self.speed != 100 { c.accent } else { c.text });
            g.spot(b, act);
        }
        // Also in the menu, so it is the first to go when there is no room.
        if r.w >= 36.0 && self.mini.is_none() {
            let b = r.cut_right(36.0).center(34.0, 34.0);
            g.button(b, g::SOUND, 14.0, Act::Klang, self.open_sound || self.kept.sound.on);
        }
    }

    fn list(&self) -> &[String] {
        match self.tab {
            0 => &self.queue.files,
            1 => self.music.as_deref().unwrap_or(&[]),
            3 => &self.lists,
            _ => self.videos.as_deref().unwrap_or(&[]),
        }
    }
    fn list_rows(&mut self) {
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
    fn rows_height(&self) -> f32 {
        (self.side_at().h - 104.0).max(0.0)
    }
    fn most_scroll(&self) -> f32 {
        (self.rows.len() as f32 * ROW - self.rows_height()).max(0.0)
    }
    fn draw_side(&self, g: &mut Page) {
        let c = g.pal;
        let mut a = g.p.area().inset(10.0, 0.0);
        a.cut_top(10.0);
        let tabs = a.cut_top(36.0);
        g.p.fill(tabs, 12.0, c.well);
        for (i, (r, s)) in tabs.inset(3.0, 3.0).columns(4, 3.0).into_iter().zip(["Liste", "Musik", "Videos", "Meins"]).enumerate() {
            if self.tab == i {
                g.p.fill(r, 9.5, c.raised);
            }
            middle(g.p, s, r, 12.5, if self.tab == i { 600 } else { 400 }, if self.tab == i { c.text } else { c.dim });
            g.spot(r, Act::Tab(i));
        }
        a.cut_top(8.0);
        let mut f = a.cut_top(34.0);
        if matches!(self.tab, 1 | 2) {
            let b = f.cut_right(34.0).center(32.0, 32.0);
            f.cut_right(6.0);
            g.button(b, g::FOLDER, 14.0, Act::PickFolder, false);
        }
        g.p.fill(f, 12.0, if self.typing == Some(Typing::Search) { c.raised } else { c.well });
        g.p.icon(g::SEARCH, rect(f.x + 8.0, f.y, 20.0, f.h), 13.0, c.dim);
        let t = rect(f.x + 36.0, f.y, f.w - 46.0, f.h);
        if self.filter.is_empty() && self.typing != Some(Typing::Search) {
            put(g.p, "Suchen", t, 13.0, 400, c.faint);
        } else {
            put(g.p, &self.filter, t, 13.0, 400, c.text);
            if self.typing == Some(Typing::Search) {
                let x = (g.p.measure(&self.filter, 13.0, 400) + 1.0).min(t.w);
                g.p.fill(rect(t.x + x, t.cy() - 8.0, 1.5, 16.0), 0.7, c.accent);
            }
        }
        g.spot(f, Act::Search);
        a.cut_top(8.0);
        a.cut_bottom(8.0);
        let files = self.list();
        if self.rows.is_empty() {
            let loading = self.tab == 1 && self.music.is_none() || self.tab == 2 && self.videos.is_none();
            let s = match () {
                _ if loading => "Wird gesucht…",
                _ if !self.filter.is_empty() => "Nichts gefunden",
                _ if self.tab == 0 => "Die Liste ist leer",
                _ if self.tab == 3 => "Noch keine Favoriten oder Listen",
                _ if self.tab == 1 => "Keine Musik in diesem Ordner",
                _ => "Keine Videos in diesem Ordner",
            };
            middle(g.p, s, a, 13.0, 400, c.faint);
            return;
        }
        g.p.clip(a);
        let first = (self.scroll / ROW) as usize;
        for (n, i) in self.rows.iter().enumerate().skip(first).take((a.h / ROW) as usize + 2) {
            let Some(file) = files.get(*i) else { continue };
            let r = rect(a.x, a.y + n as f32 * ROW - self.scroll, a.w, ROW - 2.0);
            let now = self.queue.now() == Some(file.as_str());
            let (row, out) = (Act::Row(n), Act::Drop(n));
            if now || g.on(row) || g.on(out) {
                g.p.fill(r, 12.0, if now { c.accent.alpha(0.24) } else { c.card });
            }
            let video = player::is_video(file);
            let kind = match () {
                _ if engine::is_list(file) => g::LIST,
                _ if self.tab == 3 => g::STAR,
                _ if video => g::VIDEO,
                _ => g::MUSIC,
            };
            g.p.icon(kind, rect(r.x + 6.0, r.y, 26.0, r.h), 14.0, if now { c.accent } else { c.dim });
            let place = player::folder(file).rsplit(['\\', '/']).next().unwrap_or("");
            let w = r.w - 44.0 - 34.0;
            put(g.p, player::stem(file), rect(r.x + 40.0, r.y + 5.0, w, 18.0), 13.0, if now { 600 } else { 400 }, c.text);
            put(g.p, place, rect(r.x + 40.0, r.y + 23.0, w, 16.0), 11.5, 400, c.faint);
            // Only what can be seen can be clicked.
            g.spot(within(r, a), row);
            if (self.tab == 0 || self.tab == 3 && !engine::is_list(file)) && (g.on(row) || g.on(out)) {
                let b = rect(r.right() - 34.0, r.y, 30.0, r.h).center(28.0, 28.0);
                g.button(b, g::REMOVE, 10.0, out, false);
                if let Some(s) = g.spots.last_mut() {
                    s.r = within(b, a);
                }
            }
        }
        g.p.unclip();
        let most = self.most_scroll();
        if most > 0.0 {
            let h = (a.h * a.h / (a.h + most)).max(28.0);
            g.p.fill(rect(a.right() + 4.0, a.y + (a.h - h) * self.scroll / most, 3.0, h), 1.5, c.track);
        }
    }

    fn draw_menu(&self, g: &mut Page) {
        let c = g.pal;
        let seen = g.p.area().inset(6.0, 6.0);
        let mut a = rect(seen.x, seen.y - self.menu_scroll, seen.w, self.menu_length());
        g.p.clip(seen);
        for e in self.entries() {
            let Some((name, on, act)) = e else {
                let r = a.cut_top(9.0);
                g.p.fill(rect(r.x + 8.0, r.cy(), r.w - 16.0, 1.0), 0.0, c.line);
                continue;
            };
            let r = a.cut_top(LINE);
            if g.on(act) {
                g.p.fill(r, 10.0, c.track);
            }
            if on {
                g.p.icon(g::CHECK, rect(r.x + 6.0, r.y, 20.0, r.h), 12.0, c.accent);
            }
            put(g.p, &name, rect(r.x + 32.0, r.y, r.w - 38.0, r.h), 13.0, if on { 600 } else { 400 }, c.text);
            g.spot(within(r, seen), act);
        }
        g.p.unclip();
    }

    // Where the mouse is.

    fn spot_at(&self, x: f32, y: f32) -> Option<(Part, Act)> {
        for part in PARTS.iter().rev().copied() {
            let bar = matches!(part, Part::Top | Part::Deck | Part::Side | Part::Menu | Part::Peek | Part::Sound);
            if bar && !self.shown {
                continue;
            }
            // The last one painted lies on top.
            if let Some(s) = self.spots[part as usize].iter().rev().find(|s| s.r.contains(x, y)) {
                return Some((part, s.act));
            }
            let glass = match part {
                Part::Deck => Some(self.deck_at()),
                Part::Side if self.open_side && self.mini.is_none() => Some(self.side_at()),
                Part::Menu if self.open_menu.is_some() => Some(self.menu_at()),
                Part::Sound if self.open_sound => Some(self.sound_at()),
                Part::Note if self.note.is_some() => Some(self.note_at()),
                Part::Ask if self.asking() => Some(self.ask_at()),
                _ => None,
            };
            if glass.is_some_and(|r| r.contains(x, y)) {
                return Some((part, Act::None));
            }
        }
        None
    }
    /// What Windows should take a point of the window for.
    fn touch(&self, x: i32, y: i32) -> u32 {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        if self.full.is_some() || self.drag.is_some() {
            return HTCLIENT;
        }
        let zoomed = unsafe { IsZoomed(hwnd(self.win)).as_bool() };
        if !zoomed {
            const B: f32 = 6.0;
            let (l, r, t, b) = (x < B, x >= self.w - B, y < B, y >= self.h - B);
            match (l, r, t, b) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => {}
            }
        }
        match self.spot_at(x, y) {
            None if y < TOP || self.mini.is_some() => HTCAPTION,
            _ => HTCLIENT,
        }
    }
    fn point(&mut self, x: i32, y: i32) {
        let new = self.spot_at(x as f32 / self.scale, y as f32 / self.scale).filter(|s| s.1 != Act::None);
        let seek = |s: Option<(Part, Act)>| s.is_some_and(|s| s.1 == Act::Seek);
        if new != self.hover || seek(new) {
            for p in [self.hover, new].into_iter().flatten() {
                self.touch_up(&[p.0]);
            }
            self.hover = new;
        }
        self.look_ahead();
    }
    /// How far along a slider the mouse is, 0 to 1.
    fn along(&self, act: Act) -> Option<f64> {
        // The strip for cutting is exactly as wide as it looks; sliders can be hit a little beside.
        let r = self.spots[Part::Deck as usize].iter().find(|s| s.act == act)?.r;
        let r = if self.edit.is_some() { r } else { r.inset(6.0, 0.0) };
        let off = if matches!(self.drag, Some(Act::Handle(_))) { self.grab } else { 0.0 };
        (r.w > 0.0).then(|| (((self.mouse.0 as f32 / self.scale) - off - r.x) / r.w).clamp(0.0, 1.0) as f64)
    }
    fn follow(&mut self) {
        match self.drag {
            Some(Act::Seek) => {
                if let Some(v) = self.along(Act::Seek) {
                    self.dragged = v * self.engine.length();
                }
            }
            Some(Act::Handle(end)) => {
                let length = self.engine.length();
                if let (Some(v), Some(e)) = (self.along(Act::Seek), &mut self.edit) {
                    if end == End::From {
                        e.range.set_from(v * length, length);
                    } else {
                        e.range.set_to(v * length, length);
                    }
                    self.chase = Some(if end == End::From { e.range.from } else { e.range.to });
                }
            }
            Some(a @ Act::Band(n)) => {
                let r = self.spots[Part::Sound as usize].iter().find(|s| s.act == a).map(|s| s.r.inset(0.0, 9.0));
                if let Some(r) = r.filter(|r| r.h > 0.0) {
                    let v = sound::dragged(n, 1.0 - ((self.mouse.1 as f32 / self.scale - r.y) / r.h) as f64);
                    let mut s = self.kept.sound;
                    s.set(n, v);
                    s.on = true;
                    self.set_sound(s);
                }
            }
            Some(Act::Volume) => {
                if let Some(v) = self.along(Act::Volume) {
                    self.set_volume(v);
                }
            }
            _ => {}
        }
        self.touch_up(&[Part::Deck]);
        self.look_ahead();
    }
    /// The small picture over the bar: ask for it, and put it where the mouse is.
    fn look_ahead(&mut self) {
        if let Some((_, t)) = self.pointed() {
            if !self.pictures.contains_key(&Peek::bucket(self.engine.length(), t)) {
                self.peek.want(self.engine.length(), t);
            }
        }
        let on = self.peeking();
        if on || self.peeked {
            self.peeked = on;
            self.settle();
            self.touch_up(&[Part::Peek, Part::Deck]);
        }
    }

    /// Show the controls, or let the film have the window.
    fn wake(&mut self) {
        self.awake = Instant::now() + REST;
        self.show();
    }
    fn show(&mut self) {
        let busy = self.drag.is_some() || self.open_menu.is_some() || self.typing.is_some() || self.edit.is_some() || self.open_sound;
        let calm = self.film() || self.full.is_some();
        let on = !calm || busy || !self.engine.playing() || Instant::now() < self.awake;
        HIDDEN.set(!on);
        if on != self.shown {
            self.shown = on;
            let (to, time) = if on { (1.0, 120) } else { (0.0, 260) };
            for v in [&self.deck.glass.root, &self.side.glass.root] {
                let _ = fade(v, None, to, Duration::from_millis(time), Duration::ZERO);
            }
            let _ = fade(&self.top.visual, None, to, Duration::from_millis(time), Duration::ZERO);
            if on {
                self.touch_up(&[Part::Deck, Part::Top]);
            } else {
                self.hover = None;
                if self.mouse.0 >= 0 {
                    unsafe { SetCursor(None) };
                }
                self.settle();
            }
            self.touch_up(&[Part::Said]);
        }
    }

    // What happens.

    fn event(&mut self, e: Ev) {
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
                self.set_menu(Some(Menu::More).filter(|_| self.open_menu.is_none()));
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
            Ev::Shutdown => self.leave(),
        }
    }

    fn message(&mut self, m: Msg) {
        match m {
            Msg::Files(v, at) => {
                if v.is_empty() {
                    return self.tell("Darin ist nichts, was sich abspielen lässt");
                }
                self.skip = (None, 0);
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
                    self.begin();
                }
            }
            Msg::Library(videos, v) => {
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
                unsafe {
                    let _ = SetWindowTextW(hwnd(self.win), &HSTRING::from(format!("{} – {NAME}", self.title)));
                }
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
            Msg::Folder(videos, p) => {
                *(if videos { &mut self.kept.videos } else { &mut self.kept.music }) = Some(p);
                *(if videos { &mut self.videos } else { &mut self.music }) = None;
                self.save();
                self.find(videos);
                self.list_rows();
            }
            Msg::Binned(f, binned) if binned || !std::path::Path::new(&f).exists() => {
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
            Msg::Binned(..) => self.tell("Ging nicht in den Papierkorb, die Datei ist noch da"),
            Msg::Opened(_) => {
                self.skip = (None, 0);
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
    fn fail(&mut self, why: &'static str) {
        self.engine.stop();
        self.trouble = Some(why);
        // The rest of the list is not to suffer, but it ends when nothing in it can be played.
        self.skip.1 += 1;
        if self.skip.1 < self.queue.files.len() {
            self.skip.0 = Some(Instant::now() + Duration::from_millis(2500));
        }
        self.restyle();
    }
    /// The colours differ between a film and everything else.
    fn restyle(&mut self) {
        self.look();
        self.arrange();
        self.show();
    }
    fn find_tracks(&mut self) {
        self.tracks = self.engine.texts();
        self.sounds = self.engine.sounds();
        self.touch_up(&[Part::Deck, Part::Menu]);
    }

    /// Play what the list is at.
    fn begin(&mut self) {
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
    fn remember(&mut self) {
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
    fn forget(&mut self) {
        if let Some(f) = self.queue.now().map(String::from) {
            self.kept.shelf.played(&f, 0.0, self.engine.length(), util::now());
            self.save();
        }
    }
    fn save(&self) {
        let _ = memory().parent().map(std::fs::create_dir_all);
        let _ = store::save(&memory(), &self.kept);
    }
    /// While a file is written the first click only says so.
    fn close(&mut self) {
        let now = Instant::now();
        if self.work.is_some() && !self.closing.is_some_and(|t| now < t) {
            self.closing = Some(now + Duration::from_secs(8));
            return self.tell("Es wird noch gespeichert. Noch einmal schließen bricht ab");
        }
        self.leave();
    }
    fn leave(&mut self) {
        self.remember();
        // A file that is being written is not to be left behind in pieces.
        if let Some(w) = self.work.take() {
            w.cancel();
            self.engine.stop();
            unsafe {
                let _ = ShowWindow(hwnd(self.win), SW_HIDE);
            }
            let end = Instant::now() + Duration::from_secs(16);
            while let Ok(m) = self.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                if matches!(m, Msg::Work(Progress::Cancelled | Progress::Done(_) | Progress::Failed(_))) {
                    break;
                }
            }
        }
        unsafe {
            let w = hwnd(self.win);
            let mut p = self.full.or(self.mini).unwrap_or_default();
            if p.length == 0 {
                p.length = size_of::<WINDOWPLACEMENT>() as u32;
                let _ = GetWindowPlacement(w, &mut p);
            }
            let r = p.rcNormalPosition;
            if r.right > r.left {
                self.kept.window = Some([r.left, r.top, r.right - r.left, r.bottom - r.top]);
            }
            self.save();
            self.engine.stop();
            SetThreadExecutionState(ES_CONTINUOUS);
            let _ = DestroyWindow(w);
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

    fn set_sound(&mut self, s: Sound) {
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
    fn again(&mut self, shaped: bool) {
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
    fn set_volume(&mut self, v: f64) {
        self.kept.volume = v.clamp(0.0, 1.0);
        self.kept.muted = false;
        self.engine.volume(self.kept.volume, false);
        self.touch_up(&[Part::Deck]);
    }
    fn set_menu(&mut self, m: Option<Menu>) {
        if self.open_menu != m {
            self.open_menu = m;
            self.menu_scroll = 0.0;
            self.touch_up(&[Part::Deck]);
            self.flush();
            self.arrange();
        }
    }
    fn set_texts(&mut self, t: Texts) {
        self.texts = t;
        self.kept.texts = t != Texts::Off;
        self.engine.read_text(if let Texts::Track(i) = t { Some(i) } else { None });
        self.said.clear();
        self.touch_up(&[Part::Said, Part::Deck, Part::Menu]);
    }
    fn set_side(&mut self, on: bool) {
        self.open_side = on;
        self.typing = None;
        if on {
            self.list_rows();
        }
        self.arrange();
    }

    fn find(&self, videos: bool) {
        engine::library(&self.link, videos, if videos { self.kept.videos.clone() } else { self.kept.music.clone() });
    }
    fn set_note(&mut self, n: Option<Note>) {
        self.note = n;
        self.touch_up(&[Part::Note]);
        self.settle();
    }
    fn tell(&mut self, s: &str) {
        self.set_note(Some(Note { text: s.into(), button: None, progress: None, until: Some(Instant::now() + Duration::from_secs(4)) }));
    }
    fn saved(&mut self, f: String) {
        let name = f.rsplit(['\\', '/']).next().unwrap_or("").to_string();
        self.set_note(Some(Note { text: format!("Gespeichert: {name}"), button: Some(("Im Ordner", Do::Reveal(f))), progress: None, until: Some(Instant::now() + Duration::from_secs(15)) }));
    }
    fn worked(&mut self, p: Progress) {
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
    fn export(&mut self, what: What, limit: Option<u32>, exact: bool) {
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
    fn start_edit(&mut self, repeat: bool) {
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
    fn ask(&mut self, t: Option<Typing>) {
        self.typing = t;
        self.answer.clear();
        self.arrange();
        self.show();
    }
    fn answered(&mut self) {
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
                engine::bin(&self.link, f);
            }
            _ => {}
        }
    }
    /// The lists that were saved, then the favourites.
    fn mine(&mut self) {
        self.lists = engine::lists();
        self.lists.extend(self.kept.shelf.favourites.iter().cloned());
        self.list_rows();
    }

    fn act(&mut self, a: Act) {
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
            Act::Menu(m) => self.set_menu(Some(m).filter(|_| self.open_menu != Some(m))),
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
                    util::thread("recent", move || match std::path::Path::new(&f).is_file() {
                        true => engine::gather(&link, vec![f], false),
                        false => link.send(Msg::Gone(f)),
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
    /// In front of everything, or among the others again. A film that fills the screen lies over the
    /// bar of Smooth too, but only while somebody is watching it.
    fn raise(&self) {
        let on = self.on_top || self.mini.is_some() || self.full.is_some() && self.active;
        unsafe {
            let w = hwnd(self.win);
            let above = |h: HWND| GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
            let front = GetForegroundWindow();
            let after = if on {
                HWND_TOPMOST
            } else if above(w) && !front.is_invalid() && front != w && !above(front) {
                // Behind the one the user has turned to, which would be covered otherwise. That too
                // ends being in front of everything.
                front
            } else {
                HWND_NOTOPMOST
            };
            let _ = SetWindowPos(w, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    fn placement(&self) -> WINDOWPLACEMENT {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe {
            let _ = GetWindowPlacement(hwnd(self.win), &mut p);
        }
        p
    }
    fn toggle_full(&mut self) {
        if self.mini.is_some() {
            self.toggle_mini();
        }
        unsafe {
            let w = hwnd(self.win);
            if let Some(p) = self.full.take() {
                PLACING.set(true);
                FRAMELESS.set(false);
                framed(w, true);
                SetWindowLongPtrW(w, GWL_STYLE, GetWindowLongPtrW(w, GWL_STYLE) & !(WS_POPUP.0 as isize) | WS_OVERLAPPEDWINDOW.0 as isize);
                let _ = SetWindowPlacement(w, &p);
                let _ = SetWindowPos(w, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
                PLACING.set(false);
                self.rescale();
            } else {
                self.full = Some(self.placement());
                FRAMELESS.set(true);
                framed(w, false);
                self.refit();
            }
        }
        self.raise();
        self.arrange();
        self.wake();
    }
    /// The size of everything, after the window has got onto another screen.
    fn rescale(&mut self) {
        let scale = unsafe { GetDpiForWindow(hwnd(self.win)) }.max(96) as f32 / 96.0;
        if scale != self.scale {
            self.scale = scale;
            self.look();
        }
    }
    /// What fills the screen covers it to the last pixel: also a new screen when the old one is gone,
    /// one it was sent to with the keyboard, and after it was minimized.
    fn refit(&mut self) {
        if self.full.is_none() || unsafe { IsIconic(hwnd(self.win)) }.as_bool() {
            return;
        }
        unsafe {
            let w = hwnd(self.win);
            PLACING.set(true);
            // Once more, should Windows have changed the size on the way to a screen scaled differently.
            for _ in 0..2 {
                let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                if !GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() {
                    break;
                }
                // As maximized it would be put back to where the bar of Windows leaves room.
                let style = GetWindowLongPtrW(w, GWL_STYLE);
                let bare = style & !((WS_OVERLAPPEDWINDOW | WS_MAXIMIZE).0 as isize) | WS_POPUP.0 as isize;
                let (r, mut now, mut inside) = (m.rcMonitor, RECT::default(), RECT::default());
                let _ = GetWindowRect(w, &mut now);
                let _ = GetClientRect(w, &mut inside);
                if style == bare && now == r && (inside.right, inside.bottom) == (r.right - r.left, r.bottom - r.top) {
                    break;
                }
                if style != bare {
                    SetWindowLongPtrW(w, GWL_STYLE, bare);
                }
                let _ = SetWindowPos(w, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
            PLACING.set(false);
        }
        self.rescale();
    }
    /// A small window that stays in front, in the corner of the screen.
    fn toggle_mini(&mut self) {
        if self.full.is_some() {
            self.toggle_full();
        }
        unsafe {
            let w = hwnd(self.win);
            PLACING.set(true);
            if let Some(p) = self.mini.take() {
                let _ = SetWindowPlacement(w, &p);
            } else {
                let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                if !GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() {
                    PLACING.set(false);
                    return;
                }
                self.edit = None;
                self.open_sound = false;
                self.mini = Some(self.placement());
                if IsZoomed(w).as_bool() {
                    let _ = ShowWindow(w, SW_RESTORE);
                }
                let shape = self.engine.picture().filter(|_| self.film()).map_or(9.0 / 16.0, |p| p.1 / p.0).clamp(0.4, 1.2);
                let (mw, mh) = ((420.0 * self.scale) as i32, (420.0 * self.scale * shape).max(214.0 * self.scale) as i32);
                // Above the bar of Smooth.
                let (x, y) = (m.rcWork.right - mw - (16.0 * self.scale) as i32, m.rcWork.bottom - mh - (70.0 * self.scale) as i32);
                let _ = SetWindowPos(w, None, x, y, mw, mh, SWP_NOZORDER);
            }
            PLACING.set(false);
            MINI.set(self.mini.is_some());
        }
        self.rescale();
        self.raise();
        self.arrange();
        self.wake();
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
const BROKEN: &str = "Windows kann dieses Format nicht abspielen.";
/// The part of `r` that can be seen in `a`.
fn within(r: Rect, a: Rect) -> Rect {
    let (x, y) = (r.x.max(a.x), r.y.max(a.y));
    rect(x, y, (r.right().min(a.right()) - x).max(0.0), (r.bottom().min(a.bottom()) - y).max(0.0))
}
fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}
