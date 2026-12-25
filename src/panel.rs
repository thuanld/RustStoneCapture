//! Capture Panel: a small floating toolbar that never appears in captures.

use crate::app::{self, Action};
use crate::geom::Rect;
use crate::look::{self, theme};
use crate::win::*;
use std::cell::Cell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStonePanel");
/// Sizes at 96 DPI: grip width, button side, label height.
const GRIP: i32 = 16;
const SIDE: i32 = 36;
const LABEL: i32 = 22;
/// A line stands before these buttons, with this much room.
const BREAKS: [usize; 3] = [2, 5, 8];
const GAP: i32 = 9;
/// What stays visible of a folded panel, and how long it waits before folding.
const STRIP: i32 = 4;
const FOLD_TIMER: usize = 1;
const FOLD_MS: u32 = 1200;

thread_local! {
    static HOT: Cell<Option<usize>> = const { Cell::new(None) };
    static FOLDED: Cell<bool> = const { Cell::new(false) };
}

/// Actions on the panel, in display order.
pub const BUTTONS: [Action; 10] = [
    Action::Window,
    Action::Object,
    Action::Region,
    Action::Freehand,
    Action::Fixed,
    Action::Fullscreen,
    Action::Scroll,
    Action::Repeat,
    Action::Menu,
    Action::HidePanel,
];

fn scale(hwnd: HWND, v: i32) -> i32 {
    // SAFETY: valid window handle.
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96) as i32;
    v * dpi / 96
}

fn button(hwnd: HWND, i: usize) -> Rect {
    let side = scale(hwnd, SIDE);
    let gaps = BREAKS.iter().filter(|b| **b <= i).count() as i32;
    Rect::new(1 + scale(hwnd, GRIP) + i as i32 * side + gaps * scale(hwnd, GAP), 1 + scale(hwnd, 2), side, side)
}

fn size(hwnd: HWND) -> (i32, i32) {
    let last = button(hwnd, BUTTONS.len() - 1);
    (last.right() + scale(hwnd, 5) + 1, last.bottom() + scale(hwnd, 2 + LABEL) + 1)
}

pub fn create(at: Option<(i32, i32)>) -> Result<HWND> {
    register_class(CLASS, Some(proc), IDC_ARROW);
    // SAFETY: standard window creation; it lives until the process ends.
    unsafe {
        let (x, y) = at.unwrap_or((0, 0));
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, w!("RustStone"), WS_POPUP, x, y, 10, 10, None, None, instance(), None)?;
        hide_from_capture(hwnd);
        restyle(hwnd);
        place(hwnd, at);
        Ok(hwnd)
    }
}

/// Takes over the colours of the settings or of Windows, and shows what else has changed.
pub fn restyle(hwnd: HWND) {
    look::set_theme(app::dark());
    let t = theme();
    look::round(hwnd, if FOLDED.get() { t.accent } else { t.control });
    // SAFETY: our own window.
    let _ = unsafe { InvalidateRect(hwnd, None, false) };
}

/// Applies the size for the current DPI and keeps the panel on a visible monitor.
fn place(hwnd: HWND, at: Option<(i32, i32)>) {
    let (w, h) = size(hwnd);
    let work = at.map_or_else(|| monitor_at(0, 0).1, |(x, y)| monitor_at(x + w / 2, y + h / 2).1);
    let (x, y) = at.unwrap_or((work.x + (work.w - w) / 2, work.y));
    let r = Rect::new(x, y, w, h).moved_inside(&work);
    // SAFETY: our own window.
    let _ = unsafe { SetWindowPos(hwnd, HWND_TOPMOST, r.x, r.y, r.w, r.h, SWP_NOACTIVATE) };
    FOLDED.set(false);
    settle(hwnd);
}

/// Shows the whole panel and, if it sits at the top edge, starts the wait before folding.
/// The timer runs only for that wait.
pub fn settle(hwnd: HWND) {
    fold(hwnd, false);
    let (x, y) = position(hwnd);
    let docked = y <= monitor_at(x + size(hwnd).0 / 2, y).1.y;
    // SAFETY: our own window and timer.
    unsafe {
        if docked && app::auto_hide() {
            SetTimer(hwnd, FOLD_TIMER, FOLD_MS, None);
        } else {
            let _ = KillTimer(hwnd, FOLD_TIMER);
        }
    }
}

/// Folding shrinks the window to a strip, so nothing slides onto a monitor above.
fn fold(hwnd: HWND, on: bool) {
    if FOLDED.replace(on) == on {
        return;
    }
    let (w, h) = size(hwnd);
    let h = if on { scale(hwnd, STRIP) } else { h };
    // SAFETY: our own window.
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    restyle(hwnd);
}

fn under_pointer(hwnd: HWND) -> bool {
    let mut r = RECT::default();
    let (x, y) = cursor_pos();
    // SAFETY: `r` outlives the call.
    unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() && from_win(&r).contains(x, y)
}

