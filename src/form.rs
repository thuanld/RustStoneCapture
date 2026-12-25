//! A small dialog built from a list of fields. The caller hears about every change, for a live preview.

use crate::geom::Rect;
use crate::look::{self, plate, theme};
use crate::shapes::Plus;
use crate::win::*;
use std::cell::RefCell;
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStoneForm");
/// Control id of the first field; the others follow.
pub const FIRST: i32 = 100;
const COLOR_BUTTON: i32 = 200;
const SHOWN_VALUE: i32 = 300;
const RESET: i32 = 400;
const EDIT: PCWSTR = w!("EDIT");
const COMBO: PCWSTR = w!("COMBOBOX");
/// Not in the generated Windows headers used here.
const SS_NOTIFY: u32 = 0x100;
const TBM_GETPOS: u32 = WM_USER;

pub enum Kind {
    /// Lowest and highest value.
    Slider(i32, i32),
    Number(i32, i32),
    Check,
    Choice(Vec<String>),
    Text,
    Color,
}

pub struct Field {
    pub label: &'static str,
    pub kind: Kind,
}

/// A number for most kinds (0 or 1, index, 0xRRGGBB), text for `Kind::Text`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Value {
    pub n: i32,
    pub s: String,
}

impl From<i32> for Value {
    fn from(n: i32) -> Self {
        Self { n, s: String::new() }
    }
}

struct Form {
    fields: Vec<Field>,
    values: Vec<Value>,
    /// For the button that takes everything back.
    first: Vec<Value>,
    /// Field changed since the caller was last told; starts with the first one, for a preview of the start values.
    changed: Option<usize>,
    /// Set while the program itself writes into the controls.
    quiet: bool,
    done: Option<bool>,
    /// Control that had the focus when another window took over.
    focus: HWND,
}

thread_local! {
    static FORM: RefCell<Option<Form>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Form) -> R) -> Option<R> {
    FORM.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

fn item(hwnd: HWND, id: i32) -> HWND {
    // SAFETY: our own window.
    unsafe { GetDlgItem(hwnd, id) }.unwrap_or_default()
}

fn send(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: our own control; pointers passed in `lp` outlive the call.
    unsafe { SendMessageW(h, msg, WPARAM(wp), LPARAM(lp)) }.0
}

fn words(h: HWND) -> String {
    let mut b = [0u16; 2048];
    // SAFETY: our own control.
    let n = unsafe { GetWindowTextW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// Shows the dialog beside the owner's middle. `changed` gets the values and the field that changed, and may correct them.
pub fn ask(owner: HWND, title: &str, fields: Vec<Field>, values: Vec<Value>, mut changed: impl FnMut(&mut Vec<Value>, usize)) -> Option<Vec<Value>> {
    const ROW: i32 = 34;
    let (wide_px, high_px) = (scaled(400), scaled(fields.len() as i32 * ROW + 66));
    let n = fields.len();
    register_class(CLASS, Some(proc), IDC_ARROW);
    let f = font(scaled(12), 400, "Segoe UI");
    // SAFETY: a window of this thread with its own message loop, destroyed before the function returns.
    let result = unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: 8, dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES });
        let style = WS_CAPTION | WS_SYSMENU | WS_POPUP | WS_CLIPCHILDREN;
        let mut r = RECT { left: 0, top: 0, right: wide_px, bottom: high_px };
        let _ = AdjustWindowRectEx(&mut r, style, false, WS_EX_DLGMODALFRAME);
        let mut o = RECT::default();
        let _ = GetWindowRect(owner, &mut o);
        // At the right edge of the editor, so the picture stays visible.
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let place = Rect::new(o.right - w - scaled(24), o.top + scaled(110), w, h).moved_inside(&monitor_at(o.right - w, o.top + 100).1);
        let hwnd = CreateWindowExW(WS_EX_CONTROLPARENT | WS_EX_DLGMODALFRAME, CLASS, &HSTRING::from(title), style, place.x, place.y, w, h, owner, None, instance(), None).ok()?;
        FORM.set(Some(Form { fields, first: values.clone(), values, changed: Some(0), quiet: true, done: None, focus: HWND::default() }));
        look::frame(hwnd);
        build(hwnd, ROW, &f);
        write(hwnd);
        with(|f| f.quiet = false);
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(item(hwnd, FIRST));
        let mut m = MSG::default();
        // Tells the caller about a change and shows its corrections.
        let mut news = || {
            let Some((i, mut v)) = with(|f| f.changed.take().map(|i| (i, f.values.clone()))).flatten() else { return false };
            let old = v.clone();
            changed(&mut v, i);
            if v != old {
                with(|f| (f.values, f.quiet) = (v, true));
                write(hwnd);
                with(|f| f.quiet = false);
            }
            true
        };
        let ok = loop {
            if let Some(ok) = with(|f| f.done).flatten() {
                if let Some(bad) = if ok { unusable(hwnd) } else { None } {
                    with(|f| f.done = None);
                    let _ = MessageBeep(MB_ICONWARNING);
                    let _ = SetFocus(bad);
                    // Selects all of it, ready to type over.
                    send(bad, EM_SETSEL, 0, -1);
                    continue;
                }
                if ok {
                    news();
                }
                break ok;
            }
            if !PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                // Nothing else to do: many quick changes become one call.
                if !news() {
                    let _ = WaitMessage();
                }
                continue;
            }
            if m.message == WM_QUIT {
                PostQuitMessage(m.wParam.0 as i32);
                break false;
            }
            // Enter on a button means that button; buttons that draw themselves do not tell the dialog.
            if m.message == WM_KEYDOWN && m.wParam.0 == VK_RETURN.0 as usize && matches!(GetDlgCtrlID(m.hwnd), 2 | COLOR_BUTTON..SHOWN_VALUE | RESET) {
                send(m.hwnd, BM_CLICK, 0, 0);
                continue;
            }
            if !IsDialogMessageW(hwnd, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        };
        // The owner first, or Windows would bring another program to the front.
        let _ = EnableWindow(owner, true);
        let values = with(|f| std::mem::take(&mut f.values));
        let _ = DestroyWindow(hwnd);
        FORM.set(None);
        values.filter(|v| ok && v.len() == n)
    };
    drop(f);
    result
}

