//! Settings dialog. Runs in its own process and tells the resident one to reload after saving.

use crate::app;
use crate::config::{Format, Output, Settings, HOTKEY_KEYS};
use crate::hotkey::{Hotkey, ALT, CTRL, SHIFT, WIN};
use crate::win::*;
use std::cell::RefCell;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStoneSettings");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

// Control ids. Hotkey rows use HOTKEY + 10 * row + column.
const DIR: i32 = 100; // each "..." button is its field + 1
const DIR_PICK: i32 = 101;
const NAME: i32 = 102;
const FORMAT: i32 = 103;
const QUALITY: i32 = 104;
const OUTPUT: i32 = 105;
const PROGRAM: i32 = 106;
const PROGRAM_PICK: i32 = 107;
const DELAY: i32 = 108;
const INTERVAL: i32 = 109;
const SIZES: i32 = 110;
const LANGUAGE: i32 = 111;
const CURSOR: i32 = 112;
const ALL_MONITORS: i32 = 113;
const AUTO_HIDE: i32 = 114;
const AUTOSTART: i32 = 115;
const PRTSC: i32 = 116;
const HOTKEY: i32 = 200;
const MODS: [(u32, &str); 4] = [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win")];
const LANGUAGES: [&str; 3] = ["", "vi", "en"];

struct Dialog {
    font: Gdi,
    bold: Gdi,
    autostart: bool,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

/// Every key that can be part of a hotkey, in list order. The first entry means "no hotkey".
fn key_names() -> Vec<String> {
    let mut v = vec![tr("(không)", "(none)").to_string(), "PrtSc".into(), "Pause".into()];
    v.extend((1..=24).map(|n| format!("F{n}")));
    v.extend(["Insert", "Delete", "Home", "End", "PageUp", "PageDown"].map(String::from));
    v.extend(('A'..='Z').chain('0'..='9').map(String::from));
    v
}

/// Child process: `--settings`.
pub fn child() -> i32 {
    // SAFETY: a second copy only brings the first to the front.
    unsafe {
        if let Ok(other) = FindWindowW(CLASS, None) {
            if IsIconic(other).as_bool() {
                let _ = ShowWindow(other, SW_RESTORE);
            }
            let _ = SetForegroundWindow(other);
            return 0;
        }
    }
    let s = app::load_settings();
    match run(&s) {
        Ok(()) => 0,
        Err(e) => {
            warn(HWND::default(), &e.message());
            1
        }
    }
}

fn warn(owner: HWND, body: &str) {
    // SAFETY: both strings are null-terminated and outlive the call.
    unsafe { MessageBoxW(owner, &HSTRING::from(body), w!("RustStone"), MB_ICONWARNING | MB_SETFOREGROUND) };
}

fn run(s: &Settings) -> Result<()> {
    // SAFETY: standard dialog-like window with its own message loop.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: 8, dwICC: ICC_STANDARD_CLASSES });
        register_class(CLASS, Some(proc), IDC_ARROW);
        let autostart = autostart_value().is_some();
        DIALOG.set(Some(Dialog { font: font(scaled(12), 400, "Segoe UI"), bold: font(scaled(13), 600, "Segoe UI"), autostart }));
        let style = WS_CAPTION | WS_SYSMENU | WS_POPUP | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let (x, y) = cursor_pos();
        let work = monitor_at(x, y).1;
        let mut r = RECT { left: 0, top: 0, right: scaled(880), bottom: scaled(500) };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let title = HSTRING::from(tr("Cài đặt RustStone", "RustStone settings"));
        let hwnd = CreateWindowExW(WS_EX_CONTROLPARENT | WS_EX_DLGMODALFRAME, CLASS, &title, style, work.x + (work.w - w) / 2, work.y + ((work.h - h) / 2).max(0), w, h, None, None, instance(), None)?;
        SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon(SM_CXSMICON).0 as isize));
        build(hwnd, s, autostart);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if !IsDialogMessageW(hwnd, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
    Ok(())
}

// ---- controls ----

struct Builder {
    hwnd: HWND,
}

impl Builder {
    fn add(&self, class: PCWSTR, words: &str, style: u32, id: i32, r: (i32, i32, i32, i32)) -> HWND {
        let words = HSTRING::from(words);
        // SAFETY: child creation with valid strings; children go away with the window.
        unsafe {
            let ex = if style & WS_TABSTOP.0 != 0 && class.0 == w!("EDIT").0 { WS_EX_CLIENTEDGE } else { WINDOW_EX_STYLE(0) };
            let h = CreateWindowExW(
                ex, class, &words, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                scaled(r.0), scaled(r.1), scaled(r.2), scaled(r.3), self.hwnd, HMENU(id as isize as *mut _), instance(), None,
            )
            .unwrap_or_default();
            let f = DIALOG.with_borrow(|d| d.as_ref().map_or(0, |d| d.font.0 .0 as usize));
            SendMessageW(h, WM_SETFONT, WPARAM(f), LPARAM(0));
            h
        }
    }

    fn label(&self, words: &str, x: i32, y: i32, w: i32) {
        self.add(w!("STATIC"), words, 0, -1, (x, y + 4, w, 18));
    }

    fn heading(&self, words: &str, x: i32, y: i32) {
        let h = self.add(w!("STATIC"), words, 0, -1, (x, y, 380, 20));
        let f = DIALOG.with_borrow(|d| d.as_ref().map_or(0, |d| d.bold.0 .0 as usize));
        // SAFETY: our own control and a font that outlives it.
        unsafe { SendMessageW(h, WM_SETFONT, WPARAM(f), LPARAM(0)) };
    }

    fn edit(&self, id: i32, words: &str, x: i32, y: i32, w: i32) {
        self.add(w!("EDIT"), words, WS_TABSTOP.0 | ES_AUTOHSCROLL as u32, id, (x, y, w, 23));
    }

    fn button(&self, id: i32, words: &str, x: i32, y: i32, w: i32) {
        self.add(w!("BUTTON"), words, WS_TABSTOP.0, id, (x, y, w, 25));
    }

    fn check(&self, id: i32, words: &str, on: bool, x: i32, y: i32, w: i32) {
        let h = self.add(w!("BUTTON"), words, WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32, id, (x, y, w, 22));
        // SAFETY: our own control.
        unsafe { SendMessageW(h, BM_SETCHECK, WPARAM(on as usize), LPARAM(0)) };
    }

    fn combo(&self, id: i32, items: &[String], pick: usize, x: i32, y: i32, w: i32) {
        let h = self.add(w!("COMBOBOX"), "", WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32, id, (x, y, w, 300));
        for i in items {
            let t = wide(i);
            // SAFETY: `t` outlives the call; the control copies it.
            unsafe { SendMessageW(h, CB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize)) };
        }
        // SAFETY: our own control.
        unsafe { SendMessageW(h, CB_SETCURSEL, WPARAM(pick), LPARAM(0)) };
    }
}

