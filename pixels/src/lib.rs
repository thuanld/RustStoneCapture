//! Pixel loops of RustStone. A crate of its own only so it can be compiled for speed; the rest is compiled for size.
//! Never inlined: inside a caller compiled for size they would lose that again.

/// x, y, width, height.
#[derive(Clone, Copy)]
pub struct Part {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Weights of one axis add up to this.
const ONE: f64 = 4096.0;

struct Axis {
    /// First source index and its weights, per target index.
    taps: Vec<(usize, Vec<u32>)>,
}

impl Axis {
    /// For target positions `from..to` when target `p` shows the sources `p / k .. (p + 1) / k`.
    fn new(from: i32, to: i32, k: f64, len: i32) -> Self {
        let taps = (from..to).map(|p| {
            let end = len as f64;
            let a = (p as f64 / k).clamp(0.0, end - 1.0);
            let b = ((p + 1) as f64 / k).clamp(a + 1e-6, end);
            let (first, last) = (a.floor() as usize, (b.ceil() as usize).min(len as usize));
            // Rounding running totals instead of single weights keeps the sum exact.
            let total = |i: usize| (((i as f64).clamp(a, b) - a) / (b - a) * ONE).round() as u32;
            (first, (first..last).map(|i| total(i + 1) - total(i)).collect())
        });
        Self { taps: taps.collect() }
    }

