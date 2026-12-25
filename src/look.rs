//! Colours, icons, menus and window frame after the design in docs/design.

use crate::geom::Rect;
use crate::shapes::{Line, Plus};
use crate::win::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Theme {
    pub dark: bool,
    /// Bars.
    pub app: u32,
    /// Property bar, buttons, pop-ups.
    pub surface: u32,
    /// Around the picture.
    pub canvas: u32,
    pub hover: u32,
    pub active: u32,
    /// Between bars and groups.
    pub line: u32,
    /// Around buttons.
    pub control: u32,
    /// Around what is selected, and its flat shadow.
    pub edge: u32,
    pub ink: u32,
    pub soft: u32,
    pub off: u32,
    pub accent: u32,
    pub accent_ink: u32,
    pub badge: u32,
    pub badge_ink: u32,
    /// Flat shadow of the main button.
    pub drop: u32,
    /// Around the picture itself.
    pub frame: u32,
}

const LIGHT: Theme = Theme {
    dark: false, app: 0xFAF9F6, surface: 0xFFFFFF, canvas: 0xEDEAF6, hover: 0xF0ECF9, active: 0xEDE9FE, line: 0xDCD8EA, control: 0xC3BDDD,
    edge: 0x5B21B6, ink: 0x171521, soft: 0x524C6B, off: 0x9B95B2, accent: 0x5B21B6, accent_ink: 0x4C1D95, badge: 0xD9F99D, badge_ink: 0x1A2E05,
    drop: 0x171521, frame: 0x9B95B2,
};
const DARK: Theme = Theme {
    dark: true, app: 0x13111C, surface: 0x1D1A2B, canvas: 0x0D0B14, hover: 0x28243A, active: 0x2E234D, line: 0x2F2A42, control: 0x443E5E,
    edge: 0xC4B5FD, ink: 0xF2F0FA, soft: 0xABA4C4, off: 0x5E5875, accent: 0x6D28D9, accent_ink: 0xDDD6FE, badge: 0x365314, badge_ink: 0xECFCCB,
    drop: 0x000000, frame: 0x443E5E,
};

/// Text on the accent colour.
pub const ON_ACCENT: u32 = 0xFFFFFF;

/// 0 light, 1 dark.
static NOW: AtomicU8 = AtomicU8::new(0);

pub fn theme() -> &'static Theme {
    if NOW.load(Ordering::Relaxed) == 0 { &LIGHT } else { &DARK }
}

/// What the user picked, or without a choice what Windows uses for its apps.
pub fn set_theme(dark: Option<bool>) {
    let dark = dark.unwrap_or_else(|| {
        let (mut light, mut n) = (1u32, 4u32);
        // SAFETY: a four byte value and its size.
        let _ = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD, None, Some((&mut light as *mut u32).cast()), Some(&mut n),
            )
        };
        light == 0
    });
    NOW.store(dark.into(), Ordering::Relaxed);
}

/// Title bar in the colours of the theme. Windows 10 knows only light and dark.
pub fn frame(hwnd: HWND) {
    let t = theme();
    let set = |what: i32, v: u32| {
        // SAFETY: a four byte value; older versions just refuse.
        let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(what), (&v as *const u32).cast(), 4) };
    };
    set(20, t.dark.into());
    set(35, bgr(t.app).0);
    set(36, bgr(t.ink).0);
}

/// Round corners and a line in the given colour around a window without a title bar. Windows 10 keeps it square.
pub fn round(hwnd: HWND, line: u32) {
    for (what, v) in [(33, 2), (34, bgr(line).0)] {
        // SAFETY: a four byte value; older versions just refuse.
        let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(what), (&v as *const u32).cast(), 4) };
    }
}

// ---- smooth shapes with plain GDI, for the resident process, which must not load GDI+ ----

/// Lets `draw` work on the area at four times its size, then puts it back, so edges come out smooth.
fn smooth(dc: HDC, r: &Rect, draw: impl FnOnce(HDC)) {
    // SAFETY: valid DCs; the large picture is released at the end.
    unsafe {
        let Ok(big) = Canvas::new(CreateCompatibleBitmap(dc, r.w * 4, r.h * 4)) else { return };
        let _ = StretchBlt(big.dc, 0, 0, r.w * 4, r.h * 4, dc, r.x, r.y, r.w, r.h, SRCCOPY);
        draw(big.dc);
        let old = SetStretchBltMode(dc, HALFTONE);
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        let _ = StretchBlt(dc, r.x, r.y, r.w, r.h, big.dc, 0, 0, r.w * 4, r.h * 4, SRCCOPY);
        SetStretchBltMode(dc, STRETCH_BLT_MODE(old));
    }
}

