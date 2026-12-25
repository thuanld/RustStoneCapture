//! Draws annotations onto a picture, at any scale: the same code makes the saved result and the live view.

use crate::capture::Image;
use crate::doc::{distance, font_name, pad, Doc, End, Kind, Pixels, Point, Shape, Style};
use crate::geom::Rect;
use crate::win::{bgr, fill, to_win, wide, Gdi};
use std::sync::OnceLock;
use windows::core::{Result, PCWSTR};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, GetSystemMetrics, LoadCursorW, DI_NORMAL, IDC_ARROW, SM_CXCURSOR};
use windows::Win32::Graphics::GdiPlus::{
    DashStyleDash, DashStyleDashDot, DashStyleDot, FillModeAlternate, GdipAddPathArc, GdipAddPathBezier, GdipAddPathLine, GdipClosePathFigure, GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0,
    GdipCreateFromHDC, GdipCreateLineBrush, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics,
    GdipDeletePath, GdipDeletePen, GdipDisposeImage, GdipDrawCurve, GdipDrawEllipse, GdipDrawImageRectI, GdipDrawLines, GdipDrawPath, GdipDrawPolygon, GdipFillClosedCurve,
    GdipFillEllipse, GdipFillPath, GdipFillPolygon, GdipGetImageGraphicsContext, GdipGetImageHeight, GdipGetImageWidth, GdipSetPenDashStyle, GdipSetPenEndCap,
    GdipSetPenLineJoin, GdipSetPenStartCap, GdipSetSmoothingMode, GdipStartPathFigure, GdipTranslateWorldTransform, GdiplusStartup, GdiplusStartupInput,
    GpBitmap, GpBrush, GpGraphics, GpPath, GpPen, LineCapFlat, LineCapRound, LineJoinMiter, LineJoinRound, MatrixOrderPrepend, PointF,
    SmoothingModeAntiAlias, UnitPixel, WrapModeTileFlipXY,
};

/// Shapes as drawn, back to front, each with its step number.
pub type List = Vec<(Shape, usize)>;

pub fn list(doc: &Doc, skip: &[u32]) -> List {
    doc.shapes.iter().filter(|s| !skip.contains(&s.id)).map(|s| (s.clone(), doc.step_number(s.id))).collect()
}

/// Draws `area` of the picture with its annotations.
pub fn render(base: &Image, doc: &Doc, area: &Rect) -> Result<Image> {
    let mut out = Image::new(area.w, area.h)?;
    refresh(&mut out, base, &list(doc, &[]), area, *area)?;
    Ok(out)
}

/// Redraws the `dirty` part of a rendered `area`, both in picture positions. Returns what was really redrawn.
pub fn refresh(out: &mut Image, base: &Image, shapes: &List, area: &Rect, dirty: Rect) -> Result<Rect> {
    let mut d = dirty.intersect(area);
    if d.is_empty() {
        return Ok(d);
    }
    // A blur takes its colour from its surroundings and a magnifier reads what is below it: redone whole or not at all.
    loop {
        let mut more = d;
        for (s, _) in shapes.iter().filter(|s| matches!(s.0.kind, Kind::Blur | Kind::Magnify)) {
            let r = covers(s).intersect(area);
            if !r.intersect(&d).is_empty() {
                more = more.union(&r);
            }
        }
        if more == d {
            break;
        }
        d = more;
    }
    let clip = d.offset(-area.x, -area.y);
    // SAFETY: both DCs are valid; the clip region is removed again.
    unsafe {
        IntersectClipRect(out.dc(), clip.x, clip.y, clip.right(), clip.bottom());
        let copied = BitBlt(out.dc(), clip.x, clip.y, clip.w, clip.h, base.dc(), d.x, d.y, SRCCOPY);
        let v = View { shift: (-area.x, -area.y), scale: 1.0, limit: Rect::new(0, 0, area.w, area.h) };
        let lights: Vec<&Shape> = shapes.iter().map(|s| &s.0).filter(|s| s.kind == Kind::Spotlight).collect();
        for (s, n) in shapes.iter().filter(|s| !covers(&s.0).intersect(&d).is_empty()) {
            if s.kind == Kind::Spotlight {
                // All of them are holes in one curtain, drawn where the lowest one is.
                if lights.first().is_some_and(|f| f.id == s.id) {
                    curtain(out, &lights, &v, &clip);
                }
                continue;
            }
            draw(out, s, *n, &v, &clip);
        }
        SelectClipRgn(out.dc(), None);
        copied?;
    }
    Ok(d)
}

/// Every pixel a shape may touch or, for some kinds, depend on.
pub fn covers(s: &Shape) -> Rect {
    if s.kind == Kind::Spotlight {
        return Rect::new(-1_000_000, -1_000_000, 3_000_000, 3_000_000);
    }
    let mut by = s.style.width * 4 + 12;
    if matches!(s.kind, Kind::Pen | Kind::Eraser | Kind::Marker | Kind::Poly) {
        // The smooth curve swings out a little between distant points.
        by += s.points.windows(2).map(|w| (w[0].0 - w[1].0).abs().max((w[0].1 - w[1].1).abs())).max().unwrap_or(0) / 3;
        if let (Some(a), Some(b)) = (s.points.first(), s.points.last()) {
            by += (a.0 - b.0).abs().max((a.1 - b.1).abs()) / 3;
        }
    }
    if s.has_text() {
        by += s.style.text_px / 2;
    }
    match s.kind {
        // What they read around themselves.
        Kind::Blur => by = by.max(2 * s.style.amount.min(60) + 2),
        Kind::Magnify => by += s.frame().w.max(s.frame().h) / 2,
        _ => {}
    }
    if s.style.shadow {
        by += SHADOW_AT + 2 * SHADOW_SOFT + 2;
    }
    let r = s.bounds();
    Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by)
}

const SHADOW_AT: i32 = 3;
const SHADOW_SOFT: i32 = 3;

/// Area in which two lists look different.
pub fn difference(old: &List, new: &List) -> Rect {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[same..], &new[same..]);
    let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    let changed = old[..old.len() - tail].iter().chain(&new[..new.len() - tail]);
    changed.fold(Rect::default(), |r, s| r.union(&covers(&s.0)))
}

/// Maps picture positions to the target: `p * scale + shift`.
#[derive(Clone, Copy)]
pub struct View {
    pub shift: Point,
    pub scale: f64,
    /// Where the picture is in the target.
    pub limit: Rect,
}

impl View {
    pub fn at(&self, p: Point) -> Point {
        ((p.0 as f64 * self.scale).round() as i32 + self.shift.0, (p.1 as f64 * self.scale).round() as i32 + self.shift.1)
    }

    fn path(&self, s: &Shape) -> Vec<PointF> {
        let at = |v: f64, shift: i32| (v * self.scale) as f32 + shift as f32;
        s.exact_path().iter().map(|p| PointF { X: at(p.0, self.shift.0), Y: at(p.1, self.shift.1) }).collect()
    }

    pub fn len(&self, v: i32) -> i32 {
        ((v as f64 * self.scale).round() as i32).max(1)
    }

    pub fn rect(&self, r: &Rect) -> Rect {
        let (a, b) = (self.at((r.x, r.y)), self.at((r.right(), r.bottom())));
        Rect::new(a.0, a.1, b.0 - a.0, b.1 - a.1)
    }
}

/// `clip` limits the kinds that work on pixels directly; the others follow the clip region of the DC.
pub fn draw(out: &mut Image, s: &Shape, number: usize, v: &View, clip: &Rect) {
    let clip = clip.intersect(&Rect::new(0, 0, out.w, out.h));
    let frame = || v.rect(&s.frame());
    let w = out.w as usize;
    match s.kind {
        Kind::Blur => {
            let r = frame().intersect(&Rect::new(0, 0, out.w, out.h));
            mosaic(out.bits_mut(), w, &r, v.len(s.style.amount.clamp(4, 60)), s.style.smooth);
        }
        Kind::Highlight => multiply(out, &frame().intersect(&clip), s.style.rgb, None),
        Kind::Marker => {
            let Some(mut l) = layer_for(s, v, &clip, (out.w, out.h)) else { return };
            let path: Vec<PointF> = s.points.iter().map(|p| point(v.at(*p))).collect();
            Plus::layer(&mut l).stroke(&path, &Line { width: v.len(s.style.width) as f32, smooth: true, dash: 0, round: true }, 0);
            multiply(out, &l.r.intersect(&clip), s.style.rgb, Some(&l));
        }
        Kind::Spotlight => curtain(out, &[s], v, &clip),
        Kind::Magnify => magnify(out, s, v, &clip),
        Kind::Picture => {
            if let Some(p) = &s.picture {
                paste(out, p, &frame(), &clip, s.style.opacity);
            }
        }
        _ if s.style.opacity >= 100 && !s.style.shadow && s.style.halo.is_none() && s.style.dash == 0 => ink(&mut Canvas::Dc(out.dc()), s, number, v),
        _ => {
            for part in parts(s, v, &clip) {
                let Some(mut l) = layer_for(s, v, &part, (out.w, out.h)) else { continue };
                ink(&mut Canvas::Layer(&mut l), s, number, v);
                if s.style.shadow {
                    let at = v.len(SHADOW_AT);
                    blend(out, &l.shadow(v.len(SHADOW_SOFT)), (at, at), &part, s.style.opacity);
                }
                blend(out, &l, (0, 0), &part, s.style.opacity);
            }
        }
    }
}

