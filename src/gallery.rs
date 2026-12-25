//! A small pop-up of pictures to choose from: emoji and colours.

use crate::capture::Image;
use crate::bars::PALETTE;
use crate::geom::Rect;
use crate::look::{plate, theme};
use crate::shapes::Plus;
use crate::win::*;
use std::cell::RefCell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStoneGallery");

pub const EMOJI: [&str; 60] = [
    "👍", "👎", "👌", "👏", "🙏", "💪", "👉", "👈", "👆", "👇", "✌️", "👀",
    "😀", "😂", "😊", "😍", "😎", "🤔", "😮", "😢", "😡", "😱", "🥳", "😴",
    "✅", "❌", "❗", "❓", "⚠️", "⛔", "🚫", "💯", "🔴", "🟡", "🟢", "🔵",
    "⭐", "❤️", "🔥", "💡", "🎯", "🎉", "🏆", "📌", "📍", "🔍", "🔒", "🔑",
    "🐞", "🔧", "⚙️", "🚀", "💻", "📱", "📁", "📷", "📝", "📅", "⏰", "💰",
];

struct Popup {
    sheet: Image,
    cells: Vec<Rect>,
    hot: Option<usize>,
    /// Set once the button is pressed in here: the release of the click that opened it chooses nothing.
    armed: bool,
    /// Set when it is over; the inner value is the choice.
    done: Option<Option<usize>>,
}

