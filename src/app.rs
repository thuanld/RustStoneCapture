//! The resident process: tray icon, hotkeys, menu, timers and the capture flow.

use crate::capture::{window_bounds, Frozen, Selection};
use crate::config::{Output, Settings, HOTKEY_KEYS};
use crate::deliver::{deliver, save};
use crate::geom::Rect;
use crate::hotkey::Hotkey;
use crate::objects::{active_window, is_ordinary, Tree};
use crate::overlay::{self, Mode};
use crate::saver::OwnedProcess;
use crate::win::*;
use crate::look::{self, theme};
use crate::{panel, saver};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStoneMain");
/// Carries an `Action` in wParam; also how a second launch talks to the first.
pub const WM_ACTION: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TIMER_COUNTDOWN: usize = 1;
const TIMER_INTERVAL: usize = 2;
/// Menu ids of the fixed sizes start here.
const SIZE_IDS: usize = 1000;
const COUNT_CLASS: PCWSTR = w!("RustStoneCountdown");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Action {
    // The first eight match the hotkey slots in `config::HOTKEY_KEYS`.
    Fullscreen,
    Window,
    Object,
    Region,
    Freehand,
    Fixed,
    Repeat,
    Scroll,
    Menu,
    ShowPanel,
    HidePanel,
    Interval,
    Cursor,
    AllMonitors,
    OpenFolder,
    OpenSettings,
    PrtScSettings,
    Exit,
    OutClipboard,
    OutFile,
    OutBoth,
    OutAsk,
    Delay0,
    Delay3,
    Delay5,
    Delay10,
    OutApp,
    AutoHide,
    OutEdit,
    /// Sent by the settings dialog after saving.
    Reload,
    About,
}

use Action::*;

const ALL: [Action; 31] = [
    Fullscreen, Window, Object, Region, Freehand, Fixed, Repeat, Scroll, Menu, ShowPanel, HidePanel, Interval, Cursor, AllMonitors, OpenFolder,
    OpenSettings, PrtScSettings, Exit, OutClipboard, OutFile, OutBoth, OutAsk, Delay0, Delay3, Delay5, Delay10, OutApp, AutoHide, OutEdit, Reload, About,
];

impl Action {
    fn from_index(i: usize) -> Option<Self> {
        ALL.get(i).copied()
    }

    pub fn from_flag(flag: &str) -> Option<Self> {
        Some(match flag {
            "--fullscreen" => Fullscreen,
            "--window" => Window,
            "--object" => Object,
            "--region" => Region,
            "--freehand" => Freehand,
            "--fixed" => Fixed,
            "--repeat" => Repeat,
            "--scroll-pick" => Scroll,
            "--exit" => Exit,
            _ => return None,
        })
    }

    fn is_capture(self) -> bool {
        (self as usize) < HOTKEY_KEYS.len()
    }

