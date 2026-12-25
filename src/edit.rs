//! Editor shown right after a capture. Every annotation stays an object that can be picked, moved, resized,
//! restyled, rewritten and deleted. Runs in its own process; closing it gives all its memory back.

use crate::adjust::{self, Edge, Op, Tone};
use crate::bars::{MENUS, self, least, presets, props, ratio_name, Bars, Cmd, Look, Prop, Tool, Work, RATIOS, TOOLS, WORKS};
use crate::capture::Image;
use crate::config::{Output, Settings};
use crate::doc::{drag_edge, edges, font_id, font_name, snap, square, Align, Doc, Handle, History, Kind, Pixels, Point, Shape, Sheet, Style};
use crate::geom::Rect;
use crate::saver::Mode;
use crate::look::{self, theme};
use crate::shapes::{self, contrast, measure, outline, render, text_colors, text_font, Line, Plus, View};
use crate::win::*;
use crate::tabs::{self, Strip};
use crate::{about, app, clip, deliver, form, gallery, print};
use std::cell::RefCell;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, WM_MOUSELEAVE};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("RustStoneEditor");
type Styles = [Style; TOOLS.len()];


/// What the pressed mouse button is doing. `before` is the document at the press, for undo.
enum Drag {
    /// Drawing. `over` is a shape under the press: a plain click picks it instead.
    New { shape: Shape, from: Point, over: Option<u32> },
    /// `undo` is an earlier document if starting the move already changed something.
    Move { from: Point, before: Doc, undo: Option<Doc> },
    /// Picking a part of the picture, and pressing inside a picked one.
    Area { from: Point },
    Region { from: Point, copy: bool },
    Resize { id: u32, handle: Handle, before: Doc },
    Frame { from: Point, to: Point },
    CropNew { from: Point, before: Doc },
    CropEdge { handle: Handle, start: Rect, before: Doc },
    CropMove { from: Point, start: Rect, before: Doc },
    /// Window positions, not picture positions.
    Pan { from: Point, scroll: Point },
}

struct Typing {
    edit: HWND,
    /// The shape being rewritten, or none for a new one.
    id: Option<u32>,
    shape: Shape,
    /// Kept while the control uses it.
    _font: Gdi,
}

/// One of the open pictures.
struct Tab {
    id: usize,
    name: String,
    /// Not looked at yet.
    fresh: bool,
    /// An empty sheet from the "+" button. The next picture takes its place while nothing is drawn on it.
    blank: bool,
    /// None while the tab is shown: then all this is in the editor itself.
    parked: Option<Page>,
}

struct Page {
    base: Image,
    doc: Doc,
    history: History,
    exported: Doc,
    selected: Vec<u32>,
    zoom: Option<f64>,
    scroll: Point,
    copied: Option<(u32, Doc)>,
    taken: bool,
}

impl Page {
    fn new(base: Image, copied: Option<(u32, Doc)>, taken: bool) -> Self {
        Self { base, doc: Doc::default(), history: History::default(), exported: Doc::default(), selected: Vec::new(), zoom: None, scroll: (0, 0), copied, taken }
    }
}

fn unsaved(doc: &Doc, exported: &Doc) -> bool {
    doc != exported && *doc != Doc::default()
}

struct Editor {
    tabs: Vec<Tab>,
    /// Which tab is shown.
    active: usize,
    /// Tabs opened so far.
    opened: usize,
    /// Numbers of the last captures taken in, against taking one twice.
    numbers: [u32; 8],
    /// Whether the user ever saved or copied this picture, or it came from a file.
    taken: bool,
    /// What the strip of tabs in `view` shows now.
    strip: Option<Strip>,
    hwnd: HWND,
    settings: Settings,
    /// The picture as captured. `Doc::sheet` replaces it once the picture itself is changed.
    base: Image,
    doc: Doc,
    history: History,
    /// The document at the last copy or save.
    exported: Doc,
    selected: Vec<u32>,
    /// Shapes left out of `flat` because they are being changed; they are drawn live on top.
    lifted: Vec<u32>,
    /// Picture at 100%, its visible part at the current zoom, and the window contents.
    flat: Image,
    /// What `flat` shows now.
    shown: (Rect, shapes::List, Option<Sheet>),
    view: Image,
    back: Image,
    client: (i32, i32),
    dpi: i32,
    zoom: Option<f64>,
    scroll: Point,
    tool: Tool,
    /// Last style used with each tool.
    styles: Styles,
    drag: Option<Drag>,
    typing: Option<Typing>,
    /// Corners clicked so far; the last one follows the mouse.
    corners: Option<Shape>,
    hot: Option<Cmd>,
    note: &'static str,
    /// What is being repeated, moving by keys or turning one value, and on which shapes: one undo step.
    repeat: Option<(Option<Prop>, Vec<u32>)>,
    /// Wheel movement not yet used, for touchpads that send small steps.
    turned: i32,
    /// Shapes selected at the last copy, with the clipboard number after it.
    cloned: Option<(u32, Vec<Shape>)>,
    /// The crop when the crop tool was picked, for Esc.
    crop_before: Option<Rect>,
    /// Part of the picture picked with the area tool.
    region: Option<Rect>,
    /// Clipboard number and document of the last picture this app put there.
    copied: Option<(u32, Doc)>,
    /// What the bars in `view` show now.
    painted: Option<Look>,
    /// Proportions of the crop; zeros mean any.
    ratio: (i32, i32),
    /// How far the left bar is scrolled.
    column: i32,
    /// The colour that the next click on the picture sets.
    dropper: Option<Prop>,
}

thread_local! {
    static ED: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

/// Short borrow only: nothing inside may open a dialog or run a message loop.
fn with<R>(f: impl FnOnce(&mut Editor) -> R) -> Option<R> {
    ED.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}

/// Child process: `--edit section w h [number]`.
pub fn child(args: &[String]) -> i32 {
    let nums: Vec<usize> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let [section, w, h, ref number @ ..] = nums[..] else { return 2 };
    let number = number.first().map_or_else(tabs::number, |n| *n as u32);
    // Another capture may have opened a window since this process was asked for.
    if tabs::offer(HANDLE(section as *mut _), w as i32, h as i32, number, 5000) {
        return 0;
    }
    match run(section, w as i32, h as i32) {
        Ok(()) => 0,
        Err(e) => {
            message(HWND::default(), &e.message(), MB_ICONERROR);
            1
        }
    }
}

fn message(owner: HWND, body: &str, kind: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    // SAFETY: both strings are null-terminated and outlive the call.
    unsafe { MessageBoxW(owner, &HSTRING::from(body), w!("RustStone"), kind | MB_SETFOREGROUND) }
}

fn run(section: usize, w: i32, h: i32) -> Result<()> {
    let settings = app::load_settings();
    look::set_theme(settings.dark);
    // SAFETY: no arguments.
    let copied = (settings.output == Output::Edit).then(|| (unsafe { GetClipboardSequenceNumber() }, Doc::default()));
    let base = Image::open(section, w, h)?;
    let all = Rect::new(0, 0, w, h);
    let flat = render(&base, &Doc::default(), &all)?;
    let first = Tab { id: 1, name: capture_name(1), fresh: false, blank: false, parked: None };
    let (tool, styles) = load_tools();
    register_class(CLASS, Some(proc), IDC_ARROW);
    let (x, y) = cursor_pos();
    let work = monitor_at(x, y).1;
    // SAFETY: window setup and message loop on this thread; the state lives until the loop ends.
    unsafe {
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("RustStone Capture"), style, work.x, work.y, 100, 100, None, None, instance(), None)?;
        // Input methods would swallow the tool keys. The text box keeps its own.
        ImmAssociateContext(hwnd, HIMC::default());
        SetClassLongPtrW(hwnd, GCL_STYLE, CS_DBLCLKS.0 as isize);
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            SendMessageW(hwnd, WM_SETICON, WPARAM(kind as usize), LPARAM(icon(metric).0 as isize));
        }
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as i32;
        let bars = Bars::new(dpi);
        // Large enough for the picture and the bars, at most 85% of the monitor.
        // Where the monitor allows it, every tool shows without scrolling.
        let (least_w, least_h) = (px(dpi, 1160), px(dpi, 690));
        let mut r = RECT { left: 0, top: 0, right: (w + bars.left + 2 * bars.gap).max(least_w), bottom: (h + bars.top + bars.bottom + 2 * bars.gap).max(least_h) };
        let _ = AdjustWindowRectEx(&mut r, style, false, WINDOW_EX_STYLE(0));
        let size = ((r.right - r.left).min(work.w * 85 / 100), (r.bottom - r.top).min(work.h * 85 / 100));
        ED.set(Some(Editor {
            tabs: vec![first],
            active: 0,
            opened: 1,
            numbers: [u32::MAX; 8],
            taken: false,
            strip: None,
            hwnd,
            settings,
            base,
            doc: Doc::default(),
            history: History::default(),
            exported: Doc::default(),
            selected: Vec::new(),
            lifted: Vec::new(),
            flat,
            shown: (all, Vec::new(), None),
            view: Image::new(1, 1)?,
            back: Image::new(1, 1)?,
            client: (1, 1),
            dpi,
            zoom: None,
            scroll: (0, 0),
            tool,
            styles,
            drag: None,
            typing: None,
            corners: None,
            hot: None,
            note: "",
            repeat: None,
            turned: 0,
            cloned: None,
            crop_before: None,
            region: None,
            copied,
            painted: None,
            ratio: (0, 0),
            column: 0,
            dropper: None,
        }));
        look::frame(hwnd);
        SetWindowPos(hwnd, None, work.x + (work.w - size.0) / 2, work.y + (work.h - size.1) / 2, size.0, size.1, SWP_NOZORDER)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        DragAcceptFiles(hwnd, true);
        tabs::accept(hwnd);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            // Only here: dialogs and menus have loops of their own, and the picture must not change under them.
            if m.message == tabs::WM_SHOW {
                arrive(hwnd, m.wParam.0);
                continue;
            }
            if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) && key(m.hwnd, VIRTUAL_KEY(m.wParam.0 as u16), m.lParam.0 & 1 << 30 != 0) {
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    with(|e| save_tools(e.tool, &e.styles));
    Ok(())
}

// ---- remembered tools ----

fn capture_name(n: usize) -> String {
    format!("{} {n}", tr("Ảnh", "Picture"))
}

fn default_styles() -> Styles {
    std::array::from_fn(|i| {
        let mut s = Style { shadow: true, ..Style::NEW };
        let Some(k) = TOOLS[i].0.kind() else { return s };
        if matches!(k, Kind::Arrow | Kind::Line | Kind::Box | Kind::Ellipse) {
            return presets(k, &s)[0];
        }
        match k {
            Kind::Fancy => s.width = 9,
            Kind::Poly => (s.width, s.closed) = (3, TOOLS[i].0 == Tool::Polygon),
            Kind::Pen | Kind::Bracket => s.width = 3,
            Kind::Text if TOOLS[i].0 == Tool::Plate => return presets(Kind::Callout, &s)[2],
            // Readable on any background without a thought.
            Kind::Text => s.halo = Some(0xFFFFFF),
            Kind::Callout => return presets(k, &s)[0],
            Kind::Highlight => (s.rgb, s.shadow) = (0xFACC15, false),
            Kind::Marker => (s.rgb, s.width, s.shadow) = (0xFACC15, 24, false),
            Kind::Spotlight => (s.amount, s.shadow) = (55, false),
            Kind::Magnify => (s.amount, s.round, s.width) = (200, 1, 4),
            Kind::Blur => s.shadow = false,
            Kind::Eraser => (s.width, s.shadow) = (24, false),
            Kind::Bucket => (s.amount, s.shadow) = (32, false),
            _ => {}
        }
        s
    })
}

fn tools_file() -> std::path::PathBuf {
    app::settings_file().with_file_name("ruststone-editor.ini")
}

fn load_tools() -> (Tool, Styles) {
    parse_tools(&std::fs::read_to_string(tools_file()).unwrap_or_default())
}

/// Properties in the order they are stored.
const STORED: [Prop; 22] = [
    Prop::Color, Prop::Cover, Prop::Fill, Prop::Width, Prop::Dash, Prop::Start, Prop::End, Prop::Round, Prop::Smooth, Prop::Closed, Prop::Size, Prop::Bold,
    Prop::Italic, Prop::Underline, Prop::Align, Prop::Spacing, Prop::Halo, Prop::Letters, Prop::Amount, Prop::Opacity, Prop::Shadow,
    Prop::Font,
];

/// The first line is the key of the tool in use, then one line per tool: key, properties, font name.
fn parse_tools(text: &str) -> (Tool, Styles) {
    let mut styles = default_styles();
    let find = |key: &str| key.parse::<u16>().ok().and_then(|k| TOOLS.iter().position(|t| t.1 .0 == k));
    let mut lines = text.lines();
    let tool = lines.next().and_then(find).map_or(Tool::Draw(Kind::Arrow), |i| TOOLS[i].0);
    for l in lines {
        let parts: Vec<&str> = l.splitn(STORED.len() + 1, ',').collect();
        let (Some(i), Some(name)) = (find(parts[0]), parts.get(STORED.len())) else { continue };
        let numbers: Vec<i32> = parts[1..STORED.len()].iter().filter_map(|p| p.parse().ok()).collect();
        if numbers.len() != STORED.len() - 1 {
            continue;
        }
        let mut s = styles[i];
        STORED.iter().zip(&numbers).for_each(|(p, v)| p.set(&mut s, *v));
        s.font = font_id(name);
        // A text box without a box, or the other way round, is no use.
        if TOOLS[i].0.kind().is_none_or(|k| Tool::of(k, &s) == TOOLS[i].0) {
            styles[i] = s;
        }
    }
    // Starting in crop mode would surprise.
    (if tool == Tool::Crop { Tool::Select } else { tool }, styles)
}

fn tools_text(tool: Tool, styles: &Styles) -> String {
    let mut out = format!("{}\n", TOOLS[tool.index()].1 .0);
    for (t, s) in TOOLS.iter().zip(styles) {
        let v: Vec<String> = STORED[..STORED.len() - 1].iter().map(|p| p.get(s).to_string()).collect();
        out += &format!("{},{},{}\n", t.1 .0, v.join(","), font_name(s.font));
    }
    out
}

fn save_tools(tool: Tool, styles: &Styles) {
    let file = tools_file();
    let text = tools_text(tool, styles);
    if std::fs::read_to_string(&file).unwrap_or_default() != text {
        let _ = file.parent().map(std::fs::create_dir_all);
        // Only a convenience: failing to remember colours is not worth a message.
        let _ = std::fs::write(file, text);
    }
}

// ---- layout ----

fn px(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
}

impl Editor {
    fn sheet(&self) -> &Image {
        self.doc.sheet.as_ref().map_or(&self.base, |s| &s.0)
    }

    fn full(&self) -> Rect {
        let i = self.sheet();
        Rect::new(0, 0, i.w, i.h)
    }

    fn crop(&self) -> Rect {
        self.doc.crop.map(|c| c.intersect(&self.full())).filter(|c| !c.is_empty()).unwrap_or(self.full())
    }

    /// The part of the picture on screen: while cropping all of it, so the crop can be widened again.
    fn area(&self) -> Rect {
        if self.tool == Tool::Crop { self.full() } else { self.crop() }
    }

    /// Window area between the bars.
    fn stage(&self) -> Rect {
        let b = Bars::new(self.dpi);
        Rect::new(b.left, b.top, (self.client.0 - b.left).max(1), (self.client.1 - b.top - b.bottom).max(1))
    }

    fn scale(&self) -> f64 {
        let (s, a, gap) = (self.stage(), self.area(), 2 * Bars::new(self.dpi).gap);
        let (fw, fh) = ((s.w - gap).max(1) as f64 / a.w as f64, (s.h - gap).max(1) as f64 / a.h as f64);
        // A long scrolling capture fits its width and scrolls; anything else fits whole.
        let fit = if a.h > a.w * 3 { fw } else { fw.min(fh) };
        self.zoom.unwrap_or(fit.min(1.0)).clamp(0.02, 8.0)
    }

    /// How far the picture can be scrolled at the current zoom.
    fn scroll_room(&self) -> Point {
        let (s, a, k, gap) = (self.stage(), self.area(), self.scale(), 2 * Bars::new(self.dpi).gap);
        let most = |len: i32, room: i32| ((len as f64 * k) as i32 + gap - room).max(0);
        (most(a.w, s.w), most(a.h, s.h))
    }

    /// Where the top left corner of the visible area is in the window.
    fn origin(&self) -> Point {
        let (s, a, k, gap, most) = (self.stage(), self.area(), self.scale(), Bars::new(self.dpi).gap, self.scroll_room());
        let place = |start: i32, room: i32, len: i32, scroll: i32, most: i32| {
            if most == 0 { start + (room - (len as f64 * k) as i32) / 2 } else { start + gap - scroll.clamp(0, most) }
        };
        (place(s.x, s.w, a.w, self.scroll.0, most.0), place(s.y, s.h, a.h, self.scroll.1, most.1))
    }