    /// For enlarging: each target pixel mixes the two nearest sources.
    fn soft(n: i32, k: f64, len: i32) -> Self {
        let taps = (0..n).map(|p| {
            let c = ((p as f64 + 0.5) / k - 0.5).clamp(0.0, (len - 1) as f64);
            let second = ((c - c.floor()) * ONE).round() as u32;
            let first = c.floor() as usize;
            if second == 0 || first + 1 >= len as usize { (first, vec![ONE as u32]) } else { (first, vec![ONE as u32 - second, second]) }
        });
        Self { taps: taps.collect() }
    }
}

/// Scales a picture for display. Every target pixel depends only on its own position, so any part can be
/// redone alone and still match its surroundings; StretchBlt cannot do that.
///
/// Fills `part` of the target with the source scaled by `k`, its top left corner at `origin`.
/// Both are 32-bit pictures given as bytes and width; `part` must lie inside the target and the scaled source.
#[inline(never)]
pub fn scale(src: (&[u8], i32), dst: (&mut [u8], i32), part: &Part, origin: (i32, i32), k: f64) {
    if part.w <= 0 || part.h <= 0 {
        return;
    }
    let sh = (src.0.len() / 4 / src.1 as usize) as i32;
    let xs = Axis::new(part.x - origin.0, part.x + part.w - origin.0, k, src.1);
    let ys = Axis::new(part.y - origin.1, part.y + part.h - origin.1, k, sh);
    resample(src, dst, part, &xs, &ys);
}

/// The whole source in a new size; enlarging is smooth, not blocky.
#[inline(never)]
pub fn resize(src: (&[u8], i32), w: i32, h: i32) -> Vec<u8> {
    let sh = (src.0.len() / 4 / src.1 as usize) as i32;
    let axis = |n: i32, len: i32| {
        let k = n as f64 / len as f64;
        if k > 1.0 { Axis::soft(n, k, len) } else { Axis::new(0, n, k, len) }
    };
    let mut out = vec![0; w as usize * h as usize * 4];
    resample(src, (&mut out, w), &Part { x: 0, y: 0, w, h }, &axis(w, src.1), &axis(h, sh));
    out
}

#[inline(never)]
fn resample(src: (&[u8], i32), dst: (&mut [u8], i32), part: &Part, xs: &Axis, ys: &Axis) {
    let (sw, dw) = (src.1 as usize, dst.1 as usize);
    let mut row = vec![0u32; part.w as usize * 3];
    let mut sum = row.clone();
    let mut have = usize::MAX;
    for (i, (first, weights)) in ys.taps.iter().enumerate() {
        sum.fill(0);
        for (j, wy) in weights.iter().enumerate() {
            // Neighbouring target rows share a source row.
            if have != first + j {
                have = first + j;
                squeeze(&src.0[have * sw * 4..][..sw * 4], xs, &mut row);
            }
            for (s, r) in sum.iter_mut().zip(&row) {
                *s += r * wy;
            }
        }
        let at = ((part.y as usize + i) * dw + part.x as usize) * 4;
        for (d, s) in dst.0[at..][..part.w as usize * 4].chunks_exact_mut(4).zip(sum.chunks_exact(3)) {
            for c in 0..3 {
                d[c] = (s[c] >> 20) as u8;
            }
        }
    }
}

#[inline(never)]
fn squeeze(line: &[u8], xs: &Axis, out: &mut [u32]) {
    for (o, (first, weights)) in out.chunks_exact_mut(3).zip(&xs.taps) {
        let mut s = [0u32; 3];
        for (p, w) in line[first * 4..].chunks_exact(4).zip(weights) {
            s[0] += u32::from(p[0]) * w;
            s[1] += u32::from(p[1]) * w;
            s[2] += u32::from(p[2]) * w;
        }
        for c in 0..3 {
            o[c] = s[c] >> 4;
        }
    }
}


/// Soft black copy of premultiplied pixels: two passes of a box with radius `by`, at 45% strength.
#[inline(never)]
pub fn shadow(px: &[u32], w: usize, by: usize) -> Vec<u32> {
    let h = px.len() / w.max(1);
    // Division by the box size as a multiplication; exact enough for sums of bytes.
    let n = 2 * by as u32 + 1;
    let share = (1 << 20) / n + 1;
    let mut a: Vec<u8> = px.iter().map(|p| (p >> 24) as u8).collect();
    let mut b = vec![0u8; a.len()];
    let mut sums = vec![0u32; w];
    for _ in 0..2 {
        for (from, to) in a.chunks_exact(w).zip(b.chunks_exact_mut(w)) {
            let mut sum: u32 = from.iter().take(by).map(|v| u32::from(*v)).sum();
            for i in 0..w {
                if i + by < w {
                    sum += u32::from(from[i + by]);
                }
                to[i] = ((sum * share) >> 20) as u8;
                if i >= by {
                    sum -= u32::from(from[i - by]);
                }
            }
        }
        // Downwards row by row, with one running sum per column: columns one by one would miss the cache.
        sums.fill(0);
        for row in b.chunks_exact(w).take(by) {
            sums.iter_mut().zip(row).for_each(|(s, v)| *s += u32::from(*v));
        }
        for y in 0..h {
            if y + by < h {
                sums.iter_mut().zip(&b[(y + by) * w..][..w]).for_each(|(s, v)| *s += u32::from(*v));
            }
            a[y * w..][..w].iter_mut().zip(&sums).for_each(|(t, s)| *t = ((s * share) >> 20) as u8);
            if y >= by {
                sums.iter_mut().zip(&b[(y - by) * w..][..w]).for_each(|(s, v)| *s -= u32::from(*v));
            }
        }
    }
    a.iter().map(|a| (u32::from(*a) * 115 / 255) << 24).collect()
}

/// Puts premultiplied pixels over a row; `percent` weakens them.
#[inline(never)]
pub fn over(row: &mut [u8], from: &[u32], percent: u32) {
    for (d, s) in row.chunks_exact_mut(4).zip(from) {
        if *s == 0 {
            continue;
        }
        let left = 255 - (s >> 24) * percent / 100;
        for (c, d) in d[..3].iter_mut().enumerate() {
            let s = (s >> (8 * c) & 255) * percent / 100;
            *d = (s + (u32::from(*d) * left + 127) / 255).min(255) as u8;
        }
    }
}

/// Darkens a row to `keep` percent, except pixels inside one of the `lit` stretches.
#[inline(never)]
pub fn dim(row: &mut [u8], start: i32, keep: u32, lit: &[(i32, i32)]) {
    let share = keep * 65536 / 100;
    for (x, p) in (start..).zip(row.chunks_exact_mut(4)) {
        if !lit.iter().any(|(a, b)| x >= *a && x < *b) {
            p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * share) >> 16) as u8);
        }
    }
}