    pub fn icon(self) -> &'static str {
        match self {
            Window => look::icon::WINDOW,
            Object => look::icon::OBJECT,
            Region => look::icon::AREA,
            Freehand => look::icon::LASSO,
            Fixed => look::icon::FIXED,
            Fullscreen => look::icon::SCREEN,
            Repeat => look::icon::REPEAT,
            Scroll => look::icon::SCROLL,
            Menu => look::icon::MENU,
            _ => look::icon::CLOSE,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Fullscreen => tr("Toàn màn hình", "Full screen"),
            Window => tr("Cửa sổ đang mở", "Active window"),
            Object => tr("Cửa sổ / đối tượng", "Window / object"),
            Region => tr("Vùng chữ nhật", "Rectangular region"),
            Freehand => tr("Vùng vẽ tay", "Freehand region"),
            Fixed => tr("Vùng cố định", "Fixed-size region"),
            Repeat => tr("Chụp lại vùng trước", "Repeat last capture"),
            Scroll => tr("Cửa sổ cuộn", "Scrolling window"),
            Reload => "",
            About => tr("Giới thiệu và giấy phép...", "About and licence..."),
            OutEdit => tr("Chép và mở chú thích nhanh", "Copy and open quick editor"),
            Menu => tr("Menu và cài đặt", "Menu and settings"),
            ShowPanel => tr("Hiện thanh chụp", "Show capture panel"),
            HidePanel => tr("Ẩn thanh chụp", "Hide capture panel"),
            Interval => tr("Tự chụp theo chu kỳ", "Capture at intervals"),
            Cursor => tr("Chụp cả con trỏ chuột", "Include mouse pointer"),
            AllMonitors => tr("Toàn màn hình gồm mọi màn hình", "Full screen covers all monitors"),
            OpenFolder => tr("Mở thư mục ảnh", "Open pictures folder"),
            OpenSettings => tr("Cài đặt...", "Settings..."),
            PrtScSettings => tr("Phím PrtSc trong Windows...", "PrtSc key in Windows..."),
            Exit => tr("Thoát", "Exit"),
            OutClipboard => tr("Chép vào clipboard", "Copy to clipboard"),
            OutFile => tr("Lưu file", "Save to file"),
            OutBoth => tr("Chép và lưu file", "Copy and save"),
            OutAsk => tr("Hỏi nơi lưu", "Ask where to save"),
            Delay0 => tr("Không hẹn giờ", "No delay"),
            Delay3 => tr("Hẹn 3 giây", "Delay 3 seconds"),
            Delay5 => tr("Hẹn 5 giây", "Delay 5 seconds"),
            Delay10 => tr("Hẹn 10 giây", "Delay 10 seconds"),
            OutApp => tr("Mở bằng ứng dụng khác", "Open with another app"),
            AutoHide => tr("Tự ẩn thanh chụp ở mép trên", "Auto-hide panel at the top edge"),
        }
    }
}

struct App {
    main: HWND,
    panel: HWND,
    settings: Settings,
    file: PathBuf,
    /// Modification time of the file when it was last read or written here.
    stamp: Option<SystemTime>,
    icon: HICON,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Set while an overlay or menu runs, so a second hotkey cannot start another.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static COUNTDOWN: Cell<(u32, Option<Action>, isize)> = const { Cell::new((0, None, 0)) };
    /// Interval capture: its fixed area and the save still in progress.
    static REPEATING: RefCell<Option<(Rect, Option<OwnedProcess>)>> = const { RefCell::new(None) };
    static SAVE_FAILED: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn settings() -> Settings {
    with(|a| a.settings.clone()).unwrap_or_else(|| Settings::new(pictures()))
}

fn change(f: impl FnOnce(&mut Settings)) {
    reload();
    let failed = with(|a| {
        let before = a.settings.clone();
        f(&mut a.settings);
        if a.settings == before {
            return false;
        }
        let ok = write_settings(&a.file, &a.settings).is_ok();
        a.stamp = modified(&a.file);
        !ok
    });
    if failed == Some(true) && !SAVE_FAILED.replace(true) {
        notice("RustStone", tr("Không ghi được file cài đặt; thay đổi sẽ mất khi thoát.", "The settings file cannot be written; changes will be lost on exit."));
    }
}

/// Written beside the file and swapped in, so a full disk or power loss never leaves it empty.
pub fn write_settings(file: &Path, s: &Settings) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("ini-tmp");
    std::fs::write(&tmp, s.to_ini())?;
    std::fs::rename(&tmp, file)
}

/// Reads the file; keeps a copy when some lines cannot be used, because the next save would drop them.
fn read_settings(file: &Path) -> Option<(Settings, Vec<String>)> {
    let text = decode_text(&std::fs::read(file).ok()?);
    let (s, refused) = Settings::parse_checked(&text, pictures());
    if !refused.is_empty() {
        let _ = std::fs::copy(file, file.with_extension("ini-old"));
    }
    set_language(&s.language);
    Some((s, refused))
}

