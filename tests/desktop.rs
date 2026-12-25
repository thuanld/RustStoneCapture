//! Needs an unlocked desktop: cargo test --release --test desktop -- --ignored --test-threads=1

use ruststone::capture::{Frozen, Image, Selection};
use ruststone::config::Format;
use ruststone::doc::Kind;
use ruststone::bars::{Cmd, Prop, Tool};
use ruststone::geom::Rect;
use ruststone::objects::{Top, Tree};
use ruststone::overlay::{self, Mode};
use ruststone::saver;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ruststone-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn sample() -> Image {
    let img = Image::new(37, 21).unwrap();
    for y in 0..21 {
        for x in 0..37 {
            ruststone::win::fill(img.dc(), &Rect::new(x, y, 1, 1), (x * 6) as u32 | ((y * 12) as u32) << 8 | 0x400000);
        }
    }
    img
}

fn save(img: &Image, dir: &Path, name: &str, format: &str) -> i32 {
    std::env::set_var("RUSTSTONE_QUIET", "1");
    let args = [(img.section.0 as usize).to_string(), img.w.to_string(), img.h.to_string(), format.into(), "90".into(), "auto".into(), dir.join(name).display().to_string(), String::new(), String::new()];
    saver::child(&args)
}

fn decode(path: &Path) -> (u32, u32, Vec<u8>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).unwrap();
        let src = WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, &d.GetFrame(0).unwrap()).unwrap();
        let (mut w, mut h) = (0, 0);
        src.GetSize(&mut w, &mut h).unwrap();
        let mut v = vec![0; (w * h * 3) as usize];
        src.CopyPixels(std::ptr::null(), w * 3, &mut v).unwrap();
        (w, h, v)
    }
}

#[test]
#[ignore]
fn png_is_pixel_identical_and_never_overwrites() {
    let (img, d) = (sample(), dir("png"));
    assert_eq!(save(&img, &d, "a", "png"), 0);
    assert_eq!(save(&img, &d, "a", "png"), 0);
    let want: Vec<u8> = img.bits().chunks(4).flat_map(|p| p[..3].to_vec()).collect();
    for name in ["a.png", "a (2).png"] {
        assert_eq!(decode(&d.join(name)), (37, 21, want.clone()));
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "no temporary files left");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
#[ignore]
fn every_format_is_written_with_the_right_size() {
    let (img, d) = (sample(), dir("formats"));
    for (_, ext) in Format::ALL {
        assert_eq!(save(&img, &d, "ảnh đẹp", ext), 0, "{ext}");
        let (w, h, _) = decode(&d.join(format!("ảnh đẹp.{ext}")));
        assert_eq!((w, h), (37, 21), "{ext}");
    }
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
#[ignore]
fn unwritable_folder_reports_failure() {
    let d = dir("blocked");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("file"), b"x").unwrap();
    assert_eq!(save(&sample(), &d.join("file"), "a", "png"), 1);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
#[ignore]
fn freehand_and_several_are_white_outside() {
    let f = Frozen::grab(false).unwrap();
    let tri = Selection::Freehand(vec![(10, 10), (110, 10), (10, 110)]);
    let img = f.cut(&tri).unwrap();
    assert_eq!((img.w, img.h), (101, 101));
    let last = &img.bits()[img.bits().len() - 4..];
    assert_eq!(&last[..3], [255, 255, 255]);
    let img = f.cut(&Selection::Several(vec![Rect::new(0, 0, 10, 10), Rect::new(50, 50, 10, 10)])).unwrap();
    assert_eq!((img.w, img.h), (60, 60));
    let gap = (30 * 60 + 30) * 4;
    assert_eq!(&img.bits()[gap..gap + 3], [255, 255, 255]);
}

#[test]
#[ignore]
fn two_hundred_captures_leak_nothing_and_are_fast() {
    let count = || unsafe {
        let mut n = 0;
        GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap();
        (GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), n)
    };
    let one = || {
        let f = Frozen::grab(true).unwrap();
        let _ = f.cut(&Selection::Rect(f.area)).unwrap();
        let _ = f.cut(&Selection::Freehand(vec![(0, 0), (50, 0), (0, 50)])).unwrap();
    };
    one();
    let (before, mut times) = (count(), Vec::new());
    for _ in 0..200 {
        let t = Instant::now();
        let f = Frozen::grab(false).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1e3);
        drop(f);
        one();
    }
    let after = count();
    times.sort_by(f64::total_cmp);
    println!("grab median {:.1} ms, p95 {:.1} ms; gdi/handles {before:?} -> {after:?}", times[100], times[190]);
    assert!(after.0 <= before.0 + 1 && after.1 <= before.1 + 2);
    assert!(times[100] < 60.0);
}

/// Runs the overlay while another thread posts mouse and key messages to it.
fn drive(mode: Mode, tree: Tree, script: Vec<(u32, usize, i32, i32)>) -> Option<Selection> {
    let f = Frozen::grab(false).unwrap();
    let t = std::thread::spawn(move || unsafe {
        let start = Instant::now();
        let hwnd = loop {
            if let Ok(h) = FindWindowW(overlay::CLASS, None) {
                if IsWindowVisible(h).as_bool() {
                    break h.0 as isize;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(5), "overlay did not appear");
            std::thread::sleep(Duration::from_millis(5));
        };
        for (msg, wp, x, y) in script {
            let lp = LPARAM((y as u16 as isize) << 16 | x as u16 as isize);
            PostMessageW(HWND(hwnd as *mut _), msg, WPARAM(wp), lp).unwrap();
        }
    });
    let r = overlay::pick(&f, &tree, mode).unwrap();
    t.join().unwrap();
    r
}

const DOWN: u32 = WM_LBUTTONDOWN;
const UP: u32 = WM_LBUTTONUP;
const MOVE: u32 = WM_MOUSEMOVE;

fn tree() -> Tree {
    Tree(vec![Top { rect: Rect::new(100, 100, 400, 300), kids: vec![Rect::new(120, 120, 50, 40), Rect::new(300, 200, 60, 30)] }])
}

#[test]
#[ignore]
fn overlay_modes() {
    let origin = ruststone::win::virtual_screen();
    let shift = |s: Option<Selection>| match s {
        Some(Selection::Rect(r)) => Some(r.offset(-origin.x, -origin.y)),
        None => None,
        other => panic!("{other:?}"),
    };
    // The tree is in screen coordinates; the posted points are relative to the overlay.
    let moved = || {
        let mut t = tree();
        for w in &mut t.0 {
            w.rect = w.rect.offset(origin.x, origin.y);
            w.kids.iter_mut().for_each(|k| *k = k.offset(origin.x, origin.y));
        }
        t
    };
    let drag = |a: (i32, i32), b: (i32, i32)| vec![(DOWN, 1, a.0, a.1), (MOVE, 1, (a.0 + b.0) / 2, (a.1 + b.1) / 2), (UP, 0, b.0, b.1)];
    let want = Some(Rect::new(200, 150, 101, 51));
    assert_eq!(shift(drive(Mode::Region, moved(), drag((200, 150), (300, 200)))), want);
    assert_eq!(shift(drive(Mode::Region, moved(), drag((300, 200), (200, 150)))), want, "reversed drag");
    assert_eq!(shift(drive(Mode::Region, moved(), drag((250, 250), (250, 250)))), Some(Rect::new(100, 100, 400, 300)), "click takes the window");
    let edge = shift(drive(Mode::Region, moved(), drag((200, 150), (-40, -30)))).unwrap();
    assert_eq!(edge, Rect::new(0, 0, 201, 151), "clamped to the screen");
    assert_eq!(shift(drive(Mode::Object, moved(), drag((130, 130), (130, 130)))), Some(Rect::new(120, 120, 50, 40)));
    assert_eq!(shift(drive(Mode::Fixed(200, 100), moved(), drag((500, 400), (500, 400)))), Some(Rect::new(400, 350, 200, 100)));
    assert_eq!(shift(drive(Mode::Fixed(200, 100), moved(), drag((5, 5), (5, 5)))), Some(Rect::new(0, 0, 200, 100)), "kept on screen");
    assert_eq!(drive(Mode::Region, moved(), vec![(WM_KEYDOWN, 27, 0, 0)]), None, "Esc cancels");
    assert_eq!(drive(Mode::Region, moved(), vec![(DOWN, 1, 200, 200), (WM_RBUTTONUP, 0, 210, 210), (WM_RBUTTONUP, 0, 210, 210)]), None, "right click steps back, then cancels");
    let two = drive(Mode::Object, moved(), vec![(DOWN, 1, 130, 130), (UP, 8, 130, 130), (DOWN, 1, 310, 210), (UP, 0, 310, 210)]);
    assert!(matches!(two, Some(Selection::Several(v)) if v.len() == 2));
    let line = vec![(DOWN, 1, 200, 200), (MOVE, 1, 400, 400), (UP, 0, 500, 500), (WM_HOTKEY, 27, 0, 0)];
    assert_eq!(drive(Mode::Freehand, moved(), line), None, "a straight line is not a shape");
    let free = drive(Mode::Freehand, moved(), vec![(DOWN, 1, 200, 200), (MOVE, 1, 300, 200), (MOVE, 1, 300, 300), (UP, 0, 200, 300)]).unwrap();
    assert_eq!(free.bounds().offset(-origin.x, -origin.y), Rect::new(200, 200, 101, 101));
}

#[test]
#[ignore]
fn saves_in_the_same_second_all_survive() {
    use windows::core::PWSTR;
    std::env::set_var("RUSTSTONE_QUIET", "1");
    let (img, d) = (sample(), dir("race"));
    let mut running = Vec::new();
    for _ in 0..12 {
        let line = format!("\"{}\" --save {} 37 21 png 90 auto \"{}\" \"\" \"\"", env!("CARGO_BIN_EXE_ruststone"), img.section.0 as usize, d.join("same").display());
        let mut line = ruststone::win::wide(&line);
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe { CreateProcessW(None, PWSTR(line.as_mut_ptr()), None, None, true, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi).unwrap() };
        running.push(pi.hProcess);
    }
    for p in running {
        unsafe { WaitForSingleObject(p, 20_000) };
    }
    let files: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(files.len(), 12, "{files:?}");
    files.iter().for_each(|f| assert_eq!(decode(f).0, 37));
    std::fs::remove_dir_all(d).unwrap();
}

/// The panel must be missing from captures; it is also drawn to a file for a look by eye.
#[test]
#[ignore]
fn panel_is_invisible_to_captures() {
    use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_INVALIDATE, RDW_UPDATENOW};
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    let hwnd = ruststone::panel::create(Some((300, 300))).unwrap();
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    let area = ruststone::win::from_win(&r);
    let grab = || {
        let f = Frozen::grab(false).unwrap();
        f.cut(&Selection::Rect(area)).unwrap().bits().to_vec()
    };
    let show = |on| {
        ruststone::panel::show(hwnd, on);
        let _ = unsafe { RedrawWindow(hwnd, None, None, RDW_INVALIDATE | RDW_UPDATENOW) };
        std::thread::sleep(Duration::from_millis(300));
    };
    // The panel's own colour.
    let c = ruststone::look::theme().app.to_le_bytes();
    let share = |v: &[u8]| v.chunks(4).filter(|p| p[..3] == c[..3]).count() * 100 / (v.len() / 4);
    show(false);
    let without = share(&grab());
    show(true);
    let with = share(&grab());
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_NONE).unwrap() };
    show(true);
    let exposed = share(&grab());
    println!("panel colour in capture: hidden {without}%, shown {with}%, affinity off {exposed}%");
    let img = Image::new(area.w, area.h).unwrap();
    assert!(unsafe { PrintWindow(hwnd, img.dc(), PRINT_WINDOW_FLAGS(2)) }.as_bool());
    if let Some(d) = std::env::var_os("RUSTSTONE_LOOK") {
        assert_eq!(save(&img, Path::new(&d), "panel", "png"), 0);
    }
    unsafe { DestroyWindow(hwnd).unwrap() };
    assert!(exposed > 50 && with < exposed - 30);
}