/// Splits a large hollow shape into tiles and leaves out the empty ones: a frame around the whole picture
/// costs little more than its line.
fn parts(s: &Shape, v: &View, clip: &Rect) -> Vec<Rect> {
    // Smaller tiles waste less area but cost more GDI+ surfaces; 160 measured fastest.
    const TILE: i32 = 160;
    let all = v.rect(&covers(s)).intersect(clip);
    let hollow = s.style.fill.is_none() && matches!(s.kind, Kind::Box | Kind::Ellipse | Kind::Arrow | Kind::Line | Kind::Pen | Kind::Eraser | Kind::Poly);
    if !hollow || s.style.dash > 0 || all.area() < 2 * i64::from(TILE * TILE) {
        return vec![all];
    }
    // Everything a shape draws is this close to its line.
    let near = v.len(s.bounds().x - covers(s).x);
    let frame = v.rect(&s.frame());
    if s.kind == Kind::Box {
        let hole = Rect::new(frame.x + near, frame.y + near, frame.w - 2 * near, frame.h - 2 * near).intersect(&all);
        if hole.is_empty() {
            return vec![all];
        }
        let bands = [
            Rect::new(all.x, all.y, all.w, hole.y - all.y),
            Rect::new(all.x, hole.bottom(), all.w, all.bottom() - hole.bottom()),
            Rect::new(all.x, hole.y, hole.x - all.x, hole.h),
            Rect::new(hole.right(), hole.y, all.right() - hole.right(), hole.h),
        ];
        return bands.into_iter().filter(|b| !b.is_empty()).collect();
    }
    let path: Vec<Point> = s.path().iter().map(|p| v.at(*p)).collect();
    let used = |t: &Rect| match s.kind {
        Kind::Ellipse => {
            let (l, t, r, b) = (t.x - near, t.y - near, t.right() + near, t.bottom() + near);
            let inside = |x: i32, y: i32| {
                let (rx, ry) = (frame.w as f64 / 2.0, frame.h as f64 / 2.0);
                ((x as f64 - frame.x as f64 - rx) / rx).powi(2) + ((y as f64 - frame.y as f64 - ry) / ry).powi(2) < 1.0
            };
            !(inside(l, t) && inside(r, t) && inside(l, b) && inside(r, b))
        }
        _ => {
            let far = f64::from(near) + f64::from(TILE) * 0.71 + 1.0;
            let c = (t.x + t.w / 2, t.y + t.h / 2);
            path.windows(2).any(|w| distance(c, w[0], w[1]) <= far)
        }
    };
    let steps = |from: i32, to: i32| (from..to).step_by(TILE as usize);
    steps(all.y, all.bottom()).flat_map(|y| steps(all.x, all.right()).map(move |x| Rect::new(x, y, TILE, TILE).intersect(&all))).filter(used).collect()
}

/// A transparent picture of what a shape covers, as far as it can matter inside `clip`.
fn layer_for(s: &Shape, v: &View, clip: &Rect, size: Point) -> Option<Layer> {
    let by = v.len(SHADOW_AT) + 2 * v.len(SHADOW_SOFT) + 2;
    let grown = |r: &Rect| Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by);
    let (near, all) = (grown(clip), grown(&Rect::new(0, 0, size.0, size.1)));
    // GDI+ places dashes a little differently when a layer starts elsewhere, so theirs never depends on `clip`.
    let near = if s.style.dash > 0 { all } else { near };
    let r = v.rect(&covers(s)).intersect(&near);
    (!r.is_empty()).then(|| Layer { r, px: vec![0; r.w as usize * r.h as usize] })
}

/// Everything made of lines, areas and text.
fn ink(c: &mut Canvas, s: &Shape, number: usize, v: &View) {
    let st = &s.style;
    let (rgb, t) = (st.rgb, v.len(st.width) as f32);
    let line = Line { width: t, smooth: st.smooth, dash: st.dash, round: true };
    match s.kind {
        Kind::Arrow | Kind::Line => {
            let path = v.path(s);
            let g = c.plus();
            if s.kind == Kind::Arrow && st.dash == 0 && st.halo.is_none() && st.ends == (End::None, End::None) {
                g.polygon(&ribbon(&path, (t * 0.5, t), Some(t * 3.5 + 6.0)), rgb);
            } else {
                // An arrow always has its head; without one it would be a line.
                let ends = if s.kind == Kind::Arrow && st.ends.1 == End::None { (st.ends.0, End::Arrow) } else { st.ends };
                if let Some(rim) = st.halo {
                    g.line_with_ends(&path, &line, ends, rim, (t * 0.4).max(1.0));
                }
                g.line_with_ends(&path, &line, ends, rgb, 0.0);
            }
        }
        Kind::Fancy => {
            let path = v.path(s);
            let shape = ribbon(&path, (t * 0.6, t * 2.2), Some(t * 5.0 + 8.0));
            c.plus().gradient(&shape, path[0], path[path.len() - 1], rgb);
        }
        Kind::Poly => {
            let path = v.path(s);
            let g = c.plus();
            if let Some(f) = st.fill {
                g.area(&path, st.smooth, st.wash(f));
            }
            g.line_with_ends(&path, &line, if st.closed || st.fill.is_some() { (End::None, End::None) } else { st.ends }, rgb, 0.0);
        }
        Kind::Pen | Kind::Eraser => {
            let path: Vec<PointF> = s.points.iter().map(|p| point(v.at(*p))).collect();
            c.plus().stroke(&path, &Line { smooth: true, ..line }, rgb);
        }
        Kind::Bracket => {
            let (a, b) = (point(v.at(s.a)), point(v.at(s.b)));
            let len = (b.X - a.X).hypot(b.Y - a.Y).max(1.0);
            let arm = t * 2.0 + v.len(6) as f32;
            let (nx, ny) = ((b.Y - a.Y) / len * arm, -(b.X - a.X) / len * arm);
            let out = |p: PointF| PointF { X: p.X + nx, Y: p.Y + ny };
            c.plus().stroke(&[out(a), a, b, out(b)], &line, rgb);
        }
        Kind::Box | Kind::Ellipse => {
            let r = v.rect(&s.frame());
            let round = if s.kind == Kind::Ellipse { None } else { Some(if st.round > 0 { v.len(st.round) } else { 0 }) };
            c.plus().panel(&r, round, st.fill.map(|f| st.wash(f)), Some((rgb, &line)));
        }
        Kind::Text | Kind::Callout => text(c, s, v),
        Kind::Step => {
            let (p, r) = (v.at(s.a), v.len(st.step_radius()));
            let disc = |r: i32| Rect::new(p.0 - r, p.1 - r, 2 * r, 2 * r);
            let g = c.plus();
            // A thin light ring keeps it visible on any background.
            g.panel(&disc(r + (r / 9).max(1)), None, Some(contrast(rgb)), None);
            g.panel(&disc(r), None, Some(rgb), None);
            drop(g);
            let words = label(number, st.letters);
            let px = r * if words.len() > 2 { 8 } else { 12 } / 10;
            c.write(&text_font(px, st), contrast(rgb), &disc(r), DT_CENTER | DT_VCENTER | DT_SINGLELINE, &words, None);
        }
        _ => {}
    }
}