/// SAFETY: `hwnd` must be our new window.
unsafe fn build(hwnd: HWND, row: i32, f: &Gdi) {
    let add = |class: PCWSTR, words: &str, style: u32, id: i32, r: (i32, i32, i32, i32)| {
        let edit = class.0 == EDIT.0;
        let style = if edit { style | WS_BORDER.0 } else { style };
        // SAFETY: child creation with valid strings; children go away with the window.
        let h = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from(words), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), scaled(r.0), scaled(r.1), scaled(r.2), scaled(r.3), hwnd, HMENU(id as isize as *mut _), instance(), None)
        }
        .unwrap_or_default();
        send(h, WM_SETFONT, f.0 .0 as usize, 0);
        if theme().dark {
            // SAFETY: our own control and static names; an unknown one changes nothing.
            let _ = unsafe { SetWindowTheme(h, if class.0 == COMBO.0 { w!("DarkMode_CFD") } else { w!("DarkMode_Explorer") }, None) };
        }
        h
    };
    type Row = (&'static str, Option<(i32, i32)>, u8, Vec<String>);
    let kinds: Vec<Row> = with(|f| {
        f.fields
            .iter()
            .map(|f| match &f.kind {
                Kind::Slider(a, b) => (f.label, Some((*a, *b)), 0, vec![]),
                Kind::Number(..) => (f.label, None, 1, vec![]),
                Kind::Check => (f.label, None, 2, vec![]),
                Kind::Choice(v) => (f.label, None, 3, v.clone()),
                Kind::Text => (f.label, None, 4, vec![]),
                Kind::Color => (f.label, None, 5, vec![]),
            })
            .collect()
    })
    .unwrap_or_default();
    let tab = WS_TABSTOP.0;
    for (i, (label, range, kind, items)) in kinds.into_iter().enumerate() {
        let (id, y) = (FIRST + i as i32, 12 + i as i32 * row);
        // A check box draws its own words in black, whatever the theme.
        add(w!("STATIC"), label, 0, -1, (14, y + 4, 128, 20));
        match kind {
            0 => {
                let (a, b) = range.unwrap_or_default();
                let h = add(w!("msctls_trackbar32"), "", tab | TBS_NOTICKS, id, (140, y, 200, 26));
                // Redrawing here places the thumb; setting the position it already has would not.
                send(h, TBM_SETRANGEMIN, 1, a as isize);
                send(h, TBM_SETRANGEMAX, 1, b as isize);
                send(h, TBM_SETPAGESIZE, 0, ((b - a) / 10).max(1) as isize);
                add(w!("STATIC"), "", 0, SHOWN_VALUE + i as i32, (346, y + 4, 44, 20));
            }
            1 => drop(add(EDIT, "", tab | ES_AUTOHSCROLL as u32, id, (146, y, 90, 24))),
            2 => drop(add(w!("BUTTON"), "", tab | BS_AUTOCHECKBOX as u32, id, (146, y, 24, 24))),
            3 => {
                let h = add(COMBO, "", tab | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32, id, (146, y, 240, 300));
                for s in items {
                    let t = wide(&s);
                    send(h, CB_ADDSTRING, 0, t.as_ptr() as isize);
                }
            }
            4 => drop(add(EDIT, "", tab | ES_AUTOHSCROLL as u32, id, (146, y, 240, 24))),
            _ => {
                add(w!("STATIC"), "", SS_NOTIFY | WS_BORDER.0, id, (146, y + 1, 60, 22));
                add(w!("BUTTON"), tr("Chọn...", "Choose..."), tab | BS_OWNERDRAW as u32, COLOR_BUTTON + i as i32, (214, y, 90, 25));
            }
        }
    }
    let n = with(|f| f.fields.len()).unwrap_or(0) as i32;
    let (y, own) = (18 + n * row, tab | BS_OWNERDRAW as u32);
    add(w!("BUTTON"), tr("Đặt lại", "Reset"), own, RESET, (14, y, 78, 30));
    add(w!("BUTTON"), tr("Hủy", "Cancel"), own, IDCANCEL.0, (200, y, 78, 30));
    add(w!("BUTTON"), tr("Áp dụng", "Apply"), own, IDOK.0, (286, y, 100, 30));
}