    /// Maps picture positions to the window.
    fn map(&self) -> View {
        let (o, k, a) = (self.origin(), self.scale(), self.area());
        let limit = Rect::new(o.0, o.1, (a.w as f64 * k).round() as i32, (a.h as f64 * k).round() as i32).intersect(&self.stage());
        View { shift: (o.0 - (a.x as f64 * k).round() as i32, o.1 - (a.y as f64 * k).round() as i32), scale: k, limit }
    }

    fn to_picture(&self, p: Point) -> Point {
        let v = self.map();
        (((p.0 - v.shift.0) as f64 / v.scale).round() as i32, ((p.1 - v.shift.1) as f64 / v.scale).round() as i32)
    }

    fn inside(&self, p: Point) -> Point {
        let a = self.area();
        (p.0.clamp(a.x, a.right()), p.1.clamp(a.y, a.bottom()))
    }

    /// Mouse tolerance in picture pixels.
    fn reach(&self) -> i32 {
        ((px(self.dpi, 6) as f64 / self.scale()).round() as i32).max(1)
    }

    /// What the property bar is about: the tool, or the one that made the selected shape.
    fn about(&self) -> Tool {
        let first = self.selected.first().and_then(|id| self.doc.get(*id));
        self.typing.as_ref().map(|t| &t.shape).or(first).map_or(self.tool, |s| Tool::of(s.kind, &s.style))
    }

    fn kind(&self) -> Option<Kind> {
        self.about().kind()
    }

    fn style(&self) -> Style {
        if let Some(t) = &self.typing {
            return t.shape.style;
        }
        let first = self.selected.first().and_then(|id| self.doc.get(*id));
        first.map_or(self.styles[self.tool.index()], |s| s.style)
    }

    fn look(&self) -> Look {
        Look {
            dpi: self.dpi,
            client: self.client,
            dark: theme().dark,
            tool: self.tool,
            about: self.about(),
            style: self.style(),
            hot: self.hot,
            can: [self.history.can_undo(), self.history.can_redo(), !self.selected.is_empty() || self.region.is_some()],
            hint: self.hint(),
            crop: self.crop(),
            percent: (self.scale() * 100.0).round() as i32,
            ratio: self.ratio,
            column: self.column,
        }
    }

    fn strip(&self) -> Strip {
        let changed = |t: &Tab| t.parked.as_ref().map_or_else(|| self.unsaved(), |p| unsaved(&p.doc, &p.exported));
        Strip {
            dpi: self.dpi,
            w: self.client.0,
            dark: theme().dark,
            active: self.active,
            hot: self.hot.filter(|c| matches!(c, Cmd::Menu(_) | Cmd::Tab(_) | Cmd::CloseTab(_) | Cmd::NewTab | Cmd::TabList)),
            tabs: self.tabs.iter().map(|t| tabs::Label { name: t.name.clone(), changed: changed(t), fresh: t.fresh }).collect(),
        }
    }

    /// Takes a picture in as the last tab, without showing it, and returns the number of the tab.
    fn add(&mut self, name: Option<String>, mut base: Image, copied: Option<(u32, Doc)>) -> usize {
        // Only files bring a name.
        let taken = name.is_some();
        base.park();
        self.opened += 1;
        let name = name.unwrap_or_else(|| capture_name(self.opened));
        self.tabs.push(Tab { id: self.opened, name, fresh: true, blank: false, parked: Some(Page::new(base, copied, taken)) });
        self.invalidate();
        self.opened
    }

    fn swap(&mut self, p: &mut Page) {
        use std::mem::swap;
        swap(&mut self.base, &mut p.base);
        swap(&mut self.doc, &mut p.doc);
        swap(&mut self.history, &mut p.history);
        swap(&mut self.exported, &mut p.exported);
        swap(&mut self.selected, &mut p.selected);
        swap(&mut self.zoom, &mut p.zoom);
        swap(&mut self.scroll, &mut p.scroll);
        swap(&mut self.copied, &mut p.copied);
        swap(&mut self.taken, &mut p.taken);
    }

    /// Typing, corners and the crop tool must be finished before.
    fn show_tab(&mut self, i: usize) -> bool {
        let Some(mut p) = self.tabs.get_mut(i).and_then(|t| t.parked.take()) else { return false };
        if p.base.wake().is_err() {
            self.tabs[i].parked = Some(p);
            self.note = tr("Không đủ bộ nhớ", "Not enough memory");
            self.invalidate();
            return false;
        }
        self.swap(&mut p);
        p.base.park();
        self.tabs[self.active].parked = Some(p);
        self.active = i;
        self.tabs[i].fresh = false;
        (self.drag, self.region, self.repeat, self.dropper, self.hot, self.note) = (None, None, None, None, None, "");
        self.lifted.clear();
        self.crop_before = self.doc.crop;
        // Nothing of the old picture may be kept.
        self.shown = (Rect::default(), Vec::new(), None);
        self.rebuild();
        self.save_memory();
        true
    }

    /// Changed pictures kept for undo in tabs out of sight are the only large part.
    fn save_memory(&mut self) {
        const MOST: usize = 900_000_000;
        loop {
            let mut pages: Vec<&mut Page> = self.tabs.iter_mut().filter_map(|t| t.parked.as_mut()).collect();
            if pages.iter().map(|p| p.history.bytes()).sum::<usize>() <= MOST {
                return;
            }
            let Some(p) = pages.iter_mut().max_by_key(|p| p.history.bytes()) else { return };
            if !p.history.forget() {
                return;
            }
        }
    }

    /// Drops a tab for good. The last one cannot be dropped.
    fn drop_tab(&mut self, i: usize) {
        if self.tabs.len() < 2 || i >= self.tabs.len() {
            return;
        }
        let next = if i + 1 < self.tabs.len() { i + 1 } else { i - 1 };
        if i == self.active && !self.show_tab(next) {
            return;
        }
        self.tabs.remove(i);
        self.active -= usize::from(self.active > i);
        self.hot = None;
        self.invalidate();
    }

    /// The shown tab, if it is an empty sheet nobody drew on.
    fn empty(&self) -> Option<usize> {
        self.tabs.get(self.active).filter(|t| t.blank && self.doc == Doc::default() && !self.history.can_undo()).map(|t| t.id)
    }

    /// Tabs with changes that were neither saved nor copied.
    fn unsaved_tabs(&self) -> Vec<usize> {
        self.strip().tabs.iter().enumerate().filter(|t| t.1.changed).map(|t| t.0).collect()
    }

    /// Tabs whose picture is nowhere else. A capture nobody touched counts too, once the next one has replaced it on the clipboard.
    fn at_risk(&self) -> Vec<usize> {
        // SAFETY: no arguments.
        let now = unsafe { GetClipboardSequenceNumber() };
        let changed = self.unsaved_tabs();
        let only_here = |t: &Tab| {
            let (taken, copied) = t.parked.as_ref().map_or((self.taken, &self.copied), |p| (p.taken, &p.copied));
            !taken && copied.as_ref().is_none_or(|c| c.0 != now)
        };
        self.tabs.iter().enumerate().filter(|(i, t)| changed.contains(i) || only_here(t)).map(|t| t.0).collect()
    }

    /// Whether a menu entry has something to work on.
    fn can(&self, c: Cmd) -> bool {
        let any = !self.selected.is_empty();
        match c {
            Cmd::Undo => self.history.can_undo(),
            Cmd::Redo => self.history.can_redo(),
            Cmd::Cut | Cmd::Delete | Cmd::Duplicate => any || self.region.is_some(),
            Cmd::Front | Cmd::Back => any,
            Cmd::SelectAll => !self.doc.shapes.is_empty(),
            Cmd::CloseOthers | Cmd::NextTab | Cmd::LastTab => self.tabs.len() > 1,
            _ => true,
        }
    }

    fn button_at(&self, p: Point) -> Option<Cmd> {
        if p.1 < Bars::new(self.dpi).tabs {
            return self.strip().buttons().into_iter().find(|b| b.1.contains(p.0, p.1)).map(|b| b.0);
        }
        self.look().button_at(p.0, p.1)
    }

    // ---- drawing ----

    fn rebuild(&mut self) {
        let (area, list) = (self.area(), shapes::list(&self.doc, &self.lifted));
        let mut dirty = shapes::difference(&self.shown.1, &list);
        let whole = area != self.shown.0 || self.doc.sheet != self.shown.2;
        if (self.flat.w, self.flat.h) == (area.w, area.h) {
            if whole {
                dirty = area;
            }
        } else {
            match Image::new(area.w, area.h) {
                Ok(f) => (self.flat, dirty) = (f, area),
                Err(_) => {
                    self.note = tr("Không đủ bộ nhớ", "Not enough memory");
                    return self.invalidate();
                }
            }
        }
        let base = self.doc.sheet.as_ref().map_or(&self.base, |s| &s.0);
        let done = shapes::refresh(&mut self.flat, base, &list, &area, dirty);
        self.shown = (area, list, self.doc.sheet.clone());
        match done {
            Ok(d) if !whole => self.redraw_part(&d.offset(-area.x, -area.y)),
            _ => self.redraw_view(),
        }
    }

    /// Scales the visible part once, so dragging only has to copy it.
    fn redraw_view(&mut self) {
        let most = self.scroll_room();
        self.scroll = (self.scroll.0.clamp(0, most.0), self.scroll.1.clamp(0, most.1));
        if (self.view.w, self.view.h) != self.client {
            let (Ok(v), Ok(b)) = (Image::new(self.client.0, self.client.1), Image::new(self.client.0, self.client.1)) else { return };
            (self.view, self.back, self.painted, self.strip) = (v, b, None, None);
            self.column = self.column.min(self.look().column_room());
        }
        fill(self.view.dc(), &self.stage(), theme().canvas);
        self.redraw_part(&Rect::new(0, 0, self.flat.w, self.flat.h));
    }

    /// Brings `part` of the 100% picture into the scaled view.
    fn redraw_part(&mut self, part: &Rect) {
        let (k, o) = (self.scale(), self.origin());
        let low = |v: i32| (v as f64 * k).floor() as i32 - 1;
        let high = |v: i32| (v as f64 * k).ceil() as i32 + 1;
        let to = Rect::new(o.0 + low(part.x), o.1 + low(part.y), high(part.right()) - low(part.x), high(part.bottom()) - low(part.y));
        let len = |v: i32| ((v as f64 * k).round() as i32).max(1);
        let picture = Rect::new(o.0, o.1, len(self.flat.w), len(self.flat.h));
        let r = to.intersect(&picture).intersect(&self.stage()).intersect(&Rect::new(0, 0, self.view.w, self.view.h));
        if !part.is_empty() && !r.is_empty() {
            if k == 1.0 {
                // SAFETY: valid DCs.
                let _ = unsafe { BitBlt(self.view.dc(), r.x, r.y, r.w, r.h, self.flat.dc(), r.x - o.0, r.y - o.1, SRCCOPY) };
            } else {
                let (fw, vw) = (self.flat.w, self.view.w);
                let part = pixels::Part { x: r.x, y: r.y, w: r.w, h: r.h };
                pixels::scale((self.flat.bits(), fw), (self.view.bits_mut(), vw), &part, o, k);
            }
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        // SAFETY: our own window.
        let _ = unsafe { InvalidateRect(self.hwnd, None, false) };
    }

    /// Takes the shapes out of the cached picture while they change.
    fn lift(&mut self, mut ids: Vec<u32>) {
        // Spotlights make one curtain together.
        let light = |s: &&Shape| s.kind == Kind::Spotlight;
        if self.doc.shapes.iter().filter(light).any(|s| ids.contains(&s.id)) {
            ids.extend(self.doc.shapes.iter().filter(light).map(|s| s.id));
            ids.sort_unstable();
            ids.dedup();
        }
        if self.lifted != ids {
            self.lifted = ids;
            self.rebuild();
        }
    }

    fn paint(&mut self) {
        // SAFETY: both are pictures of the window size.
        let _ = unsafe { BitBlt(self.back.dc(), 0, 0, self.client.0, self.client.1, self.view.dc(), 0, 0, SRCCOPY) };
        let (v, all) = (self.map(), Rect::new(0, 0, self.client.0, self.client.1));
        // A line around the picture, so a white one does not melt into a light window.
        let (o, t) = (self.origin(), theme());
        let len = |n: i32| (n as f64 * v.scale).round() as i32;
        let edge = |by: i32| Rect::new(o.0 - by, o.1 - by, len(self.flat.w) + 2 * by, len(self.flat.h) + 2 * by);
        if t.dark {
            outline(self.back.dc(), &edge(px(self.dpi, 6)), px(self.dpi, 6), 0x191626);
        }
        outline(self.back.dc(), &edge(1), 1, t.frame);
        let drawn = if let Some(Drag::New { shape, .. }) = &self.drag { Some(shape) } else { None };
        let lights: Vec<&Shape> = self.doc.shapes.iter().filter(|s| self.lifted.contains(&s.id)).chain(drawn).filter(|s| s.kind == Kind::Spotlight).collect();
        if !lights.is_empty() {
            let stage = self.stage();
            shapes::curtain(&mut self.back, &lights, &v, &stage);
        }
        for s in self.doc.shapes.iter().filter(|s| self.lifted.contains(&s.id) && s.kind != Kind::Spotlight) {
            let typing = self.typing.as_ref().is_some_and(|t| t.id == Some(s.id));
            if !typing {
                shapes::draw(&mut self.back, s, self.doc.step_number(s.id), &v, &all);
            }
        }
        if let Some(t) = &self.typing {
            shapes::draw(&mut self.back, &t.shape, 0, &v, &all);
        }
        if let Some(s) = &self.corners {
            shapes::draw(&mut self.back, s, 0, &v, &all);
        }
        if let Some(shape) = drawn.filter(|s| s.kind != Kind::Spotlight) {
            let next = self.doc.step_number(u32::MAX) + 1;
            shapes::draw(&mut self.back, shape, next, &v, &all);
        }
        let dc = self.back.dc();
        let accent = theme().accent;
        if self.tool == Tool::Crop {
            self.paint_crop(&v);
        } else if self.typing.is_none() {
            for s in self.selected.iter().filter_map(|id| self.doc.get(*id)) {
                let handles = s.handles();
                if handles.is_empty() || self.selected.len() > 1 {
                    let r = v.rect(&s.bounds());
                    dashes(&Plus::on(dc), &Rect::new(r.x - 4, r.y - 4, r.w + 8, r.h + 8), accent);
                } else {
                    if s.is_line() || matches!(s.kind, Kind::Poly | Kind::Bracket) {
                        let r = v.rect(&s.bounds());
                        dashes(&Plus::on(dc), &Rect::new(r.x - 1, r.y - 1, r.w + 3, r.h + 3), accent);
                    }
                    self.paint_handles(&handles, &v);
                }
            }
        }
        if let Some(Drag::Frame { from, to }) = &self.drag {
            dashes(&Plus::on(dc), &v.rect(&Rect::from_points(*from, *to)), accent);
        }
        if let Some(r) = &self.region {
            let r = v.rect(r);
            outline(dc, &Rect::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2), 1, 0xFFFFFF);
            outline(dc, &r, px(self.dpi, 1).max(1), accent);
        }
        self.paint_bars();
    }

    fn paint_handles(&self, handles: &[(Handle, Point)], v: &View) {
        let t = theme();
        let g = Plus::on(self.back.dc());
        let half = px(self.dpi, 5);
        for (h, p) in handles {
            let p = v.at(*p);
            let at = |half: i32| Rect::new(p.0 - half, p.1 - half, 2 * half + 1, 2 * half + 1);
            let line = Line { width: px(self.dpi, 3) as f32 / 2.0, smooth: false, dash: 0, round: true };
            match h {
                Handle::Mid => g.panel(&at(half - 1), None, Some(t.accent), Some((0xFFFFFF, &line))),
                Handle::Edge(..) => look::plate(&g, &at(half - 1), px(self.dpi, 2), Some(0xFFFFFF), Some((t.accent, 1))),
                _ => g.panel(&at(half), None, Some(0xFFFFFF), Some((t.accent, &line))),
            }
        }
    }

    fn paint_crop(&mut self, v: &View) {
        let keep = v.rect(&self.crop());
        let all = v.rect(&self.full()).intersect(&self.stage());
        let w = self.back.w as usize;
        // Darken what will be cut away.
        for y in all.y..all.bottom() {
            let row = &mut self.back.bits_mut()[(y as usize * w + all.x as usize) * 4..][..all.w.max(0) as usize * 4];
            let lit = [(keep.x, keep.right())];
            pixels::dim(row, all.x, 50, if y >= keep.y && y < keep.bottom() { &lit } else { &[] });
        }
        let (dc, t) = (self.back.dc(), theme());
        outline(dc, &Rect::new(keep.x - 1, keep.y - 1, keep.w + 2, keep.h + 2), 1, t.accent);
        let half = px(self.dpi, 4);
        for (_, p) in edges(&self.crop()) {
            let p = v.at(p);
            let r = Rect::new(p.0 - half, p.1 - half, 2 * half, 2 * half);
            fill(dc, &r, 0xD9F99D);
            outline(dc, &r, 1, t.accent);
        }
        if self.doc.crop.is_some() {
            let (c, f) = (self.crop(), font(px(self.dpi, 11), 700, "Segoe UI"));
            let words = format!("{} × {} px", c.w, c.h);
            let (w, h) = (look::text_width(&f, &words) + px(self.dpi, 16), px(self.dpi, 22));
            // Inside the frame, or above one that is too small for it.
            let inside = keep.w > w + 2 * h && keep.h > 2 * h;
            let r = Rect::new(keep.x + if inside { px(self.dpi, 8) } else { 0 }, if inside { keep.y + px(self.dpi, 8) } else { keep.y - h - px(self.dpi, 6) }, w, h);
            look::plate(&Plus::on(dc), &r, px(self.dpi, 3), Some(t.accent), None);
            text(dc, &f, look::ON_ACCENT, &r, DT_CENTER | DT_VCENTER, &words);
        }
    }

