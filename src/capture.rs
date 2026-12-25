//! Freezing the desktop and cutting selections out of it.

use crate::geom::Rect;
use crate::win::{fill, virtual_screen, Canvas, Gdi};
use windows::core::{Error, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Memory::{CreateFileMappingW, PAGE_READWRITE};
use windows::Win32::UI::WindowsAndMessaging::*;

/// What the user chose, in screen coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    Rect(Rect),
    Freehand(Vec<(i32, i32)>),
    Several(Vec<Rect>),
}

impl Selection {
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Rect(r) => *r,
            Self::Freehand(p) => p.iter().fold(Rect::default(), |a, &(x, y)| a.union(&Rect::new(x, y, 1, 1))),
            Self::Several(v) => v.iter().fold(Rect::default(), |a, r| a.union(r)),
        }
    }
}

/// 32-bit top-down pixels inside a shared-memory section, so a child process can read them without a copy.
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub section: HANDLE,
    canvas: Option<Canvas>,
    bits: *const u8,
}

impl Image {
    pub fn new(w: i32, h: i32) -> Result<Self> {
        let bytes = w as u64 * h as u64 * 4;
        if w <= 0 || h <= 0 || bytes > i32::MAX as u64 {
            return Err(Error::new(E_INVALIDARG, "image size"));
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            bInheritHandle: true.into(),
            ..Default::default()
        };
        // SAFETY: an unnamed section backed by the page file; its handle is closed in Drop.
        let section = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&sa), PAGE_READWRITE, 0, bytes as u32, None) }?;
        let mut img = Self { w, h, section, canvas: None, bits: std::ptr::null() };
        let (canvas, bits) = dib(w, h, section)?;
        img.canvas = Some(canvas);
        img.bits = bits;
        Ok(img)
    }

    /// Takes over a section inherited from the parent process.
    pub fn open(section: usize, w: i32, h: i32) -> Result<Self> {
        if w <= 0 || h <= 0 || w as u64 * h as u64 * 4 > i32::MAX as u64 {
            return Err(Error::new(E_INVALIDARG, "image size"));
        }
        let mut img = Self { w, h, section: HANDLE(section as *mut _), canvas: None, bits: std::ptr::null() };
        let (canvas, bits) = dib(w, h, img.section)?;
        img.canvas = Some(canvas);
        img.bits = bits;
        Ok(img)
    }

    /// Lets go of the memory while the picture is out of sight. Nothing may use it before `wake`.
    pub fn park(&mut self) {
        (self.canvas, self.bits) = (None, std::ptr::null());
    }

    pub fn wake(&mut self) -> Result<()> {
        if self.canvas.is_none() {
            let (canvas, bits) = dib(self.w, self.h, self.section)?;
            (self.canvas, self.bits) = (Some(canvas), bits);
        }
        Ok(())
    }

    /// Copies one area of the screen as it is now.
    pub fn grab(area: &Rect) -> Result<Self> {
        let img = Self::new(area.w, area.h)?;
        // SAFETY: the screen DC is released before the result is checked.
        unsafe {
            let screen = GetDC(None);
            let r = BitBlt(img.dc(), 0, 0, area.w, area.h, screen, area.x, area.y, SRCCOPY);
            ReleaseDC(None, screen);
            r?;
        }
        Ok(img)
    }

    pub fn bits_mut(&mut self) -> &mut [u8] {
        assert!(!self.bits.is_null(), "parked picture");
        // SAFETY: as in `bits`; the DIB section is mapped read-write and self is borrowed exclusively.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits.cast_mut(), self.w as usize * self.h as usize * 4)
        }
    }

    pub fn dc(&self) -> HDC {
        self.canvas.as_ref().map_or(HDC::default(), |c| c.dc)
    }

    pub fn bits(&self) -> &[u8] {
        assert!(!self.bits.is_null(), "parked picture");
        // SAFETY: the DIB section holds w*h*4 bytes and lives as long as self; pending GDI drawing is flushed first.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.w as usize * self.h as usize * 4)
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        self.canvas = None;
        // SAFETY: owned handle, and the bitmap using it is already gone.
        let _ = unsafe { CloseHandle(self.section) };
    }
}

fn dib(w: i32, h: i32, section: HANDLE) -> Result<(Canvas, *const u8)> {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: `bi` describes a valid 32-bit bitmap and `bits` receives its address.
    let bmp = unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, section, 0) }?;
    Ok((Canvas::new(bmp)?, bits as *const u8))
}

/// The whole desktop at one moment.
pub struct Frozen {
    pub area: Rect,
    canvas: Canvas,
}