/// Puts the values into the controls.
fn write(hwnd: HWND) {
    let list: Vec<(u8, Value)> = with(|f| {
        let kind = |k: &Kind| match k {
            Kind::Slider(..) => 0,
            Kind::Number(..) => 1,
            Kind::Check => 2,
            Kind::Choice(_) => 3,
            Kind::Text => 4,
            Kind::Color => 5,
        };
        f.fields.iter().map(|f| kind(&f.kind)).zip(f.values.iter().cloned()).collect()
    })
    .unwrap_or_default();
    let put = |h: HWND, s: &str| {
        // Rewriting the same text would move the caret while the user types.
        if words(h) != s {
            // SAFETY: our own control.
            let _ = unsafe { SetWindowTextW(h, &HSTRING::from(s)) };
        }
    };
    for (i, (kind, v)) in list.into_iter().enumerate() {
        let h = item(hwnd, FIRST + i as i32);
        match kind {
            0 => {
                send(h, TBM_SETPOS, 1, v.n as isize);
                put(item(hwnd, SHOWN_VALUE + i as i32), &v.n.to_string());
            }
            1 => put(h, &v.n.to_string()),
            2 => drop(send(h, BM_SETCHECK, v.n as usize, 0)),
            3 => drop(send(h, CB_SETCURSEL, v.n as usize, 0)),
            4 => put(h, &v.s),
            // SAFETY: our own control.
            _ => drop(unsafe { InvalidateRect(h, None, true) }),
        }
    }
}

/// First number field whose text is not a number in its range.
fn unusable(hwnd: HWND) -> Option<HWND> {
    let ranges: Vec<Option<(i32, i32)>> = with(|f| f.fields.iter().map(|f| if let Kind::Number(a, b) = f.kind { Some((a, b)) } else { None }).collect())?;
    let good = |h: HWND, (a, b): (i32, i32)| words(h).trim().parse::<i32>().is_ok_and(|n| (a..=b).contains(&n));
    ranges.into_iter().enumerate().find_map(|(i, r)| Some(item(hwnd, FIRST + i as i32)).filter(|h| r.is_some_and(|r| !good(*h, r))))
}

/// Reads one control after the user touched it.
fn read(hwnd: HWND, i: usize) {
    let h = item(hwnd, FIRST + i as i32);
    // The control is asked outside the borrow: it may answer with a message of its own.
    let Some(kind) = with(|f| {
        if f.quiet {
            return None;
        }
        f.fields.get(i).map(|f| match f.kind {
            Kind::Slider(..) => (0, 0, 0),
            Kind::Number(a, b) => (1, a, b),
            Kind::Check => (2, 0, 0),
            Kind::Choice(_) => (3, 0, 0),
            Kind::Text => (4, 0, 0),
            Kind::Color => (5, 0, 0),
        })
    })
    .flatten() else {
        return;
    };
    let new = match kind.0 {
        0 => Value::from(send(h, TBM_GETPOS, 0, 0) as i32),
        1 => match words(h).trim().parse::<i32>() {
            // Half-typed numbers are left alone.
            Ok(n) if (kind.1..=kind.2).contains(&n) => n.into(),
            _ => return,
        },
        2 => Value::from(send(h, BM_GETCHECK, 0, 0) as i32),
        3 => Value::from(send(h, CB_GETCURSEL, 0, 0).max(0) as i32),
        4 => Value { n: 0, s: words(h) },
        _ => return,
    };
    if kind.0 == 0 {
        // SAFETY: our own control.
        let _ = unsafe { SetWindowTextW(item(hwnd, SHOWN_VALUE + i as i32), &HSTRING::from(new.n.to_string())) };
    }
    with(|f| {
        if f.values[i] != new {
            f.values[i] = new;
            f.changed = Some(i);
        }
    });
}