/// 1, 2, 3 or A, B, ... Z, AA.
pub fn label(mut n: usize, letters: bool) -> String {
    if !letters {
        return n.to_string();
    }
    let mut s = String::new();
    while n > 0 {
        s.insert(0, (b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    s
}

/// Black or white, whichever reads better on the colour.
pub fn contrast(rgb: u32) -> u32 {
    let luma = (rgb >> 16 & 255) * 299 + (rgb >> 8 & 255) * 587 + (rgb & 255) * 114;
    if luma > 160_000 { 0x1F1F1F } else { 0xFFFFFF }
}

/// Plate and letters. A callout without its own fill uses the line colour as plate.
pub fn text_colors(s: &Shape) -> (Option<u32>, u32) {
    match (s.style.fill, s.kind) {
        (None, Kind::Callout) => (Some(s.style.rgb), contrast(s.style.rgb)),
        (f, _) => (f, s.style.rgb),
    }
}

fn text(c: &mut Canvas, s: &Shape, v: &View) {
    let st = &s.style;
    let px = v.len(st.text_px);
    let (plate, rgb) = text_colors(s);
    if let Some(color) = plate {
        let r = v.rect(&s.plate());
        let g = c.plus();
        let tail = if s.kind == Kind::Callout { tail_points(&r, v.at(s.b), pad(px) * 2) } else { None };
        let round = if st.round > 0 { v.len(st.round) } else { pad(px) };
        if let Some(edge) = st.halo {
            // All of the border first, so plate and tail become one outline.
            let t = v.len(2);
            if let Some([a, b, c]) = tail {
                g.stroke(&[a, b, c, a], &Line { width: 2.0 * t as f32, smooth: false, dash: 0, round: true }, edge);
            }
            let out = Rect::new(r.x - t, r.y - t, r.w + 2 * t, r.h + 2 * t);
            g.panel(&out, Some((round + t).min(out.h / 2)), Some(edge), None);
        }
        if let Some(p) = tail {
            g.polygon(&p, color);
        }
        g.panel(&r, Some(round.min(r.h / 2)), Some(color), None);
    }
    let f = text_font(px, st);
    let at = v.at(s.a);
    let step = (line_height(&f) * st.spacing + 50) / 100;
    // On a plate the second colour is the border of the plate.
    let halo = st.halo.filter(|_| plate.is_none()).map(|h| (h, (px / 12).max(1)));
    let flags = [DT_LEFT, DT_CENTER, DT_RIGHT][st.align.min(2) as usize] | DT_NOCLIP | DT_EXPANDTABS | DT_SINGLELINE;
    for (i, l) in lines(&s.text).enumerate() {
        c.write(&f, rgb, &Rect::new(at.0, at.1 + i as i32 * step, v.len(s.extent.0), step), flags, l, halo);
    }
}

fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.split('\n').map(|l| l.trim_end_matches('\r'))
}

fn line_height(f: &Gdi) -> i32 {
    let mut m = TEXTMETRICW::default();
    // SAFETY: the screen DC is released and its font restored.
    unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, f.0);
        let _ = GetTextMetricsW(dc, &mut m);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
    }
    m.tmHeight
}

/// Size of a text at 100%.
pub fn measure(s: &str, st: &Style) -> (i32, i32) {
    if s.is_empty() {
        return (0, 0);
    }
    let f = text_font(st.text_px, st);
    let high = line_height(&f);
    let (mut wide, mut n) = (0, 0);
    // SAFETY: the screen DC is released and its font restored.
    unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, f.0);
        for l in lines(s) {
            let mut r = Default::default();
            let mut w: Vec<u16> = l.encode_utf16().collect();
            if !w.is_empty() {
                DrawTextW(dc, &mut w, &mut r, DT_CALCRECT | DT_NOPREFIX | DT_EXPANDTABS | DT_SINGLELINE);
            }
            wide = wide.max(r.right);
            n += 1;
        }
        SelectObject(dc, old);
        ReleaseDC(None, dc);
    }
    (wide, high + (n - 1) * ((high * st.spacing + 50) / 100))
}

pub fn text_font(px: i32, st: &Style) -> Gdi {
    let face = wide(&font_name(st.font));
    let weight = if st.bold { 600 } else { 400 };
    // Grey smoothing: colour fringes would look wrong in a saved picture.
    // SAFETY: `face` is null-terminated and outlives the call.
    let f = unsafe {
        CreateFontW(
            -px.max(1), 0, 0, 0, weight, st.italic.into(), st.underline.into(), 0, DEFAULT_CHARSET.0.into(), 0, 0,
            ANTIALIASED_QUALITY.0.into(), 0, PCWSTR(face.as_ptr()),
        )
    };
    Gdi(f.into())
}

pub fn outline(dc: HDC, r: &Rect, t: i32, rgb: u32) {
    let t = t.min(r.w / 2 + 1).min(r.h / 2 + 1).max(1);
    for s in [Rect::new(r.x, r.y, r.w, t), Rect::new(r.x, r.bottom() - t, r.w, t), Rect::new(r.x, r.y, t, r.h), Rect::new(r.right() - t, r.y, t, r.h)] {
        fill(dc, &s, rgb);
    }
}

// ---- geometry ----

fn point(p: Point) -> PointF {
    PointF { X: p.0 as f32, Y: p.1 as f32 }
}

/// Outline of a stroke along `path` whose width goes from `w.0` to `w.1`, with an arrow head of the given length.
fn ribbon(path: &[PointF], w: (f32, f32), head: Option<f32>) -> Vec<PointF> {
    let mut at = vec![0.0f32];
    for p in path.windows(2) {
        at.push(at[at.len() - 1] + (p[1].X - p[0].X).hypot(p[1].Y - p[0].Y));
    }
    let len = at[at.len() - 1];
    if len < 2.0 {
        return Vec::new();
    }
    let head = head.unwrap_or(0.0).min(len * 0.6);
    let neck = len - head;
    // Position and direction at a distance along the path.
    let find = |d: f32| {
        let i = (1..at.len() - 1).find(|&i| at[i] >= d).unwrap_or(at.len() - 1);
        let (a, b, l) = (path[i - 1], path[i], (at[i] - at[i - 1]).max(1e-3));
        let (ux, uy) = ((b.X - a.X) / l, (b.Y - a.Y) / l);
        (PointF { X: a.X + ux * (d - at[i - 1]), Y: a.Y + uy * (d - at[i - 1]) }, ux, uy)
    };
    let side = |d: f32, by: f32| {
        let (p, ux, uy) = find(d);
        PointF { X: p.X - uy * by, Y: p.Y + ux * by }
    };
    let stops: Vec<f32> = std::iter::once(0.0).chain(at[1..].iter().copied().filter(|d| *d < neck - 0.5)).chain([neck]).collect();
    let half = |d: f32| (w.0 + (w.1 - w.0) * d / neck.max(1.0)) / 2.0;
    let mut out: Vec<PointF> = stops.iter().map(|&d| side(d, half(d))).collect();
    if head > 0.0 {
        // The head points from the neck to the tip, also on a bend.
        let (n, tip) = (find(neck).0, path[path.len() - 1]);
        let l = (tip.X - n.X).hypot(tip.Y - n.Y).max(1e-3);
        let (ux, uy) = ((tip.X - n.X) / l, (tip.Y - n.Y) / l);
        let s = (head * 0.45).max(half(neck));
        out.extend([PointF { X: n.X - uy * s, Y: n.Y + ux * s }, tip, PointF { X: n.X + uy * s, Y: n.Y - ux * s }]);
    }
    out.extend(stops.iter().rev().map(|&d| side(d, -half(d))));
    out
}

/// Triangle from the middle of a plate to the spot it points at.
fn tail_points(plate: &Rect, to: Point, width: i32) -> Option<[PointF; 3]> {
    if plate.contains(to.0, to.1) {
        return None;
    }
    let (cx, cy) = ((plate.x + plate.w / 2) as f32, (plate.y + plate.h / 2) as f32);
    let (dx, dy) = (to.0 as f32 - cx, to.1 as f32 - cy);
    let len = dx.hypot(dy).max(1.0);
    let half = (width as f32).min(plate.h as f32 / 2.0).max(3.0);
    let (sx, sy) = (-dy / len * half, dx / len * half);
    Some([PointF { X: cx + sx, Y: cy + sy }, point(to), PointF { X: cx - sx, Y: cy - sy }])
}

// ---- layers ----

/// Premultiplied 32-bit pixels, transparent at first.
struct Layer {
    r: Rect,
    px: Vec<u32>,
}

impl Layer {
    fn row(&self, y: i32) -> &[u32] {
        &self.px[((y - self.r.y) * self.r.w) as usize..][..self.r.w as usize]
    }

    /// Soft black copy.
    fn shadow(&self, by: i32) -> Layer {
        Layer { r: self.r, px: pixels::shadow(&self.px, self.r.w as usize, by as usize) }
    }
}

fn blend(out: &mut Image, l: &Layer, by: Point, clip: &Rect, percent: i32) {
    let r = l.r.offset(by.0, by.1).intersect(clip);
    let w = out.w as usize;
    let bits = out.bits_mut();
    for y in r.y..r.bottom() {
        let from = &l.row(y - by.1)[(r.x - by.0 - l.r.x) as usize..][..r.w as usize];
        pixels::over(&mut bits[(y as usize * w + r.x as usize) * 4..][..r.w as usize * 4], from, percent as u32);
    }
}

/// Where vector shapes and letters go.
enum Canvas<'a> {
    Dc(HDC),
    Layer(&'a mut Layer),
}

