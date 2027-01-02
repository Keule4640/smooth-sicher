//! Smooth Player: videos and music in the look of Smooth. As a library, so that another program can
//! contain it.
mod app;
mod cut;
mod engine;
pub mod install;
mod klang;
mod peek;
mod recode;

use windows::Win32::UI::HiDpi::*;

pub const NAME: &str = "Smooth Player";

/// The whole program. `args` is what comes after its name. Ends the process when something fails.
pub fn main(args: Vec<String>) {
    // Nothing is loaded from the folder a file happens to lie in. Stricter rules would lock out the
    // decoders that come with graphics drivers and from the Microsoft Store.
    unsafe {
        let _ = windows::Win32::System::LibraryLoader::SetDllDirectoryW(windows::core::w!(""));
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let done = match args.first().map_or("", |s| s.as_str()) {
        "--install" => install::install(),
        "--uninstall" => install::uninstall(),
        _ => {
            if install::installed() {
                install::clean();
            }
            app::run(args)
        }
    };
    if let Err(e) = done {
        install::failed(&e);
        std::process::exit(1);
    }
}