thread_local! {
    static POPUP: RefCell<Option<Popup>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Popup) -> R) -> Option<R> {
    POPUP.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

/// Height of the title above the cells.
pub fn title_height() -> i32 {
    scaled(34)
}

/// Shows cells to choose from, in a field of the given size below a title. `draw` paints them all: the whole picture
/// and the place of each cell in it.
pub fn choose(owner: HWND, at: (i32, i32), title: &str, size: (i32, i32), cells: &[Rect], draw: impl FnOnce(&mut Image, &[Rect])) -> Option<usize> {
    let (t, high) = (theme(), title_height());
    let mut sheet = Image::new(size.0, size.1 + high).ok()?;
    let all = Rect::new(0, 0, sheet.w, sheet.h);
    fill(sheet.dc(), &all, t.surface);
    let cells: Vec<Rect> = cells.iter().map(|r| r.offset(0, high)).collect();
    let bold = font(scaled(12), 700, "Segoe UI");
    text(sheet.dc(), &bold, t.ink, &Rect::new(scaled(10), 0, size.0 - scaled(20), high - 1), DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS, title);
    fill(sheet.dc(), &Rect::new(scaled(10), high - 1, size.0 - scaled(20), 1), t.line);
    draw(&mut sheet, &cells);
    crate::shapes::outline(sheet.dc(), &all, 1, t.control);
    let work = monitor_at(at.0, at.1).1;
    let place = Rect::new(at.0, at.1, all.w, all.h).moved_inside(&work);
    register_class(CLASS, Some(proc), IDC_ARROW);
    POPUP.set(Some(Popup { sheet, cells, hot: None, armed: false, done: None }));
    // SAFETY: a window of this thread with its own message loop; it is gone before the function returns.
    unsafe {
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, CLASS, None, WS_POPUP, place.x, place.y, place.w, place.h, owner, None, instance(), None).ok()?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetCapture(hwnd);
        // It never becomes the active window, so nothing tells it when the user goes to another program.
        let front = GetForegroundWindow();
        SetTimer(hwnd, 1, 150, None);
        let mut m = MSG::default();
        while with(|p| p.done.is_none()) == Some(true) {
            if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                PostQuitMessage(0);
                break;
            }
            if m.message == WM_TIMER && GetForegroundWindow() != front {
                break;
            }
            // Keys go to the window with the focus, which is still the owner.
            if m.message == WM_KEYDOWN {
                if m.wParam.0 == VK_ESCAPE.0 as usize {
                    break;
                }
                continue;
            }
            DispatchMessageW(&m);
        }
        let choice = with(|p| p.done.take().flatten()).flatten();
        // Marks the end first: losing the capture must not count as a second answer.
        with(|p| p.done = Some(None));
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
        POPUP.set(None);
        choice
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let over = |p: &Popup| p.cells.iter().position(|r| r.contains(x, y));
    // SAFETY: standard message handling for our own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                with(|p| {
                    let _ = BitBlt(dc, 0, 0, p.sheet.w, p.sheet.h, p.sheet.dc(), 0, 0, SRCCOPY);
                    if let Some(r) = p.hot.and_then(|i| p.cells.get(i)) {
                        crate::shapes::outline(dc, r, scaled(2), theme().edge);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
            }
            WM_MOUSEMOVE => {
                let changed = with(|p| {
                    let hot = over(p);
                    std::mem::replace(&mut p.hot, hot) != hot
                });
                if changed == Some(true) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            // A press outside closes it, a click on a cell chooses.
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                with(|p| {
                    // Title and gaps belong to it, too.
                    if !Rect::new(0, 0, p.sheet.w, p.sheet.h).contains(x, y) {
                        p.done = Some(None);
                    }
                    p.armed = true;
                });
            }
            WM_LBUTTONUP => {
                with(|p| {
                    if let Some(i) = over(p).filter(|_| p.armed) {
                        p.done = Some(Some(i));
                    }
                });
            }
            WM_CAPTURECHANGED => {
                with(|p| p.done.get_or_insert(None).is_some());
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

/// What was picked from the palette.
pub enum Pick {
    /// 0xRRGGBB, or -1 for none.
    Color(i32),
    /// The colour should come from the picture.
    Dropper,
}

/// Colours to choose from, with ways to any other. `none` offers no colour as well.
pub fn palette(owner: HWND, at: (i32, i32), now: i32, none: bool) -> Option<Pick> {
    let s = scaled;
    let (w, h, gap, pad) = (s(32), s(22), s(5), s(10));
    let across = 6 * w + 5 * gap;
    let mut cells: Vec<Rect> = (0..24).map(|i| Rect::new(pad + i % 6 * (w + gap), pad + i / 6 * (h + gap), w, h)).collect();
    let hex = if now < 0 { "HEX...".to_string() } else { format!("#{now:06X}") };
    let mut words = vec![hex.as_str(), tr("Hút màu", "Dropper"), tr("Khác...", "Other...")];
    if none {
        words.push(tr("Không màu", "No colour"));
    }
    let y = pad + 4 * (h + gap) + s(3);
    let third = (across - 2 * gap) / 3;
    cells.extend((0..3).map(|i| Rect::new(pad + i * (third + gap), y, third, s(24))));
    if none {
        cells.push(Rect::new(pad, y + s(24) + gap, across, s(24)));
    }
    let high = cells.last().map_or(0, |r| r.bottom()) + pad;
    let i = choose(owner, at, tr("Bảng màu", "Colours"), (across + 2 * pad, high), &cells, |sheet, cells| {
        let t = theme();
        let g = Plus::on(sheet.dc());
        for (r, c) in cells.iter().zip(PALETTE) {
            if c as i32 == now {
                plate(&g, &Rect::new(r.x - s(2), r.y - s(2), r.w + s(4), r.h + s(4)), s(4), Some(t.edge), None);
                plate(&g, &Rect::new(r.x - s(1), r.y - s(1), r.w + s(2), r.h + s(2)), s(3), Some(t.surface), None);
            }
            plate(&g, r, s(3), Some(c), Some((t.control, 1)));
        }
        for r in &cells[24..] {
            plate(&g, r, s(4), Some(t.app), Some((t.control, 1)));
        }
        drop(g);
        let f = font(s(12), 400, "Segoe UI");
        for (r, s) in cells[24..].iter().zip(&words) {
            text(sheet.dc(), &f, t.ink, r, DT_CENTER | DT_VCENTER | DT_END_ELLIPSIS, s);
        }
    })?;
    match i {
        0..24 => Some(Pick::Color(PALETTE[i] as i32)),
        24 => crate::form::ask_hex(owner, now.max(0) as u32).map(|c| Pick::Color(c as i32)),
        25 => Some(Pick::Dropper),
        26 => crate::form::ask_color(owner, now.max(0) as u32).map(|c| Pick::Color(c as i32)),
        _ => Some(Pick::Color(-1)),
    }
}

/// Draws emoji in colour, one in the middle of each cell; GDI can only do outlines.
pub fn emoji(out: &Image, cells: &[(Rect, &str)], px: f32) -> Result<()> {
    // SAFETY: factories and target live only here; the DC belongs to `out` and outlives the target.
    unsafe {
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
        let format = write.CreateTextFormat(w!("Segoe UI Emoji"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, px, w!(""))?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            // One unit is one pixel, whatever the screen.
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        })?;
        target.BindDC(out.dc(), &RECT { left: 0, top: 0, right: out.w, bottom: out.h })?;
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.12, g: 0.12, b: 0.12, a: 1.0 }, None)?;
        target.BeginDraw();
        for (r, s) in cells {
            let words: Vec<u16> = s.encode_utf16().collect();
            let r = D2D_RECT_F { left: r.x as f32, top: r.y as f32, right: r.right() as f32, bottom: r.bottom() as f32 };
            target.DrawText(&words, &format, &r, &brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        }
        target.EndDraw(None, None)
    }
}

/// One emoji as a transparent picture.
pub fn emoji_picture(s: &str, side: i32) -> Option<crate::doc::Pixels> {
    let i = Image::new(side, side).ok()?;
    emoji(&i, &[(Rect::new(0, 0, side, side), s)], side as f32 * 0.74).ok()?;
    Some(crate::doc::Pixels(std::rc::Rc::new((i.bits().to_vec(), side, side))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_have_colour_and_transparency() {
        let p = emoji_picture("🔴", 64).unwrap();
        let at = |x: usize, y: usize| &p.0 .0[(y * 64 + x) * 4..][..4];
        assert_eq!(at(0, 0), [0; 4]);
        let c = at(32, 34);
        assert!(c[3] == 255 && c[2] > c[0] + 60, "red in the middle: {c:?}");
    }
}