impl Frozen {
    pub fn grab(with_cursor: bool) -> Result<Self> {
        Self::grab_area(virtual_screen(), with_cursor)
    }

    pub fn grab_area(area: Rect, with_cursor: bool) -> Result<Self> {
        let (canvas, _) = dib(area.w, area.h, HANDLE::default())?;
        // SAFETY: the screen DC is released on every path.
        unsafe {
            let screen = GetDC(None);
            let r = BitBlt(canvas.dc, 0, 0, area.w, area.h, screen, area.x, area.y, SRCCOPY);
            ReleaseDC(None, screen);
            r?;
        }
        if with_cursor {
            draw_cursor(canvas.dc, &area);
        }
        Ok(Self { area, canvas })
    }

    pub fn dc(&self) -> HDC {
        self.canvas.dc
    }

    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        // SAFETY: valid DC; outside points return CLR_INVALID.
        let c = unsafe { GetPixel(self.canvas.dc, x - self.area.x, y - self.area.y) }.0;
        (c & 0xFF) << 16 | c & 0xFF00 | (c >> 16) & 0xFF
    }

    /// Copies the selection; parts of the bounding box outside its shape are white.
    pub fn cut(&self, sel: &Selection) -> Result<Image> {
        let b = sel.bounds().intersect(&self.area);
        let img = Image::new(b.w, b.h)?;
        let clip = match sel {
            Selection::Rect(_) => None,
            Selection::Freehand(p) => {
                let pts: Vec<POINT> = p.iter().map(|&(x, y)| POINT { x: x - b.x, y: y - b.y }).collect();
                // SAFETY: `pts` outlives the call.
                Some(Gdi(unsafe { CreatePolygonRgn(&pts, WINDING) }.into()))
            }
            Selection::Several(v) => {
                // SAFETY: regions are owned; temporaries are deleted by Gdi.
                unsafe {
                    let all = CreateRectRgn(0, 0, 0, 0);
                    for r in v {
                        let r = r.offset(-b.x, -b.y);
                        let one = Gdi(CreateRectRgn(r.x, r.y, r.right(), r.bottom()).into());
                        CombineRgn(all, all, HRGN(one.0 .0), RGN_OR);
                    }
                    Some(Gdi(all.into()))
                }
            }
        };
        // SAFETY: both DCs are valid; the clip region is copied by SelectClipRgn.
        unsafe {
            if let Some(rgn) = &clip {
                fill(img.dc(), &Rect::new(0, 0, b.w, b.h), 0xFFFFFF);
                SelectClipRgn(img.dc(), HRGN(rgn.0 .0));
            }
            BitBlt(img.dc(), 0, 0, b.w, b.h, self.canvas.dc, b.x - self.area.x, b.y - self.area.y, SRCCOPY)?;
            SelectClipRgn(img.dc(), None);
        }
        Ok(img)
    }
}

/// Whether a drawn outline contains any pixel at all.
pub fn encloses(points: &[(i32, i32)]) -> bool {
    let pts: Vec<POINT> = points.iter().map(|&(x, y)| POINT { x, y }).collect();
    let mut r = RECT::default();
    // SAFETY: the region is freed by Gdi; `r` outlives the call.
    unsafe {
        let rgn = CreatePolygonRgn(&pts, WINDING);
        let _free = Gdi(rgn.into());
        GetRgnBox(rgn, &mut r).0 > NULLREGION.0
    }
}

fn draw_cursor(dc: HDC, area: &Rect) {
    let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
    // SAFETY: structures are valid; the bitmaps GetIconInfo creates are deleted by Gdi.
    unsafe {
        if GetCursorInfo(&mut ci).is_err() || ci.flags != CURSOR_SHOWING {
            return;
        }
        let mut ii = ICONINFO::default();
        if GetIconInfo(ci.hCursor, &mut ii).is_err() {
            return;
        }
        let _free = (Gdi(ii.hbmMask.into()), Gdi(ii.hbmColor.into()));
        let (x, y) = (ci.ptScreenPos.x - ii.xHotspot as i32 - area.x, ci.ptScreenPos.y - ii.yHotspot as i32 - area.y);
        let _ = DrawIconEx(dc, x, y, ci.hCursor, 0, 0, 0, None, DI_NORMAL);
    }
}

/// Visible bounds of a window, without its invisible resize border and shadow.
pub fn window_bounds(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    let p = (&mut r as *mut RECT).cast();
    // SAFETY: `r` has the size passed to DWM and outlives both calls.
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, p, std::mem::size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(hwnd, &mut r);
        }
    }
    crate::win::from_win(&r)
}