fn build(hwnd: HWND, s: &Settings, autostart: bool) {
    let b = Builder { hwnd };
    let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let (x, fx) = (16, 150);
    b.heading(tr("Lưu và đầu ra", "Output"), x, 14);
    let outputs = [
        tr("Chép và mở chú thích nhanh", "Copy and open quick editor"),
        tr("Chép vào clipboard", "Copy to clipboard"),
        tr("Lưu file", "Save to file"),
        tr("Chép và lưu file", "Copy and save"),
        tr("Hỏi nơi lưu", "Ask where to save"),
        tr("Mở bằng ứng dụng khác", "Open with another app"),
    ];
    let mut y = 42;
    let mut row = |words: &str| {
        b.label(words, x, y, fx - x - 6);
        y += 31;
        y - 31
    };
    let r = row(tr("Sau khi chụp", "After a capture"));
    b.combo(OUTPUT, &strings(&outputs), Output::ALL.iter().position(|o| o.0 == s.output).unwrap_or(0), fx, r, 290);
    let r = row(tr("Thư mục ảnh", "Pictures folder"));
    b.edit(DIR, &s.save_dir.display().to_string(), fx, r, 250);
    b.button(DIR_PICK, "...", fx + 256, r - 1, 34);
    let r = row(tr("Mẫu tên file", "File name"));
    b.edit(NAME, &s.name, fx, r, 290);
    let r = row(tr("Định dạng", "Format"));
    b.combo(FORMAT, &Format::ALL.map(|f| f.1.to_uppercase()), Format::ALL.iter().position(|f| f.0 == s.format).unwrap_or(0), fx, r, 80);
    b.label(tr("Chất lượng JPG (1-100)", "JPG quality (1-100)"), fx + 92, r, 145);
    b.edit(QUALITY, &s.jpeg_quality.to_string(), fx + 240, r, 50);
    let r = row(tr("Ứng dụng mở ảnh", "App to open with"));
    b.edit(PROGRAM, &s.open_with, fx, r, 250);
    b.button(PROGRAM_PICK, "...", fx + 256, r - 1, 34);

    let top = 212;
    b.heading(tr("Khi chụp", "Capturing"), x, top);
    y = top + 28;
    let mut row = |words: &str| {
        b.label(words, x, y, fx - x - 6);
        y += 31;
        y - 31
    };
    let r = row(tr("Hẹn giờ (giây)", "Delay (seconds)"));
    b.edit(DELAY, &s.delay_s.to_string(), fx, r, 50);
    b.label(tr("Chu kỳ tự chụp (giây)", "Interval (seconds)"), fx + 92, r, 145);
    b.edit(INTERVAL, &s.interval_s.to_string(), fx + 240, r, 50);
    let r = row(tr("Vùng cố định", "Fixed sizes"));
    b.edit(SIZES, &s.fixed_sizes.iter().map(|z| format!("{},{}", z.0, z.1)).collect::<Vec<_>>().join("; "), fx, r, 290);
    let r = row(tr("Ngôn ngữ", "Language"));
    b.combo(LANGUAGE, &strings(&[tr("Theo Windows", "Same as Windows"), "Tiếng Việt", "English"]), LANGUAGES.iter().position(|l| *l == s.language).unwrap_or(0), fx, r, 140);
    let checks = [
        (CURSOR, tr("Chụp cả con trỏ chuột", "Include the mouse pointer"), s.cursor),
        (ALL_MONITORS, tr("Toàn màn hình gồm mọi màn hình", "Full screen covers all monitors"), s.all_monitors),
        (AUTO_HIDE, tr("Tự ẩn thanh chụp ở mép trên", "Auto-hide the panel at the top edge"), s.auto_hide),
        (AUTOSTART, tr("Chạy cùng Windows", "Start with Windows"), autostart),
    ];
    for (i, (id, words, on)) in checks.into_iter().enumerate() {
        b.check(id, words, on, x, top + 126 + i as i32 * 25, 420);
    }

    let hx = 470;
    b.heading(tr("Phím tắt", "Hotkeys"), hx, 14);
    let keys = key_names();
    for (i, t) in s.hotkeys.iter().enumerate() {
        let y = 42 + i as i32 * 31;
        let id = HOTKEY + 10 * i as i32;
        b.label(app::hotkey_label(i), hx, y, 126);
        let k = Hotkey::parse(t);
        for (c, (bit, name)) in MODS.into_iter().enumerate() {
            b.check(id + c as i32, name, k.is_some_and(|k| k.mods & bit != 0), hx + 128 + c as i32 * 47, y + 1, 47);
        }
        let name = k.map(|k| Hotkey { mods: 0, ..k }.to_string());
        let pick = name.and_then(|n| keys.iter().position(|x| *x == n)).unwrap_or(0);
        b.combo(id + 4, &keys, pick, hx + 318, y, 78);
    }
    b.button(PRTSC, tr("Phím PrtSc trong Windows...", "PrtSc key in Windows..."), hx, 298, 200);
    b.label(tr("Windows 11 có thể giao PrtSc cho Snipping Tool;", "Windows 11 can give PrtSc to Snipping Tool;"), hx, 326, 390);
    b.label(tr("tắt ở đó nếu phím PrtSc không chụp.", "turn that off there if PrtSc does not capture."), hx, 344, 390);

    let ok = b.add(w!("BUTTON"), tr("Lưu", "Save"), WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32, IDOK.0, (684, 456, 88, 28));
    b.add(w!("BUTTON"), tr("Hủy", "Cancel"), WS_TABSTOP.0, IDCANCEL.0, (780, 456, 84, 28));
    // SAFETY: our own control.
    let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(ok) };
}