/// Starts this exe the way the app does, with a settings file of its own.
fn launch(args: &str, ini: &Path) -> (HANDLE, u32) {
    use windows::core::PWSTR;
    std::env::set_var("RUSTSTONE_INI", ini);
    std::env::set_var("RUSTSTONE_QUIET", "1");
    let mut line = ruststone::win::wide(&format!("\"{}\" {args}", env!("CARGO_BIN_EXE_ruststone")));
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe { CreateProcessW(None, PWSTR(line.as_mut_ptr()), None, None, true, PROCESS_CREATION_FLAGS(0), None, None, &si, &mut pi).unwrap() };
    (pi.hProcess, pi.dwProcessId)
}

/// Visible window of a class in one process, so other running copies are left alone.
fn window(class: windows::core::PCWSTR, pid: u32) -> HWND {
    let start = Instant::now();
    loop {
        let mut after = HWND::default();
        while let Ok(h) = unsafe { FindWindowExW(None, after, class, None) } {
            let mut p = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
            if p == pid && unsafe { IsWindowVisible(h) }.as_bool() {
                std::thread::sleep(Duration::from_millis(300));
                return h;
            }
            after = h;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "window did not appear");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn look(hwnd: HWND, name: &str) {
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    let Some(d) = std::env::var_os("RUSTSTONE_LOOK") else { return };
    std::thread::sleep(Duration::from_millis(200));
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    let img = Image::new(r.right - r.left, r.bottom - r.top).unwrap();
    let _ = unsafe { PrintWindow(hwnd, img.dc(), PRINT_WINDOW_FLAGS(2)) };
    save(&img, Path::new(&d), name, "png");
}

fn say(h: HWND, msg: u32, wp: usize, x: i32, y: i32) {
    unsafe { PostMessageW(h, msg, WPARAM(wp), LPARAM((y as u16 as isize) << 16 | x as u16 as isize)).unwrap() };
    std::thread::sleep(Duration::from_millis(15));
}

/// An editor started on a picture, driven with posted messages.
struct Bench {
    h: HWND,
    pid: u32,
    process: HANDLE,
    dpi: i32,
    client: (i32, i32),
    origin: (i32, i32),
    language: String,
}

impl Bench {
    fn new(img: &Image, ini: &Path) -> Self {
        let language = ruststone::config::Settings::parse(&std::fs::read_to_string(ini).unwrap(), "C:\\x".into()).language;
        let (process, pid) = launch(&format!("--edit {} {} {}", img.section.0 as usize, img.w, img.h), ini);
        let h = window(ruststone::edit::CLASS, pid);
        let mut r = RECT::default();
        unsafe { GetClientRect(h, &mut r).unwrap() };
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) } as i32;
        // At 100% the picture is centred between the bars.
        let b = ruststone::bars::Bars::new(dpi);
        let origin = (b.left + (r.right - b.left - img.w) / 2, b.top + (r.bottom - b.top - b.bottom - img.h) / 2);
        Self { h, pid, process, dpi, client: (r.right, r.bottom), origin, language }
    }

    fn mouse(&self, msg: u32, p: (i32, i32)) {
        say(self.h, msg, usize::from(msg != UP), self.origin.0 + p.0, self.origin.1 + p.1);
    }

    fn click(&self, p: (i32, i32)) {
        self.mouse(DOWN, p);
        self.mouse(UP, p);
    }

    fn drag(&self, a: (i32, i32), b: (i32, i32)) {
        self.mouse(DOWN, a);
        self.mouse(MOVE, ((a.0 + b.0) / 2, (a.1 + b.1) / 2));
        self.mouse(MOVE, b);
        self.mouse(UP, b);
    }

    fn key(&self, k: u8) {
        say(self.h, WM_KEYDOWN, k.into(), 0, 0);
    }

    fn place(&self, c: Cmd, kind: Kind) -> (i32, i32) {
        // Places depend on the length of the words, and saving a screenshot changes the language of this process.
        ruststone::win::set_language(&self.language);
        let r = ruststone::bars::layout(self.dpi, self.client, Tool::Draw(kind)).into_iter().find(|b| b.0 == c).unwrap_or_else(|| panic!("{c:?} is not shown")).1;
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    /// A button of the property bar, as it is for one kind.
    fn set(&self, c: Cmd, kind: Kind) {
        let (x, y) = self.place(c, kind);
        for m in [DOWN, UP] {
            say(self.h, m, 0, x, y);
        }
    }

    fn press(&self, c: Cmd) {
        self.set(c, Kind::Box);
    }

    fn turn(&self, p: Prop, kind: Kind, delta: i16) {
        let (x, y) = self.place(Cmd::Prop(p), kind);
        let mut at = POINT { x, y };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.h, &mut at);
            PostMessageW(self.h, WM_MOUSEWHEEL, WPARAM((delta as u16 as usize) << 16), LPARAM((at.y as u16 as isize) << 16 | at.x as u16 as isize)).unwrap();
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    /// Opens the palette of a colour and picks one of its fields.
    fn color(&self, p: Prop, kind: Kind, cell: (i32, i32)) {
        self.set(Cmd::Prop(p), kind);
        let popup = window(ruststone::gallery::CLASS, self.pid);
        look(popup, "palette");
        let s = ruststone::win::scaled;
        let (x, y) = (s(10 + 37 * cell.0 + 16), ruststone::gallery::title_height() + s(10 + 27 * cell.1 + 11));
        // The release of the click that opened it must choose nothing.
        say(popup, UP, 0, x, y);
        assert!(unsafe { IsWindow(popup) }.as_bool(), "still open");
        say(popup, DOWN, 0, x, y);
        say(popup, UP, 0, x, y);
        std::thread::sleep(Duration::from_millis(150));
    }

    fn entry(&self) -> Option<HWND> {
        unsafe { FindWindowExW(self.h, None, windows::core::w!("EDIT"), None) }.ok()
    }

    fn write(&self, s: &str) {
        let start = Instant::now();
        let e = loop {
            if let Some(e) = self.entry() {
                break e;
            }
            assert!(start.elapsed() < Duration::from_secs(3), "text box");
            std::thread::sleep(Duration::from_millis(20));
        };
        s.encode_utf16().for_each(|c| say(e, WM_CHAR, c.into(), 0, 0));
    }
}

impl Drop for Bench {
    /// A failed check must not leave our window behind.
    fn drop(&mut self) {
        let _ = unsafe { TerminateProcess(self.process, 1) };
    }
}

const UNDO: Cmd = Cmd::Undo;
const REDO: Cmd = Cmd::Redo;
const DELETE: Cmd = Cmd::Delete;
const SAVE: Cmd = Cmd::Save;
const VK_DOWN: u8 = 0x28;

#[test]
#[ignore]
fn editor_annotations_stay_editable() {
    let d = dir("editor");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\noutput=file\r\n", d.display())).unwrap();
    let img = Image::new(900, 500).unwrap();
    ruststone::win::fill(img.dc(), &Rect::new(0, 0, 900, 500), 0xFFFFFF);
    for i in 0..12 {
        ruststone::win::fill(img.dc(), &Rect::new(40 + i * 60, 300, 30, 60), 0x3060A0);
    }
    let e = Bench::new(&img, &ini);
    // Draw an arrow, then pick it with the select tool and move it down.
    e.key(b'A');
    e.drag((100, 60), (300, 60));
    e.key(b'V');
    e.click((700, 450));
    e.drag((200, 60), (200, 160));
    // Draw a box, pull its corner and make it purple while it is still selected.
    e.key(b'R');
    e.drag((400, 100), (560, 200));
    e.drag((560, 200), (600, 240));
    e.press(Cmd::Preset(1));
    look(e.h, "editor-selected");
    e.key(b'B');
    e.drag((40, 290), (280, 370));
    // Three numbers; deleting the second one leaves 1 and 2.
    e.key(b'N');
    for x in [60, 120, 180] {
        e.click((x, 440));
    }
    e.key(b'V');
    e.click((120, 440));
    e.press(DELETE);
    // Text, then changed by a double click.
    e.key(b'T');
    e.click((640, 60));
    e.write("Nháp");
    e.key(b'V');
    e.mouse(WM_LBUTTONDBLCLK, (650, 72));
    e.mouse(UP, (650, 72));
    e.write("Chú thích đẹp\rhai dòng");
    // Coming back to the window must continue the text, not press tool keys.
    say(e.h, WM_SETFOCUS, 0, 0, 0);
    let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(e.h, None), &mut gui).unwrap() };
    assert_eq!(Some(gui.hwndFocus), e.entry(), "focus returns to the text box");
    look(e.h, "editor-typing");
    e.key(b'V');
    // A held arrow key is one undo step.
    e.click((200, 160));
    for _ in 0..20 {
        e.key(VK_DOWN);
    }
    e.press(UNDO);
    // Undo while typing takes back only that text.
    e.key(b'T');
    e.click((700, 200));
    e.write("Thừa");
    e.press(UNDO);
    // The click that finishes a text does not start another one.
    e.click((650, 250));
    e.write("Một");
    e.click((760, 420));
    std::thread::sleep(Duration::from_millis(500));
    assert!(e.entry().is_none(), "no second text box");
    e.press(UNDO);
    // A callout is dragged from the spot to the text.
    e.key(b'K');
    e.drag((560, 400), (660, 430));
    e.write("Chỗ này");
    e.key(b'V');
    // One box too many: undone, redone, undone.
    e.key(b'R');
    e.drag((30, 30), (60, 60));
    e.press(UNDO);
    e.press(REDO);
    look(e.h, "editor");
    e.press(UNDO);
    let mem = memory(e.process);
    e.key(b'C');
    e.drag((20, 20), (860, 480));
    look(e.h, "editor-cropped");
    e.press(SAVE);
    let out = d.join("out.png");
    let start = Instant::now();
    while std::fs::metadata(&out).map_or(0, |m| m.len()) == 0 && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    let (w, hh, v) = decode(&out);
    if let Ok(l) = std::env::var("RUSTSTONE_LOOK") {
        std::fs::copy(&out, Path::new(&l).join("editor-result.png")).unwrap();
    }
    assert_eq!((w, hh), (840, 460));
    let at = |x: u32, y: u32| {
        let p = &v[((y - 20) * w + (x - 20)) as usize * 3..][..3];
        u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])
    };
    assert_eq!((at(290, 160), at(200, 60)), (0xE11D48, 0xFFFFFF), "arrow was moved");
    assert_eq!((at(401, 150), at(598, 150)), (0x5B21B6, 0x5B21B6), "box is purple and wider");
    assert_eq!((at(559, 150), at(500, 150)), (0xFFFFFF, 0xFFFFFF), "old edge is gone");
    assert_eq!(at(460, 320), 0x3060A0, "bars outside the blur are untouched");
    assert_ne!(at(100, 320), 0x3060A0, "blurred");
    assert_eq!((at(60, 427), at(120, 427), at(180, 427)), (0xE11D48, 0xFFFFFF, 0xE11D48), "second number deleted");
    assert_eq!(at(31, 45), 0xFFFFFF, "undone box is gone");
    let ink = (640..850).flat_map(|x| (55..100).map(move |y| (x, y))).filter(|&(x, y)| at(x, y) != 0xFFFFFF).count();
    assert!(ink > 300, "text is there: {ink}");
    let ink = (640..780).flat_map(|x| (100..125).map(move |y| (x, y))).filter(|&(x, y)| at(x, y) != 0xFFFFFF).count();
    assert!(ink > 200, "second line is there: {ink}");
    let extra = (620..850).flat_map(|x| (190..290).map(move |y| (x, y))).filter(|&(x, y)| at(x, y) != 0xFFFFFF).count();
    assert_eq!(extra, 0, "undone texts are gone");
    println!("editor private memory {mem:.1} MB");
    say(e.h, WM_CLOSE, 0, 0, 0);
    assert_eq!(unsafe { WaitForSingleObject(e.process, 5000) }, WAIT_OBJECT_0, "closes without asking after a save");
    // The tools file is written after the window is gone, next to the settings.
    assert!(d.join("ruststone-editor.ini").exists());
    std::fs::remove_dir_all(d).unwrap();
}