impl Canvas<'_> {
    fn plus(&mut self) -> Plus {
        match self {
            Self::Dc(dc) => Plus::on(*dc),
            Self::Layer(l) => Plus::layer(l),
        }
    }

    fn write(&mut self, f: &Gdi, rgb: u32, r: &Rect, flags: DRAW_TEXT_FORMAT, s: &str, halo: Option<(u32, i32)>) {
        let mut w: Vec<u16> = s.encode_utf16().collect();
        if w.is_empty() {
            return;
        }
        let mut put = |dc: HDC, rgb: u32, r: &Rect| {
            // SAFETY: valid DC and font; the previous font is restored.
            unsafe {
                let old = SelectObject(dc, f.0);
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, bgr(rgb));
                DrawTextW(dc, &mut w, &mut to_win(r), flags | DT_NOPREFIX);
                SelectObject(dc, old);
            }
        };
        let l = match self {
            Self::Dc(dc) => return put(*dc, rgb, r),
            Self::Layer(l) => l,
        };
        // GDI knows no transparency: white letters on black give the coverage of each pixel.
        let by = r.h + halo.map_or(0, |h| h.1);
        let part = Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by).intersect(&l.r);
        let grown = halo.map_or(0, |h| h.1);
        let area = Rect::new(part.x - grown, part.y - grown, part.w + 2 * grown, part.h + 2 * grown);
        let Ok(mask) = Image::new(area.w, area.h) else { return };
        if part.is_empty() {
            return;
        }
        put(mask.dc(), 0xFFFFFF, &r.offset(-area.x, -area.y));
        let cover: Vec<u8> = mask.bits().chunks_exact(4).map(|p| p[1]).collect();
        let mw = area.w as usize;
        let mut lay = |rgb: u32, get: &dyn Fn(usize, usize) -> u8| {
            for y in 0..part.h as usize {
                let row = (part.y - l.r.y) as usize + y;
                let start = row * l.r.w as usize + (part.x - l.r.x) as usize;
                for (x, d) in l.px[start..][..part.w as usize].iter_mut().enumerate() {
                    let a = u32::from(get(x + grown as usize, y + grown as usize));
                    if a > 0 {
                        let left = 255 - a;
                        let mix = |shift: u32, s: u32| ((s * a + (*d >> shift & 255) * left + 127) / 255) << shift;
                        *d = mix(24, 255) | mix(16, rgb >> 16 & 255) | mix(8, rgb >> 8 & 255) | mix(0, rgb & 255);
                    }
                }
            }
        };
        if let Some((color, g)) = halo {
            // Distance to the nearest ink: first within each column, then across.
            let far = g + 2;
            let mut down = vec![far; cover.len()];
            for i in 0..cover.len() {
                let above = if i >= mw { down[i - mw] + 1 } else { far };
                down[i] = if cover[i] > 90 { 0 } else { above.min(far) };
            }
            for i in (0..cover.len().saturating_sub(mw)).rev() {
                down[i] = down[i].min(down[i + mw] + 1);
            }
            lay(color, &|x, y| {
                let row = &down[y * mw..][..mw];
                let near = (x.saturating_sub(g as usize)..(x + g as usize + 1).min(mw)).map(|i| {
                    let d = i as i32 - x as i32;
                    d * d + row[i] * row[i]
                });
                let d = (near.min().unwrap_or(far * far) as f32).sqrt();
                (((g as f32 + 1.0 - d) * 255.0).clamp(0.0, 255.0) as u8).max(cover[y * mw + x])
            });
        }
        lay(rgb, &|x, y| cover[y * mw + x]);
    }
}

// ---- pixels ----

/// Like a real marker: white takes the colour, black text stays black.
fn multiply(out: &mut Image, r: &Rect, rgb: u32, mask: Option<&Layer>) {
    let w = out.w as usize;
    let ink = [rgb & 255, rgb >> 8 & 255, rgb >> 16 & 255];
    let bits = out.bits_mut();
    for y in r.y..r.bottom() {
        let row = bits[(y as usize * w + r.x as usize) * 4..][..r.w as usize * 4].chunks_exact_mut(4);
        for (x, p) in row.enumerate() {
            let a = mask.map_or(255, |m| m.row(y)[(r.x - m.r.x) as usize + x] >> 24);
            for c in 0..3 {
                let full = 255 * 255 - (255 - ink[c]) * a;
                p[c] = (u32::from(p[c]) * full / (255 * 255)) as u8;
            }
        }
    }
}

/// Darkens everything outside the given frames.
pub fn curtain(out: &mut Image, lights: &[&Shape], v: &View, clip: &Rect) {
    let w = out.w as usize;
    let keep = 100 - lights.first().map_or(50, |l| l.style.amount.clamp(10, 95)) as u32;
    let frames: Vec<(Rect, bool)> = lights.iter().map(|l| (v.rect(&l.frame()), l.style.round > 0)).collect();
    let bits = out.bits_mut();
    for y in clip.y..clip.bottom() {
        // Lit stretches of this row.
        let lit: Vec<(i32, i32)> = frames.iter().filter(|(r, _)| y >= r.y && y < r.bottom()).map(|(r, oval)| if *oval { chord(r, y) } else { (r.x, r.right()) }).collect();
        pixels::dim(&mut bits[(y as usize * w + clip.x as usize) * 4..][..clip.w as usize * 4], clip.x, keep, &lit);
    }
}

/// Part of row `y` inside the ellipse that fills `r`.
fn chord(r: &Rect, y: i32) -> (i32, i32) {
    let (rx, ry) = (r.w as f64 / 2.0, r.h as f64 / 2.0);
    let dy = (y as f64 + 0.5 - r.y as f64 - ry) / ry.max(0.5);
    let half = rx * (1.0 - dy * dy).max(0.0).sqrt();
    ((r.x as f64 + rx - half).round() as i32, (r.x as f64 + rx + half).round() as i32)
}

/// Shows the middle of its frame larger, with a border.
fn magnify(out: &mut Image, s: &Shape, v: &View, clip: &Rect) {
    let r = v.rect(&s.frame());
    let all = Rect::new(0, 0, out.w, out.h).intersect(&v.limit);
    let seen = r.intersect(&all);
    if seen.w < 4 || seen.h < 4 {
        return;
    }
    let k = s.style.amount.clamp(110, 800) as f64 / 100.0;
    let (sw, sh) = (((r.w as f64 / k) as i32).max(1), ((r.h as f64 / k) as i32).max(1));
    let from = Rect::new(r.x + (r.w - sw) / 2, r.y + (r.h - sh) / 2, sw, sh).moved_inside(&all).intersect(&all);
    let w = out.w as usize;
    let copy: Vec<u8> = {
        let bits = out.bits_mut();
        (from.y..from.bottom()).flat_map(|y| bits[(y as usize * w + from.x as usize) * 4..][..from.w as usize * 4].iter().copied()).collect()
    };
    // Filling the whole frame, even where rounding made the source a little small.
    let k = (r.w as f64 / from.w as f64).max(r.h as f64 / from.h as f64);
    let part = seen.intersect(clip);
    let oval = s.style.round > 0;
    let mut lens = vec![0u8; part.w as usize * part.h as usize * 4];
    pixels::scale((&copy, from.w), (&mut lens, part.w), &pixels::Part { x: 0, y: 0, w: part.w, h: part.h }, (r.x - part.x, r.y - part.y), k);
    let bits = out.bits_mut();
    for y in part.y..part.bottom() {
        let (a, b) = if oval { chord(&r, y) } else { (r.x, r.right()) };
        let (a, b) = (a.max(part.x), b.min(part.right()));
        if a < b {
            let n = (b - a) as usize * 4;
            let start = ((y - part.y) * part.w + a - part.x) as usize * 4;
            bits[(y as usize * w + a as usize) * 4..][..n].copy_from_slice(&lens[start..][..n]);
        }
    }
    let line = Line { width: v.len(s.style.width) as f32, smooth: false, dash: 0, round: true };
    Plus::on(out.dc()).panel(&r, if oval { None } else { Some(0) }, None, Some((s.style.rgb, &line)));
}

