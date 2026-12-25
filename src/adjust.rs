//! Changes to the picture itself. Annotations follow along and stay editable, except where noted.

use crate::capture::Image;
use crate::doc::{Doc, Kind, Pixels, Point, Shape, Sheet, Style};
use crate::geom::Rect;
use crate::shapes::{self, covers, measure, outline, render};
use crate::win::fill;
use std::rc::Rc;
use windows::core::Result;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// New size of the visible part.
    Resize(i32, i32),
    /// Clockwise quarter turns.
    Turn(u8),
    /// Sideways, or upside down.
    Flip(bool),
    /// Clockwise degrees and background. Merges the annotations into the picture.
    Angle(f64, u32),
    /// Takes out rows (`true`) or columns: position and length.
    Strip(bool, i32, i32),
    /// Space added left, top, right, bottom.
    Grow([i32; 4], u32),
    /// Text, above the picture or below, bar colour. The text becomes an ordinary annotation.
    Caption(String, bool, u32, Style),
    /// Merges the annotations into the picture.
    Edge(Edge),
    Tone(Tone),
    /// Position, colour, tolerance.
    Fill(Point, u32, i32),
    Clear(Rect, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub border: i32,
    pub border_rgb: u32,
    pub torn: i32,
    pub fade: i32,
    /// Left, top, right, bottom: where to tear or fade.
    pub sides: [bool; 4],
    pub shadow: i32,
    /// Percent.
    pub dark: i32,
    pub back: u32,
}

/// All -100 to 100 with 0 for no change, except gamma in percent and sharpness from 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Tone {
    pub light: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub gamma: i32,
    pub rgb: [i32; 3],
    pub sharp: i32,
    pub grey: bool,
    pub invert: bool,
}

impl Tone {
    pub const SAME: Self = Self { light: 0, contrast: 0, saturation: 0, gamma: 100, rgb: [0; 3], sharp: 0, grey: false, invert: false };

    fn curve(&self, extra: i32) -> [u8; 256] {
        // Full contrast still leaves a usable picture.
        let steep = if self.contrast >= 0 { 1.0 + self.contrast as f64 / 40.0 } else { 1.0 + self.contrast as f64 / 110.0 };
        std::array::from_fn(|i| {
            let mut v = (i as f64 / 255.0).powf(100.0 / self.gamma.clamp(10, 500) as f64);
            v = (v - 0.5) * steep + 0.5 + (self.light + extra) as f64 / 200.0;
            if self.invert {
                v = 1.0 - v;
            }
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        })
    }
}

fn duplicate(i: &Image, part: &Rect) -> Result<Image> {
    let mut out = Image::new(part.w, part.h)?;
    let (from, row) = (i.w as usize * 4, part.w as usize * 4);
    for (y, d) in out.bits_mut().chunks_exact_mut(row).enumerate() {
        d.copy_from_slice(&i.bits()[(y + part.y as usize) * from + part.x as usize * 4..][..row]);
    }
    Ok(out)
}

fn picture(px: &[u8], w: i32, h: i32) -> Result<Image> {
    let mut i = Image::new(w, h)?;
    i.bits_mut().copy_from_slice(px);
    Ok(i)
}

/// A new picture of a size that is still reasonable to work with.
fn blank(w: i32, h: i32) -> Result<Image> {
    if w as i64 * h as i64 > 150_000_000 {
        return Err(windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, "picture size"));
    }
    Image::new(w, h)
}

fn whole(i: &Image) -> Rect {
    Rect::new(0, 0, i.w, i.h)
}

const fn bytes(rgb: u32) -> [u8; 3] {
    [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8]
}

/// Applies a change to `doc` whose picture is `base`. Returns an equal document if there is nothing to do.
pub fn apply(base: &Image, doc: &Doc, op: &Op) -> Result<Doc> {
    let merged = bake(base, doc, &rigid(doc, op))?;
    let Some(m) = merged else { return run(base, doc, op) };
    let out = run(m.sheet.as_ref().map_or(base, |s| &s.0), &m, op)?;
    Ok(if out == m { doc.clone() } else { out })
}