/// Every tool and property on one picture, mostly to look at with RUSTSTONE_LOOK.
#[test]
#[ignore]
fn editor_tools_and_properties() {
    let d = dir("editorall");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=dark\r\noutput=file\r\n", d.display())).unwrap();
    let img = Image::new(1000, 560).unwrap();
    ruststone::win::fill(img.dc(), &Rect::new(0, 0, 1000, 560), 0xF7F9FC);
    for i in 0..9 {
        ruststone::win::fill(img.dc(), &Rect::new(40 + i * 100, 440, 60, 80), 0x3060A0 + i as u32 * 0x100800);
    }
    let e = Bench::new(&img, &ini);
    e.key(b'A');
    e.drag((40, 160), (120, 40));
    // Bend it by the middle handle, thicker by the wheel.
    e.drag((80, 100), (60, 70));
    e.turn(Prop::Width, Kind::Arrow, 120);
    e.turn(Prop::Width, Kind::Arrow, 120);
    look(e.h, "all-arrow");
    e.key(b'W');
    e.drag((160, 160), (260, 50));
    e.key(b'L');
    e.drag((290, 160), (380, 50));
    e.key(b'R');
    e.drag((420, 50), (540, 130));
    e.turn(Prop::Round, Kind::Box, 1200);
    for _ in 0..6 {
        e.turn(Prop::Round, Kind::Box, 120);
    }
    e.key(b'O');
    e.drag((420, 150), (540, 210));
    // Corner by corner; the switch turns it into a curve.
    e.key(b'Y');
    for p in [(580, 160), (630, 60), (690, 150)] {
        e.click(p);
    }
    e.click((750, 60));
    e.key(13);
    e.set(Cmd::Prop(Prop::Smooth), Kind::Poly);
    e.key(b'J');
    e.drag((790, 50), (790, 160));
    e.key(b'N');
    e.click((840, 80));
    e.click((890, 80));
    e.key(b'K');
    e.drag((840, 220), (870, 150));
    e.write("Ghi chú\rhai dòng");
    look(e.h, "all-callout-typing");
    e.key(b'T');
    e.click((40, 220));
    e.write("Chữ có viền, bóng");
    e.key(b'V');
    e.key(b'T');
    e.click((40, 290));
    e.write("Tô sáng bằng bút");
    e.key(b'M');
    e.drag((45, 306), (240, 306));
    e.key(b'H');
    e.drag((330, 290), (480, 330));
    e.key(b'B');
    e.drag((30, 430), (210, 530));
    e.key(b'G');
    e.drag((420, 400), (560, 540));
    look(e.h, "all-tools");
    e.press(Cmd::Cursor);
    e.key(b'S');
    e.drag((20, 20), (980, 350));
    look(e.h, "all-spotlight");
    e.press(SAVE);
    let out = d.join("out.png");
    let start = Instant::now();
    while std::fs::metadata(&out).map_or(0, |m| m.len()) == 0 && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, v) = decode(&out);
    assert_eq!((w, h), (1000, 560));
    let at = |x: u32, y: u32| u32::from(v[((y * w + x) * 3) as usize]);
    assert_eq!(at(300, 200), 0xFC, "lit part is untouched");
    assert!(at(990, 200) < 0x90, "the rest is darker");
    println!("memory with every tool {:.1} MB", memory(e.process));
    say(e.h, WM_CLOSE, 0, 0, 0);
    assert_eq!(unsafe { WaitForSingleObject(e.process, 5000) }, WAIT_OBJECT_0);
    std::fs::remove_dir_all(d).unwrap();
}

