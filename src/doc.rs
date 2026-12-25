//! The editor's document: annotations as objects that stay editable, the crop, and undo/redo.
//! No drawing and no windows here.

use crate::capture::Image;
use crate::geom::Rect;
use std::rc::Rc;

pub type Point = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Arrow,
    Line,
    /// Wide stroke that grows and gets stronger towards its end.
    Fancy,
    /// Corner by corner: open or closed, straight or smooth.
    Poly,
    Bracket,
    Box,
    Ellipse,
    Pen,
    /// Paints the background colour.
    Eraser,
    /// Freehand highlighter.
    Marker,
    Highlight,
    Text,
    /// Text with a pointer: `a` is the text, `b` the spot it talks about.
    Callout,
    /// Numbered circle. The number follows from the order of creation, so deleting one renumbers the rest.
    Step,
    /// Hides what is below for good.
    Blur,
    /// Darkens everything outside.
    Spotlight,
    /// Enlarges what is below, in place.
    Magnify,
    Picture,
    /// Not a shape: the fill tool, which has a colour and a tolerance like one.
    Bucket,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    None,
    Arrow,
    Open,
    Dot,
    Bar,
}

/// One set for all kinds; each uses the parts that make sense for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Line, or text.
    pub rgb: u32,
    pub fill: Option<u32>,
    /// Percent of the fill that covers what is below.
    pub cover: i32,
    pub width: i32,
    /// Percent.
    pub opacity: i32,
    pub shadow: bool,
    /// 0 solid, 1 dashes, 2 dots, 3 both.
    pub dash: u8,
    pub ends: (End, End),
    /// Corner radius; for a spotlight or magnifier anything above 0 means an ellipse.
    pub round: i32,
    /// Smooth corners, or a smooth instead of a blocky blur.
    pub smooth: bool,
    pub closed: bool,
    /// Index into `fonts`.
    pub font: u16,
    pub text_px: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// 0 left, 1 centre, 2 right.
    pub align: u8,
    /// Line distance in percent.
    pub spacing: i32,
    /// Outline around letters and lines; with a plate, its border.
    pub halo: Option<u32>,
    /// Steps show A B C.
    pub letters: bool,
    /// Blur: block size. Magnifier: percent. Spotlight: percent of darkness.
    pub amount: i32,
}

impl Style {
    pub const NEW: Self = Self {
        rgb: 0xE11D48,
        fill: None,
        cover: 100,
        width: 4,
        opacity: 100,
        shadow: false,
        dash: 0,
        ends: (End::None, End::None),
        round: 0,
        smooth: false,
        closed: false,
        font: 0,
        text_px: 24,
        bold: true,
        italic: false,
        underline: false,
        align: 0,
        spacing: 100,
        halo: None,
        letters: false,
        amount: 14,
    };

    /// A fill colour with its transparency in the top byte.
    pub fn wash(&self, rgb: u32) -> u32 {
        (((100 - self.cover.clamp(0, 100)) * 255 / 100) as u32) << 24 | rgb
    }

    pub fn step_radius(&self) -> i32 {
        (self.text_px * 7 / 10).max(6)
    }
}

/// Font names used so far; a style keeps only the number.
pub fn font_id(name: &str) -> u16 {
    let mut f = names();
    if let Some(i) = f.iter().position(|n| n == name) {
        return i as u16;
    }
    f.push(name.to_string());
    (f.len() - 1) as u16
}

pub fn font_name(id: u16) -> String {
    let f = names();
    f.get(id as usize).unwrap_or(&f[0]).clone()
}

fn names() -> std::sync::MutexGuard<'static, Vec<String>> {
    static NAMES: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| std::sync::Mutex::new(vec!["Segoe UI".into()])).lock().unwrap_or_else(|e| e.into_inner())
}

/// Inserted picture: 32-bit pixels, premultiplied. Shared, because undo keeps many copies of a document.
#[derive(Clone, Debug)]
pub struct Pixels(pub Rc<(Vec<u8>, i32, i32)>);

impl Pixels {
    /// Mirrored sideways if asked, then turned clockwise.
    pub fn turned(&self, quarters: u8, mirror: bool) -> Self {
        let (px, w, h) = &*self.0;
        let out = pixels::turn(px, *w as usize, *h as usize, quarters, mirror);
        Self(Rc::new(if quarters.is_multiple_of(2) { (out, *w, *h) } else { (out, *h, *w) }))
    }
}