/// For child processes: the settings as saved, without the resident state.
pub fn load_settings() -> Settings {
    let s = read_settings(&settings_file()).map_or_else(|| Settings::new(pictures()), |(s, _)| s);
    set_language(&s.language);
    s
}

fn report_refused(refused: &[String]) {
    if !refused.is_empty() {
        notice(tr("File cài đặt có dòng không dùng được", "Some settings could not be used"), &refused.join("\n"));
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// Picks up edits the user made to the settings file, so they are neither ignored nor overwritten.
fn reload() {
    let refused = with(|a| {
        let stamp = modified(&a.file);
        if stamp.is_none() || stamp == a.stamp {
            return None;
        }
        let (settings, refused) = read_settings(&a.file)?;
        a.settings = settings;
        a.stamp = stamp;
        Some(refused)
    });
    if let Some(Some(refused)) = refused {
        report_hotkeys(&register_hotkeys());
        report_refused(&refused);
    }
}

fn report_hotkeys(failed: &[String]) {
    if !failed.is_empty() {
        notice(
            tr("Phím tắt đang bị chương trình khác dùng", "Hotkeys used by another program"),
            &format!("{}\n{}", failed.join(", "), tr("Đổi phím trong file cài đặt, hoặc tắt chương trình kia.", "Change them in the settings file, or close the other program.")),
        );
    }
}

/// Tells the resident process, if there is one, that the settings file has changed.
pub fn settings_changed() {
    if let Some(main) = resident() {
        // SAFETY: a plain message.
        let _ = unsafe { PostMessageW(main, WM_ACTION, WPARAM(Reload as usize), LPARAM(0)) };
    }
}

fn main_window() -> HWND {
    with(|a| a.main).unwrap_or_default()
}

pub fn post(a: Action) {
    // SAFETY: posting to our own window.
    let _ = unsafe { PostMessageW(main_window(), WM_ACTION, WPARAM(a as usize), LPARAM(0)) };
}

pub fn panel_moved(at: (i32, i32)) {
    change(|s| s.panel = Some(at));
}

/// Button hint: the action's name and its hotkey.
pub fn describe(a: Action) -> (String, String) {
    let s = settings();
    let key = if a.is_capture() { s.hotkeys[a as usize].clone() } else { String::new() };
    let name = if a == Fixed { format!("{} {} × {}", a.label(), s.fixed.0, s.fixed.1) } else { a.label().into() };
    (name, key)
}

/// Light, dark, or as Windows has it.
pub fn dark() -> Option<bool> {
    settings().dark
}

/// Name of the command a hotkey slot belongs to.
pub fn hotkey_label(slot: usize) -> &'static str {
    Action::from_index(slot).map_or("", Action::label)
}

pub fn auto_hide() -> bool {
    settings().auto_hide
}

/// Shown on the panel when the pointer is elsewhere: where captures go.
pub fn status_line() -> String {
    let s = settings();
    let mut t = String::from(output_action(s.output).label());
    if s.delay_s > 0 {
        t += &format!(" · {} s", s.delay_s);
    }
    t
}

fn output_action(o: Output) -> Action {
    match o {
        Output::Clipboard => OutClipboard,
        Output::File => OutFile,
        Output::Both => OutBoth,
        Output::Ask => OutAsk,
        Output::App => OutApp,
        Output::Edit => OutEdit,
    }
}

pub fn pictures() -> PathBuf {
    std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("C:\\"), PathBuf::from).join("Pictures").join("RustStone")
}

/// Next to the exe when a file is already there (portable), otherwise in the user's profile.
pub fn settings_file() -> PathBuf {
    if let Some(p) = std::env::var_os("RUSTSTONE_INI") {
        return p.into();
    }
    if let Some(p) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("ruststone.ini"))).filter(|p| p.exists()) {
        return p;
    }
    std::env::var_os("APPDATA").map_or_else(PathBuf::new, PathBuf::from).join("RustStone").join("ruststone.ini")
}