/// `plate` without GDI+.
pub fn plain_plate(dc: HDC, r: &Rect, round: i32, rgb: u32) {
    smooth(dc, r, |big| {
        // SAFETY: stock objects and a valid DC.
        unsafe {
            SelectObject(big, GetStockObject(DC_BRUSH));
            SelectObject(big, GetStockObject(NULL_PEN));
            SetDCBrushColor(big, bgr(rgb));
            let _ = RoundRect(big, 0, 0, r.w * 4 + 1, r.h * 4 + 1, round * 8, round * 8);
        }
    });
}

/// An icon in a square, without GDI+. The paths are those of `Plus::icon`.
pub fn plain_icon(dc: HDC, data: &str, r: &Rect, rgb: u32) {
    let k = r.w as f32 * 4.0 / 20.0;
    smooth(dc, r, |big| {
        for part in data.split('|') {
            let (mark, d) = if let Some(d) = part.strip_prefix('*') { (b'*', d) } else { part.strip_prefix('-').map_or((b' ', part), |d| (b'-', d)) };
            // SAFETY: valid DC; the pen is taken out again before it is deleted.
            unsafe {
                let _ = BeginPath(big);
                let starts: Vec<usize> = d.bytes().enumerate().filter(|(_, b)| b.is_ascii_alphabetic()).map(|(i, _)| i).collect();
                for (n, &i) in starts.iter().enumerate() {
                    let v: Vec<i32> = d[i + 1..starts.get(n + 1).copied().unwrap_or(d.len())].split_whitespace().filter_map(|n| n.parse::<f32>().ok()).map(|v| (v * k).round() as i32).collect();
                    let p: Vec<POINT> = v.chunks_exact(2).map(|c| POINT { x: c[0], y: c[1] }).collect();
                    match (d.as_bytes()[i], &p[..]) {
                        (b'M', [a]) => _ = MoveToEx(big, a.x, a.y, None),
                        (b'L', [a]) => _ = LineTo(big, a.x, a.y),
                        (b'C', [_, _, _]) => _ = PolyBezierTo(big, &p),
                        _ => _ = CloseFigure(big),
                    }
                }
                let _ = EndPath(big);
                if mark == b'*' {
                    SelectObject(big, GetStockObject(DC_BRUSH));
                    SetDCBrushColor(big, bgr(rgb));
                    let _ = FillPath(big);
                    continue;
                }
                // Thinner than with GDI+: averaging down makes lines look heavier.
                let width = k;
                let brush = LOGBRUSH { lbStyle: BS_SOLID, lbColor: bgr(rgb), lbHatch: 0 };
                let dashes = [(width * 1.6) as u32, (width * 2.2) as u32];
                let (style, dashes) = if mark == b'-' { (PS_USERSTYLE, Some(&dashes[..])) } else { (PS_SOLID, None) };
                let pen = Gdi(ExtCreatePen(PS_GEOMETRIC | style | PS_ENDCAP_ROUND | PS_JOIN_ROUND, width.round() as u32, &brush, dashes).into());
                let old = SelectObject(big, pen.0);
                let _ = StrokePath(big);
                SelectObject(big, old);
            }
        }
    });
}

/// A filled area with round corners, and a line of the given colour and width.
pub fn plate(g: &Plus, r: &Rect, round: i32, fill: Option<u32>, line: Option<(u32, i32)>) {
    let l = Line { width: line.map_or(1, |l| l.1) as f32, smooth: false, dash: 0, round: true };
    g.panel(r, Some(round), fill, line.map(|c| (c.0, &l)));
}

// ---- menus ----

struct Row {
    label: String,
    on: bool,
    /// Nothing to do now.
    off: bool,
}

thread_local! {
    static MENU: RefCell<Vec<Row>> = const { RefCell::new(Vec::new()) };
}

fn small() -> Gdi {
    font(scaled(12), 400, "Segoe UI")
}

pub fn text_width(f: &Gdi, s: &str) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    // SAFETY: the screen DC is released and its font restored.
    unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, f.0);
        let _ = GetTextExtentPoint32W(dc, &w, &mut size);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
    }
    size.cx
}

pub const OFF: char = '\u{1}';

/// Rows of a menu built elsewhere; each item carries its row number as data and is drawn by its owner.
pub fn set_rows(rows: Vec<(String, bool)>) {
    MENU.set(rows.into_iter().map(|(label, on)| Row { label, on, off: false }).collect());
}