/// Changes to the picture itself: tools, pop-ups and one dialog.
#[test]
#[ignore]
fn editor_changes_the_picture() {
    let d = dir("editorpic");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\noutput=file\r\n", d.display())).unwrap();
    let img = Image::new(900, 500).unwrap();
    ruststone::win::fill(img.dc(), &Rect::new(0, 0, 900, 500), 0xF7F9FC);
    for i in 0..6 {
        ruststone::win::fill(img.dc(), &Rect::new(40 + i * 140, 60, 80, 60), 0x3060A0);
    }
    let e = Bench::new(&img, &ini);
    // Part of the picture moves; what it leaves takes the colour around it.
    e.key(b'D');
    e.drag((30, 50), (130, 130));
    look(e.h, "pic-area");
    e.drag((80, 90), (80, 290));
    e.key(b'D');
    // Another part is cleared.
    e.drag((170, 50), (270, 130));
    e.press(DELETE);
    // Rubbed out, starting beside the thing.
    e.key(b'E');
    for y in [62, 78, 94, 110, 122] {
        e.drag((305, y), (420, y));
    }
    // Filled with the first colour.
    e.key(b'F');
    e.color(Prop::Color, Kind::Bucket, (1, 1));
    e.click((500, 90));
    e.key(b'V');
    // A ready-made style for a box, then an emoji.
    e.key(b'R');
    e.set(Cmd::Preset(2), Kind::Box);
    // Its colour comes from the picture: the second button below the colours.
    e.color(Prop::Color, Kind::Box, (2, 4));
    e.click((640, 90));
    e.drag((600, 300), (700, 380));
    e.press(Cmd::Emoji);
    let popup = window(ruststone::gallery::CLASS, e.pid);
    look(popup, "pic-emoji");
    let s = ruststone::win::scaled;
    for m in [DOWN, UP] {
        say(popup, m, 0, s(27), ruststone::gallery::title_height() + s(27));
    }
    std::thread::sleep(Duration::from_millis(400));
    look(e.h, "pic-tools");
    // The dialog previews its values and Cancel takes them back.
    e.key(b'V');
    let open = |item: usize| {
        let (x, y) = e.place(Cmd::Adjust, Kind::Box);
        say(e.h, DOWN, 0, x, y);
        std::thread::sleep(Duration::from_millis(300));
        for _ in 0..=item {
            say(e.h, WM_KEYDOWN, VK_DOWN.into(), 0, 0);
        }
        say(e.h, WM_KEYDOWN, 13, 0, 0);
        let f = window(ruststone::form::CLASS, e.pid);
        std::thread::sleep(Duration::from_millis(400));
        f
    };
    let gone = |f: HWND| {
        let start = Instant::now();
        while unsafe { IsWindow(f) }.as_bool() {
            assert!(start.elapsed() < Duration::from_secs(3), "dialog closes");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    for (item, name) in [(9, "edge"), (12, "tone")] {
        let f = open(item);
        look(f, &format!("pic-{name}-dialog"));
        look(e.h, &format!("pic-{name}-preview"));
        say(f, WM_COMMAND, 2, 0, 0);
        gone(f);
    }
    let f = open(0);
    let set = |id: i32, s: &str| {
        let t = ruststone::win::wide(s);
        unsafe { SendMessageW(GetDlgItem(f, id).unwrap(), WM_SETTEXT, WPARAM(0), LPARAM(t.as_ptr() as isize)) };
        std::thread::sleep(Duration::from_millis(200));
    };
    set(ruststone::form::FIRST, "1800");
    look(f, "pic-resize-dialog");
    say(f, WM_COMMAND, 1, 0, 0);
    gone(f);
    look(e.h, "pic-resized");
    println!("memory after changing the picture {:.1} MB", memory(e.process));
    e.press(SAVE);
    let out = d.join("out.png");
    let start = Instant::now();
    while std::fs::metadata(&out).map_or(0, |m| m.len()) == 0 && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, v) = decode(&out);
    assert_eq!((w, h), (1800, 1000), "twice the size, height followed");
    let at = |x: u32, y: u32| {
        let p = &v[((2 * y * w + 2 * x) * 3) as usize..][..3];
        u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])
    };
    assert_eq!((at(80, 90), at(80, 290)), (0xF7F9FC, 0x3060A0), "moved");
    assert_eq!(at(220, 90), 0xF7F9FC, "cleared");
    assert_eq!(at(360, 90), 0xF7F9FC, "erased");
    assert_eq!(at(601, 340), 0x3060A0, "colour taken from the picture");
    assert_eq!((at(500, 90), at(640, 90)), (0xE11D48, 0x3060A0), "filled, only there");
    say(e.h, WM_CLOSE, 0, 0, 0);
    assert_eq!(unsafe { WaitForSingleObject(e.process, 5000) }, WAIT_OBJECT_0);
    std::fs::remove_dir_all(d).unwrap();
}

/// Orders of steps that once broke the editor.
#[test]
#[ignore]
fn editor_survives_odd_orders() {
    let d = dir("editorodd");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nlanguage=vi\r\noutput=file\r\n", d.display())).unwrap();
    let img = Image::new(800, 400).unwrap();
    ruststone::win::fill(img.dc(), &Rect::new(0, 0, 800, 400), 0xF7F9FC);
    ruststone::win::fill(img.dc(), &Rect::new(100, 100, 300, 200), 0x3060A0);
    let e = Bench::new(&img, &ini);
    let menu = |item: usize| {
        let (x, y) = e.place(Cmd::Adjust, Kind::Box);
        say(e.h, DOWN, 0, x, y);
        std::thread::sleep(Duration::from_millis(300));
        for _ in 0..=item {
            say(e.h, WM_KEYDOWN, VK_DOWN.into(), 0, 0);
        }
        say(e.h, WM_KEYDOWN, 13, 0, 0);
        std::thread::sleep(Duration::from_millis(300));
    };
    // Turned right, cropped to the lower part, crop opened again, all undone, then Esc.
    menu(1);
    look(e.h, "odd-turned");
    e.key(b'C');
    e.drag((400, 330), (480, 380));
    e.key(13);
    e.key(b'C');
    e.press(UNDO);
    e.press(UNDO);
    e.key(27);
    look(e.h, "odd-back");
    // Resizing out of the crop tool: Esc afterwards must not cut the new picture with the old frame.
    e.key(b'C');
    e.drag((100, 100), (300, 300));
    menu(0);
    say(window(ruststone::form::CLASS, e.pid), WM_COMMAND, 2, 0, 0);
    std::thread::sleep(Duration::from_millis(200));
    e.press(UNDO);
    for (item, name) in [(13, "grow"), (11, "caption"), (9, "edge"), (12, "tone")] {
        menu(item);
        let f = window(ruststone::form::CLASS, e.pid);
        let set = |id: i32, msg: u32, wp: usize, lp: isize| unsafe { SendMessageW(GetDlgItem(f, ruststone::form::FIRST + id).unwrap(), msg, WPARAM(wp), LPARAM(lp)) };
        if name == "grow" {
            // An empty number is refused, not quietly replaced.
            let t = ruststone::win::wide("");
            set(0, WM_SETTEXT, 0, t.as_ptr() as isize);
            say(f, WM_COMMAND, 1, 0, 0);
            std::thread::sleep(Duration::from_millis(200));
            assert!(unsafe { IsWindow(f) }.as_bool(), "stays open");
        }
        if name == "caption" {
            let t = ruststone::win::wide("Hình 1: chú thích của ảnh");
            set(0, WM_SETTEXT, 0, t.as_ptr() as isize);
        }
        if name == "edge" {
            // Torn edge: moves the slider as a click right of it does.
            for _ in 0..4 {
                set(2, WM_KEYDOWN, 0x22, 0);
            }
        }
        std::thread::sleep(Duration::from_millis(500));
        look(f, &format!("odd-{name}-dialog"));
        look(e.h, &format!("odd-{name}"));
        say(f, WM_COMMAND, 2, 0, 0);
        std::thread::sleep(Duration::from_millis(200));
    }
    e.key(b'T');
    e.set(Cmd::Prop(Prop::Color), Kind::Text);
    let popup = window(ruststone::gallery::CLASS, e.pid);
    look(popup, "odd-palette");
    say(popup, DOWN, 0, -50, -50);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!unsafe { IsWindow(popup) }.as_bool(), "a click outside closes the pop-up");
    assert_eq!(unsafe { WaitForSingleObject(e.process, 0) }, WAIT_TIMEOUT, "still running");
    std::fs::remove_dir_all(d).unwrap();
}

/// How long the editor needs per mouse move, on a 4K picture that already has many annotations.
#[test]
#[ignore]
fn editor_is_quick_on_a_4k_picture() {
    let d = dir("editor4k");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\noutput=file\r\n", d.display())).unwrap();
    let img = Image::new(3840, 2160).unwrap();
    for i in 0..60 {
        ruststone::win::fill(img.dc(), &Rect::new(i * 64, 0, 32, 2160), 0x3060A0 + i as u32 * 900);
    }
    let e = Bench::new(&img, &ini);
    let mut r = RECT::default();
    unsafe { GetClientRect(e.h, &mut r).unwrap() };
    let (cx, cy) = (r.right / 2, r.bottom / 2);
    let send = |msg: u32, x: i32, y: i32| {
        let t = Instant::now();
        unsafe {
            SendMessageW(e.h, msg, WPARAM(1), LPARAM((y as isize) << 16 | x as isize));
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(e.h);
        }
        t.elapsed().as_secs_f64() * 1000.0
    };
    let mut finish = Vec::new();
    for (i, k) in b"AORPHB".iter().cycle().take(30).enumerate() {
        e.key(*k);
        let (x, y) = (cx - 250 + (i as i32 % 6) * 80, cy - 150 + (i as i32 / 6) * 60);
        send(DOWN, x, y);
        for s in 1..8 {
            send(MOVE, x + s * 7, y + s * 5);
        }
        finish.push(send(UP, x + 49, y + 35));
    }
    e.key(b'V');
    std::thread::sleep(Duration::from_millis(300));
    // The first shape is an arrow; its middle is inside the stroke.
    send(DOWN, cx - 250 + 24, cy - 150 + 17);
    let lift = send(MOVE, cx - 200, cy - 100);
    let mut moves: Vec<f64> = (0..100).map(|i| send(MOVE, cx - 200 + i * 2, cy - 100 + i)).collect();
    look(e.h, "editor-4k");
    let done = send(UP, cx, cy);
    finish.push(done);
    // A box with a shadow over nearly the whole picture.
    e.key(b'R');
    std::thread::sleep(Duration::from_millis(100));
    send(DOWN, cx - 600, cy - 270);
    let mut big: Vec<f64> = (0..40).map(|i| send(MOVE, cx + 400 + i * 4, cy + 250 + i * 2)).collect();
    big.sort_by(f64::total_cmp);
    println!("memory: whole-picture box, move median {:.1} ms, worst {:.1} ms", big[20], big[39]);
    finish.push(send(UP, cx, cy));
    moves.sort_by(f64::total_cmp);
    finish.sort_by(f64::total_cmp);
    println!(
        "memory: 4K editor {:.1} MB; move median {:.1} ms, worst {:.1} ms; first move {lift:.1} ms; release median {:.1} ms, worst {:.1} ms",
        memory(e.process), moves[50], moves[99], finish[finish.len() / 2], finish[finish.len() - 1]
    );
    // Ends our own child without the question about unsaved work.
    unsafe { TerminateProcess(e.process, 0).unwrap() };
    unsafe { WaitForSingleObject(e.process, 5000) };
    std::fs::remove_dir_all(d).unwrap();
}