    /// The bars are kept in `view` and painted again only where something changed.
    fn paint_bars(&mut self) {
        let now = self.look();
        for (i, r) in now.strips().iter().enumerate() {
            if self.painted.map(|old| old.part(i)) != Some(now.part(i)) {
                bars::paint(&mut self.view, &now, i);
            }
            // Also covers what shapes near the edge drew outside the picture's place.
            // SAFETY: both are pictures of the window size.
            let _ = unsafe { BitBlt(self.back.dc(), r.x, r.y, r.w, r.h, self.view.dc(), r.x, r.y, SRCCOPY) };
        }
        self.painted = Some(now);
        let strip = self.strip();
        if self.strip.as_ref() != Some(&strip) {
            strip.paint(&mut self.view);
        }
        // SAFETY: as above.
        let _ = unsafe { BitBlt(self.back.dc(), 0, 0, strip.w, strip.area().h, self.view.dc(), 0, 0, SRCCOPY) };
        self.strip = Some(strip);
    }

    fn hint(&self) -> &'static str {
        if self.dropper.is_some() {
            return tr("Bấm vào màu cần hút trên ảnh, Esc để bỏ", "Click the colour to take from the picture, Esc to give up");
        }
        if let Some(c) = self.hot {
            return c.label();
        }
        if self.corners.is_some() {
            return tr("Bấm để thêm điểm, bấm đúp hoặc Enter để xong, Esc để bỏ", "Click to add a corner, double-click or Enter to finish, Esc to give up");
        }
        if !self.note.is_empty() {
            return self.note;
        }
        if let Some(t) = &self.typing {
            if t.shape.extent.0 > self.area().w {
                return tr("Chữ dài hơn ảnh, bấm Enter để xuống dòng", "The text is wider than the picture; press Enter for a new line");
            }
            return tr("Gõ chữ, Enter xuống dòng. Bấm ra ngoài hoặc Ctrl+Enter để xong, Esc để bỏ", "Type; Enter starts a new line. Click outside or press Ctrl+Enter to finish, Esc to cancel");
        }
        if self.tool == Tool::Crop {
            return tr("Kéo khung để cắt, Enter để xong, Esc để bỏ. Mở lại công cụ này lúc nào cũng nới ra được", "Drag to crop, Enter to finish, Esc to give up. Use this tool again at any time to widen it");
        }
        if self.region.is_some() {
            return tr("Kéo vùng để dời, giữ Ctrl để nhân bản, Delete để xóa, chuột phải để xem thêm", "Drag the area to move it, with Ctrl to copy it; Delete clears it, right-click for more");
        }
        if !self.selected.is_empty() {
            return tr("Kéo để dời, đổi màu và cỡ ở trên, Delete để xóa, chuột phải để xem thêm", "Drag to move, change colour and size above, Delete removes, right-click for more");
        }
        if self.empty().is_some() {
            return tr("Tab trống: Ctrl+V để dán ảnh, Ctrl+O để mở tệp, thả tệp vào đây, hoặc vẽ luôn", "Empty tab: Ctrl+V pastes a picture, Ctrl+O opens a file, drop one here, or just draw");
        }
        match self.tool {
            Tool::Select => tr("Bấm vào chú thích để sửa. Shift để chọn nhiều, kéo chỗ trống để khoanh chọn", "Click an annotation to change it. Shift picks several, dragging empty space picks an area"),
            Tool::Draw(Kind::Text) | Tool::Plate => tr("Bấm vào chỗ đặt chữ, hoặc vào chữ có sẵn để sửa", "Click where the text goes, or an existing text to change it"),
            Tool::Draw(Kind::Callout) => tr("Kéo từ chỗ cần chỉ ra chỗ đặt chữ", "Drag from the spot to where the text goes"),
            Tool::Polygon => tr("Bấm từng điểm, bấm đúp để khép kín", "Click each corner, double-click to close it"),
            Tool::Draw(Kind::Poly) => tr("Bấm từng điểm, bấm đúp để xong. Bật Mượt để thành đường cong, Khép kín để thành đa giác", "Click each corner, double-click to finish. Smooth makes a curve, Closed a polygon"),
            Tool::Draw(Kind::Arrow | Kind::Line | Kind::Fancy) => tr("Kéo để vẽ, giữ Shift để vẽ thẳng. Vẽ xong kéo nút ở giữa để uốn cong", "Drag to draw, Shift keeps it straight. Then drag the middle handle to bend it"),
            Tool::Area => tr("Kéo để khoanh một vùng của ảnh", "Drag to pick a part of the picture"),
            Tool::Draw(Kind::Eraser) => tr("Kéo để tẩy. Màu lấy theo nền quanh chỗ bấm", "Drag to erase. The colour comes from around where you press"),
            Tool::Draw(Kind::Bucket) => tr("Bấm vào vùng cần tô. Mức càng cao thì màu càng lan rộng", "Click the area to fill. A higher level spreads further"),
            Tool::Draw(Kind::Step) => tr("Bấm để đặt số tiếp theo", "Click to place the next number"),
            _ => tr("Kéo để vẽ, giữ Shift để vẽ thẳng hoặc vuông. Bấm vào chú thích có sẵn để sửa", "Drag to draw, Shift keeps it straight or square. Click an existing annotation to change it"),
        }
    }

    // ---- mouse ----

    /// Starts a drag. Returns a shape whose text should be typed right away.
    fn press(&mut self, at: Point, shift: bool, ctrl: bool) -> Option<(Shape, Option<u32>)> {
        self.note = "";
        self.repeat = None;
        let (p, reach, before) = (self.to_picture(at), self.reach(), self.doc.clone());
        let near = |h: &(Handle, Point)| (h.1 .0 - p.0).abs() <= reach && (h.1 .1 - p.1).abs() <= reach;
        if self.tool == Tool::Crop {
            let c = self.crop();
            self.drag = Some(if let Some((handle, _)) = edges(&c).into_iter().rev().find(near) {
                Drag::CropEdge { handle, start: c, before }
            } else if self.doc.crop.is_some() && c.contains(p.0, p.1) {
                Drag::CropMove { from: p, start: c, before }
            } else {
                Drag::CropNew { from: self.inside(p), before }
            });
            return None;
        }
        if let [id] = self.selected[..] {
            if let Some((handle, _)) = self.doc.get(id).and_then(|s| s.handles().into_iter().rev().find(near)) {
                self.drag = Some(Drag::Resize { id, handle, before });
                return None;
            }
        }
        let over = self.doc.hit(p, reach);
        let grabbed = over.is_some_and(|id| self.selected.contains(&id)) && !ctrl;
        if self.tool == Tool::Area && !grabbed {
            self.selected.clear();
            self.drag = Some(if self.region.is_some_and(|r| r.contains(p.0, p.1)) {
                Drag::Region { from: p, copy: ctrl }
            } else {
                self.region = None;
                Drag::Area { from: self.inside(p) }
            });
            self.invalidate();
            return None;
        }
        let kind = match self.tool {
            t if t.kind().is_some() && !grabbed => t.kind().unwrap_or(Kind::Arrow),
            _ => {
                match over {
                    Some(id) if shift && self.selected.contains(&id) => self.selected.retain(|s| *s != id),
                    Some(id) if shift => self.selected.push(id),
                    Some(id) if !self.selected.contains(&id) => self.selected = vec![id],
                    None if !shift => self.selected.clear(),
                    _ => {}
                }
                self.drag = Some(if over.is_some() { Drag::Move { from: p, before, undo: None } } else { Drag::Frame { from: p, to: p } });
                self.invalidate();
                return None;
            }
        };
        if kind == Kind::Text {
            if let Some(s) = over.and_then(|id| self.doc.get(id)).filter(|s| s.has_text()) {
                return Some((s.clone(), Some(s.id)));
            }
        }
        self.selected.clear();
        if matches!(kind, Kind::Text | Kind::Callout | Kind::Step) && !self.area().contains(p.0, p.1) {
            // A click beside the picture only deselects.
            self.invalidate();
            return None;
        }
        if kind == Kind::Bucket {
            let s = self.styles[self.tool.index()];
            if self.area().contains(p.0, p.1) {
                self.adjust(&Op::Fill(p, s.rgb, s.amount));
            }
            return None;
        }
        let mut shape = Shape::new(kind, self.inside(p), self.styles[self.tool.index()]);
        if kind == Kind::Eraser {
            // What is visible around the press, not what may be hidden there.
            let (a, by) = (self.area(), shape.style.width.max(12) * 3 / 2);
            shape.style.rgb = adjust::backdrop(&self.flat, &Rect::new(shape.a.0 - a.x - by, shape.a.1 - a.y - by, 2 * by, 2 * by), false);
        }
        if kind == Kind::Text {
            return Some((shape, None));
        }
        if kind == Kind::Poly {
            shape.points = vec![shape.a, shape.a];
            self.corners = Some(shape);
            self.invalidate();
            return None;
        }
        if matches!(kind, Kind::Pen | Kind::Eraser | Kind::Marker) {
            shape.points.push(shape.a);
        }
        if kind == Kind::Spotlight {
            let others = self.doc.shapes.iter().filter(|s| s.kind == kind).map(|s| s.id).collect();
            self.lift(others);
        }
        self.drag = Some(Drag::New { from: shape.a, shape, over });
        self.invalidate();
        None
    }

    fn drag_to(&mut self, at: Point, shift: bool) {
        let (p, q) = (self.to_picture(at), self.inside(self.to_picture(at)));
        // Taken out so the rest of the editor can be used; put back at the end.
        let Some(mut drag) = self.drag.take() else { return };
        match &mut drag {
            Drag::New { shape, from, .. } => match shape.kind {
                Kind::Pen | Kind::Eraser | Kind::Marker => {
                    let last = shape.points[shape.points.len() - 1];
                    if (q.0 - last.0).abs() + (q.1 - last.1).abs() >= 3 {
                        shape.points.push(q);
                    }
                }
                Kind::Step => shape.a = q,
                Kind::Callout => shape.a = q,
                Kind::Arrow | Kind::Line | Kind::Fancy | Kind::Bracket => shape.b = if shift { snap(*from, q) } else { q },
                _ => shape.b = if shift { square(*from, q) } else { q },
            },
            Drag::Move { from, before, .. } => {
                let (mut dx, mut dy) = (p.0 - from.0, p.1 - from.1);
                if shift {
                    if dx.abs() > dy.abs() { dy = 0 } else { dx = 0 }
                }
                // A click with a slightly shaking hand is not a move.
                if !self.lifted.is_empty() || dx.abs() + dy.abs() > self.reach() / 2 {
                    self.lift(self.selected.clone());
                    self.doc = before.clone();
                    for s in self.doc.shapes.iter_mut().filter(|s| self.selected.contains(&s.id)) {
                        s.shift(dx, dy);
                    }
                }
            }
            Drag::Resize { id, handle, before } => {
                self.lift(vec![*id]);
                self.doc = before.clone();
                if let Some(s) = self.doc.shapes.iter_mut().find(|s| s.id == *id) {
                    s.drag_handle(*handle, p, shift);
                }
            }
            Drag::Frame { to, .. } => *to = p,
            Drag::Area { from } => {
                let r = Rect::from_points(*from, q).intersect(&self.area());
                self.region = Some(r).filter(|r| r.w >= 3 && r.h >= 3);
            }
            Drag::Region { from, copy } => {
                let (from, copy) = (*from, *copy);
                if (p.0 - from.0).abs() + (p.1 - from.1).abs() > self.reach() / 2 {
                    if let Some(undo) = self.carve(copy) {
                        drag = Drag::Move { from, before: self.doc.clone(), undo: Some(undo) };
                    }
                }
            }
            Drag::CropNew { from, .. } => {
                let r = if self.ratio.0 > 0 { in_ratio(*from, q, self.ratio, &self.full()) } else { Rect::new(from.0.min(q.0), from.1.min(q.1), (from.0 - q.0).abs(), (from.1 - q.1).abs()) };
                if r.w >= 4 && r.h >= 4 {
                    self.doc.crop = Some(r);
                }
            }
            Drag::CropEdge { handle, start, .. } => {
                let r = match (*handle, self.ratio) {
                    (Handle::Edge(hx, hy), ratio) if ratio.0 > 0 => {
                        // The opposite corner stays; a side counts as its right or lower corner.
                        let from = (if hx < 0 { start.right() } else { start.x }, if hy < 0 { start.bottom() } else { start.y });
                        in_ratio(from, (if hx == 0 { from.0 } else { q.0 }, if hy == 0 { from.1 } else { q.1 }), ratio, &self.full())
                    }
                    _ => drag_edge(start, *handle, q, false),
                };
                if r.w >= 4 && r.h >= 4 {
                    self.doc.crop = Some(r);
                }
            }
            Drag::CropMove { from, start, .. } => {
                self.doc.crop = Some(start.offset(p.0 - from.0, p.1 - from.1).moved_inside(&self.full()));
            }
            Drag::Pan { from, scroll } => {
                self.scroll = (scroll.0 + from.0 - at.0, scroll.1 + from.1 - at.1);
                self.redraw_view();
            }
        }
        self.drag = Some(drag);
        self.invalidate();
    }

    /// Ends a drag. Returns a callout whose text should be typed now.
    fn release(&mut self, shift: bool) -> Option<Shape> {
        let mut typed = None;
        self.lifted.clear();
        match self.drag.take()? {
            Drag::New { mut shape, over, from } => {
                let old_step = over.filter(|id| shape.kind == Kind::Step && self.doc.get(*id).is_some_and(|s| s.kind == Kind::Step));
                if shape.kind == Kind::Callout {
                    let (a, b) = (shape.a, shape.b);
                    if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 12 {
                        if let Some(id) = over {
                            self.selected = vec![id];
                            self.invalidate();
                            return None;
                        }
                        // A click without dragging: put the text up and to the right.
                        shape.a = self.inside((b.0 + 40, b.1 - 80));
                    }
                    typed = Some(shape);
                } else if old_step.is_some() && (shape.a.0 - from.0).abs() + (shape.a.1 - from.1).abs() <= self.reach() {
                    // A click on an existing number picks it.
                    self.selected = old_step.into_iter().collect();
                    self.rebuild();
                } else if shape.is_stray() {
                    self.selected = over.into_iter().collect();
                    self.rebuild();
                } else {
                    if matches!(shape.kind, Kind::Box | Kind::Ellipse | Kind::Highlight | Kind::Blur | Kind::Spotlight | Kind::Magnify) {
                        let r = shape.frame();
                        (shape.a, shape.b) = ((r.x, r.y), (r.right(), r.bottom()));
                    }
                    let before = self.doc.clone();
                    // The next stroke may start on this one and must not move it.
                    let freehand = matches!(shape.kind, Kind::Pen | Kind::Eraser | Kind::Marker);
                    let id = self.doc.add(shape);
                    self.selected = if freehand { Vec::new() } else { vec![id] };
                    self.changed(before);
                    return None;
                }
            }
            Drag::Move { before, undo, .. } => self.changed(undo.unwrap_or(before)),
            Drag::Resize { before, .. } => self.changed(before),
            Drag::Frame { from, to } => {
                let r = Rect::from_points(from, to);
                if !shift {
                    self.selected.clear();
                }
                if r.w > 3 && r.h > 3 {
                    for s in &self.doc.shapes {
                        let b = s.bounds();
                        // Lines can have no width; give them one so the test works.
                        let b = Rect::new(b.x, b.y, b.w.max(1), b.h.max(1));
                        if !b.intersect(&r).is_empty() && !self.selected.contains(&s.id) {
                            self.selected.push(s.id);
                        }
                    }
                }
            }
            Drag::CropNew { before, .. } | Drag::CropEdge { before, .. } | Drag::CropMove { before, .. } => {
                if self.doc.crop == Some(self.full()) {
                    self.doc.crop = None;
                }
                self.history.record(before, &self.doc);
            }
            Drag::Pan { .. } | Drag::Area { .. } | Drag::Region { .. } => {}
        }
        self.invalidate();
        typed
    }

    /// Gives up the current drag and restores what it changed.
    fn cancel_drag(&mut self) -> bool {
        match self.drag.take() {
            None => return false,
            Some(
                Drag::Move { undo: Some(before), .. }
                | Drag::Move { before, .. }
                | Drag::Resize { before, .. }
                | Drag::CropNew { before, .. }
                | Drag::CropEdge { before, .. }
                | Drag::CropMove { before, .. },
            ) => {
                self.doc = before;
                self.lifted.clear();
                self.selected.retain(|id| self.doc.get(*id).is_some());
                self.rebuild();
            }
            Some(other) => {
                if let Drag::Area { .. } = other {
                    self.region = None;
                }
                self.lifted.clear();
                self.rebuild();
                self.invalidate();
            }
        }
        true
    }

    // ---- changes ----

    /// Records a finished change and shows it.
    fn changed(&mut self, before: Doc) {
        self.note = "";
        self.repeat = None;
        self.history.record(before, &self.doc);
        self.selected.retain(|id| self.doc.get(*id).is_some());
        self.region = None;
        self.rebuild();
    }

    /// Changes the picture itself.
    fn adjust(&mut self, op: &Op) {
        match adjust::apply(self.sheet(), &self.doc, op) {
            Ok(d) => {
                if d == self.doc {
                    self.note = tr("Không có gì để đổi ở đây", "Nothing to change here");
                    return self.invalidate();
                }
                let merged = d.shapes.len() < self.doc.shapes.len() && !matches!(op, Op::Strip(..));
                self.change(|now, _| *now = d);
                if merged {
                    self.note = tr("Chú thích liên quan đã gộp vào ảnh, Ctrl+Z để hoàn tác", "Annotations it touches are now part of the picture; Ctrl+Z undoes it");
                }
            }
            Err(_) => self.note = tr("Ảnh quá lớn, không làm được", "The picture would be too large"),
        }
        self.invalidate();
    }

    /// Makes the picked area a picture of its own and picks that. Returns the document before.
    fn carve(&mut self, copy: bool) -> Option<Doc> {
        let r = self.region.take()?.intersect(&self.area());
        let seen = adjust::seen(self.sheet(), &self.doc).ok()?;
        let picture = adjust::piece(&seen, &r).ok()?;
        let undo = self.doc.clone();
        if !copy {
            self.doc = adjust::apply(self.sheet(), &self.doc, &Op::Clear(r, adjust::backdrop(&seen, &r, true))).ok()?;
        }
        let mut s = Shape::new(Kind::Picture, (r.x, r.y), Style::NEW);
        (s.b, s.picture) = ((r.right(), r.bottom()), Some(picture));
        self.selected = vec![self.doc.add(s)];
        Some(undo)
    }

    /// Fills the picked area with the colour around it.
    fn clear_region(&mut self) {
        let Some(r) = self.region else { return };
        if let Ok(seen) = adjust::seen(self.sheet(), &self.doc) {
            self.adjust(&Op::Clear(r, adjust::backdrop(&seen, &r, true)));
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Doc, &mut Vec<u32>)) {
        let before = self.doc.clone();
        f(&mut self.doc, &mut self.selected);
        self.changed(before);
    }

    fn nudge(&mut self, dx: i32, dy: i32) {
        let this = Some((None, self.selected.clone()));
        let again = self.repeat == this;
        let before = self.doc.clone();
        for s in self.doc.shapes.iter_mut().filter(|s| self.selected.contains(&s.id)) {
            s.shift(dx, dy);
        }
        if again {
            self.rebuild();
        } else {
            self.changed(before);
            self.repeat = this;
        }
    }

    /// Gives the crop new proportions around its middle, with about the same area.
    fn set_ratio(&mut self, ratio: (i32, i32)) {
        self.ratio = ratio;
        if ratio.0 > 0 {
            let (c, all, k) = (self.crop(), self.full(), f64::from(ratio.0) / f64::from(ratio.1));
            let w = (f64::from(c.w) * f64::from(c.h) * k).sqrt().min(f64::from(all.w)).min(f64::from(all.h) * k);
            let (w, h) = ((w.round() as i32).max(1), ((w / k).round() as i32).max(1));
            let r = Rect::new(c.x + (c.w - w) / 2, c.y + (c.h - h) / 2, w, h).moved_inside(&all).intersect(&all);
            self.change(|d, _| d.crop = Some(r).filter(|r| !r.is_empty() && *r != all));
        }
        self.invalidate();
    }

    /// Ends a corner by corner shape. The corner under the mouse counts only if it was clicked.
    fn finish_corners(&mut self, keep: bool) -> bool {
        let Some(mut s) = self.corners.take() else { return false };
        s.points.pop();
        s.points.dedup();
        if keep && s.points.len() > 1 && !s.is_stray() {
            self.change(|d, selected| *selected = vec![d.add(s)]);
        }
        self.invalidate();
        true
    }

    /// Copying with annotations selected and pasting right after means those, not the whole picture.
    fn paste_shapes(&mut self) -> bool {
        // SAFETY: no arguments.
        let now = unsafe { GetClipboardSequenceNumber() };
        let Some((_, shapes)) = self.cloned.clone().filter(|(n, v)| *n == now && !v.is_empty()) else { return false };
        let by = (self.reach() * 3).max(10);
        // From a larger picture in another tab they may lie outside this one.
        let all = shapes.iter().map(Shape::bounds).reduce(|a, b| a.union(&b)).unwrap_or_default().offset(by, by);
        let area = self.area();
        let to = if all.intersect(&area).is_empty() { all.moved_inside(&area) } else { all };
        let home = (to.x - all.x, to.y - all.y);
        self.change(|d, selected| {
            *selected = shapes
                .into_iter()
                .map(|mut s| {
                    s.shift(by + home.0, by + home.1);
                    d.add(s)
                })
                .collect();
        });
        true
    }

    /// Adds a picture in the middle of what is visible, small enough to see all of it, or with a given side.
    fn insert(&mut self, p: Pixels, side: Option<i32>) {
        let (s, a) = (self.stage(), self.area());
        let c = self.inside(self.to_picture((s.x + s.w / 2, s.y + s.h / 2)));
        let (w, h) = side.map_or((p.0 .1, p.0 .2), |n| (n, n));
        let k = (a.w as f64 / w as f64).min(a.h as f64 / h as f64).min(1.0);
        let (w, h) = (((w as f64 * k) as i32).max(1), ((h as f64 * k) as i32).max(1));
        let r = Rect::new(c.0 - w / 2, c.1 - h / 2, w, h).moved_inside(&a);
        let mut shape = Shape::new(Kind::Picture, (r.x, r.y), Style::NEW);
        shape.b = (r.right(), r.bottom());
        shape.picture = Some(p);
        self.tool = Tool::Select;
        self.change(|d, selected| *selected = vec![d.add(shape)]);
    }

    fn travel(&mut self, back: bool) {
        self.repeat = None;
        self.drag = None;
        self.region = None;
        self.lifted.clear();
        let moved = if back { self.history.undo(&mut self.doc) } else { self.history.redo(&mut self.doc) };
        // Esc in the crop tool must not bring back a crop of a picture that is gone.
        self.crop_before = self.doc.crop;
        if moved {
            self.note = "";
            self.selected.retain(|id| self.doc.get(*id).is_some());
            self.rebuild();
        }
    }

    /// Restyles what is being typed or selected, and remembers the style for new shapes.
    ///
    /// Without a property the whole style changes. `turning` joins repeated changes into one undo step.
    fn restyle(&mut self, p: Option<Prop>, turning: bool, f: impl Fn(&mut Style)) {
        let main = self.kind();
        // Only kinds that have the property; a level means something else for each kind.
        let fits = |k: Kind| match p {
            Some(Prop::Amount) | None => Some(k) == main,
            Some(p) => props(k).contains(&p),
        };
        let again = |s: &mut Shape| {
            f(&mut s.style);
            if s.has_text() {
                s.extent = measure(&s.text, &s.style);
            }
        };
        if let Some(t) = &mut self.typing {
            again(&mut t.shape);
            // After the change: a text that gets a plate now belongs to the other tool.
            let tool = Tool::of(t.shape.kind, &t.shape.style);
            f(&mut self.styles[tool.index()]);
            return self.invalidate();
        }
        if let Some(s) = &mut self.corners {
            f(&mut s.style);
        }
        if self.selected.is_empty() {
            let mut s = self.styles[self.tool.index()];
            f(&mut s);
            // Text with a plate and closed corners have tools of their own, and those keep what they are named after.
            self.tool = self.tool.kind().map_or(self.tool, |k| Tool::of(k, &s));
            self.styles[self.tool.index()] = s;
            return self.invalidate();
        }
        let before = self.doc.clone();
        // Spotlights make one curtain, so they share one darkness.
        let shared = p == Some(Prop::Amount) && main == Some(Kind::Spotlight);
        for s in self.doc.shapes.iter_mut().filter(|s| fits(s.kind) && (self.selected.contains(&s.id) || shared)) {
            again(s);
            let tool = Tool::of(s.kind, &s.style);
            f(&mut self.styles[tool.index()]);
        }
        let this = Some((p, self.selected.clone()));
        if turning && self.repeat == this {
            return self.rebuild();
        }
        self.changed(before);
        self.repeat = this.filter(|_| turning);
    }

    fn unsaved(&self) -> bool {
        unsaved(&self.doc, &self.exported)
    }

    /// Picture to copy or save.
    fn export(&self) -> Result<Image> {
        render(self.sheet(), &self.doc, &self.crop())
    }

    /// If the clipboard still holds an older state of this picture, replaces it: what was hidden or cropped
    /// since must not stay there. Returns whether that worked, or none if there was no need.
    fn freshen(&mut self) -> Option<bool> {
        // SAFETY: no arguments.
        let number = || unsafe { GetClipboardSequenceNumber() };
        self.copied.as_ref().filter(|(n, d)| *n == number() && *d != self.doc)?;
        let done = self.export().and_then(|i| clip::copy(self.hwnd, &i)).is_ok();
        if done {
            self.copied = Some((number(), self.doc.clone()));
        }
        Some(done)
    }

    fn cursor(&self, at: Point) -> PCWSTR {
        if !self.stage().contains(at.0, at.1) {
            return IDC_ARROW;
        }
        if self.dropper.is_some() {
            return IDC_CROSS;
        }
        let (p, reach) = (self.to_picture(at), self.reach());
        let shape = |h: Handle| match h {
            Handle::Edge(0, _) => IDC_SIZENS,
            Handle::Edge(_, 0) => IDC_SIZEWE,
            Handle::Edge(x, y) if x == y => IDC_SIZENWSE,
            Handle::Edge(..) => IDC_SIZENESW,
            Handle::A | Handle::B | Handle::Mid | Handle::Corner(_) => IDC_SIZEALL,
        };
        let near = |h: &(Handle, Point)| (h.1 .0 - p.0).abs() <= reach && (h.1 .1 - p.1).abs() <= reach;
        if self.tool == Tool::Crop {
            let c = self.crop();
            return match edges(&c).into_iter().rev().find(near) {
                Some((h, _)) => shape(h),
                None if self.doc.crop.is_some() && c.contains(p.0, p.1) => IDC_SIZEALL,
                None => IDC_CROSS,
            };
        }
        if let [id] = self.selected[..] {
            if let Some((h, _)) = self.doc.get(id).and_then(|s| s.handles().into_iter().rev().find(near)) {
                return shape(h);
            }
        }
        let over = self.doc.hit(p, reach);
        if self.tool == Tool::Area && self.region.is_some_and(|r| r.contains(p.0, p.1)) {
            return IDC_SIZEALL;
        }
        if over.is_some_and(|id| self.tool == Tool::Select || self.selected.contains(&id)) {
            return IDC_SIZEALL;
        }
        match self.tool {
            Tool::Select => IDC_ARROW,
            Tool::Draw(Kind::Text) | Tool::Plate => IDC_IBEAM,
            _ => IDC_CROSS,
        }
    }
}

