//! Full-screen selection window drawn over the frozen desktop. Repaints only what changed.

use crate::capture::{encloses, Frozen, Selection};
use crate::geom::Rect;
use crate::objects::Tree;
use crate::win::*;
use std::cell::RefCell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Drag a rectangle; a plain click takes the window under the pointer.
    Region,
    /// Highlight windows and controls; Ctrl+click collects several.
    Object,
    /// Click takes the control or window under the pointer, dragging draws a rectangle.
    Scroll,
    Freehand,
    /// A frame of preset size that follows the pointer.
    Fixed(i32, i32),
}

pub const CLASS: PCWSTR = w!("RustStoneOverlay");
const ACCENT: u32 = 0xE8482C;
const PICKED: u32 = 0x2C8CE8;
const LINE: i32 = 2;
/// Magnifier at 96 DPI: source pixels per side, zoom, and height of one line of the text below it.
const LOUPE: (i32, i32, i32) = (17, 8, 18);
const DRAG_START: i32 = 4;
const KEYS: [VIRTUAL_KEY; 6] = [VK_ESCAPE, VK_RETURN, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN];

struct State<'a> {
    frozen: &'a Frozen,
    tree: &'a Tree,
    mode: Mode,
    back: Canvas,
    font: Gdi,
    /// Everything below is in window coordinates (screen minus `area` origin).
    area: Rect,
    at: (i32, i32),
    anchor: Option<(i32, i32)>,
    path: Vec<(i32, i32)>,
    picked: Vec<Rect>,
    drawn: Vec<Rect>,
    /// Magnifier zoom and text line height at the system scale.
    zoom: (i32, i32),
    result: Option<Selection>,
    finished: bool,
}

