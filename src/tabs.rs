//! Several pictures in one editor window: the strip of tabs, and handing a new picture to a window that is already open.

use crate::app;
use crate::bars::{draw_icon, Bars, Cmd, CARET, MENUS};
use crate::capture::Image;
use crate::geom::Rect;
use crate::look::{plate, text_width, theme};
use crate::shapes::Plus;
use crate::win::*;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Sent to an editor: a section handle that is already its own, and `pack`. Answers 1 when it has the picture.
pub const WM_ADD: u32 = WM_APP + 1;
/// Posted by an editor to itself: show the tab with this number.
pub const WM_SHOW: u32 = WM_APP + 2;
/// More pictures than this open another window.
pub const MOST: usize = 30;

/// Tells the editors of copies with their own settings file apart. Never 0.
fn mark() -> HANDLE {
    let n = app::identity().bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
    HANDLE(std::ptr::without_provenance_mut((n & 0x7FFF_FFFF | 1) as usize))
}

/// From now on other processes may offer pictures to this window.
pub fn accept(hwnd: HWND) {
    // SAFETY: our own window; the value is only a number.
    let _ = unsafe { SetPropW(hwnd, w!("RustStoneTabs"), mark()) };
}

const SIDE: i32 = 1 << 20;

/// Size and capture number in one message parameter.
fn pack(w: i32, h: i32, number: u32) -> LPARAM {
    LPARAM(((number as i64 & 0xFF_FFFF) << 40 | i64::from(w) << 20 | i64::from(h)) as isize)
}

pub fn unpack(l: LPARAM) -> (i32, i32, u32) {
    let v = l.0 as u64;
    ((v >> 20) as i32 & (SIDE - 1), v as i32 & (SIDE - 1), (v >> 40) as u32)
}

/// Tells one capture from the next, so an editor that was slow to answer does not take the same one twice.
pub fn number() -> u32 {
    // SAFETY: no arguments.
    (unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }) as u32 & 0xFF_FFFF
}

