//! Scrolling capture: turns the wheel over an area, waits for it to settle and joins the frames.
//! Runs in its own process, so a tall picture never stays in the resident one.

use crate::capture::Image;
use crate::geom::Rect;
use crate::stitch::{Step, Stitcher};
use crate::win::*;
use std::time::{Duration, Instant};
use windows::core::{w, Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HINT_CLASS: PCWSTR = w!("RustStoneScrollHint");
/// Taller pictures are cut here: many programs cannot open more, and memory stays bounded.
const MAX_ROWS: usize = 30_000;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum End {
    Bottom,
    /// Esc, or the user took the mouse back.
    Stopped,
    TooTall,
    /// The page moved in a way that could not be followed; what came before is kept.
    Lost,
    /// The area did not scroll at all.
    Still,
}

/// Child process: `--scroll x y w h`.
pub fn child(args: &[String]) -> i32 {
    let s = crate::app::load_settings();
    let nums: Vec<i32> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let [x, y, w, h] = nums[..] else { return 2 };
    let say = |title: &str, body: &str| {
        if std::env::var_os("RUSTSTONE_QUIET").is_none() {
            // SAFETY: both strings are null-terminated and outlive the call.
            unsafe { MessageBoxW(None, &HSTRING::from(body), &HSTRING::from(title), MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) };
        } else {
            eprintln!("{title}: {body}");
        }
    };
    let hint = show_hint(&Rect::new(x, y, w, h));
    let done = capture(&Rect::new(x, y, w, h));
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(hint, SW_HIDE) };
    let title = tr("Chụp cuộn", "Scrolling capture");
    match done {
        Ok((img, end)) => {
            crate::deliver::deliver(hint, &img, &s, &say);
            match end {
                End::Lost => say(title, tr("Trang cuộn quá nhanh hoặc nội dung thay đổi, nên ảnh chỉ gồm phần ghép được.", "The page moved too fast or its content changed, so the picture holds only the part that could be joined.")),
                End::Still => say(title, tr("Vùng này không cuộn được, nên chỉ chụp phần đang hiện.", "This area did not scroll, so only the visible part was captured.")),
                End::TooTall => say(title, tr("Trang quá dài, ảnh dừng ở 30.000 điểm ảnh.", "The page is too long; the picture stops at 30,000 pixels.")),
                End::Bottom | End::Stopped => {}
            }
            0
        }
        Err(e) => {
            let why = tr("Màn hình có thể đang khóa hoặc ở phiên từ xa.", "The screen may be locked or in a remote session.");
            say(tr("Không chụp cuộn được", "Scrolling capture failed"), &format!("{why}\n{}", e.message()));
            1
        }
    }
}

pub fn capture(area: &Rect) -> Result<(Image, End)> {
    let before = cursor_pos();
    let spot = (area.x + area.w / 2, area.y + area.h / 2);
    // SAFETY: plain coordinates and handles owned by the system.
    unsafe {
        let under = GetAncestor(WindowFromPoint(POINT { x: spot.0, y: spot.1 }), GA_ROOT);
        let _ = SetForegroundWindow(under);
        SetCursorPos(spot.0, spot.1)?;
        // Clears an old press, so only a new Esc counts.
        GetAsyncKeyState(VK_ESCAPE.0.into());
    }
    let r = run(area, spot);
    // SAFETY: plain coordinates.
    let _ = unsafe { SetCursorPos(before.0, before.1) };
    let (rows, end) = r?;
    let mut img = Image::new(area.w, (rows.len() / (area.w as usize * 4)) as i32)?;
    img.bits_mut().copy_from_slice(&rows);
    Ok((img, end))
}