/// Window title and lock name. A copy started with its own settings file (as the tests do) stays separate.
pub fn identity() -> String {
    std::env::var("RUSTSTONE_INI").map_or_else(|_| "RustStone".into(), |p| format!("RustStone {p}"))
}

/// Main window of the running resident process.
pub fn resident() -> Option<HWND> {
    // SAFETY: strings outlive the call.
    unsafe { FindWindowW(CLASS, &HSTRING::from(identity())) }.ok()
}

/// Runs the resident app, or passes `first` to the one already running.
pub fn run(first: Option<Action>) -> Result<()> {
    // SAFETY: standard window setup on the main thread.
    unsafe {
        // Held until the process ends; two launches at once still give one resident.
        let _only = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{}", identity().replace('\\', "/"))))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            for _ in 0..100 {
                if let Some(other) = resident() {
                    let _ = PostMessageW(other, WM_ACTION, WPARAM(first.unwrap_or(ShowPanel) as usize), LPARAM(0));
                    break;
                }
                // The other one is still starting.
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            return Ok(());
        }
        if first == Some(Exit) {
            return Ok(());
        }
        let file = settings_file();
        let (settings, refused) = read_settings(&file).unwrap_or_else(|| (Settings::new(pictures()), Vec::new()));
        set_language(&settings.language);
        register_class(CLASS, Some(proc), IDC_ARROW);
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let main = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, &HSTRING::from(identity()), WS_POPUP, 0, 0, 0, 0, None, None, instance(), None)?;
        let icon = icon(SM_CXSMICON);
        let at = settings.panel;
        let stamp = modified(&file);
        APP.set(Some(App { main, panel: HWND::default(), settings, file, stamp, icon }));
        let bar = panel::create(at)?;
        with(|a| a.panel = bar);
        add_tray();
        let failed = register_hotkeys();
        panel::show(bar, true);
        report_hotkeys(&failed);
        report_refused(&refused);
        if failed.is_empty() && refused.is_empty() && snipping_key() == Some(1) && uses_prtsc() {
            notice(
                tr("Phím PrtSc đang mở Snipping Tool", "PrtSc opens Snipping Tool"),
                tr("Vào menu RustStone > Phím PrtSc trong Windows để tắt.", "Use RustStone's menu > PrtSc key in Windows to turn that off."),
            );
        }
        if let Some(a) = first {
            post(a);
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        Ok(())
    }
}

fn register_hotkeys() -> Vec<String> {
    let s = settings();
    let hwnd = main_window();
    let mut failed = Vec::new();
    // All old keys go first, so two actions can swap keys.
    for i in 0..s.hotkeys.len() {
        // SAFETY: unregistering an unused id just fails.
        let _ = unsafe { UnregisterHotKey(hwnd, i as i32) };
    }
    for (i, t) in s.hotkeys.iter().enumerate() {
        // SAFETY: ids are unique per slot.
        unsafe {
            if let Some(k) = Hotkey::parse(t) {
                if RegisterHotKey(hwnd, i as i32, HOT_KEY_MODIFIERS(k.mods) | MOD_NOREPEAT, k.vk).is_err() {
                    failed.push(k.to_string());
                }
            } else if !t.is_empty() {
                failed.push(t.clone());
            }
        }
    }
    failed
}

fn uses_prtsc() -> bool {
    settings().hotkeys.iter().any(|h| Hotkey::parse(h).is_some_and(|k| k.vk == 0x2C && k.mods == 0))
}

/// Whether Windows gives PrtSc to Snipping Tool: 1 yes, 0 no, `None` when never set (the default varies by build).
/// Only read, never changed.
fn snipping_key() -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    // SAFETY: `v` is 4 bytes, matching the requested DWORD type.
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Keyboard"), w!("PrintScreenKeyForSnippingEnabled"), RRF_RT_REG_DWORD, None, Some((&mut v as *mut u32).cast()), Some(&mut n))
    };
    r.is_ok().then_some(v)
}