/// Hands a picture to an editor that is already open, waiting at most `ms` for its answer.
/// False if there is none, or it cannot take it now.
pub fn offer(section: HANDLE, w: i32, h: i32, number: u32, ms: u32) -> bool {
    if w >= SIDE || h >= SIDE {
        return false;
    }
    let mut after = HWND::default();
    // SAFETY: plain window and process calls; the duplicated handle belongs to the other process from then on.
    unsafe {
        while let Ok(hwnd) = FindWindowExW(None, after, crate::edit::CLASS, None) {
            after = hwnd;
            if GetPropW(hwnd, w!("RustStoneTabs")) != mark() {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let Ok(process) = OpenProcess(PROCESS_DUP_HANDLE, false, pid) else { continue };
            let mut theirs = HANDLE::default();
            let given = DuplicateHandle(GetCurrentProcess(), section, process, &mut theirs, 0, false, DUPLICATE_SAME_ACCESS);
            let _ = CloseHandle(process);
            if given.is_err() {
                continue;
            }
            let _ = AllowSetForegroundWindow(pid);
            let mut taken = 0usize;
            // A window that hangs must not hold up the next capture.
            SendMessageTimeoutW(hwnd, WM_ADD, WPARAM(theirs.0 as usize), pack(w, h, number), SMTO_ABORTIFHUNG | SMTO_BLOCK, ms, Some(&mut taken));
            if taken == 1 {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Label {
    pub name: String,
    /// Has annotations that were neither saved nor copied.
    pub changed: bool,
    /// Came in while something else was going on, and was not looked at yet.
    pub fresh: bool,
}

/// What the strip shows. Two equal ones look the same.
#[derive(Clone, PartialEq, Debug)]
pub struct Strip {
    pub dpi: i32,
    pub w: i32,
    pub dark: bool,
    pub active: usize,
    pub hot: Option<Cmd>,
    pub tabs: Vec<Label>,
}

impl Strip {
    pub fn area(&self) -> Rect {
        Rect::new(0, 0, self.w, Bars::new(self.dpi).tabs)
    }

    /// Buttons with their places. A cross comes before the tab it lies on.
    pub fn buttons(&self) -> Vec<(Cmd, Rect)> {
        let px = |v: i32| v * self.dpi / 96;
        let n = self.tabs.len().max(1);
        let (mut out, mut x) = (Vec::new(), px(6));
        let f = font(px(12), 400, "Segoe UI");
        for (i, m) in MENUS.iter().enumerate() {
            let w = text_width(&f, tr(m.0, m.1)) + px(14);
            out.push((Cmd::Menu(i), Rect::new(x, px(4), w, px(22))));
            x += w;
        }
        x += px(12);
        let mut room = (self.w - x - px(34)).max(1);
        let each = (room / n as i32).clamp(px(92), px(180));
        let mut fit = (room / each).max(1) as usize;
        let all = fit >= n;
        if !all {
            room -= px(32);
            fit = (room / each).max(1) as usize;
        }
        // The tab in use is always among those shown.
        let first = (self.active + 1).saturating_sub(fit);
        for i in first..n.min(first + fit) {
            let r = Rect::new(x, px(4), each - px(4), px(26));
            if i == self.active || each >= px(100) {
                out.push((Cmd::CloseTab(i), Rect::new(r.right() - px(22), r.y + px(4), px(18), px(18))));
            }
            out.push((Cmd::Tab(i), r));
            x += each;
        }
        if !all {
            out.push((Cmd::TabList, Rect::new(x, px(4), px(28), px(22))));
            x += px(32);
        }
        out.push((Cmd::NewTab, Rect::new(x, px(4), px(28), px(22))));
        out
    }

    pub fn paint(&self, out: &mut Image) {
        let (t, area, dc) = (theme(), self.area(), out.dc());
        let px = |v: i32| v * self.dpi / 96;
        fill(dc, &area, t.app);
        fill(dc, &Rect::new(0, area.bottom() - 1, area.w, 1), t.line);
        let (mut words, mut menus) = (Vec::new(), Vec::new());
        let g = Plus::on(dc);
        // Backwards, so a cross is painted over its tab.
        for (c, r) in self.buttons().into_iter().rev() {
            let hot = self.hot == Some(c);
            match c {
                Cmd::Menu(i) => {
                    if hot {
                        plate(&g, &r, px(4), Some(t.hover), None);
                    }
                    menus.push((r, i));
                    if i + 1 == MENUS.len() {
                        fill(dc, &Rect::new(r.right() + px(6), px(8), 1, px(14)), t.line);
                    }
                }
                Cmd::Tab(i) => {
                    let on = i == self.active;
                    if on {
                        plate(&g, &r, px(4), Some(t.active), Some((t.edge, 1)));
                    } else if hot || self.tabs[i].fresh {
                        plate(&g, &r, px(4), Some(if hot { t.hover } else { t.badge }), None);
                    }
                    let mut x = r.x + px(10);
                    if self.tabs[i].changed {
                        let dot = px(6);
                        g.panel(&Rect::new(x, r.y + (r.h - dot) / 2, dot, dot), None, Some(t.accent), None);
                        x += px(11);
                    }
                    let end = r.right() - if on || r.w >= px(96) { px(24) } else { px(6) };
                    words.push((Rect::new(x, r.y, end - x, r.h), i, on));
                }
                Cmd::CloseTab(_) => {
                    if hot {
                        plate(&g, &r, px(3), Some(t.control), None);
                    }
                    let side = px(14);
                    draw_icon(&g, "M6 6L14 14|M14 6L6 14", (r.x + (r.w - side) / 2, r.y + (r.h - side) / 2), side, if hot { t.ink } else { t.soft });
                }
                _ => {
                    if hot {
                        plate(&g, &r, px(4), Some(t.hover), None);
                    }
                    let (icon, side) = if c == Cmd::NewTab { ("M10 4L10 16|M4 10L16 10", px(16)) } else { (CARET, px(12)) };
                    draw_icon(&g, icon, (r.x + (r.w - side) / 2, r.y + (r.h - side) / 2), side, t.ink);
                }
            }
        }
        // GDI+ is done before GDI writes on the same surface.
        drop(g);
        let (thin, bold) = (font(px(12), 400, "Segoe UI"), font(px(12), 600, "Segoe UI"));
        for (r, i) in menus {
            text(dc, &thin, t.ink, &r, DT_CENTER | DT_VCENTER, tr(MENUS[i].0, MENUS[i].1));
        }
        for (r, i, on) in words {
            let (f, ink) = if on { (&bold, t.accent_ink) } else if self.tabs[i].fresh && self.hot != Some(Cmd::Tab(i)) { (&bold, t.badge_ink) } else { (&thin, t.ink) };
            text(dc, f, ink, &r, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS, &self.tabs[i].name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_survive_the_message() {
        for v in [(1, 1, 0), (3840, 2160, 7), (SIDE - 1, SIDE - 1, 0xFF_FFFF)] {
            assert_eq!(unpack(pack(v.0, v.1, v.2)), v);
        }
    }

    #[test]
    fn the_tab_in_use_is_always_reachable() {
        for dpi in [96, 144, 192] {
            for w in [784, 1200, 1900].map(|w| w * dpi / 96) {
                for n in 1..=MOST {
                    for active in 0..n {
                        let s = Strip { dpi, w, dark: false, active, hot: None, tabs: vec![Label::default(); n] };
                        let all = s.buttons();
                        let has = |c: Cmd| all.iter().any(|b| b.0 == c);
                        assert!(has(Cmd::Tab(active)) && has(Cmd::CloseTab(active)) && has(Cmd::NewTab), "{n} {active} {w}");
                        assert!(all.iter().all(|b| b.1.x >= 0 && b.1.right() <= w && b.1.bottom() <= s.area().bottom()), "{n} {active} {w}");
                        assert_eq!(has(Cmd::TabList), all.iter().filter(|b| matches!(b.0, Cmd::Tab(_))).count() < n);
                        let solid: Vec<Rect> = all.iter().filter(|b| !matches!(b.0, Cmd::CloseTab(_))).map(|b| b.1).collect();
                        assert!(solid.windows(2).all(|p| p[0].right() <= p[1].x));
                    }
                }
            }
        }
    }
}