/// Annotations that a change can only treat correctly as part of the picture.
fn rigid(doc: &Doc, op: &Op) -> Vec<u32> {
    // Moved parts of the picture and rubbed out places count as the picture itself.
    let loose = |s: &Shape| matches!(s.kind, Kind::Eraser | Kind::Picture);
    let below_a_blur = |i: usize, s: &Shape| {
        s.kind != Kind::Blur && doc.shapes[i + 1..].iter().any(|b| b.kind == Kind::Blur && !b.frame().intersect(&covers(s)).is_empty())
    };
    let wanted = |i: usize, s: &Shape| match op {
        // What is hidden must move exactly as what hides it.
        Op::Resize(..) | Op::Flip(_) => below_a_blur(i, s),
        // Letters turn with the picture; as annotations they would stay upright and stick out.
        Op::Turn(_) => below_a_blur(i, s) || s.has_text() || s.kind == Kind::Step,
        Op::Strip(rows, from, len) => {
            let b = s.bounds();
            let (a, z) = if *rows { (b.y, b.bottom()) } else { (b.x, b.right()) };
            below_a_blur(i, s) || (s.kind == Kind::Picture && a < from + len && z > *from)
        }
        Op::Tone(_) => loose(s),
        Op::Fill(at, ..) => s.kind == Kind::Eraser || (s.kind == Kind::Picture && s.frame().contains(at.0, at.1)),
        Op::Clear(r, _) => loose(s) && !covers(s).intersect(r).is_empty(),
        Op::Angle(..) | Op::Grow(..) | Op::Caption(..) | Op::Edge(_) => false,
    };
    doc.shapes.iter().enumerate().filter(|(i, s)| wanted(*i, s)).map(|(_, s)| s.id).collect()
}

/// Draws some annotations into the picture, with everything below that they touch, so the order stays right.
fn bake(base: &Image, doc: &Doc, ids: &[u32]) -> Result<Option<Doc>> {
    if ids.is_empty() {
        return Ok(None);
    }
    let mut inside: Vec<bool> = doc.shapes.iter().map(|s| ids.contains(&s.id)).collect();
    let painted = |s: &Shape| if matches!(s.kind, Kind::Blur | Kind::Picture) { s.frame() } else { covers(s) };
    loop {
        let before = inside.clone();
        for i in 0..inside.len() {
            let s = &doc.shapes[i];
            // Spotlights share one curtain and numbers count each other.
            let together = matches!(s.kind, Kind::Spotlight | Kind::Step);
            inside[i] |= (i..inside.len()).any(|j| inside[j] && !painted(&doc.shapes[j]).intersect(&covers(s)).is_empty())
                || (together && (0..inside.len()).any(|j| inside[j] && doc.shapes[j].kind == s.kind));
        }
        if inside == before {
            break;
        }
    }
    let list: shapes::List = shapes::list(doc, &[]).into_iter().zip(&inside).filter(|(_, b)| **b).map(|(s, _)| s).collect();
    let mut i = blank(base.w, base.h)?;
    shapes::refresh(&mut i, base, &list, &whole(base), whole(base))?;
    let rest = doc.shapes.iter().zip(&inside).filter(|(_, b)| !**b).map(|(s, _)| s.clone()).collect();
    Ok(Some(Doc { shapes: rest, crop: doc.crop, sheet: Some(Sheet(Rc::new(i))) }))
}