fn tray(flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    let icon = with(|a| a.icon).unwrap_or_default();
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: main_window(),
        uID: 1,
        uFlags: flags,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    copy_text(&mut d.szTip, "RustStone Capture");
    d
}

fn copy_text(to: &mut [u16], s: &str) {
    let room = to.len() - 1;
    for (d, c) in to.iter_mut().zip(s.encode_utf16().take(room)) {
        *d = c;
    }
}

fn add_tray() {
    // SAFETY: the structure is complete and copied by the shell.
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &tray(NIF_ICON | NIF_MESSAGE | NIF_TIP)) };
}

fn notice(title: &str, body: &str) {
    let mut d = tray(NIF_INFO);
    copy_text(&mut d.szInfoTitle, title);
    copy_text(&mut d.szInfo, body);
    d.dwInfoFlags = NIIF_INFO;
    // SAFETY: as above.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

fn open(target: &Path) {
    if let Err(e) = saver::start(&["--open", &target.display().to_string()], false) {
        notice("RustStone", &e.message());
    }
}

fn handle(a: Action) {
    reload();
    match a {
        // A second press during the countdown cancels it.
        _ if a.is_capture() && COUNTDOWN.get().1.is_some() => stop_countdown(),
        _ if a.is_capture() => {
            if BUSY.get() {
                return;
            }
            match settings().delay_s {
                0 => capture(a),
                n => start_countdown(n, a),
            }
        }
        Menu => show_menu(),
        ShowPanel | HidePanel => {
            if let Some(p) = with(|x| x.panel) {
                panel::show(p, a == ShowPanel);
            }
        }
        Interval => toggle_interval(),
        Cursor => change(|s| s.cursor = !s.cursor),
        AllMonitors => change(|s| s.all_monitors = !s.all_monitors),
        OpenFolder => {
            let dir = settings().save_dir;
            let _ = std::fs::create_dir_all(&dir);
            open(&dir);
        }
        OpenSettings => {
            if let Err(e) = saver::start(&["--settings"], false) {
                notice("RustStone", &e.message());
            }
        }
        About => {
            if let Err(e) = saver::start(&["--about"], false) {
                notice("RustStone", &e.message());
            }
        }
        PrtScSettings => open(Path::new("ms-settings:easeofaccess-keyboard")),
        // SAFETY: destroys our own window, which ends the message loop.
        Exit => drop(unsafe { DestroyWindow(main_window()) }),
        OutClipboard => change(|s| s.output = Output::Clipboard),
        OutFile => change(|s| s.output = Output::File),
        OutBoth => change(|s| s.output = Output::Both),
        OutAsk => change(|s| s.output = Output::Ask),
        OutApp => change(|s| s.output = Output::App),
        OutEdit => change(|s| s.output = Output::Edit),
        AutoHide => {
            change(|s| s.auto_hide = !s.auto_hide);
            if let Some(p) = with(|x| x.panel) {
                panel::settle(p);
            }
        }
        Reload => {
            if let Some(p) = with(|x| x.panel) {
                panel::settle(p);
            }
        }
        Delay0 => change(|s| s.delay_s = 0),
        Delay3 => change(|s| s.delay_s = 3),
        Delay5 => change(|s| s.delay_s = 5),
        Delay10 => change(|s| s.delay_s = 10),
        _ => {}
    }
    if let Some(p) = with(|x| x.panel) {
        // The status line or the colours may have changed.
        panel::restyle(p);
    }
}

fn capture(a: Action) {
    let before = BUSY.replace(true);
    let r = take(a);
    BUSY.set(before);
    if let Err(e) = r {
        notice(
            tr("Không chụp được màn hình", "Could not capture the screen"),
            &format!("{}\n{}", tr("Màn hình có thể đang khóa hoặc ở phiên từ xa.", "The screen may be locked or in a remote session."), e.message()),
        );
    }
}

fn take(a: Action) -> Result<()> {
    let s = settings();
    // Asked before our overlay takes the focus.
    let active = active_window();
    let frozen = Frozen::grab(s.cursor)?;
    let on_screen = |r: Rect| Some(r.intersect(&frozen.area)).filter(|r| !r.is_empty()).map(Selection::Rect);
    let picked = match a {
        Fullscreen if s.all_monitors => Some(Selection::Rect(frozen.area)),
        Fullscreen => {
            let (x, y) = cursor_pos();
            Some(Selection::Rect(monitor_at(x, y).0))
        }
        Window => {
            let r = if active.is_invalid() { None } else { on_screen(window_bounds(active)) };
            if r.is_none() {
                notice("RustStone", tr("Không có cửa sổ nào đang mở để chụp.", "There is no open window to capture."));
            }
            r
        }
        Repeat if s.last.is_some() => {
            let r = s.last.and_then(on_screen);
            if r.is_none() {
                notice("RustStone", tr("Vùng chụp trước nằm ngoài màn hình hiện tại.", "The previous area is outside the current screens."));
            }
            r
        }
        _ => {
            let mode = match a {
                Object => Mode::Object,
                Scroll => Mode::Scroll,
                Freehand => Mode::Freehand,
                Fixed => Mode::Fixed(s.fixed.0, s.fixed.1),
                _ => Mode::Region,
            };
            overlay::pick(&frozen, &Tree::snapshot(), mode)?
        }
    };
    let Some(sel) = picked else { return Ok(()) };
    if a == Scroll {
        let b = sel.bounds().intersect(&frozen.area);
        let n = [b.x, b.y, b.w, b.h].map(|n| n.to_string());
        return saver::start(&["--scroll", &n[0], &n[1], &n[2], &n[3]], false).map(drop);
    }
    let img = frozen.cut(&sel)?;
    drop(frozen);
    change(|s| s.last = Some(sel.bounds()));
    deliver(main_window(), &img, &s, &notice);
    Ok(())
}

// ---- delay and interval ----

fn start_countdown(seconds: u32, a: Action) {
    register_class(COUNT_CLASS, Some(count_proc), IDC_ARROW);
    let (x, y) = cursor_pos();
    let work = monitor_at(x, y).1;
    let size = scaled(96);
    // SAFETY: standard window creation; destroyed when the countdown ends.
    unsafe {
        let made = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            COUNT_CLASS, w!(""), WS_POPUP, work.right() - size - 24, work.bottom() - size - 24, size, size, None, None, instance(), None,
        );
        let hwnd = made.unwrap_or_default();
        hide_from_capture(hwnd);
        look::round(hwnd, theme().edge);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 225, LWA_ALPHA);
        COUNTDOWN.set((seconds, Some(a), hwnd.0 as isize));
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(main_window(), TIMER_COUNTDOWN, 1000, None);
    }
}

