//! Small shared Win32 helpers.

use crate::geom::Rect;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn instance() -> HINSTANCE {
    // SAFETY: a null name asks for this exe's own module, which always exists.
    unsafe { GetModuleHandleW(None) }.map(Into::into).unwrap_or_default()
}

pub fn to_win(r: &Rect) -> RECT {
    RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

pub fn from_win(r: &RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub fn virtual_screen() -> Rect {
    // SAFETY: plain metric queries.
    unsafe {
        Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Full and working area (without taskbar) of the monitor nearest to a point.
pub fn monitor_at(x: i32, y: i32) -> (Rect, Rect) {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `mi` is a valid MONITORINFO with its size set.
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(m, &mut mi);
    }
    (from_win(&mi.rcMonitor), from_win(&mi.rcWork))
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: `p` outlives the call.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Text of a file the user may have saved as UTF-8, UTF-16 or in the system code page.
pub fn decode_text(b: &[u8]) -> String {
    use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let units = |f: fn([u8; 2]) -> u16| b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>();
    if b.starts_with(&[0xFF, 0xFE]) {
        return String::from_utf16_lossy(&units(u16::from_le_bytes));
    }
    if b.starts_with(&[0xFE, 0xFF]) {
        return String::from_utf16_lossy(&units(u16::from_be_bytes));
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return s.into();
    }
    let mut out = vec![0u16; b.len()];
    // SAFETY: one byte never becomes more than one UTF-16 unit in an ANSI code page, so `out` is large enough.
    let n = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut out)) };
    String::from_utf16_lossy(&out[..n.max(0) as usize])
}

pub fn now() -> crate::config::Stamp {
    // SAFETY: no arguments.
    let t: SYSTEMTIME = unsafe { GetLocalTime() };
    crate::config::Stamp { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

/// A memory DC with one bitmap selected; frees both.
pub struct Canvas {
    pub dc: HDC,
    pub bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Canvas {
    /// Takes ownership of `bmp`.
    pub fn new(bmp: HBITMAP) -> Result<Self> {
        // SAFETY: `bmp` is a live bitmap not selected elsewhere; both objects are released in Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() || bmp.is_invalid() {
                let e = windows::core::Error::from_win32();
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(dc);
                return Err(e);
            }
            let old = SelectObject(dc, bmp);
            Ok(Self { dc, bmp, old })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: created in `new`, released once.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// GDI object deleted on drop. Must not be selected in a DC at that point.
pub struct Gdi(pub HGDIOBJ);

impl Drop for Gdi {
    fn drop(&mut self) {
        // SAFETY: owned handle.
        let _ = unsafe { DeleteObject(self.0) };
    }
}

pub fn fill(dc: HDC, r: &Rect, rgb: u32) {
    // SAFETY: valid DC; the stock DC brush needs no cleanup.
    unsafe {
        SetDCBrushColor(dc, bgr(rgb));
        FillRect(dc, &to_win(r), HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

/// 0xRRGGBB to COLORREF.
pub const fn bgr(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16)
}

pub fn font(px: i32, weight: i32, face: &str) -> Gdi {
    let face = wide(face);
    // SAFETY: `face` is null-terminated and outlives the call.
    Gdi(unsafe { CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET.0.into(), 0, 0, CLEARTYPE_QUALITY.0.into(), 0, PCWSTR(face.as_ptr())) }.into())
}

pub fn text(dc: HDC, f: &Gdi, rgb: u32, r: &Rect, flags: DRAW_TEXT_FORMAT, s: &str) {
    let mut w: Vec<u16> = s.encode_utf16().collect();
    if w.is_empty() {
        return;
    }
    // SAFETY: valid DC and font; the previous font is restored before returning.
    unsafe {
        let old = SelectObject(dc, f.0);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, bgr(rgb));
        DrawTextW(dc, &mut w, &mut to_win(r), flags | DT_NOPREFIX | DT_SINGLELINE);
        SelectObject(dc, old);
    }
}

pub fn register_class(name: PCWSTR, proc: WNDPROC, cursor: PCWSTR) {
    // SAFETY: `name` is a static string; registering the same class twice just fails.
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: instance(),
            hCursor: LoadCursorW(None, cursor).unwrap_or_default(),
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassW(&wc);
    }
}

/// The app icon stored in the exe, at a system metric size such as SM_CXSMICON.
pub fn icon(metric: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY: resource 1 is the icon added by build.rs; a missing one gives an empty handle.
    unsafe {
        let n = GetSystemMetrics(metric);
        LoadImageW(instance(), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, n, n, LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default()
    }
}

/// Keeps a window out of our own captures (Windows 10 2004 and later).
pub fn hide_from_capture(hwnd: HWND) {
    // SAFETY: the window belongs to this process.
    let _ = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
}

/// A 96-DPI length at the system scale.
pub fn scaled(v: i32) -> i32 {
    // SAFETY: no arguments.
    v * unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96) as i32 / 96
}

static VIETNAMESE: AtomicBool = AtomicBool::new(false);

pub fn set_language(code: &str) {
    let vi = match code {
        "vi" => true,
        "" => {
            // SAFETY: no arguments. 0x2A is LANG_VIETNAMESE.
            unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() & 0x3FF == 0x2A }
        }
        _ => false,
    };
    VIETNAMESE.store(vi, Ordering::Relaxed);
}

/// Picks the interface language.
pub fn tr(vi: &'static str, en: &'static str) -> &'static str {
    if VIETNAMESE.load(Ordering::Relaxed) { vi } else { en }
}

#[cfg(test)]
mod tests {
    use super::decode_text;

    #[test]
    fn text_encodings() {
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Ảnh".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode_text(&utf16), "Ảnh");
        assert_eq!(decode_text("Ảnh".as_bytes()), "Ảnh");
        assert_eq!(decode_text(&[b'a', 0xFF, b'b']).chars().count(), 3);
        assert_eq!(decode_text(&[]), "");
    }
}