/// Mirrors sideways if asked, then turns clockwise by `quarters`.
#[inline(never)]
pub fn turn(src: &[u8], w: usize, h: usize, quarters: u8, mirror: bool) -> Vec<u8> {
    let (dw, dh) = if quarters.is_multiple_of(2) { (w, h) } else { (h, w) };
    let mut out = vec![0u8; src.len()];
    // Small blocks, because reading a picture column by column is slow.
    const BLOCK: usize = 32;
    for top in (0..dh).step_by(BLOCK) {
        for left in (0..dw).step_by(BLOCK) {
            for y in top..(top + BLOCK).min(dh) {
                let right = (left + BLOCK).min(dw);
                for (x, d) in (left..right).zip(out[(y * dw + left) * 4..(y * dw + right) * 4].chunks_exact_mut(4)) {
                    let (sx, sy) = match quarters % 4 {
                        0 => (x, y),
                        1 => (y, h - 1 - x),
                        2 => (w - 1 - x, h - 1 - y),
                        _ => (w - 1 - y, x),
                    };
                    let sx = if mirror { w - 1 - sx } else { sx };
                    d.copy_from_slice(&src[(sy * w + sx) * 4..][..4]);
                }
            }
        }
    }
    out
}

/// Turns by any angle, clockwise, into a target of the given size with the same centre.
#[inline(never)]
pub fn rotate(src: &[u8], w: i32, h: i32, out: (i32, i32), degrees: f64, back: [u8; 3]) -> Vec<u8> {
    const UNIT: f64 = 65536.0;
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (step_x, step_y) = ((cos * UNIT).round() as i64, (-sin * UNIT).round() as i64);
    let row = w as usize * 4;
    let mut v = vec![0u8; out.0 as usize * out.1 as usize * 4];
    for (y, line) in v.chunks_exact_mut(out.0 as usize * 4).enumerate() {
        let (dx, dy) = (0.5 - out.0 as f64 / 2.0, y as f64 + 0.5 - out.1 as f64 / 2.0);
        // Source position in 1/65536 pixels; exact at the start of each row.
        let mut sx = ((dx * cos + dy * sin + w as f64 / 2.0 - 0.5) * UNIT).round() as i64;
        let mut sy = ((dy * cos - dx * sin + h as f64 / 2.0 - 0.5) * UNIT).round() as i64;
        for d in line.chunks_exact_mut(4) {
            let (ix, iy) = ((sx >> 16) as i32, (sy >> 16) as i32);
            let (fx, fy) = ((sx >> 8 & 0xFF) as u32, (sy >> 8 & 0xFF) as u32);
            let mix = |p: [u8; 4]| {
                let p = p.map(u32::from);
                (((p[0] * (256 - fx) + p[1] * fx) * (256 - fy) + (p[2] * (256 - fx) + p[3] * fx) * fy + 0x8000) >> 16) as u8
            };
            if ix >= 0 && iy >= 0 && ix < w - 1 && iy < h - 1 {
                let i = iy as usize * row + ix as usize * 4;
                let (a, b) = (&src[i..i + 8], &src[i + row..i + row + 8]);
                d[..3].iter_mut().enumerate().for_each(|(c, d)| *d = mix([a[c], a[c + 4], b[c], b[c + 4]]));
            } else if ix < -1 || iy < -1 || ix >= w || iy >= h {
                d[..3].copy_from_slice(&back);
            } else {
                let get = |x: i32, y: i32, c: usize| if x >= 0 && y >= 0 && x < w && y < h { src[y as usize * row + x as usize * 4 + c] } else { back[c] };
                d[..3].iter_mut().enumerate().for_each(|(c, d)| *d = mix([get(ix, iy, c), get(ix + 1, iy, c), get(ix, iy + 1, c), get(ix + 1, iy + 1, c)]));
            }
            sx += step_x;
            sy += step_y;
        }
    }
    v
}