fn run(area: &Rect, spot: (i32, i32)) -> Result<(Vec<u8>, End)> {
    let stop = || {
        let (x, y) = cursor_pos();
        // SAFETY: no pointers involved.
        let esc = unsafe { GetAsyncKeyState(VK_ESCAPE.0.into()) } != 0;
        esc || (x - spot.0).abs() > 8 || (y - spot.1).abs() > 8
    };
    let mut last = settle(area, None)?;
    let mut joined = Stitcher::new(last.bits(), area.w as usize, area.h as usize);
    let mut notches = 1;
    // Pixels one wheel notch moves. The last step before the end is shorter, so the largest seen counts.
    let mut each = 0;
    let mut quiet = 0;
    let end = loop {
        if stop() {
            break End::Stopped;
        }
        if joined.height() + area.h as usize > MAX_ROWS {
            break End::TooTall;
        }
        wheel(-notches)?;
        let mut frame = settle(area, Some(&last))?;
        let expected = (each > 0).then_some((each * notches) as usize);
        let mut step = joined.add(frame.bits(), expected);
        if step == Step::Lost {
            // Perhaps still moving, or a picture was loading.
            std::thread::sleep(Duration::from_millis(400));
            frame = settle(area, None)?;
            step = joined.add(frame.bits(), expected);
        }
        // Some programs now and then jump twice as far: go back in small steps until the frames overlap.
        for _ in 0..3 {
            if step != Step::Lost || stop() {
                break;
            }
            wheel((notches / 3).max(1))?;
            frame = settle(area, Some(&frame))?;
            step = joined.add(frame.bits(), None);
        }
        if std::env::var_os("RUSTSTONE_TRACE").is_some() {
            eprintln!("notches {notches} expected {expected:?} -> {step:?}, height {}", joined.height());
        }
        match step {
            Step::Moved(s) => {
                quiet = 0;
                // Aim at about half the height: fast, with plenty of overlap.
                each = each.max(s as i32 / notches).max(1);
                notches = (area.h / 2 / each).clamp(1, 10);
                last = frame;
            }
            Step::End => {
                // Some pages load more when their end is reached; look twice.
                quiet += 1;
                if quiet == 2 {
                    break if joined.height() == area.h as usize { End::Still } else { End::Bottom };
                }
            }
            Step::Lost if stop() => break End::Stopped,
            Step::Lost => break End::Lost,
        }
    };
    Ok((joined.into_rows(), end))
}

/// Grabs until two frames in a row are equal. With `old`, first waits for something to change.
fn settle(area: &Rect, old: Option<&Image>) -> Result<Image> {
    let start = Instant::now();
    let mut last = Image::grab(area)?;
    let mut moving = old.is_none();
    loop {
        std::thread::sleep(Duration::from_millis(35));
        let now = Image::grab(area)?;
        let t = start.elapsed().as_millis();
        moving |= old.is_some_and(|o| o.bits() != now.bits());
        let same = now.bits() == last.bits();
        last = now;
        // Animated content never settles, so there is a limit.
        if (same && (moving || t > 350)) || t > 1500 {
            return Ok(last);
        }
    }
}

fn wheel(notches: i32) -> Result<()> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { mouseData: (notches * WHEEL_DELTA as i32) as u32, dwFlags: MOUSEEVENTF_WHEEL, ..Default::default() } },
    };
    // SAFETY: one complete INPUT of the stated size.
    if unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) } != 1 {
        return Err(Error::from_win32());
    }
    Ok(())
}

/// Small label telling how to stop. Hidden from captures and transparent to the mouse.
fn show_hint(area: &Rect) -> HWND {
    register_class(HINT_CLASS, Some(hint_proc), IDC_ARROW);
    let (w, h) = (scaled(260), scaled(30));
    let work = monitor_at(area.x + area.w / 2, area.y + area.h / 2).1;
    let r = Rect::new(area.x + (area.w - w) / 2, area.y - h - 8, w, h).moved_inside(&work);
    // SAFETY: standard window creation; it ends with this process.
    unsafe {
        let made = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            HINT_CLASS, w!(""), WS_POPUP, r.x, r.y, r.w, r.h, None, None, instance(), None,
        );
        let hwnd = made.unwrap_or_default();
        hide_from_capture(hwnd);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hwnd);
        hwnd
    }
}

unsafe extern "system" fn hint_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_PAINT {
        // SAFETY: default handling with the original arguments.
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: paired Begin/EndPaint.
    unsafe {
        let dc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let r = from_win(&r);
        fill(dc, &r, 0x202020);
        text(dc, &font(scaled(13), 400, "Segoe UI"), 0xFFFFFF, &r, DT_CENTER | DT_VCENTER, tr("Đang cuộn... Esc để dừng và giữ ảnh", "Scrolling... Esc stops and keeps it"));
        let _ = EndPaint(hwnd, &ps);
    }
    LRESULT(0)
}
