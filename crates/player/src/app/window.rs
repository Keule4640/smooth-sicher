//! The window itself: what Windows says to it, and its size and place.
use super::*;

pub(super) unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
                if c.dwData == PATHS && c.cbData < 1 << 20 && !LEAVING.get() {
                    let raw: &[u8] = if c.lpData.is_null() || c.cbData == 0 { &[] } else { std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize) };
                    let b: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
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

/// What Windows adds around the window: round corners, a thin line and a shadow. Over a whole screen
/// all of that would be a margin.
pub(super) unsafe fn framed(w: HWND, on: bool) {
    unsafe {
        let round = if on { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
        let _ = DwmSetWindowAttribute(w, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
        let line = if on { DWMWA_COLOR_DEFAULT } else { DWMWA_COLOR_NONE };
        let _ = DwmSetWindowAttribute(w, DWMWA_BORDER_COLOR, &line as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(w, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: on as i32 });
    }
}

impl App {
    /// In front of everything, or among the others again. A film that fills the screen lies over the
    /// bar of Smooth too, but only while somebody is watching it.
    pub(super) fn raise(&self) {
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
    pub(super) fn toggle_full(&mut self) {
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
    pub(super) fn refit(&mut self) {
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
    pub(super) fn toggle_mini(&mut self) {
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
}
