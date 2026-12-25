//! Runs in its own window station, which has its own clipboard, so the user's clipboard is never touched.

use ruststone::capture::Image;
use ruststone::geom::Rect;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[test]
fn copied_picture_reads_back_identical() {
    const ALL: u32 = 0x1000_0000; // GENERIC_ALL
    unsafe {
        let station = CreateWindowStationW(PCWSTR::null(), 0, ALL, None).unwrap();
        SetProcessWindowStation(station).unwrap();
        let desktop = CreateDesktopW(w!("test"), None, None, DESKTOP_CONTROL_FLAGS(0), ALL, None).unwrap();
        SetThreadDesktop(desktop).unwrap();
        let mut name = [0u16; 64];
        GetUserObjectInformationW(HANDLE(GetProcessWindowStation().unwrap().0), UOI_NAME, Some(name.as_mut_ptr().cast()), 128, None).unwrap();
        assert!(!String::from_utf16_lossy(&name).starts_with("WinSta0"), "must not touch the user's clipboard");
        let owner = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();

        // 5 pixels wide: rows need padding.
        let img = Image::new(5, 3).unwrap();
        for i in 0..15 {
            ruststone::win::fill(img.dc(), &Rect::new(i % 5, i / 5, 1, 1), 0x102030 + i as u32 * 0x050301);
        }
        ruststone::clip::copy(owner, &img).unwrap();
        ruststone::clip::copy(owner, &img).unwrap();

        OpenClipboard(owner).unwrap();
        assert!(IsClipboardFormatAvailable(2).is_ok(), "CF_BITMAP is offered too");
        let mem = HGLOBAL(GetClipboardData(8).unwrap().0);
        let p = GlobalLock(mem).cast::<u8>();
        let h = p.cast::<BITMAPINFOHEADER>().read_unaligned();
        assert_eq!((h.biWidth, h.biHeight, h.biBitCount), (5, 3, 24));
        let rows = std::slice::from_raw_parts(p.add(h.biSize as usize), 16 * 3);
        for y in 0..3 {
            for x in 0..5 {
                let at = (2 - y) * 16 + x * 3;
                assert_eq!(rows[at..at + 3], img.bits()[(y * 5 + x) * 4..][..3], "pixel {x},{y}");
            }
        }
        let _ = GlobalUnlock(mem);
        CloseClipboard().unwrap();
    }
}