/// A changed version of the captured picture. Shared, like `Pixels`.
#[derive(Clone)]
pub struct Sheet(pub Rc<Image>);

impl PartialEq for Sheet {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}

impl std::fmt::Debug for Sheet {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} x {}", self.0.w, self.0.h)
    }
}

impl PartialEq for Pixels {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}

/// Positions are pixels of the original picture, whatever the crop or zoom.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// Unique and increasing within a document.
    pub id: u32,
    pub kind: Kind,
    pub a: Point,
    pub b: Point,
    /// Pen and corner points; for lines one point the line bends through.
    pub points: Vec<Point>,
    pub picture: Option<Pixels>,
    pub text: String,
    /// Size of the text at 100%, measured when it was typed or restyled.
    pub extent: (i32, i32),
    pub style: Style,
}

/// Which edge a handle moves: -1 left or top, 1 right or bottom, 0 neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Edge(i32, i32),
    A,
    B,
    /// Middle of a line: bends it.
    Mid,
    Corner(usize),
}

/// Space between text and the edge of its plate.
pub const fn pad(px: i32) -> i32 {
    px / 3
}

impl Shape {
    pub fn new(kind: Kind, at: Point, style: Style) -> Self {
        Self { id: 0, kind, a: at, b: at, points: Vec::new(), picture: None, text: String::new(), extent: (0, 0), style }
    }

    /// Area between the two corners, for shapes that have corners.
    pub fn frame(&self) -> Rect {
        let (a, b) = (self.a, self.b);
        Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
    }

    /// Text with its plate.
    pub fn plate(&self) -> Rect {
        let p = if self.style.fill.is_some() || self.kind == Kind::Callout { pad(self.style.text_px) } else { 0 };
        Rect::new(self.a.0 - p, self.a.1 - p / 2, self.extent.0 + 2 * p, self.extent.1 + p)
    }

    /// Everything the shape covers, without line width.
    pub fn bounds(&self) -> Rect {
        match self.kind {
            Kind::Pen | Kind::Eraser | Kind::Marker | Kind::Poly | Kind::Arrow | Kind::Line | Kind::Fancy => {
                let points = self.path();
                let x = points.iter().map(|p| p.0);
                let y = points.iter().map(|p| p.1);
                let (x0, y0) = (x.clone().min().unwrap_or(0), y.clone().min().unwrap_or(0));
                Rect::new(x0, y0, x.max().unwrap_or(0) - x0, y.max().unwrap_or(0) - y0)
            }
            Kind::Text => self.plate(),
            Kind::Callout => {
                let p = self.plate();
                let (x0, y0) = (p.x.min(self.b.0), p.y.min(self.b.1));
                Rect::new(x0, y0, p.right().max(self.b.0) - x0, p.bottom().max(self.b.1) - y0)
            }
            Kind::Step => {
                let r = self.style.step_radius();
                Rect::new(self.a.0 - r, self.a.1 - r, 2 * r, 2 * r)
            }
            _ => self.frame(),
        }
    }

    pub fn is_line(&self) -> bool {
        matches!(self.kind, Kind::Arrow | Kind::Line | Kind::Fancy)
    }

    /// The line as short straight pieces, for lines and everything made of points.
    pub fn path(&self) -> Vec<Point> {
        self.exact_path().iter().map(|p| (p.0.round() as i32, p.1.round() as i32)).collect()
    }

    /// Not rounded, so curves have no ripples when drawn.
    pub fn exact_path(&self) -> Vec<(f64, f64)> {
        let whole = |p: &Point| (p.0 as f64, p.1 as f64);
        const STEPS: i32 = 32;
        if !self.is_line() {
            let mut p = self.points.clone();
            if self.kind == Kind::Poly && (self.style.closed || self.style.fill.is_some()) && p.len() > 2 {
                p.push(p[0]);
            }
            return p.iter().map(whole).collect();
        }
        let Some(m) = self.points.first() else { return vec![whole(&self.a), whole(&self.b)] };
        // Quadratic curve that passes through the middle point.
        let c = (2 * m.0 - (self.a.0 + self.b.0) / 2, 2 * m.1 - (self.a.1 + self.b.1) / 2);
        let at = |t: f64, a: i32, c: i32, b: i32| (1.0 - t) * (1.0 - t) * a as f64 + 2.0 * t * (1.0 - t) * c as f64 + t * t * b as f64;
        (0..=STEPS).map(|i| i as f64 / STEPS as f64).map(|t| (at(t, self.a.0, c.0, self.b.0), at(t, self.a.1, c.1, self.b.1))).collect()
    }

