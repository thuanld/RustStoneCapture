//! Screen rectangles in physical pixels. Coordinates may be negative (monitors left of the primary).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// Rectangle covering both pixels, whatever the drag direction.
    pub fn from_points(a: (i32, i32), b: (i32, i32)) -> Self {
        let (x, y) = (a.0.min(b.0), a.1.min(b.1));
        Self::new(x, y, (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1)
    }

    pub const fn right(&self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub const fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    /// Common area; empty (0 x 0) when the rectangles do not touch.
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        if r <= x || b <= y {
            return Rect::default();
        }
        Rect::new(x, y, r - x, b - y)
    }

    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    pub const fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub const fn area(&self) -> i64 {
        self.w as i64 * self.h as i64
    }

    /// The same size, moved so it lies inside `o` where it fits.
    pub fn moved_inside(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.right() - self.w).max(o.x);
        let y = self.y.min(o.bottom() - self.h).max(o.y);
        Rect::new(x, y, self.w, self.h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_direction_does_not_matter() {
        let want = Rect::new(-10, 5, 21, 16);
        assert_eq!(Rect::from_points((-10, 5), (10, 20)), want);
        assert_eq!(Rect::from_points((10, 20), (-10, 5)), want);
    }

    #[test]
    fn intersect_clamps_and_reports_no_overlap() {
        let screen = Rect::new(-1920, 0, 3840, 1080);
        assert_eq!(Rect::new(-2000, -50, 200, 100).intersect(&screen), Rect::new(-1920, 0, 120, 50));
        assert!(Rect::new(5000, 0, 10, 10).intersect(&screen).is_empty());
    }

    #[test]
    fn union_ignores_empty() {
        let a = Rect::new(1, 2, 3, 4);
        assert_eq!(a.union(&Rect::default()), a);
        assert_eq!(a.union(&Rect::new(-1, 0, 1, 1)), Rect::new(-1, 0, 5, 6));
    }

    #[test]
    fn moved_inside_keeps_size() {
        let s = Rect::new(-100, 0, 300, 200);
        assert_eq!(Rect::new(150, 190, 100, 50).moved_inside(&s), Rect::new(100, 150, 100, 50));
        assert_eq!(Rect::new(-500, -5, 100, 50).moved_inside(&s), Rect::new(-100, 0, 100, 50));
    }
}
