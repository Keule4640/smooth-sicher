//! Names and icons of programs. Both are in the files, so they are read once, on a thread that sleeps
//! until there is something new.
use crate::app::{Link, Msg};
use smooth_compose::Bitmap;
use smooth_platform::image::Pixels;
use smooth_platform::{apps, util};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use windows::core::*;
use windows::Win32::Storage::FileSystem::*;

pub struct Program {
    /// Empty where Windows does not say.
    pub path: String,
    pub title: Rc<str>,
    pub low: Rc<str>,
    pub icon: Option<Rc<Bitmap>>,
    /// It belongs to Windows.
    pub system: bool,
}
/// What was found in a file: whose, its name, its icon.
pub type Found = (u32, String, Option<Pixels>);

pub struct Programs {
    pub list: Vec<Program>,
    known: HashMap<String, u32>,
    ask: Sender<(u32, String)>,
    windows: String,
}
impl Programs {
    pub fn new(link: Link, px: i32) -> Programs {
        let (ask, jobs) = channel::<(u32, String)>();
        util::thread("programs", move || {
            while let Ok(first) = jobs.recv() {
                // In portions: each one paints the page again.
                let batch: Vec<_> = std::iter::once(first).chain(jobs.try_iter().take(39)).collect();
                link.send(Msg::Programs(batch.into_iter().map(|(n, p)| (n, about(&p).unwrap_or_default(), apps::icon(&p, px))).collect()));
            }
        });
        let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into()).to_lowercase() + r"\";
        Programs { list: vec![], known: HashMap::new(), ask, windows }
    }
    /// The number of a program, by its file, or by the name of the process where the file is a secret.
    pub fn of(&mut self, path: Option<String>, name: &str) -> u32 {
        let path = path.unwrap_or_default();
        let key = if path.is_empty() { name.to_lowercase() } else { path.to_lowercase() };
        if let Some(n) = self.known.get(&key) {
            return *n;
        }
        let n = self.list.len() as u32;
        let system = path.is_empty() || key.starts_with(&self.windows);
        if !path.is_empty() {
            let _ = self.ask.send((n, path.clone()));
        }
        self.known.insert(key, n);
        let title = name.strip_suffix(".exe").unwrap_or(name);
        self.list.push(Program { path, title: title.into(), low: title.to_lowercase().into(), icon: None, system });
        n
    }
    pub fn found(&mut self, all: Vec<Found>) {
        for (n, title, icon) in all {
            let Some(p) = self.list.get_mut(n as usize) else { continue };
            if !title.is_empty() {
                (p.title, p.low) = (title.as_str().into(), title.to_lowercase().into());
            }
            p.icon = icon.map(|i| Bitmap::new(i.w, i.h, i.bgra));
        }
    }
}

/// What the file says it is.
fn about(path: &str) -> Option<String> {
    // These are copies of Smooth, and their files say so.
    match util::file_stem(path).as_str() {
        "smooth-tasks" => return Some(crate::NAME.into()),
        "smooth-player" => return Some("Smooth Player".into()),
        _ => {}
    }
    unsafe {
        let path = HSTRING::from(path);
        let n = GetFileVersionInfoSizeW(&path, None);
        if n == 0 {
            return None;
        }
        // Two spare bytes: the last text may lack its zero.
        let mut b = vec![0u8; n as usize + 2];
        GetFileVersionInfoW(&path, None, n, b.as_mut_ptr() as _).ok()?;
        let ask = |k: &str| {
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(b.as_ptr() as _, &HSTRING::from(k), &mut p, &mut len).as_bool() && len > 0 && !p.is_null()).then_some((p, len as usize))
        };
        let (t, _) = ask(r"\VarFileInfo\Translation").filter(|t| t.1 >= 4)?;
        let (lang, page) = (*(t as *const u16), *(t as *const u16).add(1));
        let (s, len) = ask(&format!(r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription"))?;
        let s = util::text(std::slice::from_raw_parts(s as *const u16, len));
        Some(s.trim().to_string()).filter(|s| !s.is_empty())
    }
}
