//! Keys pressed anywhere, from the hook, and the switcher they open.
use super::*;

/// The windows in the order they were used, so that a quick Alt+Tab leads back to the one before. Windows lists them as they lie
/// on the screen, where one that is always on top comes first even if nobody is using it. Minimized ones stay last.
fn by_use(wins: &[wins::Win], recent: &[isize]) -> Vec<isize> {
    let mut v: Vec<_> = wins.iter().collect();
    v.sort_by_key(|w| (w.minimized, recent.iter().position(|h| *h == w.hwnd).unwrap_or(usize::MAX)));
    v.into_iter().map(|w| w.hwnd).collect()
}

/// Where choosing starts, so that one step leads to the window wanted. With the desktop in front, or another window that is not in
/// the list, that is the first one and not the second.
fn start(list: &[isize], front: isize, back: bool) -> usize {
    if back || list.contains(&front) {
        0
    } else {
        list.len().saturating_sub(1)
    }
}

impl App {
    // Keys pressed anywhere, from the hook.

    pub fn key(&mut self, k: keys::Key) {
        use keys::Key;
        let toggle = |a: &mut App, w: What| {
            if a.panel() == Some(&w) && !a.soft {
                a.close(true)
            } else {
                a.open(w, Some(a.here()), None)
            }
        };
        match k {
            Key::Win => {
                if self.shown.panel.is_some() && !self.soft && self.panel() != Some(&What::Start) {
                    self.close(true)
                } else {
                    toggle(self, What::Start)
                }
            }
            Key::Search => toggle(self, What::Start),
            Key::Clips => toggle(self, What::Clips),
            Key::Quick => toggle(self, What::Quick(Quick::Main)),
            Key::Tray => {
                self.open(What::Quick(Quick::Main), Some(self.here()), None);
                // The icons only have places once Quick settings has been painted.
                self.focus_tray = true;
            }
            Key::App(n, new) => {
                // Counted along the bar of the main screen, whatever the others show.
                let at = At { monitor: self.st.main, ..self.keyboard() };
                if let Some(id) = self.st.tasks_on(at.monitor).get(n).map(|t| t.id.clone()) {
                    self.act(if new { Act::NewWindow(id) } else { Act::App(id) }, at);
                }
            }
            Key::VolumeUp => self.volume(2),
            Key::VolumeDown => self.volume(-2),
            Key::Mute => {
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.st.sound.muted ^= true;
                self.volume_shown();
            }
            Key::Switch(back) => {
                if self.st.switch.is_empty() {
                    self.windows();
                    self.switch_all = by_use(&self.st.wins, &self.recent);
                    self.st.switch = self.switch_all.clone();
                    self.st.selected = start(&self.st.switch, self.st.active, back);
                    self.st.drafts.remove(&Field::Filter);
                    // A quick press switches at once, without showing anything.
                    self.after(Tick::Switcher, 90);
                }
                self.choose(if back { -1 } else { 1 });
            }
            Key::SwitchKey(k) => self.switch_key(VIRTUAL_KEY(k)),
            Key::SwitchDone => self.switch_to(),
        }
    }
    /// Go to the chosen window.
    fn switch_to(&mut self) {
        let to = self.st.switch.get(self.st.selected).copied();
        self.end_switch();
        if let Some(h) = to {
            wins::activate(h);
        }
    }
    fn choose(&mut self, by: isize) {
        let n = self.st.switch.len();
        if n > 0 {
            self.st.selected = (self.st.selected as isize + by).rem_euclid(n as isize) as usize;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_switcher(&mut self) {
        if keys::SWITCHING.load(Relaxed) && !self.switch_all.is_empty() {
            self.open(What::Switcher, Some(self.here()), None);
        }
    }
    pub fn end_switch(&mut self) {
        self.cancel(Tick::Switcher);
        self.st.switch.clear();
        self.switch_all.clear();
        if self.panel() == Some(&What::Switcher) {
            self.close(false);
        }
    }
    fn switch_key(&mut self, k: VIRTUAL_KEY) {
        let filter = !self.st.draft(Field::Filter).is_empty();
        // Alt is still down, so the hook does not know that this ends it.
        let over = || keys::SWITCHING.store(false, Relaxed);
        match k {
            VK_ESCAPE => {
                over();
                return self.end_switch();
            }
            VK_LEFT => return self.choose(-1),
            VK_RIGHT => return self.choose(1),
            VK_UP | VK_DOWN => return self.go_switcher(if k == VK_UP { -1.0 } else { 1.0 }),
            VK_DELETE => {
                if let Some(h) = self.st.switch.get(self.st.selected).copied() {
                    wins::close(h);
                    self.st.switch.retain(|x| *x != h);
                    self.switch_all.retain(|x| *x != h);
                    self.st.selected = self.st.selected.min(self.st.switch.len().saturating_sub(1));
                    self.dirty |= topic::VIEW;
                }
                return;
            }
            VK_RETURN => {
                over();
                return self.switch_to();
            }
            VIRTUAL_KEY(0x31..=0x39) if !filter => {
                let i = (k.0 - VK_1.0) as usize;
                if i < self.st.switch.len() {
                    self.st.selected = i;
                    over();
                    self.switch_to();
                }
                return;
            }
            VK_BACK => self.st.drafts.entry(Field::Filter).or_default().delete(Move::Left),
            _ => {
                let c = unsafe { char::from_u32(MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_CHAR) & 0xffff) };
                let Some(c) = c.filter(|c| c.is_alphanumeric() || *c == ' ') else { return };
                self.st.drafts.entry(Field::Filter).or_default().insert(&c.to_lowercase().to_string());
            }
        }
        self.filter_switcher();
    }
    /// One row up or down.
    fn go_switcher(&mut self, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let Some(here) = s.page.out.spots.get(self.st.selected).map(|s| s.r) else { return };
        let best = s.page.out.spots.iter().enumerate().filter(|(_, s)| (s.r.y - here.y) * dy > 1.0).min_by(|a, b| {
            let d = |r: &Rect| (r.y - here.y).abs() * 10.0 + (r.cx() - here.cx()).abs();
            d(&a.1.r).total_cmp(&d(&b.1.r))
        });
        if let Some((i, _)) = best {
            self.st.selected = i;
            self.dirty |= topic::VIEW;
        }
    }
    pub(super) fn filter_switcher(&mut self) {
        let q = self.st.draft(Field::Filter).trim().to_string();
        let st = &self.st;
        let fits = |h: &isize| {
            let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) else { return false };
            let app = st.owner.get(h).map(|o| st.app_name(o)).unwrap_or_default();
            q.is_empty() || smooth_core::search::score(&q, &app).max(smooth_core::search::score(&q, &w.title)).is_some()
        };
        let v: Vec<isize> = self.switch_all.iter().filter(|h| fits(h)).copied().collect();
        self.st.switch = v;
        self.st.selected = 0;
        self.dirty |= topic::VIEW | topic::EDIT;
        if self.waiting(Tick::Switcher) {
            self.later(Tick::Switcher, 0);
        }
    }