/// Colour curves per channel (blue, green, red), then saturation where 256 changes nothing.
#[inline(never)]
pub fn tone(px: &mut [u8], curves: &[[u8; 256]; 3], saturation: i32) {
    for p in px.chunks_exact_mut(4) {
        for c in 0..3 {
            p[c] = curves[c][p[c] as usize];
        }
        if saturation != 256 {
            let grey = (i32::from(p[2]) * 77 + i32::from(p[1]) * 150 + i32::from(p[0]) * 29) >> 8;
            p[..3].iter_mut().for_each(|v| *v = (grey + (((i32::from(*v) - grey) * saturation) >> 8)).clamp(0, 255) as u8);
        }
    }
}

/// Makes edges stronger by the difference to the four neighbours. 100 is a lot.
#[inline(never)]
pub fn sharpen(px: &mut [u8], w: usize, amount: i32) {
    let src = px.to_vec();
    let (row, h) = (w * 4, px.len() / 4 / w);
    if w < 3 {
        return;
    }
    for y in 1..h.saturating_sub(1) {
        let (above, here, below) = (&src[(y - 1) * row..][..row], &src[y * row..][..row], &src[(y + 1) * row..][..row]);
        for (i, d) in px[y * row..][..row].iter_mut().enumerate().take(row - 4).skip(4) {
            let v = i32::from(here[i]);
            let around = i32::from(here[i - 4]) + i32::from(here[i + 4]) + i32::from(above[i]) + i32::from(below[i]);
            // The fourth byte of a pixel is not used.
            *d = (v + (4 * v - around) * amount / 200).clamp(0, 255) as u8;
        }
    }
}

/// Colours the connected area around a pixel whose colours differ from it by at most `tolerance` per channel.
/// Returns false if nothing changed.
#[inline(never)]
pub fn flood(px: &mut [u8], w: usize, at: (usize, usize), color: [u8; 3], tolerance: i32) -> bool {
    let h = px.len() / 4 / w;
    let i = (at.1 * w + at.0) * 4;
    let seed = [px[i], px[i + 1], px[i + 2]];
    let mut done = vec![false; w * h];
    let fits = |px: &[u8], done: &[bool], x: usize, y: usize| {
        let i = y * w + x;
        !done[i] && px[i * 4..][..3].iter().zip(seed).all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= tolerance)
    };
    let mut todo = vec![at];
    let mut changed = false;
    while let Some((x, y)) = todo.pop() {
        if !fits(px, &done, x, y) {
            continue;
        }
        let mut from = x;
        while from > 0 && fits(px, &done, from - 1, y) {
            from -= 1;
        }
        let mut to = x + 1;
        while to < w && fits(px, &done, to, y) {
            to += 1;
        }
        // One entry per stretch above and below is enough.
        for ny in [y.checked_sub(1), Some(y + 1).filter(|y| *y < h)].into_iter().flatten() {
            let mut inside = false;
            for x in from..to {
                let now = fits(px, &done, x, ny);
                if now && !inside {
                    todo.push((x, ny));
                }
                inside = now;
            }
        }
        for x in from..to {
            let i = y * w + x;
            done[i] = true;
            changed |= px[i * 4..][..3] != color;
            px[i * 4..][..3].copy_from_slice(&color);
        }
    }
    changed
}