/// The Windows colour dialog.
pub fn ask_color(owner: HWND, now: u32) -> Option<u32> {
    let mut own: Vec<COLORREF> = crate::bars::PALETTE[6..22].iter().map(|c| bgr(*c)).collect();
    let mut c = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: bgr(now),
        lpCustColors: own.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    // SAFETY: the structure and the 16 custom colours outlive the call.
    let done = unsafe { ChooseColorW(&mut c) }.as_bool();
    // The same swap turns a COLORREF back into 0xRRGGBB.
    done.then(|| bgr(c.rgbResult.0).0)
}

/// "#1A2B3C", "1a2b3c" or "#abc".
fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    let n = u32::from_str_radix(s, 16).ok().filter(|_| !s.starts_with('+'))?;
    match s.len() {
        6 => Some(n),
        3 => Some((n >> 8 & 15) * 0x11_0000 + (n >> 4 & 15) * 0x1100 + (n & 15) * 0x11),
        _ => None,
    }
}

/// Asks for a colour by its number.
pub fn ask_hex(owner: HWND, now: u32) -> Option<u32> {
    let mut last = format!("#{now:06X}");
    loop {
        let field = Field { label: tr("Mã HEX", "HEX code"), kind: Kind::Text };
        last = ask(owner, tr("Mã màu", "Colour code"), vec![field], vec![Value { n: 0, s: last }], |_, _| {})?.pop()?.s;
        match parse_hex(&last) {
            Some(c) => return Some(c),
            // SAFETY: no pointers involved. Asked again, with what was typed.
            None => drop(unsafe { MessageBeep(MB_ICONWARNING) }),
        }
    }
}

/// Asks for a picture file; the name is null-terminated.
pub fn ask_file(owner: HWND) -> Option<Vec<u16>> {
    let mut name = vec![0u16; 1024];
    let filter = wide(&format!("{}\0*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff\0", tr("Ảnh", "Pictures")));
    let mut o = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: the buffers outlive the call.
    unsafe { GetOpenFileNameW(&mut o) }.as_bool().then_some(name)
}

pub fn draw_button(d: &DRAWITEMSTRUCT) {
    let (t, r) = (theme(), from_win(&d.rcItem));
    let main = d.CtlID == IDOK.0 as u32;
    let (down, focus) = (d.itemState.0 & ODS_SELECTED.0 != 0, d.itemState.0 & ODS_FOCUS.0 != 0);
    fill(d.hDC, &r, t.surface);
    let (by, round) = (scaled(2), scaled(4));
    let mut face = Rect::new(r.x, r.y, r.w - by, r.h - by);
    {
        let g = Plus::on(d.hDC);
        if main {
            plate(&g, &face.offset(by, by), round, Some(t.drop), None);
        }
        if down {
            face = face.offset(by / 2, by / 2);
        }
        let edge = if focus { if main { t.badge } else { t.edge } } else { t.control };
        plate(&g, &face, round, Some(if main { t.accent } else if down { t.active } else { t.surface }), (focus || !main).then_some((edge, if focus { by } else { 1 })));
    }
    let f = font(scaled(12), if main { 700 } else { 400 }, "Segoe UI");
    text(d.hDC, &f, if main { look::ON_ACCENT } else { t.ink }, &face, DT_CENTER | DT_VCENTER, &words(d.hwndItem));
}