// ---- text entry: a real edit control, so every input method works ----

fn start_typing(shape: Shape, id: Option<u32>) {
    let Some(hwnd) = with(|e| {
        e.selected.clear();
        e.lift(id.into_iter().collect());
        e.hwnd
    }) else {
        return;
    };
    let words = HSTRING::from(shape.text.as_str());
    // SAFETY: a child of our window; its font is kept in `Typing`.
    unsafe {
        let side = [0, ES_CENTER, ES_RIGHT][shape.style.align.min(2) as usize];
        let style = WS_CHILD | WINDOW_STYLE((side | ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
        let Ok(edit) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &words, style, 0, 0, 10, 10, hwnd, None, instance(), None) else { return };
        // Pasted text may end its lines with LF alone; show them as they will be drawn.
        SendMessageW(edit, EM_SETEXTENDEDSTYLE, WPARAM(ANY_LINE_END), LPARAM(ANY_LINE_END as isize));
        with(|e| e.typing = Some(Typing { edit, id, shape, _font: text_font(1, &Style::NEW) }));
        fit_typing();
        let _ = ShowWindow(edit, SW_SHOW);
        let _ = SetFocus(edit);
        SendMessageW(edit, EM_SETSEL_ALL.0, WPARAM(0), LPARAM(EM_SETSEL_ALL.1));
    }
}

/// A control cannot change its alignment, so a new one takes over.
fn restart_typing() {
    let Some(t) = with(|e| e.typing.take()).flatten() else { return };
    // SAFETY: our own control; it is no longer in the state.
    let _ = unsafe { DestroyWindow(t.edit) };
    start_typing(t.shape, t.id);
}

/// EM_SETSEL with "to the end": the whole old text is selected, ready to be replaced.
const EM_SETSEL_ALL: (u32, isize) = (0xB1, -1);
const EM_SETEXTENDEDSTYLE: u32 = 0x150A;
/// ES_EX_ALLOWEOL_ALL
const ANY_LINE_END: usize = 3;

fn edit_text(edit: HWND) -> String {
    // SAFETY: our own control; the buffer length is passed by the slice.
    let (buf, n) = unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(edit).max(0) as usize + 1];
        let n = GetWindowTextW(edit, &mut buf).max(0) as usize;
        (buf, n)
    };
    String::from_utf16_lossy(&buf[..n])
}