    pub fn has_text(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::Callout)
    }

    /// Too small to be meant.
    pub fn is_stray(&self) -> bool {
        let r = self.bounds();
        match self.kind {
            Kind::Arrow | Kind::Line | Kind::Fancy | Kind::Pen | Kind::Eraser | Kind::Marker | Kind::Poly | Kind::Bracket => r.w + r.h < 6,
            Kind::Step => false,
            Kind::Text | Kind::Callout => self.text.trim().is_empty(),
            _ => r.w < 4 || r.h < 4,
        }
    }

    pub fn shift(&mut self, dx: i32, dy: i32) {
        for p in [&mut self.a, &mut self.b].into_iter().chain(self.points.iter_mut()) {
            *p = (p.0 + dx, p.1 + dy);
        }
    }

    pub fn handles(&self) -> Vec<(Handle, Point)> {
        match self.kind {
            Kind::Arrow | Kind::Line | Kind::Fancy => {
                let mid = self.points.first().copied().unwrap_or(((self.a.0 + self.b.0) / 2, (self.a.1 + self.b.1) / 2));
                vec![(Handle::Mid, mid), (Handle::A, self.a), (Handle::B, self.b)]
            }
            Kind::Bracket => vec![(Handle::A, self.a), (Handle::B, self.b)],
            Kind::Poly => self.points.iter().enumerate().map(|(i, p)| (Handle::Corner(i), *p)).collect(),
            Kind::Callout => vec![(Handle::B, self.b)],
            Kind::Pen | Kind::Eraser | Kind::Marker | Kind::Text | Kind::Step => Vec::new(),
            _ => edges(&self.frame()),
        }
    }

    /// Moves one handle to `p`. `even` keeps lines at 45 degree steps and boxes square.
    pub fn drag_handle(&mut self, h: Handle, p: Point, even: bool) {
        match h {
            Handle::A => self.a = if even { snap(self.b, p) } else { p },
            Handle::B => self.b = if even && self.kind != Kind::Callout { snap(self.a, p) } else { p },
            Handle::Mid => {
                let c = ((self.a.0 + self.b.0) / 2, (self.a.1 + self.b.1) / 2);
                // Close to the straight line it becomes straight again.
                self.points = if (p.0 - c.0).abs() + (p.1 - c.1).abs() < 6 { Vec::new() } else { vec![p] };
            }
            Handle::Corner(i) => {
                if let Some(q) = self.points.get_mut(i) {
                    *q = p;
                }
            }
            Handle::Edge(..) => {
                let r = drag_edge(&self.frame(), h, p, even);
                (self.a, self.b) = ((r.x, r.y), (r.right(), r.bottom()));
            }
        }
    }

    /// Whether a click at `p` means this shape. Hollow shapes answer only on their line,
    /// so it stays possible to draw inside them.
    pub fn hit(&self, p: Point, reach: i32) -> bool {
        let near = reach + self.style.width / 2;
        match self.kind {
            Kind::Bracket => distance(p, self.a, self.b) <= near as f64 + 4.0,
            Kind::Poly if self.style.fill.is_some() => self.bounds().contains(p.0, p.1),
            Kind::Spotlight => {
                let r = self.frame();
                grown(&r, near).contains(p.0, p.1) && !grown(&r, -near).contains(p.0, p.1)
            }
            Kind::Arrow | Kind::Line | Kind::Fancy | Kind::Pen | Kind::Eraser | Kind::Marker | Kind::Poly => self.path().windows(2).any(|w| distance(p, w[0], w[1]) <= near as f64),
            Kind::Box if self.style.fill.is_none() => {
                let r = self.frame();
                grown(&r, near).contains(p.0, p.1) && !grown(&r, -near).contains(p.0, p.1)
            }
            Kind::Ellipse => {
                let r = self.frame();
                let inside = |r: Rect| {
                    let (rx, ry) = (r.w as f64 / 2.0, r.h as f64 / 2.0);
                    let (x, y) = (p.0 as f64 - r.x as f64 - rx, p.1 as f64 - r.y as f64 - ry);
                    rx > 0.0 && ry > 0.0 && (x / rx).powi(2) + (y / ry).powi(2) <= 1.0
                };
                inside(grown(&r, near)) && (self.style.fill.is_some() || !inside(grown(&r, -near)))
            }
            Kind::Callout => grown(&self.plate(), reach).contains(p.0, p.1) || distance(p, self.a, self.b) <= reach as f64,
            _ => grown(&self.bounds(), reach).contains(p.0, p.1),
        }
    }
}