fn item(hwnd: HWND, id: i32) -> HWND {
    // SAFETY: a missing control gives an empty handle, which later calls ignore.
    unsafe { GetDlgItem(hwnd, id) }.unwrap_or_default()
}

fn words(hwnd: HWND, id: i32) -> String {
    let mut b = vec![0u16; 4096];
    // SAFETY: the buffer length is passed by the slice.
    let n = unsafe { GetWindowTextW(item(hwnd, id), &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n]).trim().replace(['\r', '\n'], " ")
}

fn checked(hwnd: HWND, id: i32) -> bool {
    // SAFETY: our own control.
    unsafe { SendMessageW(item(hwnd, id), BM_GETCHECK, WPARAM(0), LPARAM(0)) }.0 == 1
}

fn picked(hwnd: HWND, id: i32) -> usize {
    // SAFETY: our own control; "nothing selected" (-1) becomes the first entry.
    unsafe { SendMessageW(item(hwnd, id), CB_GETCURSEL, WPARAM(0), LPARAM(0)) }.0.max(0) as usize
}

/// Reads the controls into settings, or tells what is wrong and where.
fn read(hwnd: HWND, old: &Settings) -> std::result::Result<Settings, (i32, String)> {
    let flag = |id| if checked(hwnd, id) { "1" } else { "0" };
    // Each value goes through the same checks as the settings file.
    let fields = [
        (DIR, "save_dir", words(hwnd, DIR)),
        (NAME, "name", words(hwnd, NAME)),
        (FORMAT, "format", Format::ALL[picked(hwnd, FORMAT).min(4)].1.into()),
        (QUALITY, "jpeg_quality", words(hwnd, QUALITY)),
        (OUTPUT, "output", Output::ALL[picked(hwnd, OUTPUT).min(5)].1.into()),
        (PROGRAM, "open_with", words(hwnd, PROGRAM)),
        (DELAY, "delay_s", words(hwnd, DELAY)),
        (INTERVAL, "interval_s", words(hwnd, INTERVAL)),
        (SIZES, "fixed_sizes", words(hwnd, SIZES)),
        (LANGUAGE, "language", LANGUAGES[picked(hwnd, LANGUAGE).min(2)].into()),
        (CURSOR, "cursor", flag(CURSOR).into()),
        (ALL_MONITORS, "all_monitors", flag(ALL_MONITORS).into()),
        (AUTO_HIDE, "auto_hide", flag(AUTO_HIDE).into()),
    ];
    let mut text = old.to_ini();
    for (id, key, value) in fields {
        let line = format!("{key}={value}\r\n");
        if !Settings::parse_checked(&line, app::pictures()).1.is_empty() {
            return Err((id, format!("{}\n\n{value}", tr("Giá trị này không dùng được:", "This value cannot be used:"))));
        }
        text += &line;
    }
    let names = key_names();
    let mut seen: Vec<Hotkey> = Vec::new();
    for (i, key) in HOTKEY_KEYS.iter().enumerate() {
        let id = HOTKEY + 10 * i as i32;
        let pick = picked(hwnd, id + 4);
        let mut t = String::new();
        if pick > 0 {
            for (c, (_, name)) in MODS.iter().enumerate() {
                if checked(hwnd, id + c as i32) {
                    t += name;
                    t += "+";
                }
            }
            t += names.get(pick).map_or("", String::as_str);
            let Some(k) = Hotkey::parse(&t) else {
                return Err((id + 4, format!("{t}\n\n{}", tr("Chữ và số cần đi kèm Ctrl, Alt hoặc Win.", "Letters and digits need Ctrl, Alt or Win."))));
            };
            if seen.contains(&k) {
                return Err((id + 4, format!("{t}\n\n{}", tr("Phím này được dùng cho hai lệnh.", "This key is used for two commands."))));
            }
            seen.push(k);
        }
        text += &format!("{key}={t}\r\n");
    }
    // Later lines win over the old ones.
    Ok(Settings::parse(&text, app::pictures()))
}

