//! The way to the equalizer. It is in a library next to the program, because Windows takes effects for
//! its player only from there; both use the same copy of it.
use smooth_core::player_sound::Sound;
use std::sync::OnceLock;
use windows::core::*;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::WinRT::{IActivationFactory, RoGetActivationFactory};

pub const FILE: &str = "smooth_player_klang.dll";
pub const CLASS: &str = "SmoothPlayer.Klang";

type Set = unsafe extern "system" fn(*const f32);
type Heard = unsafe extern "system" fn() -> u32;
struct Library {
    set: Set,
    heard: Heard,
}

fn library() -> Option<&'static Library> {
    static L: OnceLock<Option<Library>> = OnceLock::new();
    L.get_or_init(|| unsafe {
        // Exactly this file; Windows does not look for it anywhere else.
        let path = std::env::current_exe().ok()?.with_file_name(FILE);
        let m: HMODULE = LoadLibraryExW(&HSTRING::from(path.as_os_str()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let set = GetProcAddress(m, s!("SmoothKlangSet"))?;
        let heard = GetProcAddress(m, s!("SmoothKlangHeard"))?;
        // Can Windows create the class? It will do so in the same way, and ask it for the same.
        let f = RoGetActivationFactory::<IActivationFactory>(&HSTRING::from(CLASS)).ok()?;
        f.ActivateInstance().ok()?.cast::<windows::Media::IMediaExtension>().ok()?;
        Some(Library { set: std::mem::transmute::<unsafe extern "system" fn() -> isize, Set>(set), heard: std::mem::transmute::<unsafe extern "system" fn() -> isize, Heard>(heard) })
    })
    .as_ref()
}
pub fn there() -> bool {
    library().is_some()
}
pub fn set(s: &Sound) {
    if let Some(l) = library() {
        unsafe { (l.set)(s.numbers().as_ptr()) };
    }
}
/// Goes up while sound runs through it.
pub fn heard() -> u32 {
    library().map_or(0, |l| unsafe { (l.heard)() })
}