/// Shows a menu and returns the index of the chosen row. A row "-" is a line between groups; a tab starts the shortcut; `OFF` in front greys it out.
/// The owner must pass WM_MEASUREITEM and WM_DRAWITEM to the functions below.
pub fn menu(owner: HWND, rows: &[(&str, bool)], at: (i32, i32)) -> Option<usize> {
    MENU.set(rows.iter().map(|(l, on)| Row { label: l.trim_start_matches(OFF).into(), on: *on, off: l.starts_with(OFF) }).collect());
    // SAFETY: menu and brush are released below; rows are found by their number.
    let id = unsafe {
        let menu = CreatePopupMenu().ok()?;
        let back = CreateSolidBrush(bgr(theme().surface));
        let info = MENUINFO { cbSize: std::mem::size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND, hbrBack: back, ..Default::default() };
        let _ = SetMenuInfo(menu, &info);
        for (i, (label, _)) in rows.iter().enumerate() {
            let column = if i > 0 && i % 32 == 0 { MF_MENUBREAK } else { MF_STRING };
            let kind = if *label == "-" { MF_SEPARATOR } else if label.starts_with(OFF) { MF_GRAYED } else { MF_STRING };
            let _ = AppendMenuW(menu, MF_OWNERDRAW | column | kind, i + 1, PCWSTR(std::ptr::without_provenance(i)));
        }
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.0, at.1, 0, owner, None).0;
        let _ = DestroyMenu(menu);
        let _ = DeleteObject(back);
        id as usize
    };
    id.checked_sub(1)
}

pub fn measure_item(m: &mut MEASUREITEMSTRUCT) {
    MENU.with_borrow(|rows| {
        let Some(r) = rows.get(m.itemData) else { return };
        if r.label == "-" {
            (m.itemWidth, m.itemHeight) = (10, scaled(9) as u32);
            return;
        }
        let gap = if r.label.contains('\t') { 24 } else { 0 };
        (m.itemWidth, m.itemHeight) = ((text_width(&small(), &r.label.replace('\t', "")) + scaled(gap + 40)) as u32, scaled(28) as u32);
    });
}

pub fn draw_item(d: &DRAWITEMSTRUCT) {
    draw_row(d);
    // Windows would draw its own black arrow over an item with a menu behind it.
    // SAFETY: the DC of this item only.
    unsafe { ExcludeClipRect(d.hDC, d.rcItem.left, d.rcItem.top, d.rcItem.right, d.rcItem.bottom) };
}

fn draw_row(d: &DRAWITEMSTRUCT) {
    let (t, r) = (theme(), from_win(&d.rcItem));
    MENU.with_borrow(|rows| {
        let Some(row) = rows.get(d.itemData) else { return };
        fill(d.hDC, &r, t.surface);
        if row.label == "-" {
            return fill(d.hDC, &Rect::new(r.x + scaled(8), r.y + r.h / 2, r.w - scaled(16), 1), t.line);
        }
        let picked = d.itemState.0 & ODS_SELECTED.0 != 0;
        if picked {
            fill(d.hDC, &r, t.active);
        }
        let (words, key) = row.label.split_once('\t').unwrap_or((&row.label, ""));
        let ink = if row.off { t.off } else if picked || row.on { t.accent_ink } else { t.ink };
        let line = Rect::new(r.x + scaled(12), r.y, r.w - scaled(24), r.h);
        let f = if row.on { font(scaled(12), 700, "Segoe UI") } else { small() };
        text(d.hDC, &f, ink, &line, DT_LEFT | DT_VCENTER, words);
        text(d.hDC, &small(), if row.on { t.accent_ink } else if row.off { t.off } else { t.soft }, &line, DT_RIGHT | DT_VCENTER, if row.on { "✓" } else { key });
    });
}

