//! The desktop around: screens, windows, apps, and when to stay out of the way.
use super::*;

impl App {
    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        smooth_core::i18n::set(match cfg.general.language {
            Lang::Auto => sys.tongue(),
            Lang::En => Tongue::English,
            Lang::Pl => Tongue::Polish,
            Lang::De => Tongue::German,
        });
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
            Theme::Clock => cfg.look.night(smooth_core::date::minutes(util::local_now())),
        };
        let accent = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| smooth_core::color::readable(smooth_core::color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = accent.unwrap_or(self.st.accent);
        self.motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        let pal = Palette::new(dark, accent, cfg.look.tint);
        let shades = cfg.look.icon_colour.then_some(pal.accent);
        self.st.pal = pal;
        // Icons in another colour have to be made anew; they are asked for again when drawn.
        if self.shades != shades {
            self.shades = shades;
            self.st.icons.borrow_mut().retain(|k, _| !crate::icons::plain(k));
        }
    }
    /// Without transparency in Windows there is nothing to blur.
    fn solid(&self) -> bool {
        !self.st.look.transparency || self.st.cfg.look.glass == Glass::Solid
    }
    fn wallpaper_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Wallpaper || (self.st.cfg.look.glass == Glass::Live && !util::win11())
    }
    pub fn restyle(&mut self) {
        self.name_screens();
        let solid = self.solid();
        let use_wall = self.wallpaper_glass();
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id).filter(|_| use_wall);
            let _ = s.restyle(&self.st, self.motion, solid, wall);
        }
        self.dirty = topic::ALL;
    }
    pub fn wallpaper(&self) {
        let v = if self.wallpaper_glass() { self.screens.iter().map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect() } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, main, v);
    }

    fn monitors(&self) -> Vec<util::Monitor> {
        let all = util::monitors();
        match self.run.screens {
            0 if self.st.cfg.bar.all_screens => all,
            0 => all.into_iter().take(1).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    pub(super) fn build(&mut self) -> Result<()> {
        self.screens.clear();
        let all = self.monitors();
        self.st.names_of = all.iter().map(|m| (m.id, m.name.clone())).collect();
        for m in all {
            self.screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        for s in &self.screens {
            crate::drop::accept(s.input);
        }
        self.name_screens();
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        self.st.main = self.st.monitor;
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
        self.restyle();
        self.reserve();
        Ok(())
    }
    /// Names somebody recognises: the main one, and where the others are from there.
    fn name_screens(&mut self) {
        let middle = |m: &util::Monitor| (m.x + m.w / 2, m.y + m.h / 2);
        let main = self.screens.first().map_or((0, 0), |s| middle(&s.m));
        let mut out: Vec<(String, String)> = vec![];
        for (n, s) in self.screens.iter().enumerate() {
            let (x, y) = middle(&s.m);
            let (dx, dy) = (x - main.0, y - main.1);
            let word = match n {
                0 => tr("Main"),
                _ if dy.abs() > dx.abs() => {
                    if dy < 0 {
                        tr("Top")
                    } else {
                        tr("Bottom")
                    }
                }
                _ if dx < 0 => tr("Left"),
                _ => tr("Right"),
            };
            let same = out.iter().filter(|o| o.1.starts_with(word)).count();
            out.push((s.m.name.clone(), if same > 0 { format!("{word} {}", same + 1) } else { word.into() }));
        }
        self.st.monitors = out;
        self.st.names_of = self.screens.iter().map(|s| (s.m.id, s.m.name.clone())).collect();
    }
    /// Screens came, went or changed size.
    pub(super) fn rebuild(&mut self) {
        let same = {
            let now = self.monitors();
            now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m)
        };
        if same {
            if self.gfx.recover() {
                self.restyle();
            }
            return;
        }
        self.start_over();
        let _ = self.to.light.send(power::Cmd::Refresh);
    }
    pub fn start_over(&mut self) {
        self.forget_password();
        if self.panel() == Some(&What::Switcher) {
            // Or Alt would lead to a window chosen from a list that nobody sees any more.
            keys::SWITCHING.store(false, Relaxed);
            self.end_switch();
        }
        if self.shown.panel.is_some() {
            let _ = self.to.audio.send(audio::Cmd::Watch(false));
        }
        (self.shown, self.hover, self.pointer, self.focus, self.switch_cursor) = (Shown::default(), None, None, None, None);
        self.grab = crate::input::Grab::None;
        self.soft = false;
        self.gfx.recover();
        if self.build().is_ok() {
            if self.failed >= GIVE_BACK {
                self.take_over();
            }
            self.failed = 0;
            // New windows take clicks, which a bar that stepped aside for a game must not.
            if self.gone {
                for s in &self.screens {
                    s.vanish(true);
                }
            }
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                tray::stop();
                taskbar::give_back(Duration::ZERO);
            }
        }
        self.wallpaper();
        self.look_around();
    }

    /// Hide the taskbar, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        let g = &self.st.cfg.general;
        let on = !self.run.trial;
        keys::WIN.store(on && g.win_key, Relaxed);
        keys::ALT_TAB.store(on && g.alt_tab, Relaxed);
        keys::VOLUME.store(on && g.media_keys, Relaxed);
        // The list of Windows does the job when ours has nothing to show.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips, Relaxed);
        if on && !self.gone && (g.win_key || g.alt_tab || g.media_keys || clips) {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
        if on && g.replace_taskbar {
            taskbar::hide();
            self.after(Tick::Cover, 500);
            // Better before there is a tray host of ours in between, but not at any price.
            taskbar::finish(Duration::from_millis(300));
            tray::start(self.link.post(Msg::Tray));
        } else if on {
            tray::stop();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
        }
        self.reserve();
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    pub(super) fn reserve(&mut self) {
        let c = &self.st.cfg;
        wins::FOLLOW.store(c.bar.hide == Hide::Covered, Relaxed);
        let on = c.bar.reserve_space && c.bar.hide == Hide::Never && c.general.replace_taskbar && !self.run.trial;
        for s in &mut self.screens {
            s.reserve(&self.st, on);
        }
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }
    /// Look at the apps again in `ms`, and twice more: Windows takes some seconds to put a new shortcut into its own
    /// list, or to drop one, and does not say when it has.
    pub(super) fn apps_changed(&mut self, ms: u64) {
        self.apps_at = None;
        self.apps_again = vec![10_000, 4000];
        self.later(Tick::Apps, ms);
    }
    pub(super) fn refresh_search(&mut self) {
        if self.panel() != Some(&What::Start) {
            return;
        }
        let q = self.st.draft(Field::Search).to_string();
        if q.trim().is_empty() {
            return;
        }
        let v = crate::search::refresh(&self.st, &q, &self.st.results);
        crate::search::replace(&mut self.st, v);
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    pub(super) fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| smooth_core::tasks::mend(v, &st.shortcuts, &apps);
        let (bar, start) = (st.cfg.bar.pins.as_deref().map(mend), st.cfg.bar.start_pins.as_deref().map(mend));
        st.taskbar_pins = mend(&st.taskbar_pins);
        self.set(|c| (c.bar.pins, c.bar.start_pins) = (bar, start));
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        for w in &list {
            let own = smooth_core::tasks::own_shortcut(&w.aumid, &st.shortcuts, &apps).map(str::to_string);
            let app = || smooth_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone());
            let id = own.or_else(app).unwrap_or_else(|| {
                // A pinned program that is not in the app list goes by its path.
                if !w.exe.is_empty() {
                    w.exe.clone()
                } else {
                    w.aumid.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            smooth_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = smooth_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.contains(":\\") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.names.insert(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            }
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        self.activated();
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Step aside on screens where something covers everything; let go of the keys during games.
    pub fn look_around(&mut self) {
        let front = wins::foreground();
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st));
            if self.st.cfg.bar.hide == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            if [Some(front), top].into_iter().flatten().any(|h| wins::fullscreen(h) == Some(s.m.id)) {
                covered.push(s.m.id);
            }
        }
        let known = |h: isize| {
            let exe = self.st.wins.iter().find(|w| w.hwnd == h).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            exe.contains("\\steamapps\\common\\") || self.st.cfg.games.exes.iter().any(|e| exe.ends_with(&e.to_lowercase())) || wins::listed_game(&exe)
        };
        let aside = self.st.cfg.games.step_aside;
        let game = !covered.is_empty() && {
            let here = wins::fullscreen(front).is_some() && known(front);
            // When the bar goes on working, a look at Start or at another screen does not end the game.
            let there = || {
                let tops = self.screens.iter().filter_map(|s| self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized));
                tops.into_iter().any(|w| wins::fullscreen(w.hwnd).is_some() && known(w.hwnd))
            };
            here || wins::game_running() || !aside && there()
        };
        if game != self.game {
            self.game = game;
            self.play(game);
        }
        let gone = game && aside;
        if gone != self.gone {
            self.gone = gone;
            if gone {
                self.close(false);
                keys::stop();
                // Nobody will say any more that Alt was let go, and the next Alt+Tab would go on with this list.
                self.end_switch();
            } else {
                self.take_over();
            }
            for s in &self.screens {
                s.vanish(gone);
            }
            self.dirty |= topic::CLOCK;
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge; hidden again once the pointer is elsewhere.
            let near = !covered.contains(&m) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None);
            if !near && !busy {
                self.revealed = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        self.covered = covered;
        self.aside();
    }
    /// A game has begun or ended.
    pub(super) fn play(&mut self, on: bool) {
        if on {
            self.missed = 0;
            let mode = power::mode();
            if self.st.cfg.games.performance && mode.is_some_and(|m| m != power::Mode::Performance) {
                self.mode_was = mode;
                power::set_mode(power::Mode::Performance);
            }
            return;
        }
        if let Some(m) = self.mode_was.take() {
            power::set_mode(m);
            self.st.mode = power::mode();
            self.dirty |= topic::POWER;
        }
        let n = std::mem::take(&mut self.missed);
        if n > 0 && self.st.cfg.games.quiet && !self.quiet() {
            self.say(
                &smooth_core::i18n::plural(
                    n,
                    "notification while you were playing",
                    "notifications while you were playing",
                    ["powiadomienie podczas gry", "powiadomienia podczas gry", "powiadomień podczas gry"],
                ),
                tr("They are in the home panel"),
            );
        }
    }
    pub(super) fn every_minute(&mut self) {
        if let Some(s) = self.st.cfg.feeds.keep.seconds() {
            let before = util::now() - s;
            if self.st.stash.older(before) {
                let gone = self.st.stash.expire(before);
                self.forget_pictures(gone);
            }
        }
        if self.st.clip_pause.is_some() && !self.st.clips_paused() {
            self.st.clip_pause = None;
            self.dirty |= topic::LISTS | topic::VIEW;
        }
        if self.st.cfg.look.theme == Theme::Clock {
            let night = self.st.cfg.look.night(smooth_core::date::minutes(self.st.now));
            if self.night.replace(night).is_some_and(|was| was != night) {
                self.look();
                self.restyle();
            }
        }
        // Five minutes away from the computer are a break.
        self.worked = if util::idle_seconds() >= 300 { 0 } else { self.worked + 1 };
        let rest = self.st.cfg.alerts.rest;
        if rest > 0 && self.worked >= rest && !self.quiet() && !self.game {
            self.worked = 0;
            self.say(
                tr("Time for a short break"),
                &smooth_core::i18n::plural(rest as u64, "minute at the computer", "minutes at the computer", ["minuta przy komputerze", "minuty przy komputerze", "minut przy komputerze"]),
            );
        }
    }
    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.covered.contains(&id);
            self.screens[n].keep_off(&self.st, full);
            let s = &self.screens[n];
            let away = full || self.st.cfg.bar.hide == Hide::Always || self.reached.contains(&id);
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| in_the_middle(&p.what));
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // A screenshot preview can float above the pill while the other islands stay hidden.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let side = Side::of(Scene {
                away,
                revealed: self.revealed == Some(id),
                used: panel == Some(false) && !shot || panel.is_none() && menu,
                middle: panel == Some(true) || cargo || self.shown.picker.as_ref().is_some_and(|p| p.monitor == id),
                news: pointed || shot || self.news(full),
            });
            if s.side != side {
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed {
                self.after(Tick::Look, 400);
            }
        }
    }
    /// Has the pill something to say that is worth coming out for? Over a video only the volume is.
    fn news(&self, full: bool) -> bool {
        let (st, now) = (&self.st, Instant::now());
        let secs = Duration::from_secs(st.cfg.alerts.seconds as u64);
        // A code is offered for longer than anyone wants the pill in the way.
        let code = st.code.as_ref().is_some_and(|c| c.until > now && (c.copied || c.until - now + secs > CODE));
        let shot = st.shot.is_some_and(|s| s.until > now);
        st.volume_until.is_some_and(|t| t > now) || !full && (shot || st.toast.as_ref().is_some_and(|t| t.until > now) || code)
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then_some(if self.st.cfg.bar.edge == Edge::Bottom { s.m.y + s.m.h - y } else { y - s.m.y })
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.point(x - s.m.x, 0).0)
    }
    pub fn at_edge(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) <= (6.0 * s.scale).max(4.0))
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    pub(super) fn power(&mut self) {
        let b = power::battery();
        if b != self.st.battery {
            self.st.battery = b;
            self.dirty |= topic::POWER;
        }
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    pub(super) fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && util::idle_seconds() < 180 && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }
}