/// Matches the control to its text, style, and the current zoom.
fn fit_typing() {
    let Some(edit) = with(|e| e.typing.as_ref().map(|t| t.edit)).flatten() else { return };
    let words = edit_text(edit);
    let Some((r, f)) = with(|e| {
        let (v, area) = (e.map(), e.area());
        let right = v.limit.right();
        let t = e.typing.as_mut()?;
        t.shape.text = words;
        let st = t.shape.style;
        let size = st.text_px;
        // An empty text still shows a plate one letter wide.
        t.shape.extent = measure(if t.shape.text.is_empty() { " " } else { &t.shape.text }, &st);
        let extent = t.shape.extent;
        // Slides back into the picture instead of running out of it.
        let plate = t.shape.plate();
        let inside = plate.moved_inside(&area);
        t.shape.a = (t.shape.a.0 + inside.x - plate.x, t.shape.a.1 + inside.y - plate.y);
        let (p, high) = (v.at(t.shape.a), v.len(size));
        // The control knows only normal line distance.
        let tall = measure(&t.shape.text, &Style { spacing: 100, ..st }).1.max(extent.1);
        // Room for the next letters, so the control never scrolls sideways.
        let wide = (v.len(extent.0) + high * 8).min((right - p.0).max(v.len(extent.0) + high));
        e.invalidate();
        let spare = wide - v.len(extent.0);
        let left = p.0 - [0, spare / 2, spare][st.align.min(2) as usize];
        Some((Rect::new(left, p.1, wide, v.len(tall) + 2), text_font(high, &st)))
    })
    .flatten() else {
        return;
    };
    // SAFETY: our own control; the old font is dropped only after the new one is set.
    unsafe {
        SendMessageW(edit, WM_SETFONT, WPARAM(f.0 .0 as usize), LPARAM(1));
        // EM_SETMARGINS: none, so text lands exactly where it was typed.
        SendMessageW(edit, 0xD3, WPARAM(3), LPARAM(0));
        let _ = SetWindowPos(edit, None, r.x, r.y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(edit, None, true);
    }
    with(|e| e.typing.as_mut().map(|t| std::mem::replace(&mut t._font, f)));
}

/// Returns whether that changed the document, or none if nothing was being typed.
fn stop_typing(keep: bool) -> Option<bool> {
    let (typing, main) = with(|e| e.typing.take().map(|t| (t, e.hwnd))).flatten()?;
    let words = edit_text(typing.edit);
    // SAFETY: our own windows.
    unsafe {
        let _ = DestroyWindow(typing.edit);
        let _ = SetFocus(main);
    }
    with(|e| {
        e.lifted.clear();
        if !keep {
            e.rebuild();
            return false;
        }
        let old = e.doc.clone();
        let mut s = typing.shape.clone();
        s.extent = measure(&words, &s.style);
        s.text = words;
        e.change(|d, selected| match typing.id.and_then(|id| d.index(id)) {
            // Emptied text means the annotation goes away.
            Some(i) if s.is_stray() => drop(d.shapes.remove(i)),
            Some(i) => {
                *selected = vec![s.id];
                d.shapes[i] = s;
            }
            None if s.is_stray() => {}
            None => *selected = vec![d.add(s)],
        });
        e.doc != old
    })
}

// ---- commands ----

fn act(c: Cmd) {
    // Style changes apply to the text being typed; everything else finishes it first.
    with(|e| e.dropper = None);
    if !matches!(c, Cmd::Preset(_) | Cmd::MoreProps | Cmd::Prop(_)) {
        let typed = stop_typing(true);
        let cornered = with(|e| e.finish_corners(c != Cmd::Undo)) == Some(true);
        if c == Cmd::Undo && cornered {
            return;
        }
        if c == Cmd::Undo && typed == Some(false) {
            // Closing the untouched text box was the undo.
            return;
        }
    }
    if matches!(c, Cmd::Insert | Cmd::Cursor | Cmd::Emoji | Cmd::Paste | Cmd::Adjust | Cmd::Picture(_) | Cmd::Done) && with(|e| e.tool == Tool::Crop) == Some(true) {
        // Leaves the crop first, so the picture lands in what will be visible, and Esc brings back no crop of an older picture.
        act(Cmd::Tool(Tool::Select));
    }
    match c {
        Cmd::Tool(t) => {
            with(|e| {
                e.cancel_drag();
                e.note = "";
                e.selected.clear();
                let crop = (e.tool == Tool::Crop) != (t == Tool::Crop);
                e.tool = t;
                e.region = None;
                if crop {
                    e.crop_before = e.doc.crop;
                    // The visible area changes, so an old zoom makes no sense.
                    e.zoom = None;
                    e.scroll = (0, 0);
                    e.rebuild();
                }
                e.invalidate();
            });
        }
        Cmd::Preset(i) => {
            if let Some(s) = with(|e| e.kind().map(|k| presets(k, &e.style())[i])).flatten() {
                restyle(None, |now| *now = s);
            }
        }
        Cmd::MoreTop | Cmd::MoreProps => {
            let Some((hwnd, at)) = drop_place(c) else { return };
            let Some((list, style)) = with(|e| {
                let (top, props) = e.look().hidden();
                (if c == Cmd::MoreTop { top } else { props }, e.style())
            }) else {
                return;
            };
            let rows: Vec<(String, bool)> = list
                .iter()
                .map(|c| match c {
                    Cmd::Prop(p) => (p.label().into(), p.is_switch() && p.get(&style) > 0),
                    Cmd::Ratio(a, b) => (ratio_name((*a, *b)), false),
                    c => (menu_label(*c), false),
                })
                .collect();
            let rows: Vec<(&str, bool)> = rows.iter().map(|(l, on)| (l.as_str(), *on)).collect();
            if let Some(i) = look::menu(hwnd, &rows, at) {
                act(list[i]);
            }
        }
        Cmd::Ratio(a, b) => drop(with(|e| e.set_ratio((a, b)))),
        Cmd::RatioMenu => {
            let Some((hwnd, at)) = drop_place(c) else { return };
            let now = with(|e| e.ratio).unwrap_or_default();
            let rows = RATIOS.map(|r| (ratio_name(r), r == now));
            let rows: Vec<(&str, bool)> = rows.iter().map(|(l, on)| (l.as_str(), *on)).collect();
            if let Some(i) = look::menu(hwnd, &rows, at) {
                with(|e| e.set_ratio(RATIOS[i]));
            }
        }
        Cmd::CropSize => crop_numbers(),
        Cmd::CropKeep => act(Cmd::Tool(Tool::Select)),
        Cmd::CropDrop => {
            with(|e| {
                let old = e.crop_before;
                e.change(|d, _| d.crop = old);
            });
            act(Cmd::Tool(Tool::Select));
        }
        Cmd::Tab(i) => drop(go(i)),
        Cmd::CloseTab(i) => close_tab(i),
        Cmd::CloseThis => close_tab(with(|e| e.active).unwrap_or(0)),
        Cmd::CloseOthers => {
            let Some((hwnd, keep, ids, mut list)) = with(|e| (e.hwnd, e.active, e.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), e.at_risk())) else { return };
            list.retain(|i| *i != keep);
            let settled = settle(hwnd, &list);
            go(keep);
            if settled && with(|e| e.active == keep) == Some(true) {
                with(|e| {
                    for id in ids.iter().filter(|id| **id != ids[keep]) {
                        if let Some(i) = e.tabs.iter().position(|t| t.id == *id) {
                            e.drop_tab(i);
                        }
                    }
                });
            }
        }
        Cmd::NextTab | Cmd::LastTab => {
            let to = with(|e| (e.active + if c == Cmd::NextTab { 1 } else { e.tabs.len() - 1 }) % e.tabs.len());
            go(to.unwrap_or(0));
        }
        Cmd::Menu(i) => {
            let Some((hwnd, at)) = drop_place(c) else { return };
            let list = menu_rows(i);
            let labels: Vec<(String, bool)> = with(|e| {
                list.iter()
                    .map(|c| {
                        let Some(c) = *c else { return ("-".into(), false) };
                        let off = if e.can(c) { "".into() } else { look::OFF.to_string() };
                        (off + &menu_label(c), c == Cmd::Theme(e.settings.dark))
                    })
                    .collect()
            })
            .unwrap_or_default();
            let rows: Vec<(&str, bool)> = labels.iter().map(|(l, on)| (l.as_str(), *on)).collect();
            if let Some(c) = look::menu(hwnd, &rows, at).and_then(|i| list[i]) {
                // The button in the corner switches; the menu says what it does.
                if c == Cmd::ZoomFit { zoom(None) } else { act(c) }
            }
        }
        Cmd::ZoomFull => zoom(Some(1.0)),
        Cmd::Theme(dark) => {
            let Some(hwnd) = with(|e| {
                e.settings.dark = dark;
                e.hwnd
            }) else {
                return;
            };
            look::set_theme(dark);
            look::frame(hwnd);
            with(Editor::redraw_view);
            // Only this one value: the rest may have been changed elsewhere in the meantime.
            let mut s = app::load_settings();
            s.dark = dark;
            if app::write_settings(&app::settings_file(), &s).is_err() {
                with(|e| e.note = tr("Không ghi được cài đặt", "Could not write the settings"));
            }
            // The capture panel follows.
            app::settings_changed();
        }
        Cmd::Settings => {
            if crate::saver::start(&["--settings"], false).is_err() {
                with(|e| e.note = tr("Không mở được cài đặt", "Could not open the settings"));
            }
        }
        Cmd::Keys => about::show(with(|e| e.hwnd).unwrap_or_default(), &about::Page::Keys(keys_text())),
        Cmd::License => about::show(with(|e| e.hwnd).unwrap_or_default(), &about::Page::License),
        Cmd::About => about::show(with(|e| e.hwnd).unwrap_or_default(), &about::Page::About),
        Cmd::Quit => close(),
        Cmd::NewTab => empty_tab(),
        Cmd::TabList => {
            let Some((hwnd, at)) = drop_place(c) else { return };
            let Some(s) = with(|e| e.strip()) else { return };
            let rows: Vec<(&str, bool)> = s.tabs.iter().enumerate().map(|(i, t)| (t.name.as_str(), i == s.active)).collect();
            if let Some(i) = look::menu(hwnd, &rows, at) {
                go(i);
            }
        }
        Cmd::OpenFile => {
            if let Some(name) = with(|e| e.hwnd).and_then(form::ask_file) {
                open_files(&[name]);
            }
        }
        Cmd::FromClipboard => {
            let picture = clip::picture(with(|e| e.hwnd).unwrap_or_default());
            open_pictures(std::iter::once((None, picture)), tr("Clipboard không có ảnh", "There is no picture on the clipboard"));
        }
        Cmd::ZoomIn => zoom_by(1.25),
        Cmd::ZoomOut => zoom_by(0.8),
        Cmd::ZoomFit => {
            let fit = with(|e| e.zoom.is_none() && e.scale() != 1.0);
            zoom(if fit == Some(true) { Some(1.0) } else { None });
        }
        Cmd::Print => {
            let Some((hwnd, Ok(i))) = with(|e| (e.hwnd, e.export())) else { return };
            let done = print::ask(hwnd, &i);
            with(|e| {
                e.note = match done {
                    Ok(true) => tr("Đã gửi tới máy in", "Sent to the printer"),
                    Ok(false) => "",
                    Err(_) => tr("Không in được", "Could not print"),
                };
                e.invalidate();
            });
        }
        Cmd::Prop(p) => choose(p),
        Cmd::Insert => {
            if let Some(name) = with(|e| e.hwnd).and_then(form::ask_file) {
                insert(shapes::load_picture(&name), None);
            }
        }
        Cmd::Cursor => insert(shapes::pointer(), None),
        Cmd::Emoji => emoji(),
        Cmd::Adjust => {
            let list: Vec<Option<Work>> = WORKS.iter().flat_map(|g| std::iter::once(None).chain(g.iter().copied().map(Some))).skip(1).collect();
            let rows: Vec<(&str, bool)> = list.iter().map(|w| (w.map_or("-", |w| Cmd::Picture(w).label()), false)).collect();
            let Some((hwnd, at)) = drop_place(Cmd::Adjust) else { return };
            if let Some(w) = look::menu(hwnd, &rows, at).and_then(|i| list[i]) {
                act(Cmd::Picture(w));
            }
        }
        Cmd::Picture(w) => work(w),
        Cmd::Cut if with(|e| e.region.is_some()) == Some(true) => {
            if copy_area() {
                with(Editor::clear_region);
            }
        }
        Cmd::Cut => {
            if with(|e| !e.selected.is_empty()) == Some(true) && copy() {
                act(Cmd::Delete);
            }
        }
        Cmd::CropToArea => drop(with(|e| {
            let r = e.region;
            e.change(|d, _| d.crop = r.or(d.crop));
        })),
        Cmd::FillArea => {
            let Some(r) = with(|e| e.region).flatten() else { return };
            if let Some(c) = ask_color(0xFFFFFF) {
                with(|e| e.adjust(&Op::Clear(r, c)));
            }
        }
        Cmd::Strip(rows) => drop(with(|e| {
            if let Some(r) = e.region {
                e.adjust(&if rows { Op::Strip(true, r.y, r.h) } else { Op::Strip(false, r.x, r.w) });
            }
        })),
        Cmd::Paste if with(Editor::paste_shapes) == Some(true) => {}
        // The picture becomes the tab, in its own size.
        Cmd::Paste if with(|e| e.empty().is_some()) == Some(true) => act(Cmd::FromClipboard),
        Cmd::Paste => {
            let owner = with(|e| e.hwnd).unwrap_or_default();
            insert(clip::picture(owner), None);
        }
        Cmd::Align(a) => drop(with(|e| e.change(|d, s| d.align(s, a)))),
        Cmd::Swap => drop(with(|e| {
            e.change(|d, sel| {
                for s in d.shapes.iter_mut().filter(|s| sel.contains(&s.id)) {
                    if s.kind == Kind::Poly {
                        s.points.reverse();
                    } else if s.is_line() || s.kind == Kind::Bracket {
                        std::mem::swap(&mut s.a, &mut s.b);
                    }
                }
            });
        })),
        Cmd::Straighten => drop(with(|e| e.change(|d, sel| d.shapes.iter_mut().filter(|s| sel.contains(&s.id) && s.is_line()).for_each(|s| s.points.clear())))),
        Cmd::Undo => drop(with(|e| e.travel(true))),
        Cmd::Redo => drop(with(|e| e.travel(false))),
        Cmd::Delete if with(|e| e.region.is_some()) == Some(true) => drop(with(Editor::clear_region)),
        Cmd::Delete => drop(with(|e| e.change(|d, s| d.delete(s)))),
        Cmd::Duplicate if with(|e| e.region.is_some()) == Some(true) => drop(with(|e| {
            let by = (e.reach() * 3).max(10);
            if let Some(undo) = e.carve(true) {
                e.doc.shapes.iter_mut().filter(|s| e.selected.contains(&s.id)).for_each(|s| s.shift(by, by));
                e.changed(undo);
            }
        })),
        Cmd::Duplicate => drop(with(|e| {
            let by = (e.reach() * 3).max(10);
            e.change(|d, s| *s = d.duplicate(s, by));
        })),
        Cmd::Front => drop(with(|e| e.change(|d, s| d.restack(s, true)))),
        Cmd::Back => drop(with(|e| e.change(|d, s| d.restack(s, false)))),
        Cmd::SelectAll => {
            with(|e| {
                e.region = None;
                e.selected = e.doc.shapes.iter().map(|s| s.id).collect();
                e.invalidate();
            });
        }
        Cmd::EditText => {
            let s = with(|e| e.selected.first().and_then(|id| e.doc.get(*id)).filter(|s| s.has_text()).cloned()).flatten();
            if let Some(s) = s {
                let id = s.id;
                start_typing(s, Some(id));
            }
        }
        Cmd::Copy if with(|e| e.region.is_some()) == Some(true) => drop(copy_area()),
        Cmd::Copy => drop(copy()),
        Cmd::Done => {
            if copy() {
                match with(|e| (e.tabs.len(), e.active)) {
                    Some((n, i)) if n > 1 => drop(with(|e| e.drop_tab(i))),
                    _ => quit(),
                }
            }
        }
        Cmd::Save => drop(save(Mode::Auto)),
        Cmd::SaveAs => drop(save(Mode::Ask)),
    }
}

fn restyle(p: Option<Prop>, f: impl Fn(&mut Style)) {
    with(|e| e.restyle(p, false, f));
    if p == Some(Prop::Align) {
        restart_typing();
    }
    fit_typing();
}

fn ask_color(now: u32) -> Option<u32> {
    form::ask_color(with(|e| e.hwnd)?, now)
}

/// Screen position just below a button, or below the one whose list it is in.
fn drop_place(c: Cmd) -> Option<(HWND, Point)> {
    let (hwnd, r) = with(|e| {
        let mut all = e.look().buttons();
        all.extend(e.strip().buttons());
        let find = |c: Cmd| all.iter().find(|b| b.0 == c).map(|b| b.1);
        let more = if matches!(c, Cmd::Prop(_) | Cmd::RatioMenu) { Cmd::MoreProps } else { Cmd::MoreTop };
        find(c).or_else(|| find(more)).map(|r| (e.hwnd, r))
    })
    .flatten()?;
    let mut at = POINT { x: r.x, y: r.bottom() + 4 };
    // SAFETY: our own window.
    let _ = unsafe { ClientToScreen(hwnd, &mut at) };
    Some((hwnd, (at.x, at.y)))
}

/// "Name (Key)" as a menu shows it.
/// Entries of one menu; none is a line.
fn menu_rows(menu: usize) -> Vec<Option<Cmd>> {
    use Cmd::*;
    let groups: Vec<Vec<Cmd>> = match menu {
        0 => vec![vec![NewTab, OpenFile, FromClipboard], vec![Save, SaveAs, Print], vec![CloseThis, CloseOthers], vec![Settings, Quit]],
        1 => vec![vec![Undo, Redo], vec![Cut, Copy, Paste, Duplicate, Delete, SelectAll], vec![Front, Back], vec![Insert, Cursor, Emoji]],
        2 => std::iter::once(vec![Tool(bars::Tool::Crop)]).chain(WORKS.iter().map(|g| g.iter().copied().map(Picture).collect())).collect(),
        3 => vec![vec![ZoomIn, ZoomOut, ZoomFit, ZoomFull], vec![NextTab, LastTab], vec![Theme(None), Theme(Some(false)), Theme(Some(true))]],
        _ => vec![vec![Keys], vec![License, About]],
    };
    groups.into_iter().flat_map(|g| std::iter::once(None).chain(g.into_iter().map(Some))).skip(1).collect()
}

/// Every shortcut, one per line, with a tab before the key.
fn keys_text() -> String {
    let mut out = format!("{}\n", tr("CÔNG CỤ", "TOOLS"));
    for t in TOOLS {
        out += &format!("{}\t{}\n", t.0.name(), char::from(t.1 .0 as u8));
    }
    out += &format!("{}\tI\n", tr("Emoji", "Emoji"));
    for (i, name) in MENUS.iter().enumerate() {
        let keys: Vec<String> = menu_rows(i).into_iter().flatten().filter(|c| !matches!(c, Cmd::Tool(_))).map(menu_label).filter(|l| l.contains('\t')).collect();
        if !keys.is_empty() {
            out += &format!("\n{}\n{}\n", tr(name.0, name.1).to_uppercase(), keys.join("\n"));
        }
    }
    let other = [
        (tr("Cỡ chữ, độ dày: giảm, tăng", "Size: smaller, larger"), "[  ]"),
        (tr("Dời 1 px, 10 px", "Move by 1 px, 10 px"), tr("Mũi tên, Shift+Mũi tên", "Arrows, Shift+Arrows")),
        (tr("Sửa chữ", "Edit text"), "F2"),
        (tr("Phóng to, thu nhỏ", "Zoom"), tr("Ctrl+lăn chuột", "Ctrl+wheel")),
        (tr("Chép rồi đóng tab", "Copy and close the tab"), "Enter"),
        (tr("Bỏ chọn, hủy, đóng tab", "Give up, close the tab"), "Esc"),
        (tr("Mở menu", "Open the menu"), "F10"),
    ];
    out += &format!("\n{}\n", tr("KHÁC", "OTHER"));
    out + &other.map(|(a, b)| format!("{a}\t{b}")).join("\n")
}