fn run(base: &Image, doc: &Doc, op: &Op) -> Result<Doc> {
    let crop = doc.crop.map(|c| c.intersect(&whole(base))).filter(|c| !c.is_empty()).unwrap_or(whole(base));
    let new = |i: Image, shapes: Vec<Shape>, crop: Option<Rect>| Doc { shapes, crop, sheet: Some(Sheet(Rc::new(i))) };
    // The visible part as a picture of its own.
    let visible = || -> Result<(Image, Vec<Shape>)> {
        let mut shapes = doc.shapes.clone();
        shapes.iter_mut().for_each(|s| s.shift(-crop.x, -crop.y));
        Ok((duplicate(base, &crop)?, shapes))
    };
    let turn = |quarters: u8, mirror: bool| -> Result<Doc> {
        let (w, h) = (base.w as f64, base.h as f64);
        let px = pixels::turn(base.bits(), base.w as usize, base.h as usize, quarters, mirror);
        let i = if quarters.is_multiple_of(2) { picture(&px, base.w, base.h)? } else { picture(&px, base.h, base.w)? };
        let to = move |(x, y): (f64, f64)| {
            let x = if mirror { w - x } else { x };
            match quarters % 4 {
                0 => (x, y),
                1 => (h - y, x),
                2 => (w - x, h - y),
                _ => (y, w - x),
            }
        };
        let mut shapes = place(&doc.shapes, &to, 1.0, 0);
        for s in &mut shapes {
            s.picture = s.picture.as_ref().map(|p| p.turned(quarters, mirror));
            if mirror && s.kind == Kind::Bracket {
                // Its arms point to one side of the way from a to b.
                std::mem::swap(&mut s.a, &mut s.b);
            }
        }
        Ok(new(i, shapes, doc.crop.map(|c| area(&c, &to))))
    };
    Ok(match op {
        Op::Resize(w, h) => {
            let (i, shapes) = visible()?;
            let (w, h) = ((*w).max(1), (*h).max(1));
            let (kx, ky) = (w as f64 / i.w as f64, h as f64 / i.h as f64);
            // Enlarging mixes pixels over some distance: what was hidden must not reach over the edge.
            let grow = if (kx, ky) == (1.0, 1.0) { 0 } else { (kx.max(ky).max(1.0) / 2.0).ceil() as i32 + 1 };
            let shapes = place(&shapes, &|p| (p.0 * kx, p.1 * ky), (kx * ky).sqrt(), grow);
            // Checked before the work: a size that cannot exist fails here.
            let mut out = blank(w, h)?;
            out.bits_mut().copy_from_slice(&pixels::resize((i.bits(), i.w), w, h));
            new(out, shapes, None)
        }
        Op::Turn(q) => turn(*q, false)?,
        Op::Flip(sideways) => turn(if *sideways { 0 } else { 2 }, true)?,
        Op::Angle(degrees, back) => {
            let i = render(base, doc, &crop)?;
            let (sin, cos) = degrees.to_radians().sin_cos();
            let size = |a: i32, b: i32| ((a as f64 * cos.abs() + b as f64 * sin.abs()) - 1e-6).ceil() as i32;
            let (w, h) = (size(i.w, i.h), size(i.h, i.w));
            let mut out = blank(w, h)?;
            out.bits_mut().copy_from_slice(&pixels::rotate(i.bits(), i.w, i.h, (w, h), *degrees, bytes(*back)));
            new(out, Vec::new(), None)
        }
        Op::Strip(rows, from, len) => {
            let all = if *rows { base.h } else { base.w };
            let from = (*from).clamp(0, all - 1);
            let len = (*len).min(all - from);
            let (start, end) = if *rows { (crop.y, crop.bottom()) } else { (crop.x, crop.right()) };
            // All of what is visible: nothing would be left to show.
            if len <= 0 || (from <= start && from + len >= end) {
                return Ok(doc.clone());
            }
            let (w, h) = if *rows { (base.w, base.h - len) } else { (base.w - len, base.h) };
            let mut out = Image::new(w, h)?;
            let (sw, dw, cut) = (base.w as usize * 4, w as usize * 4, from as usize * 4);
            for (y, d) in out.bits_mut().chunks_exact_mut(dw).enumerate() {
                let sy = if *rows && y >= from as usize { y + len as usize } else { y };
                let row = &base.bits()[sy * sw..][..sw];
                if *rows {
                    d.copy_from_slice(row);
                } else {
                    d[..cut].copy_from_slice(&row[..cut]);
                    d[cut..].copy_from_slice(&row[cut + len as usize * 4..]);
                }
            }
            let close = |v: f64| if v <= from as f64 { v } else { (v - len as f64).max(from as f64) };
            let to = |p: (f64, f64)| if *rows { (p.0, close(p.1)) } else { (close(p.0), p.1) };
            let gone = |s: &Shape| {
                let b = s.bounds();
                let (a, z) = if *rows { (b.y, b.bottom()) } else { (b.x, b.right()) };
                a >= from && z <= from + len
            };
            let kept: Vec<Shape> = doc.shapes.iter().filter(|s| !gone(s)).cloned().collect();
            let crop = doc.crop.map(|c| area(&c, &to)).filter(|c| !c.is_empty());
            new(out, place(&kept, &to, 1.0, 0), crop)
        }
        Op::Grow(sides, back) => {
            let (i, mut shapes) = open(base, doc, &crop, &visible)?;
            let [l, t, r, b] = sides.map(|v| v.clamp(0, 20_000));
            let out = blank(i.w + l + r, i.h + t + b)?;
            fill(out.dc(), &whole(&out), *back);
            stamp(&out, &i, &whole(&i), (l, t))?;
            shapes.iter_mut().for_each(|s| s.shift(l, t));
            new(out, shapes, None)
        }
        Op::Caption(words, above, back, style) => {
            let mut style = *style;
            let room = (crop.w - 16).max(8);
            let mut words = wrap(words, &style, room);
            // Lines break between words; only a word too long for the picture makes the letters smaller.
            while measure(&words, &style).0 > room && style.text_px > 9 {
                style.text_px -= 1;
                words = wrap(&words, &style, room);
            }
            style.align = 1;
            let extent = measure(&words, &style);
            let high = extent.1 + style.text_px;
            let grown = apply(base, doc, &Op::Grow(if *above { [0, high, 0, 0] } else { [0, 0, 0, high] }, *back))?;
            let y = if *above { 0 } else { crop.h } + style.text_px / 2;
            let mut s = Shape::new(Kind::Text, ((crop.w - extent.0) / 2, y), style);
            (s.text, s.extent) = (words, extent);
            let mut grown = grown;
            grown.add(s);
            grown
        }
        Op::Edge(e) => {
            let i = render(base, doc, &crop)?;
            if e.border > 0 {
                outline(i.dc(), &whole(&i), e.border, e.border_rgb);
            }
            let s = e.shadow.max(0);
            let (w, h) = (i.w + 3 * s, i.h + 3 * s);
            let mut out = blank(w, h)?;
            fill(out.dc(), &whole(&out), e.back);
            let mask = pixels::edge_mask(i.w as usize, i.h as usize, e.sides, e.torn, e.fade);
            // The picture with its transparency, on a canvas with room for the shadow.
            let mut layer = vec![0u32; w as usize * h as usize];
            for (y, (row, mask)) in i.bits().chunks_exact(i.w as usize * 4).zip(mask.chunks_exact(i.w as usize)).enumerate() {
                pixels::veil(row, mask, &mut layer[(y + s as usize) * w as usize + s as usize..]);
            }
            if s > 0 {
                let soft = pixels::shadow(&layer, w as usize, (s / 2).max(1) as usize);
                let by = (s / 2) as usize;
                for (d, f) in out.bits_mut().chunks_exact_mut(w as usize * 4).skip(by).zip(soft.chunks_exact(w as usize)) {
                    // The shadow itself is at most 115 of 255 dark; this reaches black.
                    pixels::over(&mut d[by * 4..], f, e.dark.clamp(0, 100) as u32 * 221 / 100);
                }
            }
            for (d, f) in out.bits_mut().chunks_exact_mut(w as usize * 4).zip(layer.chunks_exact(w as usize)) {
                pixels::over(d, f, 100);
            }
            new(out, Vec::new(), None)
        }
        Op::Tone(t) => {
            let mut i = duplicate(base, &whole(base))?;
            let curves = [t.curve(t.rgb[2]), t.curve(t.rgb[1]), t.curve(t.rgb[0])];
            let full = if t.saturation > 0 { 256 + t.saturation * 512 / 100 } else { 256 + t.saturation * 256 / 100 };
            let w = i.w as usize;
            pixels::tone(i.bits_mut(), &curves, if t.grey { 0 } else { full });
            if t.sharp > 0 {
                let blurs: Vec<Rect> = doc.shapes.iter().filter(|s| s.kind == Kind::Blur).map(|s| s.frame().intersect(&whole(base))).filter(|r| !r.is_empty()).collect();
                let plain = if blurs.is_empty() { None } else { Some(duplicate(&i, &whole(base))?) };
                if plain.is_some() {
                    // Sharpening looks at neighbours, and those outside must not see what is hidden.
                    let only = Doc { shapes: doc.shapes.iter().filter(|s| s.kind == Kind::Blur).cloned().collect(), crop: None, sheet: None };
                    i = render(&i, &only, &whole(base))?;
                }
                pixels::sharpen(i.bits_mut(), w, t.sharp);
                for r in blurs {
                    // Under the blur the picture stays, so moving the blur away still shows it.
                    stamp(&i, plain.as_ref().unwrap_or(base), &r, (r.x, r.y))?;
                }
            }
            new(i, doc.shapes.clone(), doc.crop)
        }
        Op::Fill(at, rgb, tolerance) => {
            if !crop.contains(at.0, at.1) {
                return Ok(doc.clone());
            }
            let mut i = duplicate(base, &whole(base))?;
            let w = i.w as usize;
            if !pixels::flood(i.bits_mut(), w, (at.0 as usize, at.1 as usize), bytes(*rgb), *tolerance) {
                return Ok(doc.clone());
            }
            new(i, doc.shapes.clone(), doc.crop)
        }
        Op::Clear(r, rgb) => {
            let i = duplicate(base, &whole(base))?;
            fill(i.dc(), r, *rgb);
            new(i, doc.shapes.clone(), doc.crop)
        }
    })
}