fn tick() {
    let (left, action, hwnd) = COUNTDOWN.get();
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: our own window and timer.
    unsafe {
        if left > 1 {
            COUNTDOWN.set((left - 1, action, hwnd.0 as isize));
            let _ = InvalidateRect(hwnd, None, false);
            return;
        }
        if BUSY.get() {
            // Our own menu is open: close it, and capture on the next tick.
            let _ = EndMenu();
            return;
        }
    }
    stop_countdown();
    if let Some(a) = action {
        capture(a);
    }
}

fn stop_countdown() {
    let hwnd = HWND(COUNTDOWN.replace((0, None, 0)).2 as *mut _);
    // SAFETY: our own window and timer.
    unsafe {
        let _ = KillTimer(main_window(), TIMER_COUNTDOWN);
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn count_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
        fill(dc, &r, theme().surface);
        text(dc, &font(scaled(56), 600, "Segoe UI"), theme().accent_ink, &r, DT_CENTER | DT_VCENTER, &COUNTDOWN.get().0.to_string());
        let _ = EndPaint(hwnd, &ps);
    }
    LRESULT(0)
}

/// Repeats the last region on a timer. Files only: the clipboard would keep just the newest.
fn toggle_interval() {
    if REPEATING.take().is_some() {
        // SAFETY: our own window and timer.
        let _ = unsafe { KillTimer(main_window(), TIMER_INTERVAL) };
        return;
    }
    let s = settings();
    let Some(area) = s.last else {
        return notice(tr("Chưa có vùng để lặp lại", "Nothing to repeat yet"), tr("Hãy chụp một vùng trước.", "Capture a region first."));
    };
    REPEATING.set(Some((area, None)));
    // SAFETY: our own window and timer.
    unsafe { SetTimer(main_window(), TIMER_INTERVAL, s.interval_s * 1000, None) };
    notice(
        tr("Đang tự chụp theo chu kỳ", "Interval capture started"),
        &format!("{} × {}, {} s\n{}", area.w, area.h, s.interval_s, tr("Chọn lại mục này trong menu để dừng.", "Choose the same menu item to stop.")),
    );
}