/// Runs the overlay until the user selects something or cancels (Esc, right click).
pub fn pick(frozen: &Frozen, tree: &Tree, mode: Mode) -> Result<Option<Selection>> {
    register_class(CLASS, Some(proc), IDC_CROSS);
    let area = frozen.area;
    // SAFETY: the screen DC is released; the bitmap is owned by the canvas.
    let back = unsafe {
        let screen = GetDC(None);
        let bmp = CreateCompatibleBitmap(screen, area.w, area.h);
        ReleaseDC(None, screen);
        Canvas::new(bmp)?
    };
    // SAFETY: both DCs are valid and at least `area` in size.
    unsafe { BitBlt(back.dc, 0, 0, area.w, area.h, frozen.dc(), 0, 0, SRCCOPY)? };
    let (x, y) = cursor_pos();
    let state = RefCell::new(State {
        frozen,
        tree,
        mode,
        back,
        font: font(scaled(13), 400, "Segoe UI"),
        area,
        at: (x - area.x, y - area.y),
        anchor: None,
        path: Vec::new(),
        picked: Vec::new(),
        drawn: Vec::new(),
        zoom: (scaled(LOUPE.1), scaled(LOUPE.2)),
        result: None,
        finished: false,
    });
    // SAFETY: `state` outlives the window, which is destroyed below before returning; the pointer is cleared first.
    unsafe {
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, CLASS, w!(""), WS_POPUP, area.x, area.y, area.w, area.h, None, None, instance(), None)?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &state as *const _ as isize);
        state.borrow_mut().refresh(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = UpdateWindow(hwnd);
        // Windows may refuse the focus (after a countdown, or while another menu is open).
        // Borrow the few keys the overlay needs, so Esc always works.
        let borrowed = GetForegroundWindow() != hwnd;
        if borrowed {
            for k in KEYS {
                let _ = RegisterHotKey(hwnd, k.0.into(), HOT_KEY_MODIFIERS(0), k.0.into());
            }
        }
        let mut m = MSG::default();
        while !state.borrow().finished {
            if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                PostQuitMessage(m.wParam.0 as i32);
                break;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if borrowed {
            for k in KEYS {
                let _ = UnregisterHotKey(hwnd, k.0.into());
            }
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }
    Ok(state.into_inner().result)
}

/// Where the magnifier goes: beside the pointer, flipped at the monitor's right and bottom edges.
pub fn loupe_place(at: (i32, i32), size: (i32, i32), monitor: &Rect) -> Rect {
    const GAP: i32 = 24;
    let x = if at.0 + GAP + size.0 <= monitor.right() { at.0 + GAP } else { at.0 - GAP - size.0 };
    let y = if at.1 + GAP + size.1 <= monitor.bottom() { at.1 + GAP } else { at.1 - GAP - size.1 };
    Rect::new(x, y, size.0, size.1).moved_inside(monitor)
}

fn frame(r: &Rect) -> [Rect; 4] {
    let l = LINE;
    [
        Rect::new(r.x - l, r.y - l, r.w + 2 * l, l),
        Rect::new(r.x - l, r.bottom(), r.w + 2 * l, l),
        Rect::new(r.x - l, r.y, l, r.h),
        Rect::new(r.right(), r.y, l, r.h),
    ]
}

impl State<'_> {
    fn local(&self) -> Rect {
        Rect::new(0, 0, self.area.w, self.area.h)
    }

    fn to_screen(&self, r: &Rect) -> Rect {
        r.offset(self.area.x, self.area.y)
    }

    /// The rectangle that would be captured now.
    fn current(&self) -> Option<Rect> {
        let under = |r: Option<Rect>| r.map(|r| r.offset(-self.area.x, -self.area.y).intersect(&self.local()));
        let (sx, sy) = (self.at.0 + self.area.x, self.at.1 + self.area.y);
        match (self.mode, self.anchor) {
            (Mode::Region | Mode::Scroll, Some(a)) if self.dragged(a) => Some(Rect::from_points(a, self.at).intersect(&self.local())),
            (Mode::Region, Some(_)) => under(self.tree.window(sx, sy)),
            (Mode::Object | Mode::Scroll, _) => under(self.tree.hit(sx, sy)),
            (Mode::Fixed(w, h), _) => {
                let r = Rect::new(self.at.0 - w / 2, self.at.1 - h / 2, w, h).moved_inside(&self.local());
                Some(r.intersect(&self.local()))
            }
            _ => None,
        }
        .filter(|r| !r.is_empty())
    }

    fn dragged(&self, a: (i32, i32)) -> bool {
        (a.0 - self.at.0).abs() >= DRAG_START || (a.1 - self.at.1).abs() >= DRAG_START
    }

    fn loupe(&self) -> Rect {
        let (n, (zoom, line)) = (LOUPE.0, self.zoom);
        let m = monitor_at(self.at.0 + self.area.x, self.at.1 + self.area.y).0.offset(-self.area.x, -self.area.y);
        loupe_place(self.at, (n * zoom + 2, n * zoom + 2 + line * 2 + 4), &m)
    }

    /// Redraws changed areas in the back buffer and copies just those to the window.
    fn refresh(&mut self, hwnd: HWND) {
        let current = self.current();
        let loupe = self.loupe();
        let cross = matches!(self.mode, Mode::Region) && self.anchor.is_none();
        let mut now: Vec<Rect> = Vec::with_capacity(16);
        if let Some(r) = &current {
            now.extend(frame(r));
        }
        for r in &self.picked {
            now.extend(frame(r));
        }
        if cross {
            now.push(Rect::new(0, self.at.1, self.area.w, 1));
            now.push(Rect::new(self.at.0, 0, 1, self.area.h));
        }
        if let [.., a, b] = self.path[..] {
            let r = Rect::from_points(a, b);
            now.push(Rect::new(r.x - 2, r.y - 2, r.w + 4, r.h + 4));
        }
        now.push(loupe);

        let dc = self.back.dc;
        // SAFETY: all DCs and pens are valid here, and the window DC is released.
        unsafe {
            for r in &self.drawn {
                let _ = BitBlt(dc, r.x, r.y, r.w, r.h, self.frozen.dc(), r.x, r.y, SRCCOPY);
            }
            if cross {
                for r in &now[now.len() - 3..now.len() - 1] {
                    fill(dc, r, ACCENT);
                }
            }
            for r in &self.picked {
                frame(r).iter().for_each(|s| fill(dc, s, PICKED));
            }
            if let Some(r) = &current {
                frame(r).iter().for_each(|s| fill(dc, s, ACCENT));
            }
            if self.path.len() > 1 {
                // Redrawing the line repairs what restoring the magnifier area erased.
                let pts: Vec<POINT> = self.path.iter().map(|&(x, y)| POINT { x, y }).collect();
                let pen = Gdi(CreatePen(PS_SOLID, LINE, bgr(ACCENT)).into());
                let old = SelectObject(dc, pen.0);
                let _ = Polyline(dc, &pts);
                SelectObject(dc, old);
            }
            self.draw_loupe(&loupe, current.as_ref());
            let win = GetDC(hwnd);
            for r in self.drawn.iter().chain(&now) {
                let _ = BitBlt(win, r.x, r.y, r.w, r.h, dc, r.x, r.y, SRCCOPY);
            }
            ReleaseDC(hwnd, win);
        }
        // The freehand line stays on screen, so it is not queued for erasing.
        if self.path.len() > 1 {
            now.remove(now.len() - 2);
        }
        self.drawn = now;
    }

    fn draw_loupe(&self, r: &Rect, current: Option<&Rect>) {
        let (n, (zoom, high)) = (LOUPE.0, self.zoom);
        let dc = self.back.dc;
        fill(dc, r, 0x202020);
        let half = n / 2;
        let size = n * zoom;
        // SAFETY: valid DCs. Pixels beyond the desktop edge stay dark.
        unsafe {
            SetStretchBltMode(dc, COLORONCOLOR);
            let src = Rect::new(self.at.0 - half, self.at.1 - half, n, n);
            let vis = src.intersect(&self.local());
            if !vis.is_empty() {
                let _ = StretchBlt(
                    dc,
                    r.x + 1 + (vis.x - src.x) * zoom,
                    r.y + 1 + (vis.y - src.y) * zoom,
                    vis.w * zoom,
                    vis.h * zoom,
                    self.frozen.dc(),
                    vis.x,
                    vis.y,
                    vis.w,
                    vis.h,
                    SRCCOPY,
                );
            }
        }
        let c = Rect::new(r.x + 1 + half * zoom, r.y + 1 + half * zoom, zoom, zoom);
        for s in [Rect::new(c.x - 1, c.y - 1, zoom + 2, 1), Rect::new(c.x - 1, c.bottom(), zoom + 2, 1), Rect::new(c.x - 1, c.y, 1, zoom), Rect::new(c.right(), c.y, 1, zoom)] {
            fill(dc, &s, ACCENT);
        }
        let (sx, sy) = (self.at.0 + self.area.x, self.at.1 + self.area.y);
        let line = |i: i32| Rect::new(r.x + 6, r.y + size + 3 + i * high, r.w - 12, high);
        let size_text = current.map_or_else(|| format!("{sx}, {sy}"), |c| format!("{} × {}", c.w, c.h));
        text(dc, &self.font, 0xFFFFFF, &line(0), DT_LEFT | DT_VCENTER, &size_text);
        text(dc, &self.font, 0xB8B8B8, &line(1), DT_LEFT | DT_VCENTER, &format!("#{:06X}", self.frozen.pixel(sx, sy)));
    }

    fn press(&mut self) {
        self.anchor = Some(self.at);
        if self.mode == Mode::Freehand {
            self.path = vec![self.at];
        }
    }

    fn drag_to(&mut self, at: (i32, i32)) {
        self.at = at;
        if self.mode == Mode::Freehand && self.anchor.is_some() && self.path.last() != Some(&at) {
            self.path.push(at);
        }
    }

    fn release(&mut self, ctrl: bool) {
        if self.anchor.is_none() {
            return;
        }
        let current = self.current();
        self.anchor = None;
        match self.mode {
            Mode::Freehand => {
                let pts: Vec<_> = self.path.iter().map(|p| (p.0 + self.area.x, p.1 + self.area.y)).collect();
                self.path.clear();
                // A stray click or a straight line is not a shape; let the user try again.
                if encloses(&pts) {
                    self.finish(Some(Selection::Freehand(pts)));
                } else {
                    self.drawn = vec![self.local()];
                }
            }
            Mode::Object => {
                let Some(r) = current else { return };
                if ctrl {
                    match self.picked.iter().position(|p| *p == r) {
                        Some(i) => drop(self.picked.remove(i)),
                        None => self.picked.push(r),
                    }
                } else if self.picked.is_empty() {
                    self.finish(Some(Selection::Rect(self.to_screen(&r))));
                } else {
                    if !self.picked.contains(&r) {
                        self.picked.push(r);
                    }
                    self.finish_picked();
                }
            }
            _ => {
                if let Some(r) = current {
                    self.finish(Some(Selection::Rect(self.to_screen(&r))));
                }
            }
        }
    }

    fn finish_picked(&mut self) {
        let v: Vec<Rect> = self.picked.iter().map(|r| self.to_screen(r)).collect();
        self.finish(Some(match v[..] {
            [one] => Selection::Rect(one),
            _ => Selection::Several(v),
        }));
    }

    fn finish(&mut self, result: Option<Selection>) {
        self.result = result;
        self.finished = true;
    }

    fn key(&mut self, vk: VIRTUAL_KEY, shift: bool) {
        let step = if shift { 10 } else { 1 };
        let (dx, dy) = match vk {
            VK_ESCAPE => return self.finish(None),
            VK_RETURN if !self.picked.is_empty() => return self.finish_picked(),
            VK_RETURN if self.anchor.is_some() => return self.release(false),
            VK_RETURN => {
                self.press();
                if self.mode == Mode::Object || matches!(self.mode, Mode::Fixed(..)) {
                    self.release(false);
                }
                return;
            }
            VK_LEFT => (-step, 0),
            VK_RIGHT => (step, 0),
            VK_UP => (0, -step),
            VK_DOWN => (0, step),
            _ => return,
        };
        // Moving the real pointer keeps mouse and keyboard in agreement; a mouse message follows.
        // SAFETY: plain coordinates.
        let _ = unsafe { SetCursorPos(self.at.0 + self.area.x + dx, self.at.1 + self.area.y + dy) };
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the pointer is set by `pick` and cleared before the state goes away.
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<State>).as_ref() };
    // Messages sent from inside our own calls find the state borrowed and need no handling.
    let Some(mut s) = state.and_then(|s| s.try_borrow_mut().ok()) else {
        // SAFETY: default handling with the original arguments.
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    let at = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: paired Begin/EndPaint; the back buffer covers the window.
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                let r = from_win(&ps.rcPaint);
                let _ = BitBlt(dc, r.x, r.y, r.w, r.h, s.back.dc, r.x, r.y, SRCCOPY);
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            if at == s.at {
                return LRESULT(0);
            }
            s.drag_to(at);
        }
        WM_LBUTTONDOWN => {
            s.drag_to(at);
            s.press();
            // SAFETY: our window; capture ends on release or destruction.
            unsafe { SetCapture(hwnd) };
        }
        WM_LBUTTONUP => {
            s.drag_to(at);
            s.release(wp.0 & 8 != 0);
            // SAFETY: no arguments.
            let _ = unsafe { ReleaseCapture() };
        }
        // Right click steps back first, then cancels.
        WM_RBUTTONUP => {
            if s.anchor.take().is_some() || !s.picked.is_empty() {
                s.path.clear();
                s.picked.clear();
                let all = s.local();
                s.drawn = vec![all];
            } else {
                s.finish(None);
            }
        }
        WM_KEYDOWN | WM_HOTKEY => {
            // SAFETY: no pointers involved.
            let shift = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
            s.key(VIRTUAL_KEY(wp.0 as u16), shift);
        }
        // The window already spans every monitor; it must keep its size when scales differ.
        WM_DPICHANGED => return LRESULT(0),
        WM_CLOSE => s.finish(None),
        // SAFETY: default handling with the original arguments.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    if !s.finished {
        s.refresh(hwnd);
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loupe_stays_on_the_monitor() {
        let m = Rect::new(-1920, 0, 1920, 1080);
        for at in [(-1920, 0), (-1, 1079), (-900, 500), (-1, 0), (-1920, 1079)] {
            let r = loupe_place(at, (138, 178), &m);
            assert_eq!(r.intersect(&m), r, "{at:?}");
            assert!(!r.contains(at.0, at.1), "covers the pointer at {at:?}");
        }
    }
}