/// Breaks lines between words so they fit a width.
fn wrap(words: &str, style: &Style, room: i32) -> String {
    let mut lines: Vec<String> = Vec::new();
    for paragraph in words.lines() {
        let mut line = String::new();
        for w in paragraph.split_whitespace() {
            let longer = if line.is_empty() { w.to_string() } else { format!("{line} {w}") };
            if !line.is_empty() && measure(&longer, style).0 > room {
                lines.push(std::mem::replace(&mut line, w.into()));
            } else {
                line = longer;
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

type Visible<'a> = &'a dyn Fn() -> Result<(Image, Vec<Shape>)>;

/// The visible part, to be put on something larger. Annotations that were cut off by its edge would show up again
/// in the new space, and a spotlight would darken it: then everything is merged.
fn open(base: &Image, doc: &Doc, crop: &Rect, visible: Visible) -> Result<(Image, Vec<Shape>)> {
    let shown = |s: &&Shape| !covers(s).intersect(crop).is_empty();
    let over = |s: &Shape| s.kind == Kind::Spotlight || s.bounds().intersect(crop) != s.bounds();
    if doc.shapes.iter().filter(shown).any(over) {
        return Ok((render(base, doc, crop)?, Vec::new()));
    }
    let (i, mut shapes) = visible()?;
    let kept: Vec<u32> = doc.shapes.iter().filter(shown).map(|s| s.id).collect();
    shapes.retain(|s| kept.contains(&s.id));
    Ok((i, shapes))
}

/// Copies one part of a picture into another.
fn stamp(out: &Image, i: &Image, part: &Rect, at: Point) -> Result<()> {
    use windows::Win32::Graphics::Gdi::{BitBlt, SRCCOPY};
    // SAFETY: both DCs are valid.
    unsafe { BitBlt(out.dc(), at.0, at.1, part.w, part.h, i.dc(), part.x, part.y, SRCCOPY) }
}

fn area(r: &Rect, to: &dyn Fn((f64, f64)) -> (f64, f64)) -> Rect {
    let (a, b) = (to((r.x as f64, r.y as f64)), to((r.right() as f64, r.bottom() as f64)));
    let (x, y) = (a.0.min(b.0).round() as i32, a.1.min(b.1).round() as i32);
    Rect::new(x, y, a.0.max(b.0).round() as i32 - x, a.1.max(b.1).round() as i32 - y)
}

/// Moves shapes along with the picture; `k` changes line widths and letters, `grow` makes blurs larger.
fn place(shapes: &[Shape], to: &dyn Fn((f64, f64)) -> (f64, f64), k: f64, grow: i32) -> Vec<Shape> {
    let at = |p: Point| {
        let q = to((p.0 as f64, p.1 as f64));
        (q.0.round() as i32, q.1.round() as i32)
    };
    let len = |v: i32, least: i32| ((v as f64 * k).round() as i32).max(least);
    let mut out = shapes.to_vec();
    for s in &mut out {
        let st = &mut s.style;
        (st.width, st.text_px, st.round) = (len(st.width, 1), len(st.text_px, 6), if st.round > 0 { len(st.round, 1) } else { 0 });
        if s.has_text() {
            // Letters stay upright: the middle of the text goes where it belongs.
            let c = at((s.a.0 + s.extent.0 / 2, s.a.1 + s.extent.1 / 2));
            if k != 1.0 {
                s.extent = measure(&s.text, &s.style);
            }
            s.a = (c.0 - s.extent.0 / 2, c.1 - s.extent.1 / 2);
            s.b = at(s.b);
            continue;
        }
        let framed = matches!(s.kind, Kind::Box | Kind::Ellipse | Kind::Highlight | Kind::Blur | Kind::Spotlight | Kind::Magnify | Kind::Picture);
        if framed {
            let mut r = area(&s.frame(), to);
            if s.kind == Kind::Blur {
                r = Rect::new(r.x - grow, r.y - grow, r.w + 2 * grow, r.h + 2 * grow);
            }
            (s.a, s.b) = ((r.x, r.y), (r.right(), r.bottom()));
        } else {
            (s.a, s.b) = (at(s.a), at(s.b));
        }
        s.points.iter_mut().for_each(|p| *p = at(*p));
    }
    out
}

/// The commonest colour in `part`, or along its outside with `around`: what was there before something was put on it.
pub fn backdrop(i: &Image, part: &Rect, around: bool) -> u32 {
    let grown = Rect::new(part.x - 1, part.y - 1, part.w + 2, part.h + 2);
    let r = if around { grown } else { *part }.intersect(&whole(i));
    let mut seen = Vec::with_capacity((r.w * r.h) as usize);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            if !around || !part.contains(x, y) {
                let p = &i.bits()[(y as usize * i.w as usize + x as usize) * 4..][..3];
                seen.push(u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]));
            }
        }
    }
    seen.sort_unstable();
    seen.chunk_by(|a, b| a == b).max_by_key(|c| c.len()).map_or(0xFFFFFF, |c| c[0])
}