fn interval_tick() {
    let Some((area, running)) = REPEATING.take() else { return };
    let mut running = running;
    // A slow save skips a turn instead of piling up processes.
    let done = running.as_ref().map(|p| p.wait(0));
    let result = match done {
        Some(Some(code)) if code != 0 => Err(tr("Không lưu được ảnh. Kiểm tra ổ đĩa và thư mục lưu.", "Could not save the image. Check the disk and the folder.").to_string()),
        Some(None) => Ok(()),
        _ if BUSY.get() => Ok(()),
        _ => {
            let s = settings();
            Frozen::grab(s.cursor)
                .and_then(|f| f.cut(&Selection::Rect(area)))
                .and_then(|img| save(&img, &s, saver::Mode::Quiet))
                .map(|p| running = Some(p))
                .map_err(|e| e.message())
        }
    };
    REPEATING.set(Some((area, running)));
    if let Err(why) = result {
        toggle_interval();
        notice(tr("Đã dừng tự chụp", "Interval capture stopped"), &why);
    }
}

// ---- menu ----

fn show_menu() {
    reload();
    if BUSY.replace(true) {
        return;
    }
    let s = settings();
    let snipping = snipping_key() != Some(0) && uses_prtsc();
    let shown = with(|a| a.panel).is_some_and(|p| unsafe { IsWindowVisible(p) }.as_bool());
    let hwnd = main_window();
    // SAFETY: the menu is destroyed below; item strings are copied by Windows.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            BUSY.set(false);
            return;
        };
        // Drawn by us, in the colours of the panel. The rows are handed over before the menu opens.
        let rows: RefCell<Vec<(String, bool)>> = RefCell::default();
        let row = |to: HMENU, kind: MENU_ITEM_FLAGS, id: usize, label: String, on: bool| {
            let mut rows = rows.borrow_mut();
            let _ = AppendMenuW(to, MF_OWNERDRAW | kind, id, PCWSTR(std::ptr::without_provenance(rows.len())));
            rows.push((label, on));
        };
        let back = CreateSolidBrush(bgr(theme().surface));
        let item = |to: HMENU, a: Action, checked: bool| {
            let key = if a.is_capture() { s.hotkeys[a as usize].as_str() } else { "" };
            row(to, MF_STRING, a as usize + 1, if key.is_empty() { a.label().into() } else { format!("{}\t{key}", a.label()) }, checked);
        };
        let line = || row(menu, MF_SEPARATOR, 0, "-".into(), false);
        // A list behind one row, which shows the present choice.
        let list = |title: &str, now: &str, fill: &dyn Fn(HMENU)| {
            if let Ok(m) = CreatePopupMenu() {
                fill(m);
                row(menu, MF_POPUP, m.0 as usize, format!("{title}: {now}\t›"), false);
            }
        };
        for a in [Window, Object, Region, Freehand, Fixed, Fullscreen, Scroll, Repeat] {
            item(menu, a, false);
        }
        item(menu, Interval, REPEATING.with_borrow(Option::is_some));
        line();
        list(tr("Sau khi chụp", "After a capture"), output_action(s.output).label(), &|m| {
            for a in [OutEdit, OutClipboard, OutFile, OutBoth, OutAsk, OutApp] {
                item(m, a, a == output_action(s.output));
            }
        });
        let delay = if s.delay_s == 0 { tr("không", "none").into() } else { format!("{} s", s.delay_s) };
        list(tr("Hẹn giờ", "Delay"), &delay, &|m| {
            for (a, n) in [(Delay0, 0), (Delay3, 3), (Delay5, 5), (Delay10, 10)] {
                item(m, a, s.delay_s == n);
            }
        });
        list(tr("Vùng cố định", "Fixed region"), &format!("{} × {}", s.fixed.0, s.fixed.1), &|m| {
            for (i, z) in s.fixed_sizes.iter().take(50).enumerate() {
                row(m, if i > 0 && i % 25 == 0 { MF_MENUBREAK } else { MF_STRING }, SIZE_IDS + i, format!("{} × {}", z.0, z.1), *z == s.fixed);
            }
        });
        line();
        item(menu, Cursor, s.cursor);
        item(menu, AllMonitors, s.all_monitors);
        item(menu, AutoHide, s.auto_hide);
        line();
        item(menu, OpenFolder, false);
        item(menu, OpenSettings, false);
        if snipping {
            item(menu, PrtScSettings, false);
        }
        item(menu, About, false);
        item(menu, if shown { HidePanel } else { ShowPanel }, false);
        item(menu, Exit, false);
        look::set_rows(rows.take());
        let info = MENUINFO { cbSize: std::mem::size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS, hbrBack: back, ..Default::default() };
        let _ = SetMenuInfo(menu, &info);
        let (x, y) = cursor_pos();
        let front = GetForegroundWindow();
        // Without this the menu would not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, 0, hwnd, None).0;
        let _ = DestroyMenu(menu);
        let _ = DeleteObject(back);
        // Hand the focus back, so "Active window" means the window the user was in.
        if !front.is_invalid() && is_ordinary(front) {
            let _ = SetForegroundWindow(front);
        }
        id
    };
    BUSY.set(false);
    let mut chosen = chosen as usize;
    if let Some(z) = chosen.checked_sub(SIZE_IDS).and_then(|i| s.fixed_sizes.get(i)) {
        change(|s| s.fixed = *z);
        chosen = Fixed as usize + 1;
    }
    if (1..=HOTKEY_KEYS.len()).contains(&chosen) && s.delay_s == 0 {
        // Windows fades the chosen item out over a moment; it must not appear in the picture.
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if let Some(a) = chosen.checked_sub(1).and_then(Action::from_index) {
        post(a);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY | WM_ACTION => {
            if let Some(a) = Action::from_index(wp.0) {
                handle(a);
            }
        }
        WM_TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => handle(ShowPanel),
            WM_RBUTTONUP => show_menu(),
            _ => {}
        },
        // SAFETY: Windows passes a pointer to the structure that belongs to the message.
        WM_MEASUREITEM => look::measure_item(unsafe { &mut *(lp.0 as *mut MEASUREITEMSTRUCT) }),
        // SAFETY: as above.
        WM_DRAWITEM => look::draw_item(unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) }),
        WM_TIMER if wp.0 == TIMER_COUNTDOWN => tick(),
        WM_TIMER if wp.0 == TIMER_INTERVAL => interval_tick(),
        WM_DESTROY => {
            // SAFETY: removes our own icon and ends the loop.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &tray(NOTIFY_ICON_DATA_FLAGS(0)));
                PostQuitMessage(0);
            }
        }
        // Explorer restarted: the icon has to be added again.
        m if m != 0 && m == TASKBAR_CREATED.get() => add_tray(),
        // SAFETY: default handling with the original arguments.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
