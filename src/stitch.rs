//! Joins frames of a scrolling area into one tall picture.
//!
//! Every pixel row is cut into cells and hashed. The scroll distance is the shift under which most cells of
//! the new frame are found again in the old one. Cells that did not move at all (fixed headers, footers,
//! side bars) carry no information about scrolling and are left out.

const CELLS: usize = 16;
/// Hash of a cell with a single colour, which would match anywhere.
const BLANK: u32 = 0;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Step {
    /// Nothing moved: the end of the page.
    End,
    /// Rows scrolled.
    Moved(usize),
    /// No reliable overlap with the previous frame.
    Lost,
}

pub struct Stitcher {
    w: usize,
    h: usize,
    /// Always ends with the complete last frame, except a fixed header.
    rows: Vec<u8>,
    cells: Vec<u32>,
}

impl Stitcher {
    /// `frame` holds w*h 32-bit pixels, top row first.
    pub fn new(frame: &[u8], w: usize, h: usize) -> Self {
        Self { w, h, rows: frame.to_vec(), cells: hash(frame, w) }
    }

    pub fn height(&self) -> usize {
        self.rows.len() / (self.w * 4)
    }

    pub fn into_rows(self) -> Vec<u8> {
        self.rows
    }

    /// `expected` is the distance the wheel should have moved, if already known.
    pub fn add(&mut self, frame: &[u8], expected: Option<usize>) -> Step {
        let next = hash(frame, self.w);
        let step = compare(&self.cells, &next, expected);
        let Step::Moved(shift) = step else { return step };
        // Rows at the bottom that stayed put are a fixed footer: drop them and add them back at the new end.
        let still = |y: usize| {
            let (a, b) = (&self.cells[y * CELLS..][..CELLS], &next[y * CELLS..][..CELLS]);
            a.iter().zip(b).filter(|(p, q)| p != q).count() <= 1
        };
        let footer = (0..self.h).rev().take_while(|&y| still(y)).count();
        if footer + shift > self.h {
            return Step::Lost;
        }
        let stride = self.w * 4;
        self.rows.truncate(self.rows.len() - footer * stride);
        self.rows.extend_from_slice(&frame[(self.h - footer - shift) * stride..]);
        self.cells = next;
        step
    }
}

fn hash(frame: &[u8], w: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(frame.len() / (w * 4) * CELLS);
    for row in frame.chunks_exact(w * 4) {
        for c in 0..CELLS {
            let cell = &row[w * c / CELLS * 4..w * (c + 1) / CELLS * 4];
            let mut px = cell.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0]));
            let first = px.clone().next().unwrap_or(0);
            if px.clone().all(|p| p == first) {
                out.push(BLANK);
            } else {
                let h = px.try_fold(0x811C_9DC5u32, |h, p| Some((h ^ p).wrapping_mul(0x0100_0193).rotate_left(5))).unwrap_or(1);
                out.push(h.max(1));
            }
        }
    }
    out
}