fn paste(out: &mut Image, p: &Pixels, to: &Rect, clip: &Rect, percent: i32) {
    let (px, w, h) = &*p.0;
    let r = to.intersect(clip);
    if r.is_empty() || *w <= 0 || *h <= 0 {
        return;
    }
    let ow = out.w as usize;
    let bits = out.bits_mut();
    for y in r.y..r.bottom() {
        // Average of the source pixels under each target pixel, at least one.
        let span = |p: i32, start: i32, len: i32, n: i32| {
            let a = ((p - start) as i64 * n as i64 / len as i64) as i32;
            (a, (((p - start + 1) as i64 * n as i64 / len as i64) as i32).clamp(a + 1, n.max(a + 1)))
        };
        let (y0, y1) = span(y, to.y, to.h, *h);
        for (x, d) in (r.x..).zip(bits[(y as usize * ow + r.x as usize) * 4..][..r.w as usize * 4].chunks_exact_mut(4)) {
            let (x0, x1) = span(x, to.x, to.w, *w);
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for q in px[((sy * w + x0) * 4) as usize..][..((x1 - x0) * 4) as usize].chunks_exact(4) {
                    (0..4).for_each(|c| sum[c] += u32::from(q[c]));
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let [b, g, r, a] = sum.map(|s| s / n);
            pixels::over(d, &[a << 24 | r << 16 | g << 8 | b], percent as u32);
        }
    }
}

/// Covers an area with a pattern that is made only from the pixels around it. Averages of the hidden pixels
/// themselves would let short numbers be worked out again by trying every possibility.
fn mosaic(bits: &mut [u8], w: usize, r: &Rect, block: i32, smooth: bool) {
    if r.is_empty() {
        return;
    }
    let all = Rect::new(0, 0, w as i32, (bits.len() / 4 / w) as i32);
    let get = |bits: &[u8], x: i32, y: i32| {
        all.contains(x, y).then(|| {
            let p = &bits[(y as usize * w + x as usize) * 4..][..3];
            [i32::from(p[0]), i32::from(p[1]), i32::from(p[2])]
        })
    };
    let mean = |v: &mut dyn Iterator<Item = [i32; 3]>| {
        let (mut s, mut n) = ([0i64; 3], 0i64);
        v.for_each(|p| {
            (0..3).for_each(|c| s[c] += i64::from(p[c]));
            n += 1;
        });
        (n > 0).then(|| s.map(|s| (s / n) as i32))
    };
    // Averages of the ring around the area: all of it, and its stretches along each side.
    let side = |bits: &[u8], from: i32, to: i32, line: i32, across: bool| {
        mean(&mut (from..to).filter_map(|i| if across { get(bits, i, line) } else { get(bits, line, i) }))
    };
    let whole = mean(&mut [side(bits, r.x, r.right(), r.y - 1, true), side(bits, r.x, r.right(), r.bottom(), true), side(bits, r.y, r.bottom(), r.x - 1, false), side(bits, r.y, r.bottom(), r.right(), false)].into_iter().flatten());
    let base = whole.unwrap_or([128; 3]);
    let reach = 2 * block;
    let across = |bits: &[u8], line: i32| -> Vec<[i32; 3]> { (r.x..r.right()).map(|x| side(bits, x - reach, x + reach, line, true).unwrap_or(base)).collect() };
    let down = |bits: &[u8], line: i32| -> Vec<[i32; 3]> { (r.y..r.bottom()).map(|y| side(bits, y - reach, y + reach, line, false).unwrap_or(base)).collect() };
    let edges = smooth.then(|| (across(bits, r.y - 1), across(bits, r.bottom()), down(bits, r.x - 1), down(bits, r.right())));
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let color = if let Some((top, bottom, left, right)) = &edges {
                // Each side counts more the closer it is.
                let (i, j) = ((x - r.x) as usize, (y - r.y) as usize);
                let near = [y - r.y, r.bottom() - 1 - y, x - r.x, r.right() - 1 - x].map(|d| 4096 / (d + 8));
                let sum: i32 = near.iter().sum();
                std::array::from_fn(|c| (top[i][c] * near[0] + bottom[i][c] * near[1] + left[j][c] * near[2] + right[j][c] * near[3]) / sum)
            } else {
                // A fixed pattern of lighter and darker blocks.
                let (bx, by) = (((x - r.x) / block) as u32, ((y - r.y) / block) as u32);
                let mut k = bx.wrapping_mul(374_761_393) ^ by.wrapping_mul(668_265_263);
                k = (k ^ k >> 13).wrapping_mul(1_274_126_177);
                let tone = (k >> 16) as i32 % 70;
                base.map(|b| if b > 127 { b - tone } else { b + tone })
            };
            let p = &mut bits[(y as usize * w + x as usize) * 4..][..3];
            (0..3).for_each(|c| p[c] = color[c].clamp(0, 255) as u8);
        }
    }
}

// ---- pictures to insert ----