/// Transparency of a picture with torn or fading edges. `sides`: left, top, right, bottom.
#[inline(never)]
pub fn edge_mask(w: usize, h: usize, sides: [bool; 4], torn: i32, fade: i32) -> Vec<u8> {
    let noise = |side: usize, i: usize, step: usize| {
        let at = |n: usize| {
            let mut k = (n as u32 + 1).wrapping_mul(374_761_393) ^ (side as u32 * 7 + step as u32).wrapping_mul(668_265_263);
            k = (k ^ (k >> 13)).wrapping_mul(1_274_126_177);
            ((k >> 16) & 0xFF) as f32 / 255.0
        };
        let f = (i % step) as f32 / step as f32;
        at(i / step) * (1.0 - f) + at(i / step + 1) * f
    };
    // How deep the paper is torn at each place along each side.
    let depth: Vec<Vec<f32>> = (0..4)
        .map(|s| (0..if s % 2 == 0 { h } else { w }).map(|i| torn as f32 * (0.55 * noise(s, i, 23) + 0.3 * noise(s, i, 7) + 0.15 * noise(s, i, 2))).collect())
        .collect();
    let mut out = vec![255u8; w * h];
    let band = torn.max(fade).max(0) as usize + 1;
    let mut soften = |x: usize, y: usize| {
        let mut a = 1.0f32;
        for (s, (d, i)) in [(x, y), (y, x), (w - 1 - x, y), (h - 1 - y, x)].into_iter().enumerate() {
            if sides[s] {
                if torn > 0 {
                    a = a.min((d as f32 + 1.0 - depth[s][i]).clamp(0.0, 1.0));
                }
                if fade > 0 {
                    a = a.min((d as f32 + 0.5) / fade as f32);
                }
            }
        }
        out[y * w + x] = (a * 255.0) as u8;
    };
    // Only what is near a side can change.
    for y in 0..h {
        if y < band || y + band >= h || w <= 2 * band {
            (0..w).for_each(|x| soften(x, y));
        } else {
            (0..band).chain(w - band..w).for_each(|x| soften(x, y));
        }
    }
    out
}