fn compare(prev: &[u32], next: &[u32], hint: Option<usize>) -> Step {
    let h = prev.len() / CELLS;
    let informative = prev.iter().zip(next).filter(|(p, q)| **p != BLANK || **q != BLANK).count();
    let moved: Vec<bool> = prev.iter().zip(next).map(|(p, q)| p != q).collect();
    let changed = moved.iter().filter(|m| **m).count();
    // A blinking caret or a clock is not scrolling.
    if changed <= 2 + informative / 200 {
        return Step::End;
    }
    // Every shift must leave a fifth of the frame as overlap.
    let counts: Vec<(usize, usize)> = (1..=h - h / 5)
        .map(|s| {
            let (mut hits, mut misses) = (0, 0);
            let at = s * CELLS;
            for i in 0..prev.len() - at {
                let (p, q) = (prev[i + at], next[i]);
                if (p == BLANK && q == BLANK) || !moved[i] || !moved[i + at] {
                    continue;
                }
                if p == q {
                    hits += 1;
                } else {
                    misses += 1;
                }
            }
            (hits, misses)
        })
        .collect();
    // The share of matching cells decides, not their number: in a table of nearly equal rows a wrong small
    // shift matches many cells but never all of them.
    let most = counts.iter().map(|c| c.0).max().unwrap_or(0);
    let score = |s: usize| {
        let (hits, misses) = counts[s - 1];
        if hits < 12 || hits < most / 8 { 0 } else { hits * 10_000 / (hits + misses) }
    };
    let best = (1..=counts.len()).map(score).max().unwrap_or(0);
    if best < 6_000 {
        return Step::Lost;
    }
    // Repeating content fits several shifts equally well; the wheel moves by a steady amount.
    let good = (1..=counts.len()).filter(|&s| score(s) >= best - best / 200);
    let pick = match hint {
        Some(want) => good.min_by_key(|s| s.abs_diff(want)),
        None => good.max_by_key(|&s| (score(s), counts[s - 1].0)),
    };
    pick.map_or(Step::Lost, Step::Moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 320;
    const H: usize = 200;

    /// Something like text: lines of 10 px separated by 6 blank rows, all different.
    fn page(rows: usize, seed: u32) -> Vec<u8> {
        let mut v = Vec::with_capacity(rows * W * 4);
        for y in 0..rows {
            for x in 0..W {
                let ink = y % 16 < 10 && x < 40 + (y / 16 * 37) % 270 && noise(x / 2, y / 2, seed).is_multiple_of(3);
                let c = if ink { 20 } else { 255 };
                v.extend_from_slice(&[c, c, c, 0]);
            }
        }
        v
    }

    fn noise(x: usize, y: usize, seed: u32) -> u32 {
        let mut n = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ seed;
        n = (n ^ n >> 13).wrapping_mul(1_274_126_177);
        n ^ n >> 16
    }

    fn view(page: &[u8], at: usize) -> Vec<u8> {
        page[at * W * 4..(at + H) * W * 4].to_vec()
    }

    fn paint(frame: &mut [u8], x: std::ops::Range<usize>, y: std::ops::Range<usize>, seed: u32) {
        for yy in y {
            for xx in x.clone() {
                let c = (noise(xx, yy, seed) % 200) as u8;
                frame[(yy * W + xx) * 4..][..3].copy_from_slice(&[c, 90, c]);
            }
        }
    }

    #[test]
    fn plain_page_is_rebuilt_exactly() {
        let p = page(1000, 1);
        let mut s = Stitcher::new(&view(&p, 0), W, H);
        for at in [100, 220, 300, 430, 550, 700, 790, 800] {
            assert!(matches!(s.add(&view(&p, at), None), Step::Moved(_)), "at {at}");
        }
        assert_eq!(s.add(&view(&p, 800), None), Step::End);
        assert_eq!(s.height(), 1000);
        assert!(s.into_rows() == p);
    }

    #[test]
    fn header_footer_side_bar_and_scroll_bar() {
        let p = page(900, 2);
        let shot = |at: usize| {
            let mut f = view(&p, at);
            paint(&mut f, 0..W, 0..24, 7);
            paint(&mut f, 0..W, H - 20..H, 8);
            paint(&mut f, 0..60, 24..H - 20, 9);
            let thumb = 24 + at / 6;
            paint(&mut f, W - 12..W, thumb..thumb + 30, 1);
            f
        };
        let mut s = Stitcher::new(&shot(0), W, H);
        for at in [90, 180, 270, 360, 450, 540, 630, 700] {
            assert!(matches!(s.add(&shot(at), None), Step::Moved(_)), "at {at}");
        }
        assert_eq!(s.height(), 900);
        let out = s.into_rows();
        // Text between side bar and scroll bar, below the header and above the footer.
        for y in 24..880 {
            let at = |v: &[u8]| v[(y * W + 60) * 4..(y * W + W - 12) * 4].to_vec();
            assert!(at(&out) == at(&p), "row {y}");
        }
    }

    #[test]
    fn repeating_rows_follow_the_steady_wheel() {
        // Only one line in eight is unique.
        let mut p = page(1200, 3);
        for y in 0..1200 {
            if y / 16 % 8 != 0 {
                let from = (16 + y % 16) * W * 4;
                p.copy_within(from..from + W * 4, y * W * 4);
            }
        }
        let mut s = Stitcher::new(&view(&p, 0), W, H);
        for i in 1..=10 {
            assert_eq!(s.add(&view(&p, i * 100), (i > 1).then_some(100)), Step::Moved(100), "step {i}");
        }
        assert!(s.into_rows() == p);
    }

    #[test]
    fn caret_is_not_scrolling_and_a_jump_is_noticed() {
        let p = page(2000, 4);
        let mut s = Stitcher::new(&view(&p, 0), W, H);
        let mut blink = view(&p, 0);
        paint(&mut blink, 100..102, 40..42, 5);
        assert_eq!(s.add(&blink, None), Step::End);
        assert_eq!(s.add(&view(&p, 1500), None), Step::Lost);
        assert_eq!(s.height(), H, "a lost frame adds nothing");
        assert_eq!(s.add(&view(&p, 100), None), Step::Moved(100), "and the next good one still fits");
    }

    #[test]
    fn table_whose_rows_differ_only_in_one_column() {
        // Same text in every row except a narrow unique id at the left.
        let mut p = page(3000, 6);
        for y in 0..3000 {
            for x in 40..W {
                let ink = y % 16 < 10 && noise(x / 2, y % 16 / 2, 9).is_multiple_of(3);
                p[(y * W + x) * 4..][..3].fill(if ink { 20 } else { 255 });
            }
            for x in 0..40 {
                let ink = y % 16 < 10 && noise(x / 2, y / 2, 6).is_multiple_of(3);
                p[(y * W + x) * 4..][..3].fill(if ink { 20 } else { 255 });
            }
        }
        let mut s = Stitcher::new(&view(&p, 0), W, H);
        let mut at = 0;
        for step in [100, 48, 144, 112, 60, 133].into_iter().cycle().take(20) {
            at += step;
            assert_eq!(s.add(&view(&p, at), None), Step::Moved(step), "at {at}");
        }
        assert!(s.into_rows()[..] == p[..(at + H) * W * 4]);
    }

    #[test]
    fn small_animation_does_not_stop_it() {
        let p = page(1500, 7);
        let shot = |at: usize, seed: u32| {
            let mut f = view(&p, at);
            paint(&mut f, 200..260, 60..110, seed);
            f
        };
        let mut s = Stitcher::new(&shot(0, 1), W, H);
        for i in 1..=12 {
            assert_eq!(s.add(&shot(i * 100, i as u32 + 1), None), Step::Moved(100));
        }
        assert_eq!(s.height(), 1400);
    }
}
