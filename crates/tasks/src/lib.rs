//! Smooth Task Manager: what runs on this computer, in the look of Smooth. As a library, so that
//! another program can contain it.
mod admin;
mod app;
mod gpu;
mod history;
pub mod install;
pub mod instead;
mod launch;
mod model;
mod net;
mod pages;
mod perf;
mod procs;
mod programs;
mod services;
mod sessions;
mod startup;
mod view;

use windows::Win32::UI::HiDpi::*;

pub const NAME: &str = "Smooth Task Manager";

/// The whole program. `args` is what comes after its name. Ends the process when something fails.
pub fn main(args: Vec<String>) {
    // It runs as administrator, so nothing may be loaded from the folder it lies in.
    smooth_platform::util::harden();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let done = match args.first().map_or("", |s| s.as_str()) {
        "--install" => install::install(),
        "--uninstall" => install::uninstall(),
        // Opens instead of the Task Manager of Windows, or no longer does.
        instead::ON => instead::set(true),
        instead::OFF => instead::set(false),
        // `--render <page> out.png`: one page as a picture, without a window.
        "--render" => app::render(args.get(1).map_or("", |s| s), args.get(2).map_or("out.png", |s| s)),
        how => {
            // An open window comes to the front, without Windows asking for permission again. Not the one that has
            // started us as administrator: it closes.
            let leaving = args.get(1).filter(|_| how == admin::LIMITED).and_then(|p| p.parse().ok());
            if app::call(leaving) {
                return;
            }
            // `--limited` stops a second try: whoever said no to Windows still gets to see the processes.
            if how != admin::LIMITED && !admin::is() && admin::restart() {
                return;
            }
            if install::installed() {
                install::clean();
                instead::refresh();
            }
            app::run()
        }
    };
    if let Err(e) = done {
        install::failed(&e);
        std::process::exit(1);
    }
}
