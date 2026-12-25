//! Clipboard: a plain 24-bit bitmap, which every Windows program can paste.

use crate::capture::Image;
use windows::core::{Error, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

const CF_DIB: u32 = 8;
const HEADER: usize = std::mem::size_of::<BITMAPINFOHEADER>();

const fn row(w: usize) -> usize {
    (w * 3 + 3) & !3
}

/// Converts top-down 32-bit pixels to bottom-up 24-bit rows padded to 4 bytes.
pub fn to_24(src: &[u8], w: usize, dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(w * 4).rev().zip(dst.chunks_exact_mut(row(w))) {
        for (p, q) in s.chunks_exact(4).zip(d.chunks_exact_mut(3)) {
            q.copy_from_slice(&p[..3]);
        }
        d[w * 3..].fill(0);
    }
}

pub fn copy(owner: HWND, img: &Image) -> Result<()> {
    let (w, h) = (img.w as usize, img.h as usize);
    let body = row(w) * h;
    // SAFETY: the block is locked while written, and freed unless the clipboard takes it.
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, HEADER + body)?;
        let p = GlobalLock(mem).cast::<u8>();
        if p.is_null() {
            let _ = GlobalFree(mem);
            return Err(Error::from_win32());
        }
        p.cast::<BITMAPINFOHEADER>().write_unaligned(BITMAPINFOHEADER {
            biSize: HEADER as u32,
            biWidth: img.w,
            biHeight: img.h,
            biPlanes: 1,
            biBitCount: 24,
            biSizeImage: body as u32,
            ..Default::default()
        });
        to_24(img.bits(), w, std::slice::from_raw_parts_mut(p.add(HEADER), body));
        let _ = GlobalUnlock(mem);
        let r = put(owner, mem);
        if r.is_err() {
            let _ = GlobalFree(mem);
        }
        r
    }
}

/// The picture on the clipboard, if there is one.
pub fn picture(owner: HWND) -> Option<crate::doc::Pixels> {
    use windows::Win32::Graphics::Gdi::*;
    const CF_BITMAP: u32 = 2;
    // SAFETY: opened and closed in pairs; the bitmap stays owned by the clipboard and is only read while it is open.
    unsafe {
        OpenClipboard(owner).ok()?;
        let read = || {
            let bmp = HBITMAP(GetClipboardData(CF_BITMAP).ok()?.0);
            let mut b = BITMAP::default();
            GetObjectW(bmp, std::mem::size_of::<BITMAP>() as i32, Some((&mut b as *mut BITMAP).cast()));
            let (w, h) = (b.bmWidth, b.bmHeight.abs());
            if w <= 0 || h <= 0 || w as i64 * h as i64 > 100_000_000 {
                return None;
            }
            let mut px = vec![0u8; w as usize * h as usize * 4];
            let head = BITMAPINFOHEADER { biSize: HEADER as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut info = BITMAPINFO { bmiHeader: head, ..Default::default() };
            let dc = GetDC(None);
            let rows = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
            (rows > 0).then(|| crate::doc::Pixels(std::rc::Rc::new((px, w, h))))
        };
        let p = read();
        let _ = CloseClipboard();
        p
    }
}

unsafe fn put(owner: HWND, mem: HGLOBAL) -> Result<()> {
    // Another program may hold the clipboard for a moment.
    let mut tries = 0;
    // SAFETY: opened and closed in pairs.
    unsafe {
        while let Err(e) = OpenClipboard(owner) {
            tries += 1;
            if tries == 20 {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let r = EmptyClipboard().and_then(|()| SetClipboardData(CF_DIB, HANDLE(mem.0)).map(|_| ()));
        let _ = CloseClipboard();
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_flipped_and_padded() {
        // 1 x 2 pixels: top (1,2,3), bottom (4,5,6).
        let src = [1, 2, 3, 9, 4, 5, 6, 9];
        let mut out = [0xAA; 8];
        to_24(&src, 1, &mut out);
        assert_eq!(out, [4, 5, 6, 0, 1, 2, 3, 0]);
    }
}
