//! Prints a picture, fitted to the page; long captures take several pages.

use crate::capture::Image;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, AbortDoc, DOCINFOW};
use windows::Win32::UI::Controls::Dialogs::{PrintDlgW, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PRINTDLGW};

/// Asks for a printer and prints. Returns false if the user gave up.
pub fn ask(owner: HWND, i: &Image) -> Result<bool> {
    let mut d = PRINTDLGW { lStructSize: std::mem::size_of::<PRINTDLGW>() as u32, hwndOwner: owner, Flags: PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS, ..Default::default() };
    // SAFETY: the structure outlives the call; the DC and both memory blocks are ours to free.
    unsafe {
        let ok = PrintDlgW(&mut d).as_bool();
        for h in [d.hDevMode, d.hDevNames] {
            if !h.is_invalid() {
                let _ = GlobalFree(h);
            }
        }
        if !ok || d.hDC.is_invalid() {
            return Ok(false);
        }
        let done = run(d.hDC, i, PCWSTR::null());
        let _ = DeleteDC(d.hDC);
        match done {
            // The PDF printer asks for a file name, and the user may give up there.
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
            done => done.map(|()| true),
        }
    }
}

/// Rows of the picture on each page, and the scale: never larger than on the screen.
fn pages(size: (i32, i32), paper: (i32, i32), dpi: i32) -> (Vec<(i32, i32)>, f64) {
    let across = (paper.0 as f64 / size.0 as f64).min(dpi as f64 / 96.0);
    let whole = across.min(paper.1 as f64 / size.1 as f64);
    // A little smaller is better than a second page for a few rows.
    if whole >= across * 0.6 {
        return (vec![(0, size.1)], whole);
    }
    let rows = ((paper.1 as f64 / across) as i32).max(1);
    ((0..size.1).step_by(rows as usize).map(|y| (y, rows.min(size.1 - y))).collect(), across)
}

/// `file` sends the result to a file instead of the printer.
fn run(dc: HDC, i: &Image, file: PCWSTR) -> Result<()> {
    let check = |n: i32| if n > 0 { Ok(()) } else { Err(Error::from_win32()) };
    // SAFETY: valid printer DC; the picture outlives the calls.
    unsafe {
        let get = |c| GetDeviceCaps(dc, c);
        // Some printers have more dots across than down. Everything is worked out in the dots across.
        let (dx, dy) = (get(LOGPIXELSX).max(1), get(LOGPIXELSY).max(1));
        let down = f64::from(dy) / f64::from(dx);
        let paper = (get(HORZRES), (f64::from(get(VERTRES)) / down) as i32);
        let (list, k) = pages((i.w, i.h), paper, dx);
        let doc = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: w!("RustStone"), lpszOutput: file, ..Default::default() };
        check(StartDocW(dc, &doc))?;
        let sheet = |&(y, rows): &(i32, i32)| {
            check(StartPage(dc))?;
            SetStretchBltMode(dc, HALFTONE);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: i.w, biHeight: -rows, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let (w, h) = (((i.w as f64 * k) as i32).max(1), ((rows as f64 * k * down) as i32).max(1));
            let from = i.bits()[y as usize * i.w as usize * 4..].as_ptr().cast();
            check(StretchDIBits(dc, (paper.0 - w) / 2, 0, w, h, 0, 0, i.w, rows, Some(from), &bi, DIB_RGB_COLORS, SRCCOPY))?;
            check(EndPage(dc))
        };
        if let Err(e) = list.iter().try_for_each(sheet) {
            AbortDoc(dc);
            return Err(e);
        }
        check(EndDoc(dc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;
    use crate::win::{fill, wide};

    #[test]
    fn long_captures_take_several_pages() {
        let paper = (4800, 6800);
        assert_eq!(pages((800, 600), paper, 600), (vec![(0, 600)], 6.0));
        assert_eq!(pages((100, 100), paper, 600).1, 6.25, "not larger than on the screen");
        let (list, k) = pages((1000, 10_000), paper, 600);
        assert_eq!((list.len(), list[0], list[7]), (8, (0, 1416), (9912, 88)));
        assert!((k - 4.8).abs() < 1e-9);
        assert_eq!(list.iter().map(|p| p.1).sum::<i32>(), 10_000);
    }

    /// Needs the PDF printer of Windows.
    #[test]
    #[ignore]
    fn prints_to_a_pdf() {
        let i = Image::new(600, 3000).unwrap();
        fill(i.dc(), &Rect::new(0, 0, 600, 3000), 0xFFFFFF);
        fill(i.dc(), &Rect::new(50, 50, 500, 2900), 0x5B21B6);
        let out = std::env::temp_dir().join(format!("ruststone-print-{}.pdf", std::process::id()));
        let name = wide(&out.display().to_string());
        // SAFETY: valid strings; the DC is deleted.
        unsafe {
            let dc = CreateDCW(None, w!("Microsoft Print to PDF"), None, None);
            assert!(!dc.is_invalid());
            run(dc, &i, PCWSTR(name.as_ptr())).unwrap();
            let _ = DeleteDC(dc);
        }
        let start = std::time::Instant::now();
        while std::fs::metadata(&out).map_or(0, |m| m.len()) < 500 {
            assert!(start.elapsed().as_secs() < 20, "no file");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
        let _ = std::fs::remove_file(out);
    }
}