pub fn edges(r: &Rect) -> Vec<(Handle, Point)> {
    let mut v = Vec::with_capacity(8);
    for y in -1..=1 {
        for x in -1..=1 {
            if (x, y) != (0, 0) {
                v.push((Handle::Edge(x, y), (r.x + r.w * (x + 1) / 2, r.y + r.h * (y + 1) / 2)));
            }
        }
    }
    v
}

pub fn drag_edge(r: &Rect, h: Handle, p: Point, even: bool) -> Rect {
    let Handle::Edge(hx, hy) = h else { return *r };
    let (mut l, mut t, mut rr, mut b) = (r.x, r.y, r.right(), r.bottom());
    match hx {
        -1 => l = p.0,
        1 => rr = p.0,
        _ => {}
    }
    match hy {
        -1 => t = p.1,
        1 => b = p.1,
        _ => {}
    }
    if even && hx != 0 && hy != 0 {
        let side = (rr - l).abs().max((b - t).abs());
        let (sx, sy) = (if rr < l { -side } else { side }, if b < t { -side } else { side });
        if hx > 0 { rr = l + sx } else { l = rr - sx }
        if hy > 0 { b = t + sy } else { t = b - sy }
    }
    Rect::new(l.min(rr), t.min(b), (rr - l).abs(), (b - t).abs())
}

/// Nearest point to `p` on a horizontal, vertical or diagonal line through `from`.
pub fn snap(from: Point, p: Point) -> Point {
    let (dx, dy) = ((p.0 - from.0) as f64, (p.1 - from.1) as f64);
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    let len = dx * angle.cos() + dy * angle.sin();
    (from.0 + (len * angle.cos()).round() as i32, from.1 + (len * angle.sin()).round() as i32)
}

/// Second corner that makes a square with `from`.
pub fn square(from: Point, p: Point) -> Point {
    let (dx, dy) = (p.0 - from.0, p.1 - from.1);
    let side = dx.abs().max(dy.abs());
    (from.0 + if dx < 0 { -side } else { side }, from.1 + if dy < 0 { -side } else { side })
}

fn grown(r: &Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by)
}

pub fn distance(p: Point, a: Point, b: Point) -> f64 {
    let (px, py) = ((p.0 - a.0) as f64, (p.1 - a.1) as f64);
    let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { ((px * dx + py * dy) / len2).clamp(0.0, 1.0) };
    (px - t * dx).hypot(py - t * dy)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    /// Same size as the first one.
    Size,
    FlipX,
    FlipY,
}

/// What the user sees and undo restores. Back to front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub shapes: Vec<Shape>,
    pub crop: Option<Rect>,
    /// The picture under the shapes, if it is no longer the captured one.
    pub sheet: Option<Sheet>,
}

impl Doc {
    pub fn index(&self, id: u32) -> Option<usize> {
        self.shapes.iter().position(|s| s.id == id)
    }

