//! About, licence and shortcuts: small windows that only show something.

use crate::geom::Rect;
use crate::look::{self, theme};
use crate::win::*;
use crate::{app, form};
use std::cell::Cell;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{SetWindowTheme, DRAWITEMSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStoneAbout");
pub const LICENSE: i32 = 10;
const EM_SETTABSTOPS: u32 = 0xCB;

pub enum Page {
    About,
    License,
    /// Lines "name, tab, key".
    Keys(String),
}

thread_local! {
    /// Button pressed since the loop last looked.
    static PRESSED: Cell<i32> = const { Cell::new(0) };
}

/// Child process: `--about`.
pub fn child() -> i32 {
    look::set_theme(app::load_settings().dark);
    show(HWND::default(), &Page::About);
    0
}

pub fn license_text() -> String {
    format!("{}\n\n{}", include_str!("../LICENSE").trim(), include_str!("../THIRD-PARTY.txt").trim())
}

/// Returns when the user closes the window. The owner, if any, waits.
pub fn show(owner: HWND, page: &Page) {
    register_class(CLASS, Some(proc), IDC_ARROW);
    let (title, body, size) = match page {
        Page::About => (tr("Giới thiệu", "About"), None, (400, 212)),
        Page::License => (tr("Giấy phép", "Licence"), Some(license_text()), (560, 460)),
        Page::Keys(s) => (tr("Phím tắt", "Shortcuts"), Some(s.clone()), (440, 520)),
    };
    let f = font(scaled(12), 400, "Segoe UI");
    // SAFETY: a window of this thread with its own message loop, destroyed before the function returns.
    unsafe {
        let style = WS_CAPTION | WS_SYSMENU | WS_POPUP | WS_CLIPCHILDREN;
        let mut r = RECT { left: 0, top: 0, right: scaled(size.0), bottom: scaled(size.1) };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let (x, y) = cursor_pos();
        let mut o = RECT::default();
        let over = if GetWindowRect(owner, &mut o).is_ok() { from_win(&o) } else { monitor_at(x, y).1 };
        let work = monitor_at(over.x + over.w / 2, over.y + over.h / 2).1;
        let (w, h) = (r.right - r.left, (r.bottom - r.top).min(work.h));
        let at = Rect::new(over.x + (over.w - w) / 2, over.y + (over.h - h) / 2, w, h).moved_inside(&work);
        let made = CreateWindowExW(WS_EX_CONTROLPARENT | WS_EX_DLGMODALFRAME, CLASS, &HSTRING::from(title), style, at.x, at.y, w, h, owner, None, instance(), None);
        let Ok(hwnd) = made else { return };
        look::frame(hwnd);
        let _ = GetClientRect(hwnd, &mut r);
        let (cw, ch) = (r.right, r.bottom);
        let add = |class: PCWSTR, words: &str, style: u32, id: i32, r: Rect| {
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style);
            let c = CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from(words), style, r.x, r.y, r.w, r.h, hwnd, HMENU(id as isize as *mut _), instance(), None).unwrap_or_default();
            SendMessageW(c, WM_SETFONT, WPARAM(f.0 .0 as usize), LPARAM(0));
            c
        };
        if let Some(body) = &body {
            let style = WS_VSCROLL.0 | WS_TABSTOP.0 | (ES_MULTILINE | ES_READONLY) as u32;
            let e = add(w!("EDIT"), &body.replace('\n', "\r\n"), style, 20, Rect::new(scaled(16), scaled(12), cw - scaled(20), ch - scaled(66)));
            SendMessageW(e, EM_SETTABSTOPS, WPARAM(1), LPARAM(&170i32 as *const i32 as isize));
            if theme().dark {
                let _ = SetWindowTheme(e, w!("DarkMode_Explorer"), None);
            }
        }
        let button = |words: &str, id: i32, right: i32| add(w!("BUTTON"), words, WS_TABSTOP.0 | BS_OWNERDRAW as u32, id, Rect::new(right - scaled(98), ch - scaled(44), scaled(98), scaled(30)));
        let close = button(tr("Đóng", "Close"), IDOK.0, cw - scaled(14));
        if matches!(page, Page::About) {
            button(tr("Giấy phép", "Licence"), LICENSE, cw - scaled(122));
        }
        PRESSED.set(0);
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(close);
        let mut m = MSG::default();
        loop {
            match PRESSED.replace(0) {
                0 => {}
                LICENSE => {
                    show(hwnd, &Page::License);
                    PRESSED.set(0);
                }
                _ => break,
            }
            if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                PostQuitMessage(0);
                break;
            }
            if m.message == WM_KEYDOWN && m.wParam.0 == VK_RETURN.0 as usize && GetDlgCtrlID(m.hwnd) == LICENSE {
                PRESSED.set(LICENSE);
                continue;
            }
            if !IsDialogMessageW(hwnd, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        // The owner first, or Windows would bring another program to the front.
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
    }
    drop(f);
}

fn paint(dc: HDC, hwnd: HWND) {
    let t = theme();
    let mut r = RECT::default();
    // SAFETY: our own window and a shared icon.
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
        fill(dc, &from_win(&r), t.surface);
        // Only the first page has nothing but buttons in it.
        if GetDlgItem(hwnd, LICENSE).is_err() {
            return;
        }
        let side = scaled(48);
        let _ = DrawIconEx(dc, scaled(20), scaled(20), icon(SM_CXICON), side, side, 0, None, DI_NORMAL);
    }
    let (x, w) = (scaled(84), r.right - scaled(100));
    let say = |y: i32, h: i32, size: i32, weight: i32, rgb: u32, s: &str| {
        text(dc, &font(scaled(size), weight, "Segoe UI"), rgb, &Rect::new(x, scaled(y), w, scaled(h)), DT_LEFT | DT_END_ELLIPSIS, s);
    };
    say(16, 28, 19, 700, t.ink, "RustStone Capture");
    say(44, 20, 12, 400, t.soft, &format!("{} {}", tr("Phiên bản", "Version"), env!("CARGO_PKG_VERSION")));
    say(76, 20, 12, 400, t.ink, tr("Chụp màn hình và chú thích ảnh cho Windows.", "Screen capture and annotation for Windows."));
    say(94, 20, 12, 400, t.ink, tr("Nhẹ, nhanh, không gửi gì ra ngoài.", "Light, fast, and sends nothing anywhere."));
    say(122, 20, 12, 400, t.soft, tr("© 2026 RustStone. Giữ mọi quyền.", "© 2026 RustStone. All rights reserved."));
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: standard message handling for our own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                paint(BeginPaint(hwnd, &mut ps), hwnd);
                let _ = EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_DRAWITEM => form::draw_button(&*(lp.0 as *const DRAWITEMSTRUCT)),
            WM_CTLCOLORSTATIC => {
                let dc = HDC(wp.0 as *mut _);
                SetTextColor(dc, bgr(theme().ink));
                SetBkColor(dc, bgr(theme().surface));
                SetDCBrushColor(dc, bgr(theme().surface));
                return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
            }
            WM_COMMAND if matches!(wp.0 as i32, 1 | 2 | LICENSE) => PRESSED.set(wp.0 as i32),
            WM_CLOSE => PRESSED.set(IDCANCEL.0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}
