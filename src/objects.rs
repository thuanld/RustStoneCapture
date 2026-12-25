//! Windows and controls on screen, recorded at the moment the desktop is frozen.

use crate::capture::window_bounds;
use crate::geom::Rect;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::WindowsAndMessaging::*;

/// One top-level window (front to back order) and the visible controls in it.
#[derive(Debug, Default, Clone)]
pub struct Top {
    pub rect: Rect,
    pub kids: Vec<Rect>,
}

#[derive(Debug, Default, Clone)]
pub struct Tree(pub Vec<Top>);

impl Tree {
    pub fn snapshot() -> Self {
        let mut tree = Self::default();
        // SAFETY: EnumWindows is synchronous, so the pointer stays valid during the callbacks.
        unsafe {
            let _ = EnumWindows(Some(on_top), LPARAM(&mut tree as *mut Self as isize));
        }
        tree
    }

    /// Smallest control of the front-most window under the point.
    pub fn hit(&self, x: i32, y: i32) -> Option<Rect> {
        let top = self.0.iter().find(|t| t.rect.contains(x, y))?;
        let kid = top.kids.iter().filter(|r| r.contains(x, y)).min_by_key(|r| r.area());
        Some(*kid.unwrap_or(&top.rect))
    }

    /// Whole window under the point.
    pub fn window(&self, x: i32, y: i32) -> Option<Rect> {
        self.0.iter().find(|t| t.rect.contains(x, y)).map(|t| t.rect)
    }
}

/// The window the user is working in. Falls back to the front-most ordinary window when the focus is on
/// the taskbar or on this app (after using the tray menu).
pub fn active_window() -> HWND {
    // Front-most ordinary window, and front-most always-on-top one as a last resort.
    let mut found = [HWND::default(); 2];
    // SAFETY: EnumWindows is synchronous, so the pointer stays valid during the callback.
    unsafe {
        let front = GetForegroundWindow();
        if !front.is_invalid() && is_ordinary(front) {
            return front;
        }
        let _ = EnumWindows(Some(on_candidate), LPARAM(&mut found as *mut [HWND; 2] as isize));
    }
    if found[0].is_invalid() { found[1] } else { found[0] }
}

pub fn is_ordinary(hwnd: HWND) -> bool {
    let (mut pid, mut cloaked, mut class) = (0, 0u32, [0u16; 32]);
    // SAFETY: every out-pointer is a live local of the size passed.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let shell = matches!(String::from_utf16_lossy(&class[..n]).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland" | "Progman" | "WorkerW");
        pid != std::process::id() && cloaked == 0 && !shell && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
    }
}

unsafe extern "system" fn on_candidate(hwnd: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the array passed by `active_window`.
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if (ex & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)).0 != 0 || !is_ordinary(hwnd) || window_bounds(hwnd).is_empty() {
            return true.into();
        }
        let found = &mut *(found.0 as *mut [HWND; 2]);
        let slot = usize::from(ex.contains(WS_EX_TOPMOST));
        if found[slot].is_invalid() {
            found[slot] = hwnd;
        }
        found[0].is_invalid().into()
    }
}

unsafe extern "system" fn on_top(hwnd: HWND, tree: LPARAM) -> BOOL {
    // SAFETY: `tree` is the Tree passed by `snapshot`; handles come from the system.
    unsafe {
        let tree = &mut *(tree.0 as *mut Tree);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        // Click-through overlays (input panels, GPU overlays) are not something a person points at.
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TRANSPARENT) {
            return true.into();
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        let rect = window_bounds(hwnd);
        if pid == std::process::id() || cloaked != 0 || rect.is_empty() {
            return true.into();
        }
        let mut top = Top { rect, kids: Vec::new() };
        let _ = EnumChildWindows(hwnd, Some(on_child), LPARAM(&mut top as *mut Top as isize));
        tree.0.push(top);
    }
    true.into()
}

unsafe extern "system" fn on_child(hwnd: HWND, top: LPARAM) -> BOOL {
    // SAFETY: `top` is the Top passed by `on_top`.
    unsafe {
        let top = &mut *(top.0 as *mut Top);
        let mut r = RECT::default();
        if IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() {
            let r = crate::win::from_win(&r).intersect(&top.rect);
            if r.w >= 4 && r.h >= 4 {
                top.kids.push(r);
            }
        }
    }
    true.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_window_wins_and_smallest_control_is_chosen() {
        let front = Top { rect: Rect::new(0, 0, 100, 100), kids: vec![Rect::new(0, 0, 90, 90), Rect::new(10, 10, 20, 20)] };
        let back = Top { rect: Rect::new(-50, 0, 400, 400), kids: vec![Rect::new(15, 15, 2, 2)] };
        let t = Tree(vec![front, back]);
        assert_eq!(t.hit(16, 16), Some(Rect::new(10, 10, 20, 20)));
        assert_eq!(t.hit(95, 95), Some(Rect::new(0, 0, 100, 100)));
        assert_eq!(t.window(-20, 5), Some(Rect::new(-50, 0, 400, 400)));
        assert_eq!(t.hit(900, 900), None);
    }
}