/// One row of opaque pixels with a transparency per pixel, as premultiplied ARGB.
#[inline(never)]
pub fn veil(row: &[u8], mask: &[u8], out: &mut [u32]) {
    for ((d, p), a) in out.iter_mut().zip(row.chunks_exact(4)).zip(mask) {
        let a = u32::from(*a);
        let c = |v: u8| u32::from(v) * a / 255;
        *d = a << 24 | c(p[2]) << 16 | c(p[1]) << 8 | c(p[0]);
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn part(x: i32, y: i32, w: i32, h: i32) -> Part {
        Part { x, y, w, h }
    }

    #[test]
    fn a_shadow_of_a_solid_area_is_even_and_fades_at_the_edge() {
        let px: Vec<u32> = (0..40 * 40).map(|i| if (10..30).contains(&(i % 40)) && (10..30).contains(&(i / 40)) { 0xFF00_0000 } else { 0 }).collect();
        let s = shadow(&px, 40, 3);
        let at = |x: usize, y: usize| s[y * 40 + x] >> 24;
        assert_eq!((at(20, 20), at(1, 20), at(20, 1)), (115, 0, 0));
        assert!(at(10, 20) > at(8, 20) && at(8, 20) > at(5, 20));
        assert_eq!(at(8, 20), at(20, 8), "the same in both directions");
    }

    fn noise(w: i32, h: i32) -> Vec<u8> {
        let mut x = 7u32;
        (0..w * h * 4)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (x >> 16) as u8
            })
            .collect()
    }

    #[test]
    fn a_part_matches_the_whole_at_any_scale() {
        let src = noise(97, 61);
        for k in [0.03, 0.31, 0.77, 1.0, 1.5, 4.0] {
            let (w, h) = ((97.0 * k) as i32 + 1, (61.0 * k) as i32 + 1);
            let mut whole = vec![0; (w * h * 4) as usize];
            scale((&src, 97), (&mut whole, w), &part(0, 0, w, h), (0, 0), k);
            let mut parts = vec![0; whole.len()];
            for r in [part(0, 0, w / 2, h), part(w / 2, 0, w - w / 2, h / 3), part(w / 2, h / 3, w - w / 2, h - h / 3)] {
                scale((&src, 97), (&mut parts, w), &r, (0, 0), k);
            }
            assert!(whole == parts, "scale {k}");
        }
    }

    #[test]
    fn plain_colours_and_full_size_are_exact() {
        let mut out = vec![0; 40 * 40 * 4];
        scale((&vec![255; 90 * 90 * 4], 90), (&mut out, 40), &part(0, 0, 40, 40), (0, 0), 40.0 / 90.0);
        assert!(out.chunks(4).all(|p| p[..3] == [255; 3]), "white stays white");
        let src = noise(20, 20);
        let mut out = vec![0; src.len()];
        scale((&src, 20), (&mut out, 20), &part(0, 0, 20, 20), (0, 0), 1.0);
        assert!(out.chunks(4).zip(src.chunks(4)).all(|(a, b)| a[..3] == b[..3]));
    }

    #[test]
    fn turning_four_times_and_mirroring_twice_change_nothing() {
        let src = noise(7, 5);
        let once = turn(&src, 7, 5, 1, false);
        assert_eq!(once[4 * 4..][..4], src[..4], "top left goes to the top right");
        assert!(turn(&once, 5, 7, 3, false) == src);
        assert!(turn(&turn(&src, 7, 5, 2, false), 7, 5, 2, false) == src);
        assert!(turn(&turn(&src, 7, 5, 0, true), 7, 5, 0, true) == src);
        let same = rotate(&src, 7, 5, (7, 5), 0.0, [0; 3]);
        assert!(same.chunks(4).zip(src.chunks(4)).all(|(a, b)| a[..3] == b[..3]));
        let quarter = rotate(&src, 7, 5, (5, 7), 90.0, [0; 3]);
        assert!(quarter.chunks(4).zip(once.chunks(4)).all(|(a, b)| a[..3] == b[..3]), "clockwise like turn");
    }

    #[test]
    fn flood_stays_inside_its_border() {
        let (w, h) = (20, 12);
        let mut px = vec![255u8; w * h * 4];
        for y in 0..h {
            px[(y * w + 10) * 4..][..3].fill(0);
        }
        px[(3 * w + 4) * 4] = 250;
        assert!(flood(&mut px, w, (2, 2), [90, 91, 92], 8));
        let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
        assert_eq!((at(0, 11), at(4, 3), at(10, 5), at(15, 5)), ([90, 91, 92], [90, 91, 92], [0; 3], [255; 3]));
        assert!(!flood(&mut px, w, (2, 2), [90, 91, 92], 8), "nothing left to colour");
    }

    #[test]
    fn resizing_and_tone() {
        let src = noise(9, 9);
        assert!(resize((&src, 9), 9, 9).chunks(4).zip(src.chunks(4)).all(|(a, b)| a[..3] == b[..3]));
        assert!(resize((&[200; 9 * 9 * 4], 9), 31, 4).chunks(4).all(|p| p[..3] == [200; 3]));
        let same: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut px = src.clone();
        tone(&mut px, &[same; 3], 256);
        assert!(px == src);
        tone(&mut px, &[same; 3], 0);
        assert!(px.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]), "no saturation is grey");
        let m = edge_mask(50, 40, [false, false, false, true], 12, 0);
        assert!(m[..50 * 27].iter().all(|a| *a == 255) && m[50 * 39..].iter().any(|a| *a < 255));
    }

    #[test]
    fn halving_averages_four_pixels() {
        let src: Vec<u8> = [0u8, 100, 200, 60].iter().flat_map(|v| [*v; 4]).collect();
        let mut out = vec![0; 4];
        scale((&src, 2), (&mut out, 1), &part(0, 0, 1, 1), (0, 0), 0.5);
        assert_eq!(out[0], 90);
    }
}