/// Slider with a filled part up to a round thumb. Returns what the control does next.
fn draw_slider(d: &NMCUSTOMDRAW) -> u32 {
    let (t, r) = (theme(), from_win(&d.rc));
    match (d.dwDrawStage, d.dwItemSpec as u32) {
        (CDDS_PREPAINT, _) => CDRF_NOTIFYITEMDRAW,
        (CDDS_ITEMPREPAINT, TBCD_CHANNEL) => {
            let mut thumb = RECT::default();
            send(d.hdr.hwndFrom, TBM_GETTHUMBRECT, 0, &mut thumb as *mut _ as isize);
            let (high, middle) = (scaled(4), (thumb.left + thumb.right) / 2);
            let line = Rect::new(r.x, r.y + (r.h - high) / 2, r.w, high);
            let g = Plus::on(d.hdc);
            plate(&g, &line, high / 2, Some(t.line), None);
            plate(&g, &Rect::new(line.x, line.y, middle - line.x, high), high / 2, Some(t.accent), None);
            CDRF_SKIPDEFAULT
        }
        (CDDS_ITEMPREPAINT, TBCD_THUMB) => {
            let side = r.h.min(scaled(14));
            let dot = Rect::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side);
            plate(&Plus::on(d.hdc), &dot, side / 2, Some(0xFFFFFF), Some((t.edge, scaled(2))));
            CDRF_SKIPDEFAULT
        }
        _ => CDRF_DODEFAULT,
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: standard message handling for our own window.
    unsafe {
        match msg {
            WM_COMMAND => {
                let (id, code) = ((wp.0 & 0xFFFF) as i32, (wp.0 >> 16) as u32);
                match id {
                    _ if id == IDOK.0 => {
                        with(|f| f.done = Some(true));
                    }
                    _ if id == IDCANCEL.0 => {
                        with(|f| f.done = Some(false));
                    }
                    RESET => {
                        with(|f| (f.values, f.changed, f.quiet) = (f.first.clone(), Some(0), true));
                        write(hwnd);
                        with(|f| f.quiet = false);
                    }
                    COLOR_BUTTON..SHOWN_VALUE => {
                        let i = (id - COLOR_BUTTON) as usize;
                        let now = with(|f| f.values.get(i).map(|v| v.n)).flatten().unwrap_or(0);
                        if let Some(c) = ask_color(hwnd, now as u32) {
                            with(|f| (f.values[i], f.changed) = ((c as i32).into(), Some(i)));
                            let _ = InvalidateRect(item(hwnd, FIRST + i as i32), None, true);
                        }
                    }
                    FIRST..COLOR_BUTTON if matches!(code, EN_CHANGE | CBN_SELCHANGE | BN_CLICKED) => read(hwnd, (id - FIRST) as usize),
                    _ => {}
                }
            }
            WM_ACTIVATE => {
                if wp.0 & 0xFFFF == 0 {
                    let now = GetFocus();
                    with(|f| f.focus = now);
                } else if let Some(h) = with(|f| f.focus).filter(|h| !h.is_invalid()) {
                    let _ = SetFocus(h);
                }
            }
            WM_HSCROLL => read(hwnd, (GetDlgCtrlID(HWND(lp.0 as *mut _)) - FIRST).max(0) as usize),
            WM_CTLCOLORSTATIC => {
                let i = GetDlgCtrlID(HWND(lp.0 as *mut _)) - FIRST;
                let color = with(|f| f.fields.get(i as usize).filter(|f| matches!(f.kind, Kind::Color)).map(|_| f.values[i as usize].n)).flatten();
                let dc = HDC(wp.0 as *mut _);
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, bgr(theme().ink));
                let paper = bgr(color.map_or(theme().surface, |c| c as u32));
                SetDCBrushColor(dc, paper);
                return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
            }
            WM_ERASEBKGND => {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                fill(HDC(wp.0 as *mut _), &from_win(&r), theme().surface);
                return LRESULT(1);
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let (dc, t) = (HDC(wp.0 as *mut _), theme());
                SetTextColor(dc, bgr(t.ink));
                SetBkColor(dc, bgr(t.app));
                SetDCBrushColor(dc, bgr(t.app));
                return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
            }
            WM_DRAWITEM => draw_button(&*(lp.0 as *const DRAWITEMSTRUCT)),
            WM_NOTIFY if (*(lp.0 as *const NMHDR)).code == NM_CUSTOMDRAW => return LRESULT(draw_slider(&*(lp.0 as *const NMCUSTOMDRAW)) as isize),
            WM_CLOSE => {
                with(|f| f.done = Some(false));
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_codes() {
        assert_eq!(["#E11D48", " e11d48 ", "#abc"].map(parse_hex), [Some(0xE11D48), Some(0xE11D48), Some(0xAABBCC)]);
        assert_eq!(["", "#12", "12345g", "+12345", "#1234567"].map(parse_hex), [None; 5]);
    }
}