    pub fn get(&self, id: u32) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.id == id)
    }

    pub fn add(&mut self, mut s: Shape) -> u32 {
        s.id = self.shapes.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.shapes.push(s);
        self.shapes[self.shapes.len() - 1].id
    }

    pub fn hit(&self, p: Point, reach: i32) -> Option<u32> {
        self.shapes.iter().rev().find(|s| s.hit(p, reach)).map(|s| s.id)
    }

    /// Number shown in a step circle.
    pub fn step_number(&self, id: u32) -> usize {
        self.shapes.iter().filter(|s| s.kind == Kind::Step && s.id <= id).count()
    }

    pub fn delete(&mut self, ids: &[u32]) {
        self.shapes.retain(|s| !ids.contains(&s.id));
    }

    /// Copies the shapes a little to the side and returns the new ids.
    pub fn duplicate(&mut self, ids: &[u32], by: i32) -> Vec<u32> {
        let copies: Vec<Shape> = self.shapes.iter().filter(|s| ids.contains(&s.id)).cloned().collect();
        copies
            .into_iter()
            .map(|mut s| {
                s.shift(by, by);
                self.add(s)
            })
            .collect()
    }

    /// Lines the shapes up with the first one in `ids`; flips turn them within the area they cover together.
    pub fn align(&mut self, ids: &[u32], how: Align) {
        let Some(first) = ids.first().and_then(|id| self.get(*id)).map(Shape::bounds) else { return };
        // A blur stays on what it hides when a whole group moves.
        let moves = |s: &Shape| ids.contains(&s.id) && (ids.len() == 1 || s.kind != Kind::Blur);
        // Straight lines have no height or width of their own, and an empty area would not count.
        let solid = |r: Rect| Rect::new(r.x, r.y, r.w.max(1), r.h.max(1));
        let mut all = self.shapes.iter().filter(|s| moves(s)).fold(Rect::default(), |r, s| r.union(&solid(s.bounds())));
        if let [id] = ids {
            all = self.get(*id).map_or(all, Shape::bounds);
        }
        for s in self.shapes.iter_mut().filter(|s| moves(s)) {
            let b = s.bounds();
            let turn = |p: Point| if how == Align::FlipX { (2 * all.x + all.w - p.0, p.1) } else { (p.0, 2 * all.y + all.h - p.1) };
            match how {
                Align::Left => s.shift(first.x - b.x, 0),
                Align::Center => s.shift(first.x + first.w / 2 - b.x - b.w / 2, 0),
                Align::Right => s.shift(first.right() - b.right(), 0),
                Align::Top => s.shift(0, first.y - b.y),
                Align::Middle => s.shift(0, first.y + first.h / 2 - b.y - b.h / 2),
                Align::Bottom => s.shift(0, first.bottom() - b.bottom()),
                Align::Size if s.has_text() || s.is_line() || !s.points.is_empty() || matches!(s.kind, Kind::Step | Kind::Bracket) => {}
                Align::Size => (s.a, s.b) = ((b.x, b.y), (b.x + first.w, b.y + first.h)),
                Align::FlipX | Align::FlipY if s.has_text() || s.kind == Kind::Step => {
                    // Letters stay readable: only the place changes.
                    let c = (b.x + b.w / 2, b.y + b.h / 2);
                    let t = turn(c);
                    s.shift(t.0 - c.0, t.1 - c.1);
                }
                Align::FlipX | Align::FlipY => {
                    (s.a, s.b) = (turn(s.a), turn(s.b));
                    s.points.iter_mut().for_each(|p| *p = turn(*p));
                    if s.kind == Kind::Bracket {
                        // Its arms point to one side of the way from a to b.
                        std::mem::swap(&mut s.a, &mut s.b);
                    }
                    if s.kind == Kind::Picture {
                        let r = s.frame();
                        (s.a, s.b) = ((r.x, r.y), (r.right(), r.bottom()));
                        s.picture = s.picture.as_ref().map(|p| p.turned(if how == Align::FlipX { 0 } else { 2 }, true));
                    }
                }
            }
        }
    }

    /// Moves the shapes to the front or the back, keeping their order among themselves.
    pub fn restack(&mut self, ids: &[u32], front: bool) {
        let (mut picked, mut rest): (Vec<Shape>, Vec<Shape>) = self.shapes.drain(..).partition(|s| ids.contains(&s.id));
        if front {
            rest.append(&mut picked);
            self.shapes = rest;
        } else {
            picked.append(&mut rest);
            self.shapes = picked;
        }
    }
}

/// Undo and redo by keeping earlier documents; they are small.
#[derive(Default)]
pub struct History {
    past: Vec<Doc>,
    future: Vec<Doc>,
}

impl History {
    const DEPTH: usize = 300;
    /// Changed pictures are the only large part.
    const BYTES: usize = 300_000_000;

    /// Forgets the oldest step, but never the last one.
    pub fn forget(&mut self) -> bool {
        let more = self.past.len() > 1;
        if more {
            self.past.remove(0);
        }
        more
    }