fn save(hwnd: HWND) {
    // Read again: the resident process may have stored a new position or area meanwhile.
    let old = app::load_settings();
    let new = match read(hwnd, &old) {
        Ok(s) => s,
        Err((id, why)) => {
            warn(hwnd, &why);
            // SAFETY: our own control.
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(item(hwnd, id)) };
            return;
        }
    };
    if let Err(e) = app::write_settings(&app::settings_file(), &new) {
        return warn(hwnd, &format!("{}\n\n{e}", tr("Không ghi được file cài đặt.", "The settings file could not be written.")));
    }
    let before = DIALOG.with_borrow(|d| d.as_ref().is_some_and(|d| d.autostart));
    let want = checked(hwnd, AUTOSTART);
    if want != before {
        if let Err(e) = set_autostart(want) {
            warn(hwnd, &e.message());
        }
    }
    // SAFETY: tells the resident process, if there is one; then closes our own window.
    unsafe {
        app::settings_changed();
        let _ = DestroyWindow(hwnd);
    }
}

fn autostart_value() -> Option<()> {
    // SAFETY: only asks whether the value exists.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("RustStone"), RRF_RT_REG_SZ, None, None, None) }.is_ok().then_some(())
}

/// Called only when the user changed the check box.
fn set_autostart(on: bool) -> Result<()> {
    // SAFETY: strings are null-terminated; the byte count includes the terminator.
    unsafe {
        if on {
            let exe = std::env::current_exe().unwrap_or_default();
            let t = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("RustStone"), REG_SZ.0, Some(t.as_ptr().cast()), t.len() as u32 * 2).ok()
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("RustStone")).ok()
        }
    }
}