/// Icons from the design and, for the capture panel, in the same hand; 20 units wide, as paths for `Plus::icon`.
#[rustfmt::skip]
pub mod icon {
    pub const WINDOW: &str = "M5.5 4.5L14.5 4.5C15.88 4.5 16.5 5.12 16.5 6.5L16.5 13.5C16.5 14.88 15.88 15.5 14.5 15.5L5.5 15.5C4.12 15.5 3.5 14.88 3.5 13.5L3.5 6.5C3.5 5.12 4.12 4.5 5.5 4.5Z|M3.5 8.5L16.5 8.5|M9.5 6L14 6|*M5.1 6C5.1 5.56 5.46 5.2 5.9 5.2C6.34 5.2 6.7 5.56 6.7 6C6.7 6.44 6.34 6.8 5.9 6.8C5.46 6.8 5.1 6.44 5.1 6Z";
    pub const OBJECT: &str = "M3.5 7L3.5 5C3.5 3.9 3.9 3.5 5 3.5L7 3.5|M13 3.5L15 3.5C16.1 3.5 16.5 3.9 16.5 5L16.5 7|M7 16.5L5 16.5C3.9 16.5 3.5 16.1 3.5 15L3.5 13|M8.5 8.5L16.5 11.4L13.4 13.4L11.4 16.5Z";
    pub const LASSO: &str = "M10 3.8C14 3.3 17 5.3 16.8 8.2C16.6 11.4 13.4 12.9 9.6 12.7C5.8 12.5 3.2 10.8 3.3 8.1C3.4 5.7 6 4.3 10 3.8Z|M6.6 12.2C5.2 12.8 5.4 14.6 6.9 14.4C8.3 14.2 7.8 12.6 6.6 12.2C7.6 14 6.8 16.2 4.8 16.8";
    pub const FIXED: &str = "M6 4.5L14 4.5C15.66 4.5 16.5 5.84 16.5 7.5L16.5 12.5C16.5 14.16 15.66 15.5 14 15.5L6 15.5C4.34 15.5 3.5 14.16 3.5 12.5L3.5 7.5C3.5 5.84 4.34 4.5 6 4.5Z|M6 10L14 10|M7.8 8.2L6 10L7.8 11.8|M12.2 8.2L14 10L12.2 11.8";
    pub const SCREEN: &str = "M5.5 3.5L14.5 3.5C15.88 3.5 16.5 4.62 16.5 6L16.5 11C16.5 12.38 15.88 13.5 14.5 13.5L5.5 13.5C4.12 13.5 3.5 12.38 3.5 11L3.5 6C3.5 4.62 4.12 3.5 5.5 3.5Z|M10 13.5L10 16.5|M7 16.5L13 16.5|*M13.4 10.4C13.4 9.96 13.76 9.6 14.2 9.6C14.64 9.6 15 9.96 15 10.4C15 10.84 14.64 11.2 14.2 11.2C13.76 11.2 13.4 10.84 13.4 10.4Z";
    pub const SCROLL: &str = "M7 3.5L13 3.5C14.38 3.5 15.5 4.12 15.5 5.5L15.5 14.5C15.5 15.88 14.38 16.5 13 16.5L7 16.5C5.62 16.5 4.5 15.88 4.5 14.5L4.5 5.5C4.5 4.12 5.62 3.5 7 3.5Z|M10 6.2L10 13.6|M7.6 11.2L10 13.6L12.4 11.2";
    pub const REPEAT: &str = "M16 10C16 13.31 13.31 16 10 16C6.69 16 4 13.31 4 10C4 6.69 6.69 4 10 4C12.2 4 14.1 5.2 15.2 7|M15.6 3.6L15.3 7.1L11.8 6.8|*M9.2 10C9.2 9.56 9.56 9.2 10 9.2C10.44 9.2 10.8 9.56 10.8 10C10.8 10.44 10.44 10.8 10 10.8C9.56 10.8 9.2 10.44 9.2 10Z";
    pub const MENU: &str = "M3 6.5L10 6.5|M14 6.5L17 6.5|M10 6.5C10 5.4 10.9 4.5 12 4.5C13.1 4.5 14 5.4 14 6.5C14 7.6 13.1 8.5 12 8.5C10.9 8.5 10 7.6 10 6.5Z|M3 13.5L6 13.5|M10 13.5L17 13.5|M6 13.5C6 12.4 6.9 11.5 8 11.5C9.1 11.5 10 12.4 10 13.5C10 14.6 9.1 15.5 8 15.5C6.9 15.5 6 14.6 6 13.5Z";
    pub const CLOSE: &str = "M5.5 5.5L14.5 14.5|M14.5 5.5L5.5 14.5";
    pub const IMAGE: &str = "M6 4L14 4C15.66 4 17 5.34 17 7L17 13C17 14.66 15.66 16 14 16L6 16C4.34 16 3 14.66 3 13L3 7C3 5.34 4.34 4 6 4Z|M5.9 8.2C5.9 7.48 6.48 6.9 7.2 6.9C7.92 6.9 8.5 7.48 8.5 8.2C8.5 8.92 7.92 9.5 7.2 9.5C6.48 9.5 5.9 8.92 5.9 8.2Z|M4 14L7.5 10.5L10 13L12.5 10.5L16 14";
    pub const UNDO: &str = "M5 8.5L12.5 8.5C14.71 8.5 16.5 10.29 16.5 12.5C16.5 14.71 14.71 16.5 12.5 16.5L9.5 16.5|M7.5 5.5L4.5 8.5L7.5 11.5|*M14.7 5.5C14.7 5.06 15.06 4.7 15.5 4.7C15.94 4.7 16.3 5.06 16.3 5.5C16.3 5.94 15.94 6.3 15.5 6.3C15.06 6.3 14.7 5.94 14.7 5.5Z";
    pub const REDO: &str = "M15 8.5L7.5 8.5C5.29 8.5 3.5 10.29 3.5 12.5C3.5 14.71 5.29 16.5 7.5 16.5L10.5 16.5|M12.5 5.5L15.5 8.5L12.5 11.5|*M3.7 5.5C3.7 5.06 4.06 4.7 4.5 4.7C4.94 4.7 5.3 5.06 5.3 5.5C5.3 5.94 4.94 6.3 4.5 6.3C4.06 6.3 3.7 5.94 3.7 5.5Z";
    pub const DELETE: &str = "M4.5 6.5L15.5 6.5|M8 6.5L8 4.5C8 3.95 8.45 3.5 9 3.5L11 3.5C11.55 3.5 12 3.95 12 4.5L12 6.5|M8 6.5L12 6.5C13.1 6.5 14 7.4 14 8.5L14 14.5C14 15.6 13.1 16.5 12 16.5L8 16.5C6.9 16.5 6 15.6 6 14.5L6 8.5C6 7.4 6.9 6.5 8 6.5Z|M8.5 9.5L11.5 13.5M11.5 9.5L8.5 13.5";
    pub const COPY: &str = "M9.5 7L14 7C15.38 7 16.5 8.12 16.5 9.5L16.5 14C16.5 15.38 15.38 16.5 14 16.5L9.5 16.5C8.12 16.5 7 15.38 7 14L7 9.5C7 8.12 8.12 7 9.5 7Z|M13 7L13 5C13 3.9 12.1 3 11 3L5 3C3.9 3 3 3.9 3 5L3 11C3 12.1 3.9 13 5 13L7 13|*M10.8 11.8C10.8 11.25 11.25 10.8 11.8 10.8C12.35 10.8 12.8 11.25 12.8 11.8C12.8 12.35 12.35 12.8 11.8 12.8C11.25 12.8 10.8 12.35 10.8 11.8Z";
    pub const SAVE: &str = "M6 3.5L14 3.5C15.38 3.5 16.5 4.62 16.5 6L16.5 14C16.5 15.38 15.38 16.5 14 16.5L6 16.5C4.62 16.5 3.5 15.38 3.5 14L3.5 6C3.5 4.62 4.62 3.5 6 3.5Z|M7 3.5L7 7.5L13 7.5L13 3.5|M7.5 10.5L12.5 10.5C13.05 10.5 13.5 10.95 13.5 11.5L13.5 15.5C13.5 16.05 13.05 16.5 12.5 16.5L7.5 16.5C6.95 16.5 6.5 16.05 6.5 15.5L6.5 11.5C6.5 10.95 6.95 10.5 7.5 10.5Z";
    pub const SAVEAS: &str = "M6 3.5L12 3.5C13.38 3.5 14.5 4.62 14.5 6L14.5 14C14.5 15.38 13.38 16.5 12 16.5L6 16.5C4.62 16.5 3.5 15.38 3.5 14L3.5 6C3.5 4.62 4.62 3.5 6 3.5Z|M6.5 3.5L6.5 7L11.5 7L11.5 3.5|M12 15.5L16.5 11L18 12.5L13.5 17L11.5 17.5L12 15.5Z";
    pub const PRINT: &str = "M6.5 7L6.5 4C6.5 3.45 6.95 3 7.5 3L12.5 3C13.05 3 13.5 3.45 13.5 4L13.5 7|M5.5 7L14.5 7C15.6 7 16.5 7.9 16.5 9L16.5 11.5C16.5 12.6 15.6 13.5 14.5 13.5L5.5 13.5C4.4 13.5 3.5 12.6 3.5 11.5L3.5 9C3.5 7.9 4.4 7 5.5 7Z|M7.5 11L12.5 11C13.05 11 13.5 11.45 13.5 12L13.5 15.5C13.5 16.05 13.05 16.5 12.5 16.5L7.5 16.5C6.95 16.5 6.5 16.05 6.5 15.5L6.5 12C6.5 11.45 6.95 11 7.5 11Z";
    pub const DONE: &str = "M3 10C3 6.13 6.13 3 10 3C13.87 3 17 6.13 17 10C17 13.87 13.87 17 10 17C6.13 17 3 13.87 3 10Z|M6.8 10.2L9 12.4L13.5 7.6";
    pub const ARROW: &str = "M4.5 15.5C6.5 11 10 7 15.5 4.5|M10 4.5L15.5 4.5L15.5 10";
    pub const SELECT: &str = "M5 3.5C5 3.1 5.4 2.9 5.7 3.1L16 9.3C16.4 9.5 16.3 10.1 15.9 10.2L11.7 11.4L9.7 15.3C9.5 15.7 8.9 15.6 8.8 15.2L5 3.5Z";
    pub const AREA: &str = "-M6.5 3.5L13.5 3.5C15.16 3.5 16.5 4.84 16.5 6.5L16.5 13.5C16.5 15.16 15.16 16.5 13.5 16.5L6.5 16.5C4.84 16.5 3.5 15.16 3.5 13.5L3.5 6.5C3.5 4.84 4.84 3.5 6.5 3.5Z|M14.5 14.5L14.5 18M12.8 16.2L16.2 16.2";
    pub const CROP: &str = "M6.5 3L6.5 12C6.5 12.83 7.17 13.5 8 13.5L17 13.5|M3 6.5L12 6.5C12.83 6.5 13.5 7.17 13.5 8L13.5 17";
    pub const TEXT: &str = "M4.5 6.5C4.5 5.12 5.62 4 7 4L13 4C14.38 4 15.5 5.12 15.5 6.5|M10 4L10 16|M7.5 16L12.5 16";
    pub const FRAME: &str = "M6.5 4L13.5 4C15.43 4 17 5.57 17 7.5L17 12.5C17 14.43 15.43 16 13.5 16L6.5 16C4.57 16 3 14.43 3 12.5L3 7.5C3 5.57 4.57 4 6.5 4Z|M6.8 8.2L13.2 8.2M10 8.2L10 13";
    pub const CALLOUT: &str = "M3.5 6C3.5 4.62 4.62 3.5 6 3.5L14 3.5C15.38 3.5 16.5 4.62 16.5 6L16.5 11.5C16.5 12.88 15.38 14 14 14L9 14L5.5 17L5.5 14C4.32 13.76 3.48 12.71 3.5 11.5L3.5 6Z|*M6.7 8.8C6.7 8.36 7.06 8 7.5 8C7.94 8 8.3 8.36 8.3 8.8C8.3 9.24 7.94 9.6 7.5 9.6C7.06 9.6 6.7 9.24 6.7 8.8Z|*M9.2 8.8C9.2 8.36 9.56 8 10 8C10.44 8 10.8 8.36 10.8 8.8C10.8 9.24 10.44 9.6 10 9.6C9.56 9.6 9.2 9.24 9.2 8.8Z|*M11.7 8.8C11.7 8.36 12.06 8 12.5 8C12.94 8 13.3 8.36 13.3 8.8C13.3 9.24 12.94 9.6 12.5 9.6C12.06 9.6 11.7 9.24 11.7 8.8Z";
    pub const STEP: &str = "M8 3.5L12 3.5C14.49 3.5 16.5 5.51 16.5 8L16.5 12C16.5 14.49 14.49 16.5 12 16.5L8 16.5C5.51 16.5 3.5 14.49 3.5 12L3.5 8C3.5 5.51 5.51 3.5 8 3.5Z|M9 7.5L10.5 6.5L10.5 13.5|M8.5 13.5L12 13.5";
    pub const LINE: &str = "M3.2 15.5C3.2 14.78 3.78 14.2 4.5 14.2C5.22 14.2 5.8 14.78 5.8 15.5C5.8 16.22 5.22 16.8 4.5 16.8C3.78 16.8 3.2 16.22 3.2 15.5Z|M14.2 4.5C14.2 3.78 14.78 3.2 15.5 3.2C16.22 3.2 16.8 3.78 16.8 4.5C16.8 5.22 16.22 5.8 15.5 5.8C14.78 5.8 14.2 5.22 14.2 4.5Z|M5.5 14.5L14.5 5.5";
    pub const FANCY: &str = "M3.5 13L11.5 13L11.5 16.5L16.5 10L11.5 3.5L11.5 7L3.5 7C2.95 7 2.5 7.45 2.5 8L2.5 12C2.5 12.55 2.95 13 3.5 13Z|M6 9.5L9 9.5";
    pub const POLY: &str = "M3 14C3 13.17 3.67 12.5 4.5 12.5C5.33 12.5 6 13.17 6 14C6 14.83 5.33 15.5 4.5 15.5C3.67 15.5 3 14.83 3 14Z|M8.5 5.5C8.5 4.67 9.17 4 10 4C10.83 4 11.5 4.67 11.5 5.5C11.5 6.33 10.83 7 10 7C9.17 7 8.5 6.33 8.5 5.5Z|M14 13.5C14 12.67 14.67 12 15.5 12C16.33 12 17 12.67 17 13.5C17 14.33 16.33 15 15.5 15C14.67 15 14 14.33 14 13.5Z|M5.5 12.6C6.5 10.1 7.5 8.1 9 6.8M11.2 6.8C12.7 8.3 13.7 10.3 14.7 12.1";
    pub const PEN: &str = "M3.5 13.5C5.3 9.5 7 6 8.7 6C10.4 6 10.5 13 12.5 13C14.5 13 15 9 16.5 6.5|*M15.7 6.5C15.7 6.06 16.06 5.7 16.5 5.7C16.94 5.7 17.3 6.06 17.3 6.5C17.3 6.94 16.94 7.3 16.5 7.3C16.06 7.3 15.7 6.94 15.7 6.5Z";
    pub const BRACKET: &str = "M8 3.5L6 3.5C4.9 3.5 4 4.4 4 5.5L4 8.5L2.5 10L4 11.5L4 14.5C4 15.6 4.9 16.5 6 16.5L8 16.5|M12 3.5L14 3.5C15.1 3.5 16 4.4 16 5.5L16 8.5L17.5 10L16 11.5L16 14.5C16 15.6 15.1 16.5 14 16.5L12 16.5";
    pub const RECT: &str = "M6.7 4.5L13.3 4.5C15.07 4.5 16.5 5.93 16.5 7.7L16.5 12.3C16.5 14.07 15.07 15.5 13.3 15.5L6.7 15.5C4.93 15.5 3.5 14.07 3.5 12.3L3.5 7.7C3.5 5.93 4.93 4.5 6.7 4.5Z";
    pub const ELLIPSE: &str = "M3 10C3 7.13 6.13 4.8 10 4.8C13.87 4.8 17 7.13 17 10C17 12.87 13.87 15.2 10 15.2C6.13 15.2 3 12.87 3 10Z";
    pub const POLYGON: &str = "M10 3L16.5 7.8L14 15.5L6 15.5L3.5 7.8L10 3Z";
    pub const HIGHLIGHT: &str = "M6.5 4.5L13.5 4.5C15.16 4.5 16.5 5.84 16.5 7.5L16.5 12.5C16.5 14.16 15.16 15.5 13.5 15.5L6.5 15.5C4.84 15.5 3.5 14.16 3.5 12.5L3.5 7.5C3.5 5.84 4.84 4.5 6.5 4.5Z|M6 12.5L12.5 6M9.5 13L14 8.5";
    pub const MARKER: &str = "M13 3.5L16.5 7L8 15.5L4 15.5L4 11.5L13 3.5Z|M4 17L16 17";
    pub const BUCKET: &str = "M4.5 10.5L10 5L15.5 10.5L10 16L4.5 10.5Z|M8 7L6 3.5|M16.5 14C16.5 15.4 15.5 16.5 14.5 16.5C13.5 16.5 12.5 15.4 12.5 14C12.5 12.9 14.5 11 14.5 11C14.5 11 16.5 12.9 16.5 14Z";
    pub const BLUR: &str = "M6.5 3.5L13.5 3.5C15.16 3.5 16.5 4.84 16.5 6.5L16.5 13.5C16.5 15.16 15.16 16.5 13.5 16.5L6.5 16.5C4.84 16.5 3.5 15.16 3.5 13.5L3.5 6.5C3.5 4.84 4.84 3.5 6.5 3.5Z|*M6.5 7.5C6.5 6.95 6.95 6.5 7.5 6.5C8.05 6.5 8.5 6.95 8.5 7.5C8.5 8.05 8.05 8.5 7.5 8.5C6.95 8.5 6.5 8.05 6.5 7.5Z|*M11.5 7.5C11.5 6.95 11.95 6.5 12.5 6.5C13.05 6.5 13.5 6.95 13.5 7.5C13.5 8.05 13.05 8.5 12.5 8.5C11.95 8.5 11.5 8.05 11.5 7.5Z|*M6.5 12.5C6.5 11.95 6.95 11.5 7.5 11.5C8.05 11.5 8.5 11.95 8.5 12.5C8.5 13.05 8.05 13.5 7.5 13.5C6.95 13.5 6.5 13.05 6.5 12.5Z|*M11.5 12.5C11.5 11.95 11.95 11.5 12.5 11.5C13.05 11.5 13.5 11.95 13.5 12.5C13.5 13.05 13.05 13.5 12.5 13.5C11.95 13.5 11.5 13.05 11.5 12.5Z|*M9 10C9 9.45 9.45 9 10 9C10.55 9 11 9.45 11 10C11 10.55 10.55 11 10 11C9.45 11 9 10.55 9 10Z";
    pub const SPOTLIGHT: &str = "M6 3.5L14 3.5C15.66 3.5 17 4.84 17 6.5L17 13.5C17 15.16 15.66 16.5 14 16.5L6 16.5C4.34 16.5 3 15.16 3 13.5L3 6.5C3 4.84 4.34 3.5 6 3.5Z|M10 6.5L11 9L13.5 10L11 11L10 13.5L9 11L6.5 10L9 9L10 6.5Z";
    pub const MAGNIFY: &str = "M3.8 8.8C3.8 6.04 6.04 3.8 8.8 3.8C11.56 3.8 13.8 6.04 13.8 8.8C13.8 11.56 11.56 13.8 8.8 13.8C6.04 13.8 3.8 11.56 3.8 8.8Z|M12.5 12.5L16.5 16.5|M8.8 6.8L8.8 10.8M6.8 8.8L10.8 8.8";
    pub const ERASER: &str = "M11.5 4L16.5 9L10 15.5L6 15.5C4.9 15.5 4 14.6 4 13.5L4 12.5L11.5 4Z|M7.5 8.5L12 13|M11 16.5L16.5 16.5";
    pub const INSERT: &str = "M6 4L14 4C15.66 4 17 5.34 17 7L17 13C17 14.66 15.66 16 14 16L6 16C4.34 16 3 14.66 3 13L3 7C3 5.34 4.34 4 6 4Z|M6 8.2C6 7.54 6.54 7 7.2 7C7.86 7 8.4 7.54 8.4 8.2C8.4 8.86 7.86 9.4 7.2 9.4C6.54 9.4 6 8.86 6 8.2Z|M4 14L7.5 10.5L10 13L12.5 10.5L16 14";
    pub const CURSOR: &str = "M4.5 3.5L4.5 14L7.1 11.5L8.8 14.8L10.3 14L8.6 10.8L12.2 10.8L4.5 3.5Z|M15 11.5L15.7 13L17.2 13.7L15.7 14.4L15 15.9L14.3 14.4L12.8 13.7L14.3 13L15 11.5Z";
    pub const EMOJI: &str = "M3.2 10C3.2 6.24 6.24 3.2 10 3.2C13.76 3.2 16.8 6.24 16.8 10C16.8 13.76 13.76 16.8 10 16.8C6.24 16.8 3.2 13.76 3.2 10Z|M7 8.5C7.4 7.9 8.1 7.9 8.5 8.5|*M11.7 8.5C11.7 8.06 12.06 7.7 12.5 7.7C12.94 7.7 13.3 8.06 13.3 8.5C13.3 8.94 12.94 9.3 12.5 9.3C12.06 9.3 11.7 8.94 11.7 8.5Z|M7 11.8C7.8 13 8.8 13.5 10 13.5C11.2 13.5 12.2 13 13 11.8";
    pub const MORE: &str = "*M3.2 10C3.2 9.28 3.78 8.7 4.5 8.7C5.22 8.7 5.8 9.28 5.8 10C5.8 10.72 5.22 11.3 4.5 11.3C3.78 11.3 3.2 10.72 3.2 10Z|*M8.7 10C8.7 9.28 9.28 8.7 10 8.7C10.72 8.7 11.3 9.28 11.3 10C11.3 10.72 10.72 11.3 10 11.3C9.28 11.3 8.7 10.72 8.7 10Z|*M14.2 10C14.2 9.28 14.78 8.7 15.5 8.7C16.22 8.7 16.8 9.28 16.8 10C16.8 10.72 16.22 11.3 15.5 11.3C14.78 11.3 14.2 10.72 14.2 10Z";
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contrast as in WCAG.
    fn contrast(a: u32, b: u32) -> f64 {
        let light = |c: u32| {
            let f = |v: u32| {
                let v = f64::from(v & 255) / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c >> 16) + 0.7152 * f(c >> 8) + 0.0722 * f(c)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn words_are_readable_in_both_themes() {
        for t in [&LIGHT, &DARK] {
            for (ink, back) in [(t.ink, t.app), (t.ink, t.surface), (t.ink, t.hover), (t.soft, t.app), (t.soft, t.surface), (t.accent_ink, t.active), (t.badge_ink, t.badge), (ON_ACCENT, t.accent)] {
                assert!(contrast(ink, back) >= 4.5, "{ink:06X} on {back:06X}");
            }
        }
    }
}