    pub fn bytes(&self) -> usize {
        let mut last = None;
        let sheets = self.past.iter().filter_map(|d| d.sheet.as_ref());
        sheets.filter(|s| last.replace(Rc::as_ptr(&s.0)) != Some(Rc::as_ptr(&s.0))).map(|s| s.0.w as usize * s.0.h as usize * 4).sum()
    }

    /// Call with the state before a change. Does nothing if nothing changed.
    pub fn record(&mut self, before: Doc, now: &Doc) {
        if before == *now {
            return;
        }
        self.past.push(before);
        while self.past.len() > Self::DEPTH || (self.past.len() > 1 && self.bytes() > Self::BYTES) {
            self.past.remove(0);
        }
        self.future.clear();
    }

    pub fn undo(&mut self, now: &mut Doc) -> bool {
        step(&mut self.past, &mut self.future, now)
    }

    pub fn redo(&mut self, now: &mut Doc) -> bool {
        step(&mut self.future, &mut self.past, now)
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}

fn step(from: &mut Vec<Doc>, to: &mut Vec<Doc>, now: &mut Doc) -> bool {
    let Some(d) = from.pop() else { return false };
    to.push(std::mem::replace(now, d));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Style = Style::NEW;

    fn shape(kind: Kind, a: Point, b: Point) -> Shape {
        Shape { b, ..Shape::new(kind, a, RED) }
    }

    #[test]
    fn hollow_shapes_are_hit_on_the_line_only() {
        let mut r = shape(Kind::Box, (100, 100), (200, 180));
        assert!(r.hit((100, 140), 4) && r.hit((150, 183), 4));
        assert!(!r.hit((150, 140), 4), "drawing inside stays possible");
        r.style.fill = Some(0);
        assert!(r.hit((150, 140), 4));
        let e = shape(Kind::Ellipse, (0, 0), (100, 60));
        assert!(e.hit((50, 0), 3) && !e.hit((50, 30), 3) && !e.hit((2, 2), 3), "corners are outside an ellipse");
        let l = shape(Kind::Arrow, (0, 0), (100, 100));
        assert!(l.hit((50, 53), 4) && !l.hit((50, 70), 4) && !l.hit((120, 120), 4));
    }

    #[test]
    fn front_shape_is_hit_first_and_order_can_change() {
        let mut d = Doc::default();
        let a = d.add(shape(Kind::Blur, (0, 0), (50, 50)));
        let b = d.add(shape(Kind::Blur, (20, 20), (70, 70)));
        assert_eq!(d.hit((30, 30), 2), Some(b));
        d.restack(&[a], true);
        assert_eq!(d.hit((30, 30), 2), Some(a));
        d.restack(&[a], false);
        assert_eq!(d.hit((30, 30), 2), Some(b));
        assert_eq!(d.hit((300, 30), 2), None);
    }

    #[test]
    fn handles_resize_and_may_cross_over() {
        let mut r = shape(Kind::Box, (10, 10), (50, 40));
        r.drag_handle(Handle::Edge(1, 1), (80, 90), false);
        assert_eq!(r.frame(), Rect::new(10, 10, 70, 80));
        r.drag_handle(Handle::Edge(-1, 0), (100, 0), false);
        assert_eq!(r.frame(), Rect::new(80, 10, 20, 80), "left edge pulled past the right one");
        r.drag_handle(Handle::Edge(1, 1), (110, 60), true);
        assert_eq!(r.frame(), Rect::new(80, 10, 50, 50), "square with Shift");
        r.drag_handle(Handle::Edge(-1, -1), (100, 0), true);
        assert_eq!((r.frame().right(), r.frame().bottom()), (130, 60), "opposite corner stays");
        let mut l = shape(Kind::Line, (0, 0), (10, 0));
        l.drag_handle(Handle::B, (100, 8), true);
        assert_eq!(l.b, (100, 0));
        assert_eq!(snap((0, 0), (50, 46)), (48, 48));
        assert_eq!(square((10, 10), (0, 40)), (-20, 40));
    }

    #[test]
    fn steps_renumber_when_one_is_deleted() {
        let mut d = Doc::default();
        let ids: Vec<u32> = (0..4).map(|i| d.add(shape(Kind::Step, (i * 50, 0), (0, 0)))).collect();
        assert_eq!(d.step_number(ids[3]), 4);
        d.delete(&[ids[1]]);
        assert_eq!((d.step_number(ids[0]), d.step_number(ids[2]), d.step_number(ids[3])), (1, 2, 3));
        d.restack(&[ids[0]], true);
        assert_eq!(d.step_number(ids[0]), 1, "stacking order does not change numbers");
    }

    #[test]
    fn undo_and_redo_bring_back_every_kind_of_change() {
        let (mut d, mut h) = (Doc::default(), History::default());
        let mut states = vec![d.clone()];
        let mut edit = |d: &mut Doc, f: &dyn Fn(&mut Doc)| {
            let before = d.clone();
            f(d);
            h.record(before, d);
            states.push(d.clone());
        };
        edit(&mut d, &|d| {
            d.add(shape(Kind::Box, (0, 0), (9, 9)));
        });
        edit(&mut d, &|d| d.shapes[0].shift(5, 5));
        edit(&mut d, &|d| d.shapes[0].style.rgb = 0);
        edit(&mut d, &|d| {
            d.duplicate(&[1], 10);
        });
        edit(&mut d, &|d| d.crop = Some(Rect::new(0, 0, 5, 5)));
        edit(&mut d, &|d| d.delete(&[1, 2]));
        let unchanged = d.clone();
        h.record(unchanged, &d);
        for s in states.iter().rev().skip(1) {
            assert!(h.undo(&mut d));
            assert_eq!(d, *s);
        }
        assert!(!h.undo(&mut d) && !h.can_undo());
        for s in states.iter().skip(1) {
            assert!(h.redo(&mut d));
            assert_eq!(d, *s);
        }
        assert!(!h.can_redo());
        h.undo(&mut d);
        let before = d.clone();
        d.crop = None;
        h.record(before, &d);
        assert!(!h.can_redo(), "a new change drops the redone future");
    }

    #[test]
    fn a_line_bends_through_its_middle_and_straightens_again() {
        let mut l = shape(Kind::Arrow, (0, 0), (100, 0));
        l.drag_handle(Handle::Mid, (50, 40), false);
        assert_eq!(l.path()[16], (50, 40));
        assert_eq!((l.path()[0], l.path()[32]), ((0, 0), (100, 0)), "ends stay");
        assert!(l.hit((50, 41), 3) && !l.hit((50, 0), 3));
        l.drag_handle(Handle::Mid, (52, 1), false);
        assert!(l.points.is_empty());
    }

    #[test]
    fn shapes_line_up_with_the_first_one() {
        let mut d = Doc::default();
        let a = d.add(shape(Kind::Box, (10, 10), (50, 30)));
        let b = d.add(shape(Kind::Box, (100, 80), (110, 90)));
        d.align(&[a, b], Align::Right);
        assert_eq!(d.shapes[1].frame(), Rect::new(40, 80, 10, 10));
        d.align(&[a, b], Align::Size);
        assert_eq!(d.shapes[1].frame(), Rect::new(40, 80, 40, 20));
        let l = d.add(shape(Kind::Arrow, (0, 0), (30, 10)));
        d.align(&[l], Align::FlipX);
        assert_eq!((d.shapes[2].a, d.shapes[2].b), ((30, 0), (0, 10)));
        let flat = d.add(shape(Kind::Arrow, (100, 50), (200, 50)));
        d.align(&[flat], Align::FlipX);
        assert_eq!((d.shapes[3].a, d.shapes[3].b), ((200, 50), (100, 50)), "a level line stays where it is");
        let p = Pixels(Rc::new((vec![1, 1, 1, 1, 2, 2, 2, 2], 2, 1)));
        assert_eq!(p.turned(0, true).0 .0, [2, 2, 2, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn fonts_get_stable_numbers() {
        let a = font_id("Arial");
        assert_eq!((font_id("Arial"), font_name(a).as_str(), font_name(0).as_str()), (a, "Arial", "Segoe UI"));
        assert_eq!(font_name(9999), "Segoe UI");
    }

    #[test]
    fn stray_clicks_are_recognised() {
        assert!(shape(Kind::Arrow, (5, 5), (7, 6)).is_stray());
        assert!(!shape(Kind::Line, (5, 5), (5, 50)).is_stray(), "a straight line is fine");
        assert!(shape(Kind::Box, (5, 5), (5, 50)).is_stray());
        assert!(shape(Kind::Text, (5, 5), (5, 5)).is_stray());
        assert!(!shape(Kind::Step, (5, 5), (5, 5)).is_stray());
    }
}