fn menu_label(c: Cmd) -> String {
    match c {
        Cmd::Insert => return tr("Chèn ảnh từ tệp...", "Insert a picture file...").into(),
        Cmd::ZoomFit => return tr("Vừa cửa sổ\tCtrl+0", "Fit to window\tCtrl+0").into(),
        Cmd::Tool(t) => return format!("{}\t{}", t.name(), char::from(TOOLS[t.index()].1 .0 as u8)),
        _ => {}
    }
    if c == Cmd::NewTab {
        return tr("Tab mới\tCtrl+T", "New tab\tCtrl+T").into();
    }
    let l = c.label();
    l.strip_suffix(')').and_then(|l| l.rsplit_once(" (")).map_or(l.into(), |(name, key)| format!("{name}\t{key}"))
}

/// Place and size of the crop as numbers.
fn crop_numbers() {
    let Some((hwnd, full, c, before)) = with(|e| (e.hwnd, e.full(), e.crop(), e.doc.clone())) else { return };
    let field = |label, low, high| form::Field { label, kind: form::Kind::Number(low, high) };
    let fields = vec![
        field(tr("Trái (px)", "Left (px)"), 0, full.w - 1),
        field(tr("Trên (px)", "Top (px)"), 0, full.h - 1),
        field(tr("Rộng (px)", "Width (px)"), 1, full.w),
        field(tr("Cao (px)", "Height (px)"), 1, full.h),
    ];
    let of = |v: &[form::Value]| Some(Rect::new(v[0].n, v[1].n, v[2].n, v[3].n).intersect(&full)).filter(|r| !r.is_empty() && *r != full);
    let done = form::ask(hwnd, tr("Khung cắt", "Crop"), fields, vec![c.x.into(), c.y.into(), c.w.into(), c.h.into()], |v, _| {
        with(|e| {
            e.doc.crop = of(v);
            e.invalidate();
        });
    });
    with(|e| {
        e.doc = before;
        if let Some(v) = done {
            e.ratio = (0, 0);
            e.change(|d, _| d.crop = of(&v));
        }
        e.invalidate();
    });
}

fn emoji() {
    let Some((hwnd, at)) = drop_place(Cmd::Emoji) else { return };
    let dpi = with(|e| e.dpi).unwrap_or(96);
    let (side, pad) = (px(dpi, 38), px(dpi, 8));
    let cells: Vec<Rect> = (0..gallery::EMOJI.len() as i32).map(|i| Rect::new(pad + i % 12 * side, pad + i / 12 * side, side, side)).collect();
    let size = (12 * side + 2 * pad, 5 * side + 2 * pad);
    let chosen = gallery::choose(hwnd, at, tr("Chèn sticker & reaction", "Insert a sticker"), size, &cells, |sheet, cells| {
        let all: Vec<(Rect, &str)> = cells.iter().copied().zip(gallery::EMOJI).collect();
        let _ = gallery::emoji(sheet, &all, side as f32 * 0.6);
    });
    if let Some(i) = chosen {
        // Twice the size and more, so it can be enlarged without getting coarse.
        let shown = with(|e| (e.area().w.min(e.area().h) / 6).clamp(32, 128)).unwrap_or(64);
        insert(gallery::emoji_picture(gallery::EMOJI[i], shown * 3), Some(shown));
    }
}

// ---- changes to the picture itself ----