/// The picture without its annotations, but with everything that hides something or belongs to the picture.
pub fn seen(base: &Image, doc: &Doc) -> Result<Image> {
    let part = |s: &&Shape| matches!(s.kind, Kind::Blur | Kind::Eraser | Kind::Picture);
    render(base, &Doc { shapes: doc.shapes.iter().filter(part).cloned().collect(), crop: None, sheet: None }, &whole(base))
}

/// One area as an opaque picture to insert.
pub fn piece(i: &Image, part: &Rect) -> Result<Pixels> {
    let mut px = duplicate(i, part)?.bits().to_vec();
    px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    Ok(Pixels(Rc::new((px, part.w, part.h))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(i: &Image, x: i32, y: i32) -> u32 {
        let p = &i.bits()[((y * i.w + x) * 4) as usize..][..3];
        u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])
    }

    fn paper() -> Image {
        let i = Image::new(200, 100).unwrap();
        fill(i.dc(), &whole(&i), 0xFFFFFF);
        fill(i.dc(), &Rect::new(20, 10, 40, 20), 0x3060A0);
        i
    }

    fn shape(kind: Kind, a: Point, b: Point) -> Shape {
        Shape { b, ..Shape::new(kind, a, Style::NEW) }
    }

    fn sheet(d: &Doc) -> &Image {
        &d.sheet.as_ref().unwrap().0
    }

    #[test]
    fn four_turns_and_two_flips_come_back() {
        let base = paper();
        let mut d = Doc { crop: Some(Rect::new(10, 5, 100, 60)), ..Doc::default() };
        d.add(shape(Kind::Arrow, (30, 80), (90, 81)));
        d.add(shape(Kind::Blur, (20, 10), (60, 30)));
        let mut now = apply(&base, &d, &Op::Turn(1)).unwrap();
        assert_eq!((sheet(&now).w, sheet(&now).h), (100, 200));
        assert_eq!(now.shapes[0].a, (20, 30));
        assert_eq!(at(sheet(&now), 75, 25), 0x3060A0, "the blue area turned along");
        assert_eq!(now.shapes[1].frame(), Rect::new(70, 20, 20, 40), "and so did what hides it");
        for op in [Op::Turn(1), Op::Turn(2), Op::Flip(true), Op::Flip(true), Op::Flip(false), Op::Flip(false)] {
            now = apply(sheet(&now), &now, &op).unwrap();
        }
        assert_eq!((&now.shapes, now.crop), (&d.shapes, d.crop));
        assert!(sheet(&now).bits() == base.bits());
    }

    #[test]
    fn resizing_gives_the_exact_size_and_still_hides() {
        let base = paper();
        let mut d = Doc { crop: Some(Rect::new(10, 0, 100, 50)), ..Doc::default() };
        d.add(shape(Kind::Blur, (20, 10), (60, 30)));
        for (w, h) in [(33, 17), (250, 125), (100, 50)] {
            let n = apply(&base, &d, &Op::Resize(w, h)).unwrap();
            assert_eq!((sheet(&n).w, sheet(&n).h, n.crop), (w, h, None));
            let seen = render(sheet(&n), &n, &Rect::new(0, 0, w, h)).unwrap();
            let blue = seen.bits().chunks(4).filter(|p| p[0] > p[2].saturating_add(25)).count();
            assert_eq!(blue, 0, "nothing of the hidden area at {w} x {h}");
        }
        assert!(apply(&base, &d, &Op::Resize(100_000, 100_000)).is_err());
    }

    #[test]
    fn a_strip_disappears_with_what_was_on_it() {
        let base = paper();
        let mut d = Doc::default();
        d.add(shape(Kind::Box, (100, 45), (120, 55)));
        d.add(shape(Kind::Box, (100, 70), (120, 90)));
        d.add(shape(Kind::Box, (150, 20), (170, 90)));
        let n = apply(&base, &d, &Op::Strip(true, 40, 20)).unwrap();
        assert_eq!((sheet(&n).w, sheet(&n).h), (200, 80));
        assert_eq!(n.shapes.iter().map(Shape::frame).collect::<Vec<_>>(), [Rect::new(100, 50, 20, 20), Rect::new(150, 20, 20, 50)]);
        let n = apply(&base, &d, &Op::Strip(false, 30, 10)).unwrap();
        assert_eq!((sheet(&n).w, at(sheet(&n), 49, 15), at(sheet(&n), 50, 15)), (190, 0x3060A0, 0xFFFFFF));
        assert_eq!(apply(&base, &d, &Op::Strip(true, 0, 500)).unwrap(), d, "never takes everything");
        d.crop = Some(Rect::new(0, 30, 200, 40));
        assert_eq!(apply(&base, &d, &Op::Strip(true, 30, 40)).unwrap(), d, "what was cut away stays away");
    }

    #[test]
    fn captions_and_space_move_annotations_along() {
        let base = paper();
        let mut d = Doc::default();
        d.add(shape(Kind::Box, (20, 10), (60, 30)));
        let n = apply(&base, &d, &Op::Caption("Hình 1: một chú thích khá dài cho ảnh nhỏ".into(), true, 0x222222, Style { rgb: 0xFFFFFF, ..Style::NEW })).unwrap();
        let (text, by) = (&n.shapes[1], sheet(&n).h - 100);
        assert!(by > 40 && text.text.lines().count() > 1 && text.extent.0 <= 184 && text.bounds().bottom() <= by, "{text:?} {by}");
        assert_eq!(n.shapes[0].frame(), Rect::new(20, 10 + by, 40, 20));
        assert_eq!(at(sheet(&n), 1, 1), 0x222222);
        assert_eq!(at(sheet(&n), 25, 15 + by), 0x3060A0);
    }

    #[test]
    fn edges_tone_and_fill() {
        let base = paper();
        let d = Doc::default();
        let e = Edge { border: 2, border_rgb: 0xFF0000, torn: 0, fade: 0, sides: [true; 4], shadow: 8, dark: 100, back: 0xFFFFFF };
        let n = apply(&base, &d, &Op::Edge(e.clone())).unwrap();
        assert_eq!((sheet(&n).w, sheet(&n).h), (224, 124));
        assert_eq!(at(sheet(&n), 8, 8), 0xFF0000);
        assert!(at(sheet(&n), 211, 60) < 0xF0F0F0, "shadow on the right");
        assert_eq!(at(sheet(&n), 0, 0), 0xFFFFFF);
        let n = apply(&base, &d, &Op::Edge(Edge { torn: 14, shadow: 0, back: 0x00FF00, ..e })).unwrap();
        assert!((0..200).any(|x| at(sheet(&n), x, 99) == 0x00FF00) && sheet(&n).w == 200);
        assert!(sheet(&apply(&base, &d, &Op::Tone(Tone::SAME)).unwrap()).bits().chunks(4).zip(base.bits().chunks(4)).all(|(a, b)| a[..3] == b[..3]));
        let n = apply(&base, &d, &Op::Tone(Tone { invert: true, ..Tone::SAME })).unwrap();
        assert_eq!(at(sheet(&n), 100, 50), 0);
        let n = apply(&base, &d, &Op::Fill((100, 50), 0x112233, 10)).unwrap();
        assert_eq!((at(sheet(&n), 0, 0), at(sheet(&n), 25, 15)), (0x112233, 0x3060A0));
        assert_eq!(apply(&base, &d, &Op::Fill((500, 50), 0, 10)).unwrap(), d);
        assert_eq!(backdrop(&base, &Rect::new(20, 10, 40, 20), true), 0xFFFFFF);
    }

    /// Blue parts that can still be seen.
    fn blue(d: &Doc) -> usize {
        let i = sheet(d);
        let seen = render(i, d, &d.crop.unwrap_or(whole(i))).unwrap();
        seen.bits().chunks(4).filter(|p| p[0] > p[2].saturating_add(25)).count()
    }

    #[test]
    fn hidden_annotations_stay_hidden() {
        let base = Image::new(200, 100).unwrap();
        fill(base.dc(), &whole(&base), 0xFFFFFF);
        let mut d = Doc::default();
        let mut words = shape(Kind::Text, (40, 50), (40, 50));
        words.style = Style { rgb: 0x0000FF, ..Style::NEW };
        words.text = "Bí mật".into();
        words.extent = measure(&words.text, &words.style);
        d.add(words);
        let mut p = shape(Kind::Picture, (100, 10), (150, 90));
        p.picture = Some(Pixels(Rc::new(([255, 0, 0, 255].repeat(50 * 80), 50, 80))));
        d.add(p);
        d.add(shape(Kind::Blur, (30, 5), (155, 95)));
        let sharp = Op::Tone(Tone { sharp: 100, ..Tone::SAME });
        for op in [Op::Strip(true, 20, 30), Op::Strip(false, 60, 60), Op::Turn(1), Op::Turn(3), Op::Flip(true), Op::Resize(2000, 1000), Op::Resize(400, 50), Op::Resize(57, 31), sharp, Op::Grow([20; 4], 0xFFFFFF)] {
            assert_eq!(blue(&apply(&base, &d, &op).unwrap()), 0, "{op:?}");
        }
        // And the same for what is hidden in the picture itself.
        let base = paper();
        let mut d = Doc::default();
        d.add(shape(Kind::Blur, (20, 10), (60, 30)));
        for op in [Op::Resize(2000, 1000), Op::Resize(400, 50), Op::Tone(Tone { sharp: 100, ..Tone::SAME })] {
            assert_eq!(blue(&apply(&base, &d, &op).unwrap()), 0, "{op:?}");
        }
    }

    #[test]
    fn rubbed_out_and_moved_parts_belong_to_the_picture() {
        let base = paper();
        let mut d = Doc::default();
        let mut rub = shape(Kind::Eraser, (10, 20), (70, 20));
        rub.points = vec![(10, 20), (70, 20)];
        rub.style = Style { rgb: 0xFFFFFF, width: 40, shadow: false, ..Style::NEW };
        d.add(rub);
        let r = Rect::new(15, 5, 60, 40);
        assert!(piece(&seen(&base, &d).unwrap(), &r).unwrap().0 .0.chunks(4).all(|p| p[..3] == [255; 3]), "stays rubbed out");
        for op in [Op::Tone(Tone { invert: true, ..Tone::SAME }), Op::Fill((150, 80), 0, 10)] {
            let n = apply(&base, &d, &op).unwrap();
            assert!(n.shapes.is_empty() && sheet(&n).bits().chunks(4).all(|p| p[..3] == [0; 3]), "{op:?} without streaks");
        }
        let mut p = shape(Kind::Picture, (100, 50), (120, 70));
        p.picture = Some(Pixels(Rc::new(([255, 0, 0, 255].repeat(400), 20, 20))));
        d.add(p);
        let n = apply(&base, &d, &Op::Clear(Rect::new(95, 45, 30, 15), 0xFFFFFF)).unwrap();
        assert_eq!((at(sheet(&n), 110, 55), at(sheet(&n), 110, 65), n.shapes.len()), (0xFFFFFF, 0x0000FF, 0));
    }

    #[test]
    fn new_space_does_not_show_what_was_cut_away() {
        let base = paper();
        let mut d = Doc { crop: Some(Rect::new(0, 0, 200, 50)), ..Doc::default() };
        d.add(Shape { style: Style { width: 2, ..Style::NEW }, ..shape(Kind::Box, (90, 70), (110, 80)) });
        let n = apply(&base, &d, &Op::Grow([0, 0, 0, 50], 0xFFFFFF)).unwrap();
        assert_eq!((n.shapes.len(), sheet(&n).h), (0, 100));
        d.add(shape(Kind::Arrow, (150, 40), (150, 90)));
        let n = apply(&base, &d, &Op::Grow([0, 0, 0, 50], 0xFFFFFF)).unwrap();
        assert_eq!(at(sheet(&n), 150, 70), 0xFFFFFF, "cut off arrow stays cut off");
        assert!(n.shapes.is_empty());
        // A crop left over from a picture of another shape.
        d.crop = Some(Rect::new(0, 500, 500, 500));
        apply(&base, &d, &Op::Grow([5; 4], 0)).unwrap();
        assert!(apply(&base, &d, &Op::Resize(20_000, 20_000)).is_err());
    }

    /// Times on a 4K picture.
    #[test]
    #[ignore]
    fn cost() {
        let base = Image::new(3840, 2160).unwrap();
        (0..60).for_each(|i| fill(base.dc(), &Rect::new(i * 64, 0, 32, 2160), 0x3060A0 + i as u32 * 900));
        let mut d = Doc::default();
        d.add(shape(Kind::Box, (200, 100), (1600, 900)));
        let edge = Edge { border: 2, border_rgb: 0, torn: 20, fade: 0, sides: [true; 4], shadow: 12, dark: 45, back: 0xFFFFFF };
        let ops = [
            Op::Resize(1920, 1080), Op::Resize(5000, 2812), Op::Turn(1), Op::Turn(2), Op::Flip(true), Op::Angle(3.5, 0xFFFFFF), Op::Strip(true, 500, 300),
            Op::Grow([40; 4], 0), Op::Edge(edge), Op::Tone(Tone { light: 10, saturation: 20, ..Tone::SAME }), Op::Tone(Tone { sharp: 40, ..Tone::SAME }),
            Op::Fill((40, 40), 0xFF, 20), Op::Clear(Rect::new(5, 5, 900, 900), 0),
        ];
        for op in ops {
            let t = std::time::Instant::now();
            apply(&base, &d, &op).unwrap();
            println!("{:.0} ms  {}", t.elapsed().as_secs_f64() * 1000.0, format!("{op:?}").chars().take(40).collect::<String>());
        }
        let t = std::time::Instant::now();
        let s = seen(&base, &d).unwrap();
        let r = Rect::new(300, 300, 1200, 800);
        piece(&s, &r).unwrap();
        backdrop(&s, &r, true);
        println!("{:.0} ms  lifting an area", t.elapsed().as_secs_f64() * 1000.0);
    }

    #[test]
    fn moved_content_keeps_hidden_things_hidden() {
        let base = paper();
        let mut d = Doc::default();
        d.add(shape(Kind::Blur, (18, 8), (62, 32)));
        d.add(shape(Kind::Box, (30, 12), (50, 25)));
        let c = piece(&seen(&base, &d).unwrap(), &Rect::new(15, 5, 60, 40)).unwrap().0;
        assert!(c.0.chunks(4).all(|p| p[..3] != [0xA0, 0x60, 0x30]), "blurred");
        assert!(c.0.chunks(4).all(|p| p[..3] != [0x23, 0x11, 0xE8]), "without the annotation");
    }
}