pub fn show(hwnd: HWND, on: bool) {
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    if on {
        settle(hwnd);
    }
}

pub fn position(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    // SAFETY: `r` outlives the call.
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    (r.left, r.top)
}

fn at_point(hwnd: HWND, lp: LPARAM) -> Option<usize> {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    (0..BUTTONS.len()).find(|&i| button(hwnd, i).contains(x, y))
}

fn set_hot(hwnd: HWND, hot: Option<usize>) {
    if HOT.replace(hot) != hot {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(hwnd, None, false) };
    }
}

pub fn paint(hwnd: HWND, dc: HDC) {
    let ((w, h), hot, t) = (size(hwnd), HOT.get(), theme());
    let px = |v| scale(hwnd, v);
    if FOLDED.get() {
        return fill(dc, &Rect::new(0, 0, w, h), t.accent);
    }
    fill(dc, &Rect::new(0, 0, w, h), t.control);
    fill(dc, &Rect::new(1, 1, w - 2, h - 2), t.app);
    let first = button(hwnd, 0);
    let dot = px(3);
    for i in 0..6 {
        let (col, row) = (i % 2, i / 2);
        look::plain_plate(dc, &Rect::new(px(6) + col * px(5), first.y + first.h / 2 - px(7) + row * px(6), dot, dot), dot / 2, t.off);
    }
    for (i, a) in BUTTONS.iter().enumerate() {
        let r = button(hwnd, i);
        if BREAKS.contains(&i) {
            fill(dc, &Rect::new(r.x - px(GAP) / 2 - 1, r.y + px(8), 1, r.h - px(16)), t.line);
        }
        let on = hot == Some(i);
        if on {
            let face = Rect::new(r.x + px(2), r.y + px(2), r.w - px(5), r.h - px(5));
            look::plain_plate(dc, &face.offset(px(2), px(2)), px(4), t.edge);
            look::plain_plate(dc, &face, px(4), t.edge);
            look::plain_plate(dc, &Rect::new(face.x + 1, face.y + 1, face.w - 2, face.h - 2), px(4), t.active);
        }
        let side = px(20);
        let by = i32::from(on);
        let at = Rect::new(r.x + (r.w - side) / 2 - by, r.y + (r.h - side) / 2 - by, side, side);
        look::plain_icon(dc, a.icon(), &at, if on { t.accent_ink } else { t.ink });
    }
    let label = Rect::new(1, h - 1 - px(LABEL), w - 2, px(LABEL));
    fill(dc, &label, t.surface);
    fill(dc, &Rect::new(label.x, label.y, label.w, 1), t.line);
    let side = px(6);
    look::plain_plate(dc, &Rect::new(px(9), label.y + (label.h - side) / 2, side, side), side / 2, t.accent);
    let line = Rect::new(px(21), label.y, w - px(29), label.h);
    // Under the pointer: what the button does, with its key at the right.
    let (words, key) = hot.map_or_else(|| (app::status_line(), String::new()), |i| app::describe(BUTTONS[i]));
    let f = font(px(11), 400, "Segoe UI");
    text(dc, &f, if hot.is_some() { t.ink } else { t.soft }, &line, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS, &words);
    text(dc, &f, t.soft, &line, DT_RIGHT | DT_VCENTER, &key);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: standard message handling for our own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let (w, h) = size(hwnd);
                if let Ok(c) = Canvas::new(CreateCompatibleBitmap(dc, w, h)) {
                    paint(hwnd, c.dc);
                    let _ = BitBlt(dc, 0, 0, w, h, c.dc, 0, 0, SRCCOPY);
                }
                let _ = EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE => {
                fold(hwnd, false);
                set_hot(hwnd, at_point(hwnd, lp));
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            WM_MOUSELEAVE => {
                set_hot(hwnd, None);
                settle(hwnd);
            }
            WM_TIMER if wp.0 == FOLD_TIMER => {
                let _ = KillTimer(hwnd, FOLD_TIMER);
                // Under the pointer it stays open; leaving starts the wait again.
                if !under_pointer(hwnd) {
                    fold(hwnd, true);
                }
            }
            WM_LBUTTONDOWN if at_point(hwnd, lp).is_none() => {
                // Anywhere outside the buttons drags the panel.
                let _ = ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                app::panel_moved(position(hwnd));
                settle(hwnd);
            }
            WM_LBUTTONUP => {
                if let Some(i) = at_point(hwnd, lp) {
                    set_hot(hwnd, None);
                    app::post(BUTTONS[i]);
                }
            }
            WM_RBUTTONUP => app::post(Action::Menu),
            // Windows changed between light and dark.
            WM_SETTINGCHANGE => restyle(hwnd),
            WM_DPICHANGED | WM_DISPLAYCHANGE => place(hwnd, Some(position(hwnd))),
            WM_CLOSE => app::post(Action::HidePanel),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}