/// Shows a dialog and what it would do. `make` turns its values into a change, or none for no change.
fn dialog(title: &str, fields: Vec<(&'static str, form::Kind, form::Value)>, make: impl Fn(&[form::Value]) -> Option<Op>) {
    let Some((hwnd, before)) = with(|e| (e.hwnd, e.doc.clone())) else { return };
    let mut list = Vec::new();
    let mut values = Vec::new();
    for (label, kind, value) in fields {
        list.push(form::Field { label, kind });
        values.push(value);
    }
    let show = |op: Option<Op>| {
        with(|e| {
            e.doc = before.clone();
            let c = e.crop();
            if op.is_some() && c.w as i64 * c.h as i64 > 25_000_000 {
                // A preview of a very long capture would make the dialog slow.
                e.note = tr("Ảnh rất lớn: bấm OK để xem kết quả", "Very large picture: press OK to see the result");
            } else if let Some(op) = op {
                match adjust::apply(e.sheet(), &before, &op) {
                    Ok(d) => e.doc = d,
                    Err(_) => e.note = tr("Ảnh quá lớn, không làm được", "The picture would be too large"),
                }
            }
            // Outlines of what is selected may not fit the preview.
            e.selected.clear();
            e.rebuild();
        });
    };
    let done = form::ask(hwnd, title, list, values, |v, _| show(make(v)));
    show(None);
    if let Some(op) = done.and_then(|v| make(&v)) {
        with(|e| e.adjust(&op));
    }
}

fn work(w: Work) {
    use form::Kind::*;
    let title = Cmd::Picture(w).label().split('.').next().unwrap_or_default();
    let back = tr("Màu nền", "Background");
    match w {
        Work::Right => drop(with(|e| e.adjust(&Op::Turn(1)))),
        Work::Left => drop(with(|e| e.adjust(&Op::Turn(3)))),
        Work::Around => drop(with(|e| e.adjust(&Op::Turn(2)))),
        Work::FlipX => drop(with(|e| e.adjust(&Op::Flip(true)))),
        Work::FlipY => drop(with(|e| e.adjust(&Op::Flip(false)))),
        Work::Resize => resize(title),
        Work::Strip => {
            act(Cmd::Tool(Tool::Area));
            with(|e| e.note = tr("Khoanh dải cần bỏ, rồi bấm chuột phải và chọn Bỏ dải", "Pick the strip to take out, then right-click and choose to take it out"));
        }
        Work::Angle => dialog(
            title,
            vec![
                (tr("Góc (độ)", "Angle (degrees)"), Slider(-180, 180), 0.into()),
                (tr("Chỉnh mịn (0,1 độ)", "Fine (0.1 degrees)"), Slider(-20, 20), 0.into()),
                (back, Color, 0xFFFFFF.into()),
            ],
            |v| {
                let tenths = v[0].n * 10 + v[1].n;
                (tenths != 0).then(|| Op::Angle(tenths as f64 / 10.0, v[2].n as u32))
            },
        ),
        Work::Border | Work::Shadow | Work::Torn | Work::Fade => dialog(
            title,
            vec![
                (tr("Viền dày", "Border"), Slider(0, 40), if w == Work::Border { 3 } else { 0 }.into()),
                (tr("Màu viền", "Border colour"), Color, 0x5B21B6.into()),
                (tr("Mép xé", "Torn edge"), Slider(0, 60), if w == Work::Torn { 14 } else { 0 }.into()),
                (tr("Mép mờ", "Faded edge"), Slider(0, 100), if w == Work::Fade { 30 } else { 0 }.into()),
                (
                    tr("Cạnh xé hoặc mờ", "Torn or faded at"),
                    Choice([tr("Cả bốn cạnh", "All four sides"), tr("Dưới", "Bottom"), tr("Trên", "Top"), tr("Trên và dưới", "Top and bottom"), tr("Trái và phải", "Left and right")].map(String::from).into()),
                    0.into(),
                ),
                (tr("Bóng", "Shadow"), Slider(0, 60), if w == Work::Shadow { 12 } else { 0 }.into()),
                (tr("Độ đậm của bóng", "Shadow strength"), Slider(0, 100), 45.into()),
                (back, Color, 0xFFFFFF.into()),
            ],
            |v| {
                let sides = [[true; 4], [false, false, false, true], [false, true, false, false], [false, true, false, true], [true, false, true, false]];
                let e = Edge {
                    border: v[0].n,
                    border_rgb: v[1].n as u32,
                    torn: v[2].n,
                    fade: v[3].n,
                    sides: sides[(v[4].n.max(0) as usize).min(4)],
                    shadow: v[5].n,
                    dark: v[6].n,
                    back: v[7].n as u32,
                };
                (e.border + e.torn + e.fade + e.shadow > 0).then_some(Op::Edge(e))
            },
        ),
        Work::Caption => dialog(
            title,
            vec![
                (tr("Nội dung", "Text"), Text, form::Value::default()),
                (tr("Vị trí", "Place"), Choice([tr("Dưới ảnh", "Below"), tr("Trên ảnh", "Above")].map(String::from).into()), 0.into()),
                (tr("Cỡ chữ", "Text size"), Slider(10, 96), 20.into()),
                (tr("Màu chữ", "Text colour"), Color, 0x1F1F1F.into()),
                (back, Color, 0xF3F3F3.into()),
            ],
            |v| {
                let words = v[0].s.trim();
                let style = Style { rgb: v[3].n as u32, text_px: v[2].n, ..Style::NEW };
                (!words.is_empty()).then(|| Op::Caption(words.into(), v[1].n == 1, v[4].n as u32, style))
            },
        ),
        Work::Tone => {
            let level = |l| (l, Slider(-100, 100), 0.into());
            dialog(
                title,
                vec![
                    level(tr("Độ sáng", "Brightness")),
                    level(tr("Tương phản", "Contrast")),
                    level(tr("Độ rực màu", "Saturation")),
                    (tr("Gamma (%)", "Gamma (%)"), Slider(20, 300), 100.into()),
                    level(tr("Đỏ", "Red")),
                    level(tr("Lục", "Green")),
                    level(tr("Lam", "Blue")),
                    (tr("Độ nét", "Sharpness"), Slider(0, 100), 0.into()),
                    (tr("Đen trắng", "Greyscale"), Check, 0.into()),
                    (tr("Đảo màu", "Invert"), Check, 0.into()),
                ],
                |v| {
                    let t = Tone {
                        light: v[0].n,
                        contrast: v[1].n,
                        saturation: v[2].n,
                        gamma: v[3].n,
                        rgb: [v[4].n, v[5].n, v[6].n],
                        sharp: v[7].n,
                        grey: v[8].n > 0,
                        invert: v[9].n > 0,
                    };
                    (t != Tone::SAME).then_some(Op::Tone(t))
                },
            );
        }
        Work::Grow => dialog(
            title,
            vec![
                (tr("Trái (px)", "Left (px)"), Number(0, 5000), 40.into()),
                (tr("Trên (px)", "Top (px)"), Number(0, 5000), 40.into()),
                (tr("Phải (px)", "Right (px)"), Number(0, 5000), 40.into()),
                (tr("Dưới (px)", "Bottom (px)"), Number(0, 5000), 40.into()),
                (back, Color, 0xFFFFFF.into()),
            ],
            |v| {
                let sides = [v[0].n, v[1].n, v[2].n, v[3].n];
                (sides != [0; 4]).then(|| Op::Grow(sides, v[4].n as u32))
            },
        ),
    }
}

/// Width, height and percent follow each other.
fn resize(title: &str) {
    let Some((hwnd, c)) = with(|e| (e.hwnd, e.crop())) else { return };
    let field = |label, kind| form::Field { label, kind };
    let fields = vec![
        field(tr("Rộng (px)", "Width (px)"), form::Kind::Number(1, 30_000)),
        field(tr("Cao (px)", "Height (px)"), form::Kind::Number(1, 30_000)),
        field(tr("Tỉ lệ (%)", "Percent"), form::Kind::Number(1, 1000)),
        field(tr("Giữ tỉ lệ khung", "Keep proportions"), form::Kind::Check),
    ];
    let values = vec![c.w.into(), c.h.into(), 100.into(), 1.into()];
    let of = |v: i32, a: i32, b: i32| ((v as i64 * a as i64 + b as i64 / 2) / b as i64).clamp(1, 30_000) as i32;
    let done = form::ask(hwnd, title, fields, values, |v, changed| match changed {
        2 => (v[0], v[1]) = (of(c.w, v[2].n, 100).into(), of(c.h, v[2].n, 100).into()),
        1 if v[3].n > 0 => (v[0], v[2]) = (of(v[1].n, c.w, c.h).into(), of(v[1].n, 100, c.h).into()),
        _ if v[3].n > 0 => (v[1], v[2]) = (of(v[0].n, c.h, c.w).into(), of(v[0].n, 100, c.w).into()),
        _ => {}
    });
    if let Some(v) = done.filter(|v| (v[0].n, v[1].n) != (c.w, c.h)) {
        with(|e| e.adjust(&Op::Resize(v[0].n, v[1].n)));
    }
}

/// A click on the property bar: flips a switch or opens the list of a value.
fn choose(p: Prop) {
    let Some((hwnd, at)) = drop_place(Cmd::Prop(p)) else { return };
    let Some((style, Some(kind))) = with(|e| (e.style(), e.kind())) else { return };
    let now = p.get(&style);
    if p.is_switch() {
        let on = i32::from(now == 0);
        return restyle(Some(p), |s| p.set(s, on));
    }
    if p.is_color() {
        return match gallery::palette(hwnd, at, now, p != Prop::Color) {
            Some(gallery::Pick::Color(c)) => restyle(Some(p), |s| p.set(s, c)),
            Some(gallery::Pick::Dropper) => drop(with(|e| {
                e.dropper = Some(p);
                e.hot = None;
                e.invalidate();
            })),
            None => {}
        };
    }
    if p == Prop::Font {
        return choose_font(hwnd, at, &font_name(style.font));
    }
    let items = p.choices(kind);
    let labels: Vec<(&str, bool)> = items.iter().map(|(l, v)| (l.as_str(), *v == now)).collect();
    let Some((_, value)) = look::menu(hwnd, &labels, at).and_then(|i| items.get(i)) else { return };
    restyle(Some(p), |s| p.set(s, *value));
}

/// Usual fonts in a menu, all others in a list that can be searched by typing.
fn choose_font(hwnd: HWND, at: Point, now: &str) {
    const USUAL: [&str; 11] = ["Segoe UI", "Arial", "Calibri", "Tahoma", "Verdana", "Times New Roman", "Georgia", "Consolas", "Comic Sans MS", "Impact", "Segoe Script"];
    let all = bars::installed_fonts();
    let mut names: Vec<&str> = USUAL.into_iter().filter(|n| all.iter().any(|a| a == n)).collect();
    if !names.contains(&now) {
        names.insert(0, now);
    }
    let mut rows: Vec<(&str, bool)> = names.iter().map(|n| (*n, *n == now)).collect();
    rows.extend([("-", false), (tr("Phông khác...", "Other fonts..."), false)]);
    let Some(i) = look::menu(hwnd, &rows, at) else { return };
    let name = if let Some(n) = names.get(i) {
        n.to_string()
    } else {
        let field = form::Field { label: tr("Phông chữ", "Font"), kind: form::Kind::Choice(all.clone()) };
        let start = all.iter().position(|a| a == now).unwrap_or(0) as i32;
        let Some(n) = form::ask(hwnd, tr("Phông chữ", "Font"), vec![field], vec![start.into()], |_, _| {}).and_then(|v| all.get(v[0].n as usize).cloned()) else { return };
        n
    };
    let id = font_id(&name).into();
    restyle(Some(Prop::Font), |s| Prop::Font.set(s, id));
}

/// Largest frame of the given proportions from `from` towards `to` that fits into `all`.
fn in_ratio(from: Point, to: Point, ratio: (i32, i32), all: &Rect) -> Rect {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let k = ratio.0 as f64 / ratio.1 as f64;
    let room = |d: i32, p: i32, low: i32, high: i32| f64::from(if d < 0 { p - low } else { high - p });
    let w = (f64::from(dx.abs())).max(f64::from(dy.abs()) * k).min(room(dx, from.0, all.x, all.right())).min(room(dy, from.1, all.y, all.bottom()) * k);
    let (w, h) = (w.round() as i32, (w / k).round() as i32);
    Rect::new(if dx < 0 { from.0 - w } else { from.0 }, if dy < 0 { from.1 - h } else { from.1 }, w, h).intersect(all)
}

/// A thin dashed frame.
fn dashes(g: &Plus, r: &Rect, rgb: u32) {
    g.panel(r, Some(0), None, Some((rgb, &Line { width: 1.0, smooth: false, dash: 1, round: false })));
}

fn insert(p: Option<Pixels>, side: Option<i32>) {
    with(|e| match p {
        Some(p) => e.insert(p, side),
        None => {
            e.note = tr("Không có ảnh dùng được", "No usable picture");
            e.invalidate();
        }
    });
}

/// Copies only the picked part, with the annotations on it.
fn copy_area() -> bool {
    let done = with(|e| {
        let r = e.region?;
        let ok = render(e.sheet(), &e.doc, &r).and_then(|i| clip::copy(e.hwnd, &i)).is_ok();
        e.note = if ok { tr("Đã chép vùng này", "Copied this area") } else { tr("Clipboard đang bận, hãy thử lại", "The clipboard is busy, try again") };
        e.invalidate();
        Some(ok)
    });
    done.flatten() == Some(true)
}

fn copy() -> bool {
    stop_typing(true);
    let done = with(|e| {
        let ok = e.export().and_then(|i| clip::copy(e.hwnd, &i)).is_ok();
        if ok {
            e.exported = e.doc.clone();
            e.taken = true;
            // SAFETY: no arguments.
            let number = unsafe { GetClipboardSequenceNumber() };
            e.copied = Some((number, e.doc.clone()));
            e.cloned = Some((number, e.doc.shapes.iter().filter(|s| e.selected.contains(&s.id)).cloned().collect()));
            e.note = tr("Đã chép vào clipboard", "Copied to the clipboard");
        } else {
            e.note = tr("Clipboard đang bận, hãy thử lại", "The clipboard is busy, try again");
        }
        e.invalidate();
        ok
    });
    done == Some(true)
}

fn save(mode: Mode) -> bool {
    stop_typing(true);
    let started = with(|e| {
        let img = e.export()?;
        deliver::save(&img, &e.settings, mode).map(|c| (c, e.hwnd, e.doc.clone()))
    });
    let Some(Ok((child, hwnd, saved))) = started else {
        with(|e| {
            e.note = tr("Không lưu được ảnh", "Could not save the image");
            e.invalidate();
        });
        return false;
    };
    // The child owns the dialog and reports its own errors; stay responsive while it works.
    // SAFETY: our own window and message queue.
    unsafe {
        let _ = EnableWindow(hwnd, false);
        let mut m = MSG::default();
        let code = loop {
            if let Some(code) = child.wait(20) {
                break code;
            }
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    PostQuitMessage(0);
                    break;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        };
        let _ = EnableWindow(hwnd, true);
        let _ = SetForegroundWindow(hwnd);
        with(|e| {
            e.note = if code != 0 {
                tr("Chưa lưu", "Not saved")
            } else {
                e.exported = saved;
                e.taken = true;
                match e.freshen() {
                    None => tr("Đã lưu", "Saved"),
                    Some(true) => tr("Đã lưu và chép", "Saved and copied"),
                    Some(false) => tr("Đã lưu, nhưng clipboard vẫn giữ ảnh cũ. Bấm Ctrl+C để thay", "Saved, but the clipboard still holds the older picture. Press Ctrl+C to replace it"),
                }
            };
            e.invalidate();
        });
        code == 0
    }
}

fn quit() {
    if let Some(h) = with(|e| e.hwnd) {
        // SAFETY: our own window; ends the message loop.
        let _ = unsafe { DestroyWindow(h) };
    }
}

/// Shows another tab. False if that is not possible, or it is shown already.
fn go(i: usize) -> bool {
    if with(|e| i != e.active && i < e.tabs.len()) != Some(true) {
        return false;
    }
    stop_typing(true);
    with(|e| {
        e.finish_corners(true);
        e.cancel_drag();
    });
    if with(|e| e.tool == Tool::Crop) == Some(true) {
        act(Cmd::Tool(Tool::Select));
    }
    with(|e| e.show_tab(i)) == Some(true)
}

/// Shows a tab that has just got its picture. An empty sheet in sight makes room for it.
fn go_new(i: usize) {
    let old = with(|e| e.empty()).flatten();
    if go(i) {
        with(|e| {
            if let Some(i) = old.and_then(|id| e.tabs.iter().position(|t| t.id == id)) {
                e.drop_tab(i);
            }
        });
    }
}

/// A white sheet that fills the window at 100%.
fn empty_tab() {
    let made = with(|e| {
        if e.tabs.len() >= tabs::MOST {
            e.note = tr("Đã mở quá nhiều tab, hãy đóng bớt", "Too many tabs, close some first");
            e.invalidate();
            return None;
        }
        let (s, gap) = (e.stage(), 2 * Bars::new(e.dpi).gap);
        let i = Image::new((s.w - gap).max(100), (s.h - gap).max(100)).ok()?;
        fill(i.dc(), &Rect::new(0, 0, i.w, i.h), 0xFFFFFF);
        e.add(Some(tr("Tab mới", "New tab").into()), i, None);
        e.tabs.last_mut()?.blank = true;
        Some(e.tabs.len() - 1)
    });
    if let Some(i) = made.flatten() {
        go(i);
    }
}

/// A new picture from another process has become a tab.
fn arrive(hwnd: HWND, id: usize) {
    // Not in the middle of something: the next keys and clicks are meant for the picture in sight.
    if with(|e| e.drag.is_some() || e.corners.is_some() || e.typing.is_some()) == Some(true) {
        return waiting();
    }
    if let Some(i) = with(|e| e.tabs.iter().position(|t| t.id == id)).flatten() {
        go_new(i);
    }
    // SAFETY: our own window.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

fn waiting() {
    with(|e| {
        e.note = tr("Ảnh vừa chụp đã nằm ở tab cuối", "The new capture is in the last tab");
        e.invalidate();
    });
}

fn open_files(names: &[Vec<u16>]) {
    // One at a time: decoded pictures are large.
    let list = names.iter().map(|n| {
        let path = String::from_utf16_lossy(n).trim_end_matches('\0').to_string();
        (path.rsplit(['\\', '/']).next().map(String::from), shapes::load_picture(n))
    });
    open_pictures(list, tr("Không mở được ảnh này", "Could not open this picture"));
}

/// Each picture gets a tab; the last one is shown.
fn open_pictures(mut list: impl Iterator<Item = (Option<String>, Option<Pixels>)>, trouble: &'static str) {
    let (mut last, mut note) = (None, "");
    loop {
        let full = with(|e| e.tabs.len() >= tabs::MOST) != Some(false);
        let Some((name, p)) = (if full { None } else { list.next() }) else {
            if full {
                note = tr("Đã mở quá nhiều tab, hãy đóng bớt", "Too many tabs, close some first");
            }
            break;
        };
        let sheet = p.and_then(|p| {
            let mut i = Image::new(p.0 .1, p.0 .2).ok()?;
            // Premultiplied, so only the white behind is missing.
            for (to, from) in i.bits_mut().chunks_exact_mut(4).zip(p.0 .0.chunks_exact(4)) {
                for c in 0..3 {
                    to[c] = from[c].saturating_add(255 - from[3]);
                }
                to[3] = 255;
            }
            Some(i)
        });
        let Some(i) = sheet else {
            note = trouble;
            continue;
        };
        last = with(|e| {
            e.add(name, i, None);
            e.tabs.len() - 1
        });
    }
    if let Some(i) = last {
        go_new(i);
    }
    with(|e| {
        e.note = note;
        e.invalidate();
    });
}

fn ask_to_copy(hwnd: HWND) -> bool {
    let ask = tr("Chép ảnh đã chú thích vào clipboard trước khi đóng?", "Copy the annotated picture to the clipboard before closing?");
    match message(hwnd, ask, MB_YESNOCANCEL | MB_ICONQUESTION) {
        IDYES => copy(),
        r => r == IDNO,
    }
}

/// Before several tabs close at once. The clipboard holds only one picture, so the offer is to save them.
/// False if they have to stay.
fn settle(hwnd: HWND, list: &[usize]) -> bool {
    if list.is_empty() {
        return true;
    }
    let ask = tr("Còn # ảnh chưa lưu hoặc chưa chép. Lưu hết vào thư mục ảnh trước khi đóng?", "# pictures were neither saved nor copied. Save them to the pictures folder before closing?");
    match message(hwnd, &ask.replace('#', &list.len().to_string()), MB_YESNOCANCEL | MB_ICONQUESTION) {
        IDYES => list.iter().all(|i| {
            go(*i);
            with(|e| e.active == *i) == Some(true) && save(Mode::Auto)
        }),
        r => r == IDNO,
    }
}

fn close_tab(i: usize) {
    stop_typing(true);
    let Some((hwnd, id, unsaved)) = with(|e| {
        e.finish_corners(true);
        let changed = e.unsaved_tabs().contains(&i);
        (e.tabs.len() > 1).then(|| e.tabs.get(i).map(|t| (e.hwnd, t.id, changed))).flatten()
    })
    .flatten() else {
        return close();
    };
    if unsaved {
        // The question is about the picture in sight.
        go(i);
        if with(|e| e.active == i) != Some(true) || !ask_to_copy(hwnd) {
            return;
        }
    } else if with(|e| e.active == i) == Some(true) {
        with(Editor::freshen);
    }
    if with(|e| e.tool == Tool::Crop && e.active == i) == Some(true) {
        act(Cmd::Tool(Tool::Select));
    }
    with(|e| {
        if let Some(i) = e.tabs.iter().position(|t| t.id == id) {
            e.drop_tab(i);
        }
    });
}

/// Closes the window with all its tabs.
fn close() {
    stop_typing(true);
    with(|e| e.finish_corners(true));
    let Some((hwnd, unsaved, list, tabs)) = with(|e| (e.hwnd, e.unsaved(), e.at_risk(), e.tabs.len())) else { return };
    if tabs > 1 && !list.is_empty() {
        // A capture that came in meanwhile has not been seen yet.
        if settle(hwnd, &list) && with(|e| e.tabs.len()) == Some(tabs) {
            quit();
        }
        return;
    }
    if unsaved {
        if !ask_to_copy(hwnd) {
            return;
        }
    } else {
        with(Editor::freshen);
    }
    if with(|e| e.tabs.len()) == Some(tabs) {
        quit();
    } else {
        // A capture came in during the question: only the answered tab goes.
        if with(|e| e.tool == Tool::Crop) == Some(true) {
            act(Cmd::Tool(Tool::Select));
        }
        with(|e| e.drop_tab(e.active));
    }
}

fn context_menu(at: Point) {
    stop_typing(true);
    let on_area = with(|e| {
        let p = e.to_picture(at);
        e.region.is_some_and(|r| r.contains(p.0, p.1)).then_some(e.hwnd)
    });
    if let Some(hwnd) = on_area.flatten() {
        let items = [Cmd::Copy, Cmd::Cut, Cmd::Duplicate, Cmd::Delete, Cmd::FillArea, Cmd::CropToArea, Cmd::Strip(true), Cmd::Strip(false)];
        let label = |c: &Cmd| match c {
            Cmd::Copy => tr("Chép vùng này\tCtrl+C", "Copy this area\tCtrl+C"),
            Cmd::Delete => tr("Xóa vùng này\tDelete", "Clear this area\tDelete"),
            _ => c.label(),
        };
        let rows = items.each_ref().map(|c| (label(c), false));
        if let Some(i) = look::menu(hwnd, &rows, cursor_pos()) {
            act(items[i]);
        }
        return;
    }
    let Some((hwnd, any, has_text)) = with(|e| {
        e.region = None;
        let over = e.doc.hit(e.to_picture(at), e.reach()).filter(|_| e.tool != Tool::Crop);
        match over {
            Some(id) if !e.selected.contains(&id) => e.selected = vec![id],
            None => e.selected.clear(),
            _ => {}
        }
        e.invalidate();
        let single = if let [id] = e.selected[..] { e.doc.get(id) } else { None };
        (e.hwnd, !e.selected.is_empty(), single.is_some_and(Shape::has_text))
    }) else {
        return;
    };
    let (many, line, bent) = with(|e| {
        let picked: Vec<&Shape> = e.selected.iter().filter_map(|id| e.doc.get(*id)).collect();
        let line = picked.iter().any(|s| s.is_line() || matches!(s.kind, Kind::Poly | Kind::Bracket));
        (picked.len() > 1, line, picked.iter().any(|s| s.is_line() && !s.points.is_empty()))
    })
    .unwrap_or_default();
    let mut items = Vec::new();
    if has_text {
        items.push(Cmd::EditText);
    }
    if line {
        items.push(Cmd::Swap);
    }
    if bent {
        items.push(Cmd::Straighten);
    }
    if any {
        items.extend([Cmd::Duplicate, Cmd::Front, Cmd::Back]);
    }
    if many {
        items.extend([Align::Left, Align::Center, Align::Right, Align::Top, Align::Middle, Align::Bottom, Align::Size].map(Cmd::Align));
    }
    if any {
        items.extend([Cmd::Align(Align::FlipX), Cmd::Align(Align::FlipY), Cmd::Delete]);
    } else {
        items.extend([Cmd::SelectAll, Cmd::Paste, Cmd::Copy, Cmd::Save, Cmd::SaveAs, Cmd::OpenFile]);
    }
    let labels: Vec<String> = items.iter().map(|c| menu_label(*c)).collect();
    let rows: Vec<(&str, bool)> = labels.iter().map(|l| (l.as_str(), false)).collect();
    if let Some(c) = look::menu(hwnd, &rows, cursor_pos()).and_then(|i| items.get(i)) {
        act(*c);
    }
}

fn down(k: VIRTUAL_KEY) -> bool {
    // SAFETY: no pointers involved.
    unsafe { GetKeyState(k.0.into()) < 0 }
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: our own window.
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    r
}

/// Returns true when the key was used here.
fn key(target: HWND, vk: VIRTUAL_KEY, repeated: bool) -> bool {
    if vk == VK_ESCAPE && with(|e| e.dropper.take().is_some()) == Some(true) {
        with(|e| e.invalidate());
        return true;
    }
    // AltGr reports Ctrl as well, but it types letters.
    let (ctrl, shift) = (down(VK_CONTROL) && !down(VK_MENU), down(VK_SHIFT));
    if with(|e| e.typing.as_ref().is_some_and(|t| t.edit == target)) == Some(true) {
        match vk {
            VK_ESCAPE => drop(stop_typing(false)),
            VK_RETURN if ctrl => drop(stop_typing(true)),
            VK_S if ctrl => act(if shift { Cmd::SaveAs } else { Cmd::Save }),
            VK_TAB if ctrl => act(if shift { Cmd::LastTab } else { Cmd::NextTab }),
            VK_W if ctrl && !repeated => act(Cmd::CloseThis),
            _ => return false,
        }
        return true;
    }
    // Still held from stopping a scrolling capture or confirming a selection: not meant for this window.
    if repeated && matches!(vk, VK_ESCAPE | VK_RETURN) {
        return true;
    }
    if down(VK_MENU) {
        return false;
    }
    // Halfway through a drag the document is not in a state to work on.
    if vk != VK_ESCAPE && with(|e| e.drag.is_some()) == Some(true) {
        return true;
    }
    if vk == VK_ESCAPE && with(Editor::cancel_drag) == Some(true) {
        // SAFETY: no arguments. The release of the button finds no drag any more.
        let _ = unsafe { ReleaseCapture() };
        return true;
    }
    let picked = with(|e| !e.selected.is_empty()).unwrap_or(false);
    let cropping = with(|e| e.tool == Tool::Crop).unwrap_or(false);
    match vk {
        VK_ESCAPE | VK_RETURN if cropping => {
            if with(Editor::cancel_drag) != Some(true) {
                if vk == VK_ESCAPE {
                    with(|e| {
                        let old = e.crop_before;
                        e.change(|d, _| d.crop = old);
                    });
                }
                act(Cmd::Tool(Tool::Select));
            }
        }
        VK_ESCAPE => {
            let used = with(|e| {
                e.finish_corners(false) || e.cancel_drag() || {
                    e.invalidate();
                    e.region.take().is_some() | !std::mem::take(&mut e.selected).is_empty()
                }
            });
            if used != Some(true) {
                act(Cmd::CloseThis);
            }
        }
        VK_RETURN if with(|e| e.finish_corners(true)) == Some(true) => {}
        VK_RETURN => act(Cmd::Done),
        VK_Z if ctrl && shift => act(Cmd::Redo),
        VK_Z if ctrl => act(Cmd::Undo),
        VK_Y if ctrl => act(Cmd::Redo),
        VK_C if ctrl => act(Cmd::Copy),
        VK_X if ctrl => act(Cmd::Cut),
        VK_D if ctrl => act(Cmd::Duplicate),
        VK_V if ctrl => act(Cmd::Paste),
        VK_A if ctrl => act(Cmd::SelectAll),
        VK_S if ctrl => act(if shift { Cmd::SaveAs } else { Cmd::Save }),
        VK_P if ctrl => act(Cmd::Print),
        VK_TAB | VK_NEXT | VK_PRIOR if ctrl => act(if shift && vk == VK_TAB || vk == VK_PRIOR { Cmd::LastTab } else { Cmd::NextTab }),
        // Holding the key must not close one tab after the other.
        VK_W | VK_F4 if ctrl => {
            if !repeated {
                act(Cmd::CloseThis);
            }
        }
        VK_F1 => act(Cmd::Keys),
        VK_F10 => act(Cmd::Menu(0)),
        VK_T if ctrl && !repeated => act(Cmd::NewTab),
        VK_O if ctrl => act(Cmd::OpenFile),
        VK_N if ctrl => act(Cmd::FromClipboard),
        VK_R if ctrl => act(Cmd::Picture(Work::Resize)),
        VK_0 if ctrl => zoom(None),
        VK_1 if ctrl => zoom(Some(1.0)),
        VK_OEM_PLUS | VK_ADD if ctrl => zoom_by(1.25),
        VK_OEM_MINUS | VK_SUBTRACT if ctrl => zoom_by(0.8),
        _ if ctrl => return false,
        VK_DELETE | VK_BACK => act(Cmd::Delete),
        VK_F2 => act(Cmd::EditText),
        VK_I => act(Cmd::Emoji),
        VK_PRIOR if picked => act(Cmd::Front),
        VK_NEXT if picked => act(Cmd::Back),
        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if picked => {
            let n = if shift { 10 } else { 1 };
            let (dx, dy) = match vk {
                VK_LEFT => (-n, 0),
                VK_RIGHT => (n, 0),
                VK_UP => (0, -n),
                _ => (0, n),
            };
            with(|e| e.nudge(dx, dy));
        }
        VK_OEM_4 | VK_OEM_6 => {
            let list = with(|e| e.kind()).flatten().map_or(&[][..], props);
            if let Some(p) = [Prop::Size, Prop::Width, Prop::Amount].into_iter().find(|p| list.contains(p)) {
                turn(p, if vk == VK_OEM_4 { -1 } else { 1 });
            }
        }
        _ => match TOOLS.iter().find(|t| t.1 == vk) {
            Some(t) => act(Cmd::Tool(t.0)),
            None => return false,
        },
    }
    true
}

fn zoom(to: Option<f64>) {
    stop_typing(true);
    with(|e| {
        e.zoom = to;
        e.redraw_view();
    });
}

fn zoom_by(by: f64) {
    let middle = with(|e| {
        let s = e.stage();
        (s.x + s.w / 2, s.y + s.h / 2)
    });
    zoom_at(by, middle.unwrap_or_default());
}

/// Keeps the pixel at `at` in place.
fn zoom_at(by: f64, at: Point) {
    stop_typing(true);
    with(|e| {
        let (o, k, s, gap) = (e.origin(), e.scale(), e.stage(), Bars::new(e.dpi).gap);
        let next = (k * by).clamp(0.05, 8.0);
        e.zoom = Some(next);
        let keep = |p: i32, o: i32, start: i32| ((p - o) as f64 / k * next) as i32 - (p - start - gap);
        e.scroll = (keep(at.0, o.0, s.x), keep(at.1, o.1, s.y));
        e.redraw_view();
    });
}

/// One step up or down for a number.
fn turn(p: Prop, by: i32) {
    with(|e| {
        let Some((low, high, step)) = p.limits(e.kind()) else { return };
        let next = (p.get(&e.style()) + by * step).clamp(low, high);
        e.restyle(Some(p), true, |s| p.set(s, next));
    });
    fit_typing();
}

fn wheel(delta: i32, ctrl: bool, shift: bool, at: Point) {
    if let Some(Cmd::Prop(p)) = with(|e| e.button_at(at)).flatten() {
        let steps = with(|e| {
            e.turned += delta;
            let steps = e.turned / 120;
            e.turned %= 120;
            steps
        });
        return if let Some(n) = steps.filter(|n| *n != 0) { turn(p, n) };
    }
    if with(|e| at.1 < Bars::new(e.dpi).tabs) == Some(true) {
        return;
    }
    // Over the left bar the wheel moves the bar.
    let on_tools = with(|e| {
        let on = e.look().strips()[2].contains(at.0, at.1);
        if on {
            e.column = (e.column - delta * px(e.dpi, 58) / 120).clamp(0, e.look().column_room());
            e.invalidate();
        }
        on
    });
    if on_tools == Some(true) {
        return;
    }
    if ctrl {
        return zoom_at(if delta > 0 { 1.25 } else { 0.8 }, at);
    }
    stop_typing(true);
    with(|e| {
        let d = delta * px(e.dpi, 100) / 120;
        if shift { e.scroll.0 -= d } else { e.scroll.1 -= d }
        e.redraw_view();
    });
}

fn mouse_down(hwnd: HWND, at: Point, twice: bool) {
    if with(|e| e.drag.is_some()) == Some(true) {
        return;
    }
    let on_button = with(|e| e.button_at(at)).flatten();
    if let Some(c) = on_button {
        // After the first click another tab lies under the mouse.
        if twice && matches!(c, Cmd::CloseTab(_) | Cmd::Done) {
            return;
        }
        return act(c);
    }
    if let Some(p) = with(|e| e.dropper.take()).flatten() {
        let taken = with(|e| {
            e.invalidate();
            let (a, at) = (e.area(), e.to_picture(at));
            a.contains(at.0, at.1).then(|| {
                let i = ((at.1 - a.y) as usize * a.w as usize + (at.0 - a.x) as usize) * 4;
                let b = &e.flat.bits()[i..i + 3];
                i32::from(b[2]) << 16 | i32::from(b[1]) << 8 | i32::from(b[0])
            })
        });
        return if let Some(c) = taken.flatten() { restyle(Some(p), |s| p.set(s, c)) };
    }
    let cornering = with(|e| {
        let on_stage = e.stage().contains(at.0, at.1);
        let p = e.inside(e.to_picture(at));
        let Some(s) = &mut e.corners else { return false };
        if !on_stage {
            return true;
        }
        s.points.push(p);
        if twice {
            e.finish_corners(true);
        }
        e.invalidate();
        true
    });
    if cornering == Some(true) {
        return;
    }
    let typed = stop_typing(true) == Some(true);
    let (on_stage, tool) = with(|e| (e.stage().contains(at.0, at.1), e.tool)).unwrap_or((false, Tool::Select));
    // With a text tool, the click that finishes one text does not start the next.
    if !on_stage || (typed && matches!(tool, Tool::Draw(Kind::Text | Kind::Callout) | Tool::Plate)) {
        return;
    }
    if twice && tool == Tool::Crop {
        return act(Cmd::Tool(Tool::Select));
    }
    if twice {
        let id = with(|e| e.doc.hit(e.to_picture(at), e.reach()).filter(|id| e.tool != Tool::Crop && e.doc.get(*id).is_some_and(Shape::has_text))).flatten();
        if let Some(id) = id {
            with(|e| e.selected = vec![id]);
            return act(Cmd::EditText);
        }
    }
    match with(|e| e.press(at, down(VK_SHIFT), down(VK_CONTROL))).flatten() {
        Some((shape, id)) => start_typing(shape, id),
        // SAFETY: our own window.
        None if with(|e| e.drag.is_some()) == Some(true) => drop(unsafe { SetCapture(hwnd) }),
        None => {}
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    // SAFETY: standard message handling for our own window.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                with(|e| {
                    if (e.back.w, e.back.h) == e.client {
                        e.paint();
                        let r = from_win(&ps.rcPaint);
                        let _ = BitBlt(dc, r.x, r.y, r.w, r.h, e.back.dc(), r.x, r.y, SRCCOPY);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => {
                stop_typing(true);
                with(|e| {
                    e.client = (at.0.max(1), at.1.max(1));
                    e.redraw_view();
                });
            }
            WM_GETMINMAXINFO => {
                let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as i32;
                let (w, h) = least(dpi);
                let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
                let _ = AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0));
                // Never larger than the monitor, or part of it could not be reached.
                let at = from_win(&window_rect(hwnd));
                let work = monitor_at(at.x + at.w / 2, at.y + at.h / 2).1;
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (r.right - r.left).min(work.w), y: (r.bottom - r.top).min(work.h) };
            }
            WM_DPICHANGED => {
                stop_typing(true);
                with(|e| e.dpi = (wp.0 & 0xFFFF) as i32);
                let r = from_win(&*(lp.0 as *const RECT));
                let _ = SetWindowPos(hwnd, None, r.x, r.y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => mouse_down(hwnd, at, msg == WM_LBUTTONDBLCLK),
            WM_MBUTTONDOWN if at.1 < with(|e| Bars::new(e.dpi).tabs).unwrap_or(0) => {
                if let Some(Cmd::Tab(i) | Cmd::CloseTab(i)) = with(|e| e.button_at(at).filter(|_| e.drag.is_none())).flatten() {
                    close_tab(i);
                }
            }
            WM_MBUTTONDOWN => {
                stop_typing(true);
                let started = with(|e| {
                    let free = e.drag.is_none();
                    if free {
                        e.drag = Some(Drag::Pan { from: at, scroll: e.scroll });
                    }
                    free
                });
                if started == Some(true) {
                    SetCapture(hwnd);
                }
            }
            WM_MOUSEMOVE => {
                with(|e| {
                    if e.drag.is_some() {
                        return e.drag_to(at, down(VK_SHIFT));
                    }
                    let p = e.inside(e.to_picture(at));
                    if let Some(last) = e.corners.as_mut().and_then(|s| s.points.last_mut()) {
                        *last = p;
                        e.invalidate();
                    }
                    let hot = e.button_at(at);
                    if hot != e.hot {
                        e.hot = hot;
                        e.invalidate();
                    }
                });
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            WM_MOUSELEAVE => {
                with(|e| {
                    e.hot = None;
                    e.invalidate();
                });
            }
            // Only the button that started a drag ends it.
            WM_LBUTTONUP | WM_MBUTTONUP if with(|e| e.drag.as_ref().is_some_and(|d| matches!(d, Drag::Pan { .. }) == (msg == WM_MBUTTONUP))) == Some(true) => {
                // The drag ends before the capture does, because losing the capture cancels an open drag.
                let typed = with(|e| e.release(down(VK_SHIFT))).flatten();
                let _ = ReleaseCapture();
                if let Some(s) = typed {
                    start_typing(s, None);
                }
            }
            WM_CAPTURECHANGED => drop(with(Editor::cancel_drag)),
            WM_RBUTTONUP if at.1 < with(|e| Bars::new(e.dpi).tabs).unwrap_or(0) => {
                let on = with(|e| e.button_at(at).filter(|_| e.drag.is_none())).flatten();
                if let Some(Cmd::Tab(_) | Cmd::CloseTab(_) | Cmd::NewTab) = on {
                    if let Some(Cmd::Tab(i) | Cmd::CloseTab(i)) = on {
                        go(i);
                    }
                    let list = if on == Some(Cmd::NewTab) { &[Cmd::NewTab, Cmd::OpenFile, Cmd::FromClipboard][..] } else if with(|e| e.tabs.len() > 1) == Some(true) { &[Cmd::CloseThis, Cmd::CloseOthers][..] } else { &[Cmd::CloseThis] };
                    let labels: Vec<String> = list.iter().map(|c| menu_label(*c)).collect();
                    let rows: Vec<(&str, bool)> = labels.iter().map(|l| (l.as_str(), false)).collect();
                    if let Some(i) = look::menu(hwnd, &rows, cursor_pos()) {
                        act(list[i]);
                    }
                }
            }
            WM_RBUTTONUP => {
                // While clicking corners, a right click is the end.
                let done = with(|e| {
                    e.invalidate();
                    e.dropper.take().is_some() || e.finish_corners(true)
                }) == Some(true);
                if !done && with(|e| e.drag.is_none() && e.stage().contains(at.0, at.1)) == Some(true) {
                    context_menu(at);
                }
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT { x: at.0, y: at.1 };
                let _ = ScreenToClient(hwnd, &mut p);
                wheel((wp.0 >> 16) as i16 as i32, wp.0 & 8 != 0, wp.0 & 4 != 0, (p.x, p.y));
            }
            WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 && HWND(wp.0 as *mut _) == hwnd => {
                let (x, y) = cursor_pos();
                let mut p = POINT { x, y };
                let _ = ScreenToClient(hwnd, &mut p);
                let shape = with(|e| e.cursor((p.x, p.y))).unwrap_or(IDC_ARROW);
                SetCursor(LoadCursorW(None, shape).unwrap_or_default());
                return LRESULT(1);
            }
            WM_CTLCOLOREDIT => {
                let (plate, ink) = with(|e| e.typing.as_ref().map(|t| text_colors(&t.shape))).flatten().unwrap_or((None, 0x1F1F1F));
                let paper = plate.unwrap_or(contrast(ink));
                let dc = HDC(wp.0 as *mut _);
                SetTextColor(dc, bgr(ink));
                SetBkColor(dc, bgr(paper));
                SetDCBrushColor(dc, bgr(paper));
                return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
            }
            tabs::WM_ADD => {
                let (w, h, number) = tabs::unpack(lp);
                let Ok(base) = Image::open(wp.0, w, h) else { return LRESULT(0) };
                if with(|e| e.numbers.contains(&number)) == Some(true) {
                    // The sender gave up waiting and asked again.
                    return LRESULT(1);
                }
                // The user may have changed them since the window was opened.
                let settings = app::load_settings();
                let copied = (settings.output == Output::Edit).then(|| (GetClipboardSequenceNumber(), Doc::default()));
                let id = with(|e| {
                    (e.tabs.len() < tabs::MOST).then(|| {
                        e.settings = settings;
                        e.numbers.rotate_right(1);
                        e.numbers[0] = number;
                        e.add(None, base, copied)
                    })
                });
                let Some(id) = id.flatten() else { return LRESULT(0) };
                let _ = PostMessageW(hwnd, tabs::WM_SHOW, WPARAM(id), LPARAM(0));
                return LRESULT(1);
            }
            // Comes here only while a dialog or a menu is open.
            tabs::WM_SHOW => waiting(),
            WM_DROPFILES => {
                let drop = HDROP(wp.0 as *mut _);
                let names: Vec<Vec<u16>> = (0..DragQueryFileW(drop, u32::MAX, None))
                    .map(|i| {
                        let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                        DragQueryFileW(drop, i, Some(&mut name));
                        name
                    })
                    .collect();
                DragFinish(drop);
                open_files(&names);
            }
            WM_MEASUREITEM => look::measure_item(&mut *(lp.0 as *mut MEASUREITEMSTRUCT)),
            WM_DRAWITEM => look::draw_item(&*(lp.0 as *const DRAWITEMSTRUCT)),
            // Windows changed between light and dark.
            WM_SETTINGCHANGE => {
                if with(|e| e.settings.dark.is_none()) == Some(true) {
                    look::set_theme(None);
                    look::frame(hwnd);
                    with(Editor::redraw_view);
                }
            }
            // Coming back to the window: go on typing, not into the shortcuts.
            WM_SETFOCUS => {
                if let Some(edit) = with(|e| e.typing.as_ref().map(|t| t.edit)).flatten() {
                    let _ = SetFocus(edit);
                }
            }
            WM_QUERYENDSESSION => {
                stop_typing(true);
                with(|e| e.finish_corners(true));
                if with(|e| if e.tabs.len() > 1 { !e.at_risk().is_empty() } else { e.unsaved() }) == Some(true) {
                    let why = HSTRING::from(tr("Ảnh đang chú thích chưa lưu", "The annotated picture is not saved"));
                    let _ = ShutdownBlockReasonCreate(hwnd, &why);
                    return LRESULT(0);
                }
                return LRESULT(1);
            }
            WM_ENDSESSION if wp.0 == 0 => drop(ShutdownBlockReasonDestroy(hwnd)),
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => fit_typing(),
            WM_CLOSE => close(),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::End;

    #[test]
    fn tools_are_remembered_and_bad_files_ignored() {
        let mut s = default_styles();
        let i = Tool::Draw(Kind::Box).index();
        s[i] = Style { rgb: 0x123456, fill: Some(0xFF), width: 9, dash: 2, round: 12, opacity: 60, font: font_id("Arial"), ends: (End::Dot, End::Bar), ..Style::NEW };
        assert_eq!(parse_tools(&tools_text(Tool::Draw(Kind::Box), &s)), (Tool::Draw(Kind::Box), s));
        assert_eq!(parse_tools("99\nx,y\n4294967295,1,0\n82,-1,9,1"), (Tool::Draw(Kind::Arrow), default_styles()));
        assert_eq!(parse_tools(&tools_text(Tool::Crop, &s)).0, Tool::Select);
    }

    /// A text box stays a text box, whatever an old or broken file says.
    #[test]
    fn paired_tools_stay_apart() {
        let mut s = default_styles();
        for (i, t) in TOOLS.iter().enumerate() {
            assert!(t.0.kind().is_none_or(|k| Tool::of(k, &s[i]) == t.0), "{:?}", t.0);
        }
        s[Tool::Plate.index()].fill = None;
        s[Tool::Polygon.index()].closed = false;
        assert_eq!(parse_tools(&tools_text(Tool::Plate, &s)), (Tool::Plate, default_styles()));
    }

    #[test]
    fn every_property_can_be_set_and_read() {
        for p in STORED {
            let mut s = Style::NEW;
            p.set(&mut s, 1);
            let (low, high) = p.range().map_or((0, 1), |(a, b, _)| (a, b));
            assert_eq!(p.get(&s), 1.clamp(low, high), "{p:?}");
        }
    }

    #[test]
    fn crops_keep_their_proportions() {
        let all = Rect::new(0, 0, 1000, 500);
        assert_eq!(in_ratio((100, 100), (420, 120), (16, 9), &all), Rect::new(100, 100, 320, 180));
        assert_eq!(in_ratio((500, 400), (100, 390), (1, 1), &all), Rect::new(100, 0, 400, 400), "to the upper left");
        // Never outside the picture, whatever the mouse does.
        for to in [(5000, 200), (-900, 9000), (990, -4000), (0, 0)] {
            let r = in_ratio((700, 300), to, (4, 5), &all);
            assert!(r.x >= 0 && r.y >= 0 && r.right() <= 1000 && r.bottom() <= 500, "{r:?}");
            assert!((f64::from(r.w) / f64::from(r.h) - 0.8).abs() < 0.02, "{r:?}");
        }
    }
}