/// Reads a picture file; `name` is null-terminated.
pub fn load_picture(name: &[u16]) -> Option<Pixels> {
    Plus::start();
    let mut b = std::ptr::null_mut();
    // SAFETY: the name is null-terminated; the bitmap is released below.
    unsafe {
        GdipCreateBitmapFromFile(PCWSTR(name.as_ptr()), &mut b);
        if b.is_null() {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        GdipGetImageWidth(b.cast(), &mut w);
        GdipGetImageHeight(b.cast(), &mut h);
        let fits = w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 100_000_000;
        // A failed allocation would end the program with everything in it, so see first whether there is room.
        let room = Vec::<u8>::new().try_reserve_exact(w as usize * h as usize * 12).is_ok();
        let p = (fits && room).then(|| {
            let mut l = Layer { r: Rect::new(0, 0, w as i32, h as i32), px: vec![0; w as usize * h as usize] };
            GdipDrawImageRectI(Plus::layer(&mut l).0, b.cast(), 0, 0, w as i32, h as i32);
            Pixels(std::rc::Rc::new((l.px.iter().flat_map(|p| p.to_le_bytes()).collect(), w as i32, h as i32)))
        });
        GdipDisposeImage(b.cast());
        p
    }
}

/// The normal mouse pointer at twice its size.
pub fn pointer() -> Option<Pixels> {
    // SAFETY: a shared system cursor; the DCs belong to the two pictures.
    let on = |back: u32| unsafe {
        let side = 2 * GetSystemMetrics(SM_CXCURSOR);
        let i = Image::new(side, side).ok()?;
        fill(i.dc(), &Rect::new(0, 0, side, side), back);
        DrawIconEx(i.dc(), 0, 0, LoadCursorW(None, IDC_ARROW).ok()?, side, side, 0, None, DI_NORMAL).ok()?;
        Some(i)
    };
    // What shows through differs between a black and a white background; that is the transparency.
    let (black, white) = (on(0)?, on(0xFFFFFF)?);
    let px = black.bits().chunks_exact(4).zip(white.bits().chunks_exact(4)).flat_map(|(b, w)| [b[0], b[1], b[2], 255 - w[1].saturating_sub(b[1])]);
    Some(Pixels(std::rc::Rc::new((px.collect(), black.w, black.h))))
}

// ---- GDI+ ----

pub struct Line {
    pub width: f32,
    pub smooth: bool,
    pub dash: u8,
    pub round: bool,
}

/// GDI+ surface with smooth edges. Loaded only when something needs it.
pub struct Plus(*mut GpGraphics, *mut GpBitmap);

/// PixelFormat32bppPARGB
const PREMULTIPLIED: i32 = 0xE200B;

impl Plus {
    fn start() {
        static STARTED: OnceLock<usize> = OnceLock::new();
        STARTED.get_or_init(|| {
            let mut token = 0;
            let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
            // SAFETY: GDI+ stays started until the process ends.
            unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
            token
        });
    }

    pub fn on(dc: HDC) -> Self {
        Self::start();
        let mut g = std::ptr::null_mut();
        // SAFETY: the surface is deleted in Drop. On failure `g` stays null, which every GDI+ function rejects.
        unsafe {
            GdipCreateFromHDC(dc, &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        }
        Self(g, std::ptr::null_mut())
    }

    /// The caller drops the surface before it touches the pixels of the layer again.
    fn layer(l: &mut Layer) -> Self {
        Self::start();
        let (mut b, mut g) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: the pixels outlive the surface, see above; both objects are deleted in Drop.
        unsafe {
            GdipCreateBitmapFromScan0(l.r.w, l.r.h, l.r.w * 4, PREMULTIPLIED, Some(l.px.as_mut_ptr().cast_const().cast()), &mut b);
            GdipGetImageGraphicsContext(b.cast(), &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipTranslateWorldTransform(g, -l.r.x as f32, -l.r.y as f32, MatrixOrderPrepend);
        }
        Self(g, b)
    }

    /// The top byte of a colour is how much shows through, so plain 0xRRGGBB is solid.
    fn brush(&self, rgb: u32, f: impl FnOnce(*mut GpBrush)) {
        let mut b = std::ptr::null_mut();
        // SAFETY: created and deleted here.
        unsafe {
            GdipCreateSolidFill(0xFF00_0000 ^ rgb, &mut b);
            f(b.cast());
            GdipDeleteBrush(b.cast());
        }
    }

    fn pen(&self, rgb: u32, l: &Line, f: impl FnOnce(*mut GpPen)) {
        let mut p = std::ptr::null_mut();
        let cap = if l.round && l.dash == 0 { LineCapRound } else { LineCapFlat };
        // SAFETY: created and deleted here.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | rgb, l.width, UnitPixel, &mut p);
            GdipSetPenStartCap(p, cap);
            GdipSetPenEndCap(p, cap);
            GdipSetPenLineJoin(p, if l.round { LineJoinRound } else { LineJoinMiter });
            if let Some(d) = [DashStyleDash, DashStyleDot, DashStyleDashDot].get((l.dash as usize).wrapping_sub(1)) {
                GdipSetPenDashStyle(p, *d);
            }
            f(p);
            GdipDeletePen(p);
        }
    }

    fn polygon(&self, points: &[PointF], rgb: u32) {
        // SAFETY: the slice outlives the call.
        self.brush(rgb, |b| unsafe {
            GdipFillPolygon(self.0, b, points.as_ptr(), points.len() as i32, FillModeAlternate);
        });
    }

    fn area(&self, points: &[PointF], smooth: bool, rgb: u32) {
        if !smooth {
            return self.polygon(points, rgb);
        }
        // SAFETY: the slice outlives the call.
        self.brush(rgb, |b| unsafe {
            GdipFillClosedCurve(self.0, b, points.as_ptr(), points.len() as i32);
        });
    }

    /// From almost nothing at `a` to the full colour at `b`.
    fn gradient(&self, points: &[PointF], a: PointF, b: PointF, rgb: u32) {
        let mut g = std::ptr::null_mut();
        // SAFETY: created and deleted here; the slice outlives the calls.
        unsafe {
            GdipCreateLineBrush(&a, &b, 0x2000_0000 | rgb, 0xFF00_0000 | rgb, WrapModeTileFlipXY, &mut g);
            GdipFillPolygon(self.0, g.cast(), points.as_ptr(), points.len() as i32, FillModeAlternate);
            GdipDeleteBrush(g.cast());
        }
    }

    fn stroke(&self, points: &[PointF], l: &Line, rgb: u32) {
        // SAFETY: the slice outlives the calls.
        self.pen(rgb, l, |p| unsafe {
            if l.smooth && points.len() > 2 {
                GdipDrawCurve(self.0, p, points.as_ptr(), points.len() as i32);
            } else {
                GdipDrawLines(self.0, p, points.as_ptr(), points.len() as i32);
            }
        });
    }

    /// `grow` makes everything thicker by that much on each side, for an outline below the line itself.
    fn line_with_ends(&self, points: &[PointF], l: &Line, ends: (End, End), rgb: u32, grow: f32) {
        let mut p = points.to_vec();
        let n = p.len();
        if n < 2 {
            return;
        }
        let size = l.width * 2.5 + 6.0;
        let solid = Line { dash: 0, smooth: false, width: l.width + 2.0 * grow, round: l.round };
        let edge = Line { width: 2.0 * grow, ..solid };
        for (end, tip, back) in [(ends.0, 0, true), (ends.1, n - 1, false)] {
            let t = points[tip];
            // Direction of the last stretch that is long enough to have one.
            let far = |q: &&PointF| (q.X - t.X).hypot(q.Y - t.Y) >= size.min(8.0);
            let from = if back { points.iter().find(far) } else { points.iter().rev().find(far) };
            let Some(from) = from else { continue };
            let d = (t.X - from.X).hypot(t.Y - from.Y);
            let (ux, uy) = ((t.X - from.X) / d, (t.Y - from.Y) / d);
            let at = |along: f32, side: f32| PointF { X: t.X - ux * along - uy * side, Y: t.Y - uy * along + ux * side };
            match end {
                End::None => {}
                End::Arrow => {
                    let head = [t, at(size, size * 0.45), at(size, -size * 0.45), t];
                    self.polygon(&head, rgb);
                    if grow > 0.0 {
                        self.stroke(&head, &edge, rgb);
                    }
                    // The line stops inside the head, so its blunt end does not show at the tip.
                    if d > size {
                        p[tip] = at(size * 0.7, 0.0);
                    }
                }
                End::Open => self.stroke(&[at(size, size * 0.5), t, at(size, -size * 0.5)], &solid, rgb),
                End::Dot => {
                    let r = l.width + 2.0 + grow;
                    // SAFETY: valid brush.
                    self.brush(rgb, |b| unsafe {
                        GdipFillEllipse(self.0, b, t.X - r, t.Y - r, 2.0 * r, 2.0 * r);
                    });
                }
                End::Bar => self.stroke(&[at(0.0, size * 0.5), at(0.0, -size * 0.5)], &solid, rgb),
            }
        }
        self.stroke(&p, &Line { width: l.width + 2.0 * grow, ..*l }, rgb);
    }

    /// An icon: parts separated by "|", each of absolute M, L, C and Z. A leading "*" fills the part, "-" dashes it.
    pub fn icon(&self, data: &str, at: (f32, f32), k: f32, rgb: u32) {
        for part in data.split('|') {
            let (mark, d) = if let Some(d) = part.strip_prefix('*') { (b'*', d) } else { part.strip_prefix('-').map_or((b' ', part), |d| (b'-', d)) };
            let mut path: *mut GpPath = std::ptr::null_mut();
            let mut last = (0.0, 0.0);
            // SAFETY: path, pen and brush are valid during the calls.
            unsafe {
                GdipCreatePath(FillModeAlternate, &mut path);
                let starts: Vec<usize> = d.bytes().enumerate().filter(|(_, b)| b.is_ascii_alphabetic()).map(|(i, _)| i).collect();
                for (n, &i) in starts.iter().enumerate() {
                    let v: Vec<f32> = d[i + 1..starts.get(n + 1).copied().unwrap_or(d.len())].split_whitespace().filter_map(|n| n.parse().ok()).collect();
                    let p: Vec<(f32, f32)> = v.chunks_exact(2).map(|c| (at.0 + c[0] * k, at.1 + c[1] * k)).collect();
                    match (d.as_bytes()[i], &p[..]) {
                        (b'M', [_]) => _ = GdipStartPathFigure(path),
                        (b'L', [a]) => _ = GdipAddPathLine(path, last.0, last.1, a.0, a.1),
                        (b'C', [a, b, c]) => _ = GdipAddPathBezier(path, last.0, last.1, a.0, a.1, b.0, b.1, c.0, c.1),
                        _ => _ = GdipClosePathFigure(path),
                    }
                    last = p.last().copied().unwrap_or(last);
                }
                if mark == b'*' {
                    self.brush(rgb, |b| _ = GdipFillPath(self.0, b, path));
                } else {
                    let line = Line { width: 1.5 * k, smooth: false, dash: u8::from(mark == b'-') * 2, round: true };
                    self.pen(rgb, &line, |p| _ = GdipDrawPath(self.0, p, path));
                }
                GdipDeletePath(path);
            }
        }
    }

    /// Rectangle with corner radius, or an ellipse without one; filled, outlined or both. The line stays inside.
    pub fn panel(&self, r: &Rect, round: Option<i32>, fill: Option<u32>, line: Option<(u32, &Line)>) {
        if r.is_empty() {
            return;
        }
        let t = line.as_ref().map_or(0.0, |l| l.1.width).min(r.w.min(r.h) as f32);
        // GDI+ puts pixel centres on whole numbers, so the edge of a pixel is half a step before it.
        let (x, y, w, h) = (r.x as f32 + t / 2.0 - 0.5, r.y as f32 + t / 2.0 - 0.5, (r.w as f32 - t).max(0.5), (r.h as f32 - t).max(0.5));
        let line = line.map(|(c, l)| (c, Line { width: t, smooth: false, ..*l }));
        // SAFETY: path, pens and brushes are valid during the calls.
        unsafe {
            let Some(round) = round else {
                if let Some(c) = fill {
                    self.brush(c, |b| {
                        GdipFillEllipse(self.0, b, x, y, w, h);
                    });
                }
                if let Some((c, l)) = &line {
                    self.pen(*c, l, |p| {
                        GdipDrawEllipse(self.0, p, x, y, w, h);
                    });
                }
                return;
            };
            if round == 0 {
                let p = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| PointF { X: x, Y: y });
                if let Some(c) = fill {
                    self.polygon(&p, c);
                }
                if let Some((c, l)) = &line {
                    self.pen(*c, &Line { round: false, ..*l }, |pen| {
                        GdipDrawPolygon(self.0, pen, p.as_ptr(), 4);
                    });
                }
                return;
            }
            let d = (2.0 * round as f32).min(w).min(h);
            let mut path: *mut GpPath = std::ptr::null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            for (cx, cy, from) in [(x, y, 180.0), (x + w - d, y, 270.0), (x + w - d, y + h - d, 0.0), (x, y + h - d, 90.0)] {
                GdipAddPathArc(path, cx, cy, d, d, from, 90.0);
            }
            GdipClosePathFigure(path);
            if let Some(c) = fill {
                self.brush(c, |b| {
                    GdipFillPath(self.0, b, path);
                });
            }
            if let Some((c, l)) = &line {
                self.pen(*c, l, |p| {
                    GdipDrawPath(self.0, p, path);
                });
            }
            GdipDeletePath(path);
        }
    }
}

impl Drop for Plus {
    fn drop(&mut self) {
        // SAFETY: owned objects; the graphics goes before the bitmap it draws on.
        unsafe {
            GdipDeleteGraphics(self.0);
            if !self.1.is_null() {
                GdipDisposeImage(self.1.cast());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(i: &Image, x: i32, y: i32) -> u32 {
        let p = &i.bits()[((y * i.w + x) * 4) as usize..][..3];
        u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])
    }

    fn paper(w: i32, h: i32) -> Image {
        let i = Image::new(w, h).unwrap();
        fill(i.dc(), &Rect::new(0, 0, w, h), 0xFFFFFF);
        i
    }

    const RED: Style = Style::NEW;

    const KINDS: [Kind; 18] = [
        Kind::Eraser,
        Kind::Arrow, Kind::Line, Kind::Fancy, Kind::Poly, Kind::Bracket, Kind::Box, Kind::Ellipse, Kind::Pen, Kind::Marker, Kind::Highlight,
        Kind::Text, Kind::Callout, Kind::Step, Kind::Blur, Kind::Spotlight, Kind::Magnify, Kind::Picture,
    ];

    fn shape(kind: Kind, a: Point, b: Point) -> Shape {
        Shape { b, ..Shape::new(kind, a, RED) }
    }

    fn doc(shapes: Vec<Shape>) -> Doc {
        let mut d = Doc::default();
        shapes.into_iter().for_each(|s| {
            d.add(s);
        });
        d
    }

    fn drawn(base: &Image, shapes: Vec<Shape>) -> Image {
        render(base, &doc(shapes), &Rect::new(0, 0, base.w, base.h)).unwrap()
    }

    fn written(kind: Kind, a: Point, b: Point, s: &str, fill: bool) -> Shape {
        let style = Style { fill: fill.then_some(0xFFEB3B), ..RED };
        Shape { text: s.into(), extent: measure(s, &style), style, ..shape(kind, a, b) }
    }

    #[test]
    fn shapes_land_where_they_were_drawn_even_when_cropped() {
        let d = doc(vec![shape(Kind::Box, (50, 40), (110, 70)), shape(Kind::Arrow, (10, 10), (10, 90))]);
        let i = render(&paper(200, 100), &d, &Rect::new(5, 5, 150, 90)).unwrap();
        assert_eq!((i.w, i.h), (150, 90));
        assert_eq!(at(&i, 45, 35), RED.rgb, "box corner");
        assert_eq!(at(&i, 70, 50), 0xFFFFFF, "box is hollow");
        assert_eq!(at(&i, 5, 72), RED.rgb, "arrow head");
        assert_eq!(at(&i, 140, 80), 0xFFFFFF);
        assert_eq!(list(&d, &[1]).len(), 1, "a skipped shape is not drawn");
    }

    #[test]
    fn line_ellipse_and_pen() {
        let i = drawn(&paper(200, 100), vec![shape(Kind::Line, (10, 10), (100, 10)), shape(Kind::Ellipse, (110, 20), (190, 80))]);
        assert_eq!(at(&i, 50, 10), RED.rgb);
        assert_eq!(at(&i, 150, 21), RED.rgb, "top of the ellipse");
        assert_eq!((at(&i, 150, 50), at(&i, 111, 21)), (0xFFFFFF, 0xFFFFFF), "hollow, and no corners");
        let mut p = shape(Kind::Pen, (0, 0), (0, 0));
        p.points = vec![(10, 50), (50, 50), (90, 50)];
        assert_eq!(at(&drawn(&paper(100, 100), vec![p]), 50, 50), RED.rgb);
    }

    #[test]
    fn marker_colours_paper_but_not_ink() {
        let b = paper(60, 40);
        fill(b.dc(), &Rect::new(10, 10, 5, 5), 0);
        let mut s = shape(Kind::Highlight, (0, 0), (30, 40));
        s.style.rgb = 0xFFEB3B;
        let i = drawn(&b, vec![s]);
        assert_eq!((at(&i, 2, 2), at(&i, 12, 12), at(&i, 40, 2)), (0xFFEB3B, 0, 0xFFFFFF));
    }

    #[test]
    fn text_with_vietnamese_and_two_lines() {
        let one = written(Kind::Text, (10, 10), (0, 0), "Xin chào\r\nđẹp", false);
        assert!(one.extent.1 > 50, "two lines are measured");
        let r = one.plate();
        let i = drawn(&paper(300, 120), vec![one]);
        let ink = |x: std::ops::Range<i32>, y: std::ops::Range<i32>| y.flat_map(|y| x.clone().map(move |x| (x, y))).filter(|&(x, y)| at(&i, x, y) != 0xFFFFFF).count();
        assert!(ink(r.x..r.right(), r.y..r.bottom()) > 200);
        assert_eq!(ink(r.right() + 2..300, 0..120) + ink(0..300, 0..8), 0, "stays inside the measured size");
    }

    #[test]
    fn callout_has_a_plate_a_tail_and_readable_text() {
        let s = written(Kind::Callout, (100, 30), (20, 100), "Ở đây", false);
        let r = s.plate();
        let i = drawn(&paper(300, 120), vec![s]);
        assert_eq!(at(&i, r.x + 1, r.y + r.h / 2), RED.rgb, "plate");
        let white = (r.x..r.right()).flat_map(|x| (r.y..r.bottom()).map(move |y| (x, y))).filter(|&(x, y)| at(&i, x, y) == 0xFFFFFF).count();
        assert!(white > 40, "white text on red: {white}");
        let near = (20..36).flat_map(|x| (88..102).map(move |y| (x, y))).filter(|&(x, y)| at(&i, x, y) != 0xFFFFFF).count();
        assert!(near > 5, "tail reaches its target");
    }

    #[test]
    fn step_circle_shows_its_number() {
        let i = drawn(&paper(100, 60), vec![shape(Kind::Step, (30, 30), (30, 30)), shape(Kind::Step, (70, 30), (70, 30))]);
        assert_eq!(at(&i, 30, 16), RED.rgb);
        let half = |x: i32| (x - 10..x + 10).flat_map(|x| (20..40).map(move |y| (x, y))).filter(|&(x, y)| at(&i, x, y) == 0xFFFFFF).count();
        assert!(half(30) > 10 && half(70) > 10, "white digits");
        let look = |x: i32| (x - 10..x + 10).flat_map(|x| (20..40).map(move |y| (x, y))).map(|(x, y)| at(&i, x, y)).collect::<Vec<_>>();
        assert_ne!(look(30), look(70), "1 and 2 look different");
        assert_eq!([label(3, false), label(3, true), label(26, true), label(27, true)], ["3", "C", "Z", "AA"]);
    }

    #[test]
    fn blurred_area_says_nothing_about_its_content() {
        let hide = || vec![shape(Kind::Blur, (16, 16), (56, 116))];
        let plain = drawn(&paper(64, 64), hide());
        let secret = paper(64, 64);
        fill(secret.dc(), &Rect::new(20, 20, 9, 30), 0);
        assert!(drawn(&secret, hide()).bits() == plain.bits());
        assert_eq!(at(&plain, 10, 10), 0xFFFFFF, "outside is untouched");
        let shades: std::collections::HashSet<u32> = (16..56).map(|x| at(&plain, x, 40)).collect();
        assert!(shades.len() > 1, "visible as a mosaic");
    }

    /// The editor redraws only what changed; the picture must not depend on how it got there, except for rounding
    /// of soft edges.
    #[test]
    fn partial_redraw_equals_a_full_one() {
        let base = paper(400, 300);
        (0..20).for_each(|i| fill(base.dc(), &Rect::new(i * 20, 0, 9, 300), 0x204060 * (i as u32 % 5)));
        let area = Rect::new(10, 5, 380, 290);
        let mut seed = 5u32;
        let mut next = |n: i32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as i32 % n
        };
        const ENDS: [End; 5] = [End::None, End::Arrow, End::Open, End::Dot, End::Bar];
        let spots = Pixels(std::rc::Rc::new(((0..40 * 30 * 4).map(|i| if i % 4 == 3 { 255 } else { (i % 251) as u8 }).collect(), 40, 30)));
        let mut d = Doc::default();
        let mut flat = render(&base, &d, &area).unwrap();
        let mut shown = list(&d, &[]);
        for round in 0..120 {
            let ids: Vec<u32> = d.shapes.iter().map(|s| s.id).collect();
            match next(6) {
                0..=2 if ids.len() < 12 => {
                    let kind = KINDS[next(18) as usize];
                    let mut s = written(kind, (next(400), next(300)), (next(400), next(300)), "Ở đây", next(2) == 0);
                    s.style.width = [2, 4, 9, 20][next(4) as usize];
                    s.style.opacity = [100, 100, 60][next(3) as usize];
                    s.style.shadow = next(3) == 0;
                    s.style.dash = next(4) as u8;
                    s.style.smooth = next(2) == 0;
                    s.style.round = [0, 9][next(2) as usize];
                    s.style.ends = (ENDS[next(5) as usize], ENDS[next(5) as usize]);
                    s.style.halo = (next(3) == 0).then_some(0xFFFFFF);
                    if kind == Kind::Magnify {
                        s.style.amount = 200;
                    }
                    s.picture = Some(spots.clone());
                    
                    let corners = if s.is_line() { next(2) } else { 5 };
                    s.points = (0..corners).map(|_| (next(400), next(300))).collect();
                    d.add(s);
                }
                3 if !ids.is_empty() => d.delete(&[ids[next(ids.len() as i32) as usize]]),
                4 if !ids.is_empty() => d.restack(&[ids[next(ids.len() as i32) as usize]], next(2) == 0),
                _ if !ids.is_empty() => {
                    let i = next(ids.len() as i32) as usize;
                    d.shapes[i].shift(next(60) - 30, next(60) - 30);
                }
                _ => {}
            }
            let now = list(&d, &[]);
            refresh(&mut flat, &base, &now, &area, difference(&shown, &now)).unwrap();
            shown = now;
            let full = render(&base, &d, &area).unwrap();
            let wrong: Vec<(i32, i32, i32)> = flat.bits().chunks(4).zip(full.bits().chunks(4)).enumerate().filter(|(_, (a, b))| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 2)).map(|(i, (a, b))| (i as i32 % area.w + area.x, i as i32 / area.w + area.y, i32::from(a[1]) - i32::from(b[1]))).collect();
            if !wrong.is_empty() {
                d.shapes.iter().for_each(|s| println!("{:?} {:?} {:?} covers {:?} w{} o{} sh{} d{} {:?} sm{} r{} halo{:?} {:?}", s.kind, s.a, s.b, covers(s), s.style.width, s.style.opacity, s.style.shadow, s.style.dash, s.style.ends, s.style.smooth, s.style.round, s.style.halo.is_some(), s.points));
                panic!("round {round}: {wrong:?}");
            }
        }
    }

    #[test]
    #[ignore]
    fn cost() {
        let mut i = paper(1616, 840);
        let v = View { shift: (150, 80), scale: 0.35, limit: Rect::new(150, 80, 1344, 756) };
        let all = Rect::new(0, 0, 1616, 840);
        for (name, kind, shadow) in [("box", Kind::Box, true), ("box, no shadow", Kind::Box, false), ("arrow", Kind::Arrow, true), ("ellipse", Kind::Ellipse, true), ("spotlight", Kind::Spotlight, false)] {
            let s = Shape { style: Style { shadow, ..RED }, ..shape(kind, (150, 50), (3000, 1900)) };
            let t = std::time::Instant::now();
            (0..20).for_each(|_| draw(&mut i, &s, 1, &v, &all));
            println!("{name}: {:.1} ms, {} parts", t.elapsed().as_secs_f64() * 50.0, parts(&s, &v, &all).len());
            let t = std::time::Instant::now();
            for _ in 0..20 {
                parts(&s, &v, &all).iter().filter_map(|p| layer_for(&s, &v, p, (1616, 840))).for_each(|mut l| ink(&mut Canvas::Layer(&mut l), &s, 1, &v));
            }
            println!("    of it layers and ink {:.1} ms", t.elapsed().as_secs_f64() * 50.0);
        }
    }

    /// Not a check: a sheet of every kind and style to look at, written to RUSTSTONE_SHEET.
    #[test]
    #[ignore]
    fn sheet() {
        let base = paper(1000, 640);
        (0..12).for_each(|i| fill(base.dc(), &Rect::new(20 + i * 80, 560, 50, 60), 0x3060A0));
        let st = |f: &dyn Fn(&mut Style)| {
            let mut s = Style { shadow: true, ..RED };
            f(&mut s);
            s
        };
        let on = |kind, a, b, style: Style, points: Vec<Point>| Shape { style, points, ..shape(kind, a, b) };
        let say = |kind, a, b, style: Style, s: &str| Shape { text: s.into(), extent: measure(s, &style), style, ..shape(kind, a, b) };
        let v = vec![
            on(Kind::Arrow, (30, 150), (90, 30), st(&|s| s.width = 7), vec![]),
            on(Kind::Fancy, (120, 150), (200, 40), st(&|s| s.width = 9), vec![(125, 70)]),
            on(Kind::Arrow, (220, 150), (280, 40), st(&|s| s.width = 5), vec![(290, 110)]),
            on(Kind::Line, (310, 150), (330, 40), st(&|s| (s.dash, s.ends) = (1, (End::Dot, End::Arrow))), vec![(370, 90)]),
            on(Kind::Line, (400, 60), (520, 60), st(&|s| s.ends = (End::Arrow, End::Arrow)), vec![]),
            on(Kind::Line, (400, 100), (520, 100), st(&|s| (s.dash, s.ends) = (3, (End::Bar, End::Open))), vec![]),
            on(Kind::Line, (400, 140), (520, 140), st(&|s| s.dash = 2), vec![]),
            say(Kind::Callout, (590, 60), (550, 150), st(&|s| (s.fill, s.rgb, s.round) = (Some(0xFFF8C5), 0x1F3FBF, 12)), "Khung chữ\nđẹp"),
            say(Kind::Text, (760, 40), (0, 0), st(&|s| (s.rgb, s.halo, s.text_px) = (0x16A34A, Some(0xFFFFFF), 48)), "Viền chữ"),
            say(Kind::Text, (760, 110), (0, 0), st(&|s| (s.font, s.italic, s.underline, s.shadow) = (crate::doc::font_id("Times New Roman"), true, true, false)), "Nghiêng gạch chân"),
            on(Kind::Box, (30, 190), (150, 260), st(&|s| s.round = 14), vec![]),
            on(Kind::Box, (180, 190), (300, 260), st(&|s| (s.fill, s.opacity) = (Some(0xFFEB3B), 55)), vec![]),
            on(Kind::Ellipse, (330, 190), (450, 260), st(&|s| s.dash = 2), vec![]),
            on(Kind::Poly, (0, 0), (0, 0), st(&|s| (s.fill, s.rgb) = (Some(0xCFE4FA), 0x0078D4)), vec![(480, 260), (520, 190), (560, 230), (600, 195), (610, 260)]),
            on(Kind::Poly, (0, 0), (0, 0), st(&|s| (s.smooth, s.ends) = (true, (End::None, End::Arrow))), vec![(640, 250), (680, 190), (730, 250), (790, 200)]),
            on(Kind::Bracket, (830, 190), (830, 260), st(&|_| ()), vec![]),
            on(Kind::Step, (900, 220), (0, 0), st(&|_| ()), vec![]),
            on(Kind::Step, (950, 220), (0, 0), st(&|s| (s.letters, s.rgb) = (true, 0x0078D4)), vec![]),
            say(Kind::Text, (40, 300), (0, 0), Style { rgb: 0x1F1F1F, bold: false, ..RED }, "Chữ được tô sáng bằng bút"),
            on(Kind::Marker, (0, 0), (0, 0), Style { rgb: 0xFFEB3B, width: 26, ..RED }, vec![(40, 316), (120, 318), (240, 314)]),
            say(Kind::Text, (400, 300), (0, 0), Style { align: 1, spacing: 140, ..RED }, "Căn giữa\nhai dòng rất dài\nba"),
            on(Kind::Blur, (640, 300), (760, 360), Style { smooth: true, ..RED }, vec![]),
            on(Kind::Blur, (30, 550), (240, 625), Style { smooth: true, ..RED }, vec![]),
            on(Kind::Blur, (260, 550), (450, 625), RED, vec![]),
            on(Kind::Spotlight, (10, 10), (990, 430), Style { amount: 45, ..RED }, vec![]),
            on(Kind::Spotlight, (480, 440), (960, 632), Style { amount: 45, round: 1, ..RED }, vec![]),
            on(Kind::Magnify, (620, 480), (800, 620), Style { amount: 200, round: 1, ..RED }, vec![]),
        ];
        let i = drawn(&base, v);
        let mut f = Vec::from(*b"BM");
        let n = i.bits().len() as u32;
        [54 + n, 0, 54, 40, i.w as u32, (-i.h) as u32, 1 | 32 << 16, 0, n, 0, 0, 0, 0].iter().for_each(|v| f.extend(v.to_le_bytes()));
        f.extend(i.bits());
        std::fs::write(std::env::var("RUSTSTONE_SHEET").unwrap(), f).unwrap();
    }

    #[test]
    fn odd_shapes_do_nothing_bad() {
        for kind in KINDS {
            for (a, b) in [((5, 5), (5, 5)), ((-900, -900), (-800, -800)), ((-50, -50), (900, 900)), ((30, 3), (3, 30))] {
                let i = drawn(&paper(20, 20), vec![shape(kind, a, b)]);
                assert_eq!((i.w, i.h), (20, 20));
            }
        }
    }
}