    /// Put a panel that opened by itself under the user's control.
    pub(super) fn keep_open(&mut self, h: isize) {
        self.soft = false;
        self.cancel(Tick::Unhover);
        if !self.run.hands_off {
            win::focus(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_on_top_does_not_get_in_the_way() {
        let win = |hwnd, minimized| wins::Win { hwnd, title: String::new(), aumid: String::new(), exe: String::new(), pid: 1, minimized, monitor: 1 };
        // 1 is always on top, 2 is in use, 3 was before it, 4 is minimized.
        let all = [win(1, false), win(2, false), win(3, false), win(4, true)];
        assert_eq!(by_use(&all, &[2, 3]), [2, 3, 1, 4]);
        assert_eq!(by_use(&all, &[1, 2, 4]), [1, 2, 3, 4]);
        assert_eq!(by_use(&all, &[]), [1, 2, 3, 4], "nothing known: as Windows has them");
    }
    #[test]
    fn from_the_desktop_it_leads_to_the_last_window() {
        // What `choose` does.
        let first = |list: &[isize], front, back| (start(list, front, back) as isize + if back { -1 } else { 1 }).rem_euclid(list.len() as isize);
        assert_eq!([first(&[5, 6, 7], 5, false), first(&[5, 6, 7], 5, true)], [1, 2]);
        // 9 is the desktop.
        assert_eq!([first(&[5, 6, 7], 9, false), first(&[5, 6, 7], 9, true)], [0, 2]);
        assert_eq!([first(&[5], 9, false), first(&[5], 5, false)], [0, 0]);
        assert_eq!(start(&[], 9, false), 0);
    }
}