fn memory(p: HANDLE) -> f64 {
    use windows::Win32::System::ProcessStatus::*;
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    let n = std::mem::size_of_val(&c) as u32;
    unsafe { GetProcessMemoryInfo(p, (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), n).unwrap() };
    c.PrivateUsage as f64 / 1048576.0
}

#[test]
#[ignore]
fn settings_dialog_saves_and_refuses_bad_values() {
    let d = dir("prefs");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nlanguage=vi\r\nlast=1,2,3,4\r\nhotkey_region=Ctrl+F9\r\n", d.display())).unwrap();
    let (process, pid) = launch("--settings", &ini);
    let h = window(ruststone::prefs::CLASS, pid);
    look(h, "settings");
    let item = |id| unsafe { GetDlgItem(h, id) }.unwrap();
    let set = |id, s: &str| {
        let t = ruststone::win::wide(s);
        unsafe { SendMessageW(item(id), WM_SETTEXT, WPARAM(0), LPARAM(t.as_ptr() as isize)) };
    };
    let pick = |id, n: usize| unsafe { SendMessageW(item(id), CB_SETCURSEL, WPARAM(n), LPARAM(0)) };
    let ok = || say(h, WM_COMMAND, 1, 0, 0);
    let read = || ruststone::config::Settings::parse(&std::fs::read_to_string(&ini).unwrap(), "C:\\x".into());
    set(108, "7");
    set(110, "10,20; 30,40");
    pick(105, 2);
    pick(200 + 10 * 5 + 4, 1 + 1 + 6); // fixed size: F6
    // A bad number keeps the dialog open, with a message, and saves nothing.
    set(104, "900");
    ok();
    let warning = window(windows::core::w!("#32770"), pid);
    look(warning, "settings-warning");
    assert_eq!(read().delay_s, 0);
    say(warning, WM_COMMAND, 1, 0, 0);
    std::thread::sleep(Duration::from_millis(200));
    set(104, "80");
    ok();
    assert_eq!(unsafe { WaitForSingleObject(process, 5000) }, WAIT_OBJECT_0);
    let s = read();
    assert_eq!((s.delay_s, s.jpeg_quality, s.output), (7, 80, ruststone::config::Output::File));
    assert_eq!(s.fixed_sizes, [(10, 20), (30, 40)]);
    assert_eq!((s.hotkeys[3].as_str(), s.hotkeys[5].as_str()), ("Ctrl+F9", "F6"));
    assert_eq!(s.last, Some(Rect::new(1, 2, 3, 4)), "state of the resident process is kept");
    std::fs::remove_dir_all(d).unwrap();
}

/// The light look, the smallest window, its lists of hidden buttons, and a crop that keeps its proportions.
#[test]
#[ignore]
fn editor_in_light_and_small() {
    let d = dir("editorsmall");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=light\r\noutput=file\r\n", d.display())).unwrap();
    let img = Image::new(780, 460).unwrap();
    ruststone::win::fill(img.dc(), &Rect::new(0, 0, 780, 460), 0xFFFFFF);
    ruststone::win::fill(img.dc(), &Rect::new(14, 130, 750, 200), 0xF3F0FD);
    let mut e = Bench::new(&img, &ini);
    e.key(b'A');
    e.set(Cmd::Preset(2), Kind::Arrow);
    e.drag((500, 260), (640, 180));
    e.key(b'X');
    e.click((60, 360));
    e.write("Khung chữ");
    e.key(b'K');
    e.drag((420, 200), (100, 60));
    e.write("Chưa bank");
    e.key(b'A');
    e.set(Cmd::Preset(0), Kind::Arrow);
    e.drag((345, 200), (465, 300));
    look(e.h, "light-arrow");
    e.key(b'V');
    let menu = |c: Cmd, kind: Kind, name: &str| {
        let (x, y) = e.place(c, kind);
        say(e.h, DOWN, 0, x, y);
        look(window(windows::core::w!("#32768"), e.pid), name);
        say(e.h, WM_KEYDOWN, 27, 0, 0);
        std::thread::sleep(Duration::from_millis(100));
    };
    menu(Cmd::Adjust, Kind::Box, "light-menu");
    e.key(b'R');
    unsafe { SetWindowPos(e.h, None, 0, 0, 800, 560, SWP_NOMOVE | SWP_NOZORDER).unwrap() };
    let mut r = RECT::default();
    unsafe { GetClientRect(e.h, &mut r).unwrap() };
    assert_eq!((r.right, r.bottom), (784, 521), "the smallest window");
    e.client = (r.right, r.bottom);
    let menu = |c: Cmd, kind: Kind, name: &str| {
        let (x, y) = e.place(c, kind);
        say(e.h, DOWN, 0, x, y);
        look(window(windows::core::w!("#32768"), e.pid), name);
        say(e.h, WM_KEYDOWN, 27, 0, 0);
        std::thread::sleep(Duration::from_millis(100));
    };
    menu(Cmd::MoreProps, Kind::Box, "light-more");
    // The wheel over the tools shows the last ones.
    let mut at = POINT { x: 30, y: 300 };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(e.h, &mut at);
        PostMessageW(e.h, WM_MOUSEWHEEL, WPARAM((-600i16 as u16 as usize) << 16), LPARAM((at.y as u16 as isize) << 16 | at.x as u16 as isize)).unwrap();
    }
    look(e.h, "light-small");
    // A square crop, straight from the button.
    e.key(b'C');
    let crop = ruststone::bars::layout(e.dpi, e.client, Tool::Crop);
    let (x, y) = crop.iter().find(|b| b.0 == Cmd::Ratio(1, 1)).map(|b| (b.1.x + 5, b.1.y + 5)).unwrap();
    say(e.h, DOWN, 0, x, y);
    say(e.h, UP, 0, x, y);
    look(e.h, "light-crop");
    e.key(13);
    e.press(SAVE);
    let out = d.join("out.png");
    let start = Instant::now();
    while std::fs::metadata(&out).map_or(0, |m| m.len()) == 0 && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, _) = decode(&out);
    assert_eq!((w, h), (460, 460), "square");
    std::fs::remove_dir_all(d).unwrap();
}

/// Buttons of the strip of tabs.
fn on_tabs(e: &Bench, active: usize, n: usize, c: Cmd) -> (i32, i32) {
    // The menus before the tabs are as wide as their words.
    ruststone::win::set_language(&e.language);
    let s = ruststone::tabs::Strip { dpi: e.dpi, w: e.client.0, dark: false, active, hot: None, tabs: vec![Default::default(); n] };
    let r = s.buttons().into_iter().find(|b| b.0 == c).unwrap_or_else(|| panic!("{c:?} is not shown")).1;
    (r.x + 6 * r.w / 10, r.y + r.h / 2)
}

fn press_tab(e: &Bench, active: usize, n: usize, c: Cmd) {
    let (x, y) = on_tabs(e, active, n, c);
    for m in [DOWN, UP] {
        say(e.h, m, 0, x, y);
    }
    std::thread::sleep(Duration::from_millis(150));
}

/// Hands a picture over the way the resident process does.
fn give(section: HANDLE, w: i32, h: i32) -> bool {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    ruststone::tabs::offer(section, w, h, NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), 3000)
}