fn pick_path(hwnd: HWND, folder: bool) -> Option<String> {
    // SAFETY: plain COM calls; the returned string is freed.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        if folder {
            d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        } else {
            let kinds = [Common::COMDLG_FILTERSPEC { pszName: w!("*.exe"), pszSpec: w!("*.exe") }];
            d.SetFileTypes(&kinds).ok()?;
        }
        d.Show(hwnd).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: standard message handling for our own window.
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = wp.0 as u16 as i32;
                match id {
                    _ if id == IDOK.0 => save(hwnd),
                    _ if id == IDCANCEL.0 => drop(DestroyWindow(hwnd)),
                    DIR_PICK | PROGRAM_PICK => {
                        if let Some(p) = pick_path(hwnd, id == DIR_PICK) {
                            let _ = SetWindowTextW(item(hwnd, id - 1), &HSTRING::from(p));
                        }
                    }
                    PRTSC => drop(crate::saver::start(&["--open", "ms-settings:easeofaccess-keyboard"], false)),
                    _ => {}
                }
                // Quality matters only for JPG.
                let _ = EnableWindow(item(hwnd, QUALITY), Format::ALL[picked(hwnd, FORMAT).min(4)].0 == Format::Jpg);
            }
            WM_ERASEBKGND => {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                fill(HDC(wp.0 as *mut _), &from_win(&r), 0xFFFFFF);
                return LRESULT(1);
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                SetBkMode(HDC(wp.0 as *mut _), TRANSPARENT);
                return LRESULT(GetStockObject(WHITE_BRUSH).0 as isize);
            }
            WM_CLOSE => drop(DestroyWindow(hwnd)),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}