fn wait_file(p: &Path) {
    let start = Instant::now();
    while std::fs::metadata(p).map_or(0, |m| m.len()) == 0 {
        assert!(start.elapsed() < Duration::from_secs(8), "{p:?} was not saved");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
}

fn plain(w: i32, h: i32, rgb: u32) -> Image {
    let img = Image::new(w, h).unwrap();
    ruststone::win::fill(img.dc(), &Rect::new(0, 0, w, h), rgb);
    img
}

#[test]
#[ignore]
fn editor_keeps_several_pictures_in_tabs() {
    let d = dir("editortabs");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=light\r\noutput=file\r\n", d.display())).unwrap();
    let mut e = Bench::new(&plain(600, 300, 0xF7F9FC), &ini);
    let bars = ruststone::bars::Bars::new(e.dpi);
    let shows = |e: &mut Bench, w: i32, h: i32| {
        e.origin = (bars.left + (e.client.0 - bars.left - w) / 2, bars.top + (e.client.1 - bars.top - bars.bottom - h) / 2);
    };
    e.key(b'R');
    e.drag((100, 100), (200, 200));
    // The next capture, handed over the way the resident process does, and one through a process of its own.
    let second = plain(400, 200, 0xD0E8FF);
    assert!(give(second.section, 400, 200), "taken");
    drop(second);
    let third = plain(300, 260, 0xFFE8D0);
    let (child, _) = launch(&format!("--edit {} 300 260", third.section.0 as usize), &ini);
    assert_eq!(unsafe { WaitForSingleObject(child, 5000) }, WAIT_OBJECT_0, "no second window");
    drop(third);
    std::thread::sleep(Duration::from_millis(300));
    look(e.h, "tabs-three");
    // Third tab is in sight: draw and save it.
    shows(&mut e, 300, 260);
    e.key(b'R');
    e.drag((50, 50), (150, 150));
    e.press(SAVE);
    wait_file(&d.join("out.png"));
    let red = |v: &[u8], w: u32, x: u32, y: u32| {
        let p = &v[((y * w + x) * 3) as usize..][..3];
        p[2] > 200 && p[1] < 80
    };
    let (w, h, v) = decode(&d.join("out.png"));
    assert_eq!((w, h), (300, 260));
    assert!(red(&v, w, 50, 100), "drawn on the third");
    // Undo belongs to one tab: undoing in the empty second one changes nothing elsewhere.
    press_tab(&e, 2, 3, Cmd::Tab(1));
    e.press(UNDO);
    look(e.h, "tabs-second");
    press_tab(&e, 1, 3, Cmd::Tab(0));
    e.press(SAVE);
    wait_file(&d.join("out (2).png"));
    let (w, h, v) = decode(&d.join("out (2).png"));
    assert_eq!((w, h), (600, 300));
    assert!(red(&v, w, 100, 150), "the box of the first tab is still there");
    // A capture that arrives while a dialog is open waits in the last tab.
    let (x, y) = e.place(Cmd::Adjust, Kind::Box);
    say(e.h, DOWN, 0, x, y);
    std::thread::sleep(Duration::from_millis(300));
    say(e.h, WM_KEYDOWN, VK_DOWN.into(), 0, 0);
    say(e.h, WM_KEYDOWN, 13, 0, 0);
    let form = window(ruststone::form::CLASS, e.pid);
    let fourth = plain(200, 200, 0xE0FFE0);
    assert!(give(fourth.section, 200, 200));
    drop(fourth);
    std::thread::sleep(Duration::from_millis(200));
    look(e.h, "tabs-waiting");
    let t = ruststone::win::wide("1200");
    unsafe { SendMessageW(GetDlgItem(form, ruststone::form::FIRST).unwrap(), WM_SETTEXT, WPARAM(0), LPARAM(t.as_ptr() as isize)) };
    say(form, WM_COMMAND, 1, 0, 0);
    std::thread::sleep(Duration::from_millis(400));
    e.press(SAVE);
    wait_file(&d.join("out (3).png"));
    assert_eq!(decode(&d.join("out (3).png")).0, 1200, "the dialog changed the picture it was opened for");
    // An untouched tab closes at once.
    let (x, y) = on_tabs(&e, 0, 4, Cmd::Tab(1));
    say(e.h, WM_MBUTTONDOWN, 0, x, y);
    std::thread::sleep(Duration::from_millis(150));
    // Tabs now: first, third, fourth. A changed one asks, and stays when the answer is Cancel.
    press_tab(&e, 0, 3, Cmd::Tab(2));
    shows(&mut e, 200, 200);
    e.key(b'R');
    e.drag((50, 50), (150, 150));
    let question = |answer: usize| {
        let q = window(windows::core::w!("#32770"), e.pid);
        look(q, "tabs-question");
        say(q, WM_COMMAND, answer, 0, 0);
        std::thread::sleep(Duration::from_millis(300));
    };
    press_tab(&e, 2, 3, Cmd::CloseTab(2));
    question(2);
    look(e.h, "tabs-kept");
    // A second changed one, then the whole window: everything is saved, then it ends.
    press_tab(&e, 2, 3, Cmd::Tab(1));
    shows(&mut e, 300, 260);
    e.key(b'R');
    e.drag((160, 160), (250, 240));
    say(e.h, WM_CLOSE, 0, 0, 0);
    let q = window(windows::core::w!("#32770"), e.pid);
    look(q, "tabs-save-all");
    say(q, WM_COMMAND, 6, 0, 0);
    assert_eq!(unsafe { WaitForSingleObject(e.process, 10_000) }, WAIT_OBJECT_0, "ends");
    assert_eq!(decode(&d.join("out (4).png")).0, 300);
    assert_eq!(decode(&d.join("out (5).png")).0, 200);
    assert!(!give(plain(10, 10, 0).section, 10, 10), "no window left");
    std::fs::remove_dir_all(d).unwrap();
}

/// Dropped files, a file that is no picture, the limit, and what many large pictures cost.
#[test]
#[ignore]
fn editor_holds_many_large_tabs() {
    use windows::Win32::System::Memory::*;
    let d = dir("editormany");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=dark\r\noutput=file\r\n", d.display())).unwrap();
    let e = Bench::new(&plain(3840, 2160, 0x3060A0), &ini);
    let set = || {
        use windows::Win32::System::ProcessStatus::*;
        let mut c = PROCESS_MEMORY_COUNTERS::default();
        unsafe { GetProcessMemoryInfo(e.process, &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32).unwrap() };
        c.WorkingSetSize as f64 / 1048576.0
    };
    println!("memory: one 4K tab, private {:.1} MB, working set {:.0} MB", memory(e.process), set());
    let mut add = Vec::new();
    for i in 0..9 {
        let img = plain(3840, 2160, 0x203040 + i * 0x101010);
        let t = Instant::now();
        assert!(give(img.section, 3840, 2160));
        add.push(t.elapsed().as_secs_f64() * 1000.0);
        unsafe { SendMessageW(e.h, WM_NULL, WPARAM(0), LPARAM(0)) };
        std::thread::sleep(Duration::from_millis(200));
    }
    look(e.h, "tabs-ten");
    println!("memory: ten 4K tabs, private {:.1} MB, working set {:.0} MB", memory(e.process), set());
    let mut times = Vec::new();
    for i in 0..20 {
        let (from, to) = ((9 + i) % 10, i % 10);
        let (x, y) = on_tabs(&e, from, 10, Cmd::Tab(to));
        let t = Instant::now();
        unsafe {
            SendMessageW(e.h, DOWN, WPARAM(0), LPARAM((y as isize) << 16 | x as isize));
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(e.h);
        }
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    for v in [&mut add, &mut times] {
        v.sort_by(f64::total_cmp);
    }
    println!("memory: handing over median {:.1} ms, worst {:.1} ms; switching 4K tabs median {:.1} ms, worst {:.1} ms", add[4], add[8], times[10], times[19]);
    // Two files dropped on the window: one picture, one not.
    save(&sample(), &d, "ảnh thả", "png");
    std::fs::write(d.join("chữ.png"), "x").unwrap();
    let mut list: Vec<u16> = [20u16, 0, 0, 0, 0, 0, 0, 0, 1, 0].into();
    for f in ["ảnh thả.png", "chữ.png"] {
        list.extend(ruststone::win::wide(&d.join(f).display().to_string()));
    }
    list.push(0);
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, list.len() * 2).unwrap();
        std::ptr::copy_nonoverlapping(list.as_ptr(), GlobalLock(mem).cast(), list.len());
        let _ = GlobalUnlock(mem);
        PostMessageW(e.h, WM_DROPFILES, WPARAM(mem.0 as usize), LPARAM(0)).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    look(e.h, "tabs-dropped");
    let small = plain(50, 50, 0xFFFFFF);
    let taken = (0..40).take_while(|_| give(small.section, 50, 50)).count();
    assert_eq!(taken, ruststone::tabs::MOST - 11, "full, so the next one opens another window");
    std::thread::sleep(Duration::from_millis(500));
    look(e.h, "tabs-full");
    assert_eq!(unsafe { WaitForSingleObject(e.process, 0) }, WAIT_TIMEOUT, "still running");
    drop(e);
    std::fs::remove_dir_all(d).unwrap();
}

/// Pictures nobody saved, double clicks, a capture during a drag, and the same capture offered twice.
#[test]
#[ignore]
fn editor_tabs_lose_nothing() {
    let d = dir("editorsafe");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=light\r\noutput=file\r\n", d.display())).unwrap();
    let e = Bench::new(&plain(600, 300, 0xF7F9FC), &ini);
    e.key(b'R');
    // Halfway through a box a capture arrives: the box is finished on the picture it was started on.
    e.mouse(DOWN, (100, 100));
    e.mouse(MOVE, (150, 150));
    let img = plain(500, 250, 0xD0E8FF);
    for _ in 0..2 {
        assert!(ruststone::tabs::offer(img.section, 500, 250, 0xABCDEF, 3000), "taken, but only once");
    }
    std::thread::sleep(Duration::from_millis(200));
    e.mouse(MOVE, (200, 200));
    e.mouse(UP, (200, 200));
    look(e.h, "safe-drag");
    e.press(SAVE);
    wait_file(&d.join("out.png"));
    let (w, h, v) = decode(&d.join("out.png"));
    assert_eq!((w, h), (600, 300), "still the first picture");
    let red = |x: u32| {
        let p = &v[((150 * w + x) * 3) as usize..][..3];
        p[2] > 200 && p[1] < 80
    };
    assert!((197..203).any(red) && !(140..160).any(red), "the box is whole");
    for n in [400, 300, 200] {
        assert!(give(plain(n, 100, 0xE0FFE0).section, n, 100));
        std::thread::sleep(Duration::from_millis(200));
    }
    // Five tabs. A double click on a cross closes one.
    let (x, y) = on_tabs(&e, 4, 5, Cmd::CloseTab(1));
    for m in [DOWN, UP, WM_LBUTTONDBLCLK, UP] {
        say(e.h, m, 0, x, y);
    }
    std::thread::sleep(Duration::from_millis(200));
    look(e.h, "safe-four");
    // Three captures nobody saved are left: closing the window asks, Cancel keeps them, Yes saves them.
    for answer in [2, 6] {
        say(e.h, WM_CLOSE, 0, 0, 0);
        let q = window(windows::core::w!("#32770"), e.pid);
        look(q, "safe-question");
        say(q, WM_COMMAND, answer, 0, 0);
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(unsafe { WaitForSingleObject(e.process, 15_000) }, WAIT_OBJECT_0, "ends");
    let mut sizes: Vec<u32> = (2..5).map(|i| decode(&d.join(format!("out ({i}).png"))).0).collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [200, 300, 400]);
    assert!(!d.join("out (5).png").exists());
    std::fs::remove_dir_all(d).unwrap();
}

/// The "+" opens an empty tab at once; it can be drawn on, and an untouched one makes room for the next picture.
#[test]
#[ignore]
fn editor_plus_opens_a_tab() {
    let d = dir("editorplus");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=light\r\noutput=file\r\n", d.display())).unwrap();
    let e = Bench::new(&plain(600, 300, 0xD0E8FF), &ini);
    press_tab(&e, 0, 1, Cmd::NewTab);
    look(e.h, "plus-empty");
    // Drawn on, so it stays when the next one is opened.
    e.key(b'R');
    e.drag((100, 100), (200, 180));
    press_tab(&e, 1, 2, Cmd::NewTab);
    // This one is untouched: the capture takes its place.
    assert!(give(plain(300, 200, 0xE0FFE0).section, 300, 200));
    std::thread::sleep(Duration::from_millis(300));
    look(e.h, "plus-filled");
    e.press(SAVE);
    wait_file(&d.join("out.png"));
    assert_eq!(decode(&d.join("out.png")).0, 300);
    // Three tabs, not four: the second is the one drawn on.
    press_tab(&e, 2, 3, Cmd::Tab(1));
    e.press(SAVE);
    wait_file(&d.join("out (2).png"));
    let (w, h, v) = decode(&d.join("out (2).png"));
    assert!(w > 600 && h > 300 && v.chunks(3).any(|p| p[2] > 200 && p[1] < 80), "the sheet with the box");
    // An empty tab closes without a question.
    press_tab(&e, 1, 3, Cmd::NewTab);
    let (x, y) = on_tabs(&e, 3, 4, Cmd::Tab(3));
    say(e.h, WM_MBUTTONDOWN, 0, x, y);
    std::thread::sleep(Duration::from_millis(200));
    look(e.h, "plus-closed");
    drop(e);
    std::fs::remove_dir_all(d).unwrap();
}

/// Menus, the windows behind them, and the theme, which is kept in the settings file.
#[test]
#[ignore]
fn editor_menus_and_about() {
    let d = dir("editormenus");
    std::fs::create_dir_all(&d).unwrap();
    let ini = d.join("rs.ini");
    std::fs::write(&ini, format!("save_dir={}\r\nname=out\r\nformat=png\r\nlanguage=vi\r\ntheme=light\r\ndelay_s=3\r\noutput=file\r\n", d.display())).unwrap();
    let e = Bench::new(&plain(600, 300, 0xD0E8FF), &ini);
    // Opens a menu, goes down to an entry and chooses it.
    let choose = |menu: usize, down: usize, name: &str| {
        let (x, y) = on_tabs(&e, 0, 1, Cmd::Menu(menu));
        say(e.h, DOWN, 0, x, y);
        let popup = window(windows::core::w!("#32768"), e.pid);
        look(popup, name);
        for _ in 0..down {
            say(e.h, WM_KEYDOWN, VK_DOWN.into(), 0, 0);
        }
        say(e.h, WM_KEYDOWN, if down == 0 { 27 } else { 13 }, 0, 0);
        std::thread::sleep(Duration::from_millis(200));
    };
    look(e.h, "menu-bar");
    choose(0, 0, "menu-file");
    choose(1, 0, "menu-edit");
    choose(2, 0, "menu-picture");
    // View: dark is the last entry.
    choose(3, 9, "menu-view");
    let saved = ruststone::config::Settings::parse(&std::fs::read_to_string(&ini).unwrap(), "C:\\x".into());
    look(e.h, "menu-dark");
    assert_eq!((saved.dark, saved.delay_s), (Some(true), 3), "only the theme changed");
    let shut = |h: HWND, id: usize| {
        say(h, WM_COMMAND, id, 0, 0);
        let start = Instant::now();
        while unsafe { IsWindow(h) }.as_bool() {
            assert!(start.elapsed() < Duration::from_secs(3), "closes");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    say(e.h, WM_KEYDOWN, 0x70, 0, 0);
    let w = window(ruststone::about::CLASS, e.pid);
    look(w, "menu-keys");
    shut(w, 2);
    choose(4, 3, "menu-help");
    let about = window(ruststone::about::CLASS, e.pid);
    look(about, "menu-about");
    assert!(!unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(e.h) }.as_bool(), "the editor waits");
    // From there to the licence, and back.
    say(about, WM_COMMAND, ruststone::about::LICENSE as usize, 0, 0);
    let start = Instant::now();
    let license = loop {
        let w = window(ruststone::about::CLASS, e.pid);
        if w != about {
            break w;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "licence");
    };
    look(license, "menu-license");
    shut(license, 1);
    assert!(unsafe { IsWindow(about) }.as_bool());
    shut(about, 1);
    assert!(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(e.h) }.as_bool(), "and goes on");
    // The same window from the tray menu is a process of its own, which ends with it.
    let (process, pid) = launch("--about", &ini);
    let w = window(ruststone::about::CLASS, pid);
    shut(w, 1);
    assert_eq!(unsafe { WaitForSingleObject(process, 3000) }, WAIT_OBJECT_0);
    drop(e);
    std::fs::remove_dir_all(d).unwrap();
}

/// The capture panel and its menu in both themes, and what the resident process then holds.
#[test]
#[ignore]
fn panel_and_menu_follow_the_theme() {
    use windows::Win32::System::ProcessStatus::*;
    for theme in ["light", "dark"] {
        let d = dir(&format!("dock{theme}"));
        std::fs::create_dir_all(&d).unwrap();
        let ini = d.join("rs.ini");
        // No hotkeys, so those of a running copy stay free.
        let keys: String = ruststone::config::HOTKEY_KEYS.iter().map(|k| format!("{k}=\r\n")).collect();
        std::fs::write(&ini, format!("save_dir={}\r\nlanguage=vi\r\ntheme={theme}\r\nauto_hide=0\r\noutput=edit\r\n{keys}", d.display())).unwrap();
        let (process, pid) = launch("", &ini);
        let panel = window(ruststone::panel::CLASS, pid);
        println!("memory: resident {:.2} MB at rest", memory(process));
        let t = Instant::now();
        for i in 0..50 {
            unsafe {
                SendMessageW(panel, MOVE, WPARAM(0), LPARAM(20 << 16 | (30 + (i % 2) * 40)));
                let _ = windows::Win32::Graphics::Gdi::UpdateWindow(panel);
            }
        }
        println!("memory: hover repaint {:.2} ms", t.elapsed().as_secs_f64() * 20.0);
        unsafe { PostMessageW(panel, WM_RBUTTONUP, WPARAM(0), LPARAM(0)).unwrap() };
        let menu = window(windows::core::w!("#32768"), pid);
        look(menu, &format!("dock-{theme}-menu"));
        // The list behind "After a capture": nine rows, then it, then right.
        for k in [VK_DOWN; 10].into_iter().chain([0x27]) {
            say(menu, WM_KEYDOWN, k.into(), 0, 0);
        }
        std::thread::sleep(Duration::from_millis(500));
        let mut after = HWND::default();
        while let Ok(h) = unsafe { FindWindowExW(None, after, windows::core::w!("#32768"), None) } {
            after = h;
            let mut p = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
            if p == pid && h != menu && unsafe { IsWindowVisible(h) }.as_bool() {
                look(h, &format!("dock-{theme}-list"));
            }
        }
        say(menu, WM_KEYDOWN, 27, 0, 0);
        say(menu, WM_KEYDOWN, 27, 0, 0);
        std::thread::sleep(Duration::from_millis(300));
        println!("memory: resident {:.2} MB after the menu", memory(process));
        let mut mods = vec![HMODULE::default(); 512];
        let mut n = 0;
        unsafe { EnumProcessModules(process, mods.as_mut_ptr(), (mods.len() * 8) as u32, &mut n).unwrap() };
        let names: Vec<String> = mods[..n as usize / 8]
            .iter()
            .map(|m| {
                let mut b = [0u16; 260];
                let l = unsafe { GetModuleBaseNameW(process, *m, &mut b) } as usize;
                String::from_utf16_lossy(&b[..l]).to_lowercase()
            })
            .collect();
        println!("memory: modules {}", names.join(" "));
        assert!(!names.iter().any(|n| ["gdiplus.dll", "d2d1.dll", "comdlg32.dll", "windowscodecs.dll"].contains(&n.as_str())), "stays light");
        unsafe {
            let main = FindWindowW(ruststone::app::CLASS, &HSTRING::from(format!("RustStone {}", ini.display()))).unwrap();
            PostMessageW(main, WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
            assert_eq!(WaitForSingleObject(process, 5000), WAIT_OBJECT_0);
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}

/// Pictures of the panel for a look by eye. It hides from every capture, so it is painted straight into a picture.
#[test]
#[ignore]
fn panel_looks() {
    let Some(d) = std::env::var_os("RUSTSTONE_LOOK") else { return };
    ruststone::win::set_language("vi");
    let hwnd = ruststone::panel::create(Some((300, 300))).unwrap();
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    for (name, dark) in [("light", false), ("dark", true)] {
        for x in [None, Some(30), Some(130)] {
            unsafe { SendMessageW(hwnd, if x.is_some() { MOVE } else { 0x2A3 }, WPARAM(0), LPARAM(20 << 16 | x.unwrap_or(0))) };
            ruststone::look::set_theme(Some(dark));
            let img = Image::new(r.right - r.left, r.bottom - r.top).unwrap();
            ruststone::panel::paint(hwnd, img.dc());
            // Enlarged, to see the edges.
            let big = Image::new(img.w * 2, img.h * 2).unwrap();
            let _ = unsafe { windows::Win32::Graphics::Gdi::StretchBlt(big.dc(), 0, 0, big.w, big.h, img.dc(), 0, 0, img.w, img.h, windows::Win32::Graphics::Gdi::SRCCOPY) };
            save(&big, Path::new(&d), &format!("paneleye-{name}-{}", x.unwrap_or(0)), "png");
            ruststone::win::set_language("vi");
        }
    }
    unsafe { DestroyWindow(hwnd).unwrap() };
}

/// An invented shop page to draw on.
fn shop(w: i32, h: i32) -> Image {
    use ruststone::look::plain_plate;
    use ruststone::win::{fill, font, text};
    use windows::Win32::Graphics::Gdi::*;
    let img = Image::new(w, h).unwrap();
    let dc = img.dc();
    let words = |s: &str, x: i32, y: i32, px: i32, bold: bool, rgb: u32| text(dc, &font(px, if bold { 700 } else { 400 }, "Segoe UI"), rgb, &Rect::new(x, y, 500, px * 3 / 2), DT_LEFT | DT_TOP, s);
    fill(dc, &Rect::new(0, 0, w, h), 0xF1F3FA);
    fill(dc, &Rect::new(0, 0, w, 56), 0x1E2A5A);
    plain_plate(dc, &Rect::new(28, 14, 28, 28), 8, 0xFFB020);
    words("Tiệm Trà Sữa Mây", 68, 14, 19, true, 0xFFFFFF);
    words("Tổng quan      Đơn hàng      Kho", w - 270, 18, 14, false, 0xC8D0F0);
    for (i, (name, value, more, rgb)) in [("Doanh thu", "12.480.000đ", "+18% so với hôm qua", 0x10A070), ("Đơn hôm nay", "186", "+42 đơn", 0x3B6CF6), ("Khách mới", "57", "+9 bạn", 0xE0589B), ("Đánh giá", "4,9 / 5", "từ 1.204 lượt", 0xF09A1A)].into_iter().enumerate() {
        let x = 30 + i as i32 * 240;
        plain_plate(dc, &Rect::new(x, 76, 220, 96), 12, 0xFFFFFF);
        plain_plate(dc, &Rect::new(x + 14, 92, 5, 62), 2, rgb);
        words(name, x + 32, 86, 14, false, 0x6B7390);
        words(value, x + 32, 104, 26, true, 0x1A2142);
        words(more, x + 32, 142, 12, false, rgb);
    }
    plain_plate(dc, &Rect::new(30, 192, 580, h - 212), 12, 0xFFFFFF);
    words("Số ly bán trong tuần", 50, 206, 16, true, 0x1A2142);
    for (i, (day, n)) in [("T2", 62), ("T3", 80), ("T4", 74), ("T5", 96), ("T6", 128), ("T7", 206), ("CN", 188)].into_iter().enumerate() {
        let x = 62 + i as i32 * 76;
        plain_plate(dc, &Rect::new(x, h - 62 - n, 44, n), 8, if n > 180 { 0x6D3BF0 } else { 0xB9C4F5 });
        words(day, x + 13, h - 54, 14, false, 0x6B7390);
    }
    plain_plate(dc, &Rect::new(630, 192, 340, h - 212), 12, 0xFFFFFF);
    words("Đơn mới nhất", 650, 206, 16, true, 0x1A2142);
    for (i, (name, what, phone)) in [("Bạn An", "Trà đào size L", "0900 000 001"), ("Bạn Bình", "Trân châu đường đen", "0900 000 002"), ("Bạn Chi", "Matcha kem cheese", "0900 000 003"), ("Bạn Dũng", "Ô long sữa ít đá", "0900 000 004"), ("Bạn Giang", "Khoai môn nướng", "0900 000 005")].into_iter().enumerate() {
        let y = 244 + i as i32 * 58;
        fill(dc, &Rect::new(650, y - 4, 300, 1), 0xE6E9F5);
        words(name, 650, y + 2, 15, true, 0x1A2142);
        words(what, 650, y + 24, 13, false, 0x6B7390);
        words(phone, 858, y + 12, 15, false, 0x1A2142);
    }
    img
}

/// Pictures for the README, made with the editor itself.
#[test]
#[ignore]
fn readme_pictures() {
    let Some(shots) = std::env::var_os("RUSTSTONE_LOOK") else { return };
    let s = ruststone::win::scaled;
    let page = shop(1000, 560);
    save(&page, Path::new(&shots), "readme-before", "png");
    for theme in ["dark", "light"] {
        let d = dir(&format!("readme{theme}"));
        std::fs::create_dir_all(&d).unwrap();
        let ini = d.join("rs.ini");
        std::fs::write(&ini, format!("save_dir={}\r\nname=readme-{theme}-out\r\nformat=png\r\nlanguage=vi\r\ntheme={theme}\r\noutput=file\r\n", shots.to_string_lossy())).unwrap();
        let mut e = Bench::new(&page, &ini);
        if theme == "light" {
            // Two more captures arrive; the first tab stays the subject.
            for (w, h) in [(700, 420), (640, 400)] {
                let more = plain(w, h, 0xFFFFFF);
                assert!(give(more.section, w, h));
                std::thread::sleep(Duration::from_millis(200));
            }
            press_tab(&e, 2, 3, Cmd::Tab(0));
        }
        e.key(b'B');
        e.drag((846, 246), (962, 528));
        e.key(b'R');
        e.drag((262, 68), (500, 180));
        e.key(b'W');
        e.drag((322, 290), (418, 334));
        e.key(b'K');
        e.drag((380, 182), (64, 254));
        e.write("Cuối tuần cháy hàng!");
        e.key(b'N');
        for p in [(262, 68), (432, 346), (846, 246)] {
            e.click(p);
            // Windows may slip the real pointer in between; a pause keeps the clicks apart.
            std::thread::sleep(Duration::from_millis(200));
        }
        e.press(Cmd::Emoji);
        let popup = window(ruststone::gallery::CLASS, e.pid);
        look(popup, &format!("readme-{theme}-emoji"));
        for m in [DOWN, UP] {
            say(popup, m, 0, s(27 + 2 * 38), ruststone::gallery::title_height() + s(27 + 3 * 38));
        }
        std::thread::sleep(Duration::from_millis(400));
        e.key(b'V');
        e.drag((500, 280), (540, 262));
        look(e.h, &format!("readme-{theme}-editor"));
        e.press(SAVE);
        wait_file(&Path::new(&shots).join(format!("readme-{theme}-out.png")));
        // Dim all but the best days, then a torn edge.
        e.key(b'S');
        e.drag((420, 290), (590, 535));
        look(e.h, &format!("readme-{theme}-spot"));
        e.press(UNDO);
        e.key(b'V');
        let (x, y) = e.place(Cmd::Adjust, Kind::Box);
        say(e.h, DOWN, 0, x, y);
        std::thread::sleep(Duration::from_millis(400));
        look(window(windows::core::w!("#32768"), e.pid), &format!("readme-{theme}-adjust"));
        for _ in 0..10 {
            say(e.h, WM_KEYDOWN, VK_DOWN.into(), 0, 0);
        }
        say(e.h, WM_KEYDOWN, 13, 0, 0);
        let f = window(ruststone::form::CLASS, e.pid);
        std::thread::sleep(Duration::from_millis(400));
        look(f, &format!("readme-{theme}-edge"));
        look(e.h, &format!("readme-{theme}-torn"));
        say(f, WM_COMMAND, 2, 0, 0);
        std::thread::sleep(Duration::from_millis(300));
        e.origin = (0, 0);
        drop(e);
        std::fs::remove_dir_all(d).unwrap();
    }
    // The capture panel at its own size.
    ruststone::win::set_language("vi");
    let hwnd = ruststone::panel::create(Some((300, 300))).unwrap();
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    unsafe { SendMessageW(hwnd, MOVE, WPARAM(0), LPARAM(20 << 16 | 130)) };
    for (name, dark) in [("light", false), ("dark", true)] {
        ruststone::win::set_language("vi");
        ruststone::look::set_theme(Some(dark));
        let img = Image::new(r.right - r.left, r.bottom - r.top).unwrap();
        ruststone::panel::paint(hwnd, img.dc());
        save(&img, Path::new(&shots), &format!("readme-{name}-dock"), "png");
    }
    unsafe { DestroyWindow(hwnd).unwrap() };
}
