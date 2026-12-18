//! Rectangles in screen coordinates.

/// An axis-aligned rectangle. `x` and `y` are the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Rect {
    /// Creates a rectangle.
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The x coordinate just past the right edge.
    pub fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    /// The y coordinate just past the bottom edge.
    pub fn bottom(&self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    /// Returns true if the point lies inside the rectangle.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        i64::from(x) >= i64::from(self.x)
            && i64::from(x) < self.right()
            && i64::from(y) >= i64::from(self.y)
            && i64::from(y) < self.bottom()
    }

    /// Returns true if the two rectangles share any area.
    pub fn intersects(&self, other: &Rect) -> bool {
        i64::from(self.x) < other.right()
            && self.right() > i64::from(other.x)
            && i64::from(self.y) < other.bottom()
            && self.bottom() > i64::from(other.y)
    }

    /// Returns true if `other` lies completely inside this rectangle.
    pub fn contains_rect(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    /// Shrinks or moves `other` so it fits inside this rectangle. A larger
    /// size is reduced to this rectangle's size.
    pub fn fit(&self, other: &Rect) -> Rect {
        let width = other.width.min(self.width);
        let height = other.height.min(self.height);
        let max_x = self.right() - i64::from(width);
        let max_y = self.bottom() - i64::from(height);
        let x = i64::from(other.x).clamp(i64::from(self.x), max_x);
        let y = i64::from(other.y).clamp(i64::from(self.y), max_y);
        // The clamped values lie inside this rectangle, so they fit in i32.
        Rect::new(x as i32, y as i32, width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_containment() {
        let rect = Rect::new(10, 20, 100, 50);
        assert_eq!(rect.right(), 110);
        assert_eq!(rect.bottom(), 70);
        assert!(rect.contains(10, 20));
        assert!(rect.contains(109, 69));
        assert!(!rect.contains(110, 20));
        assert!(!rect.contains(9, 20));
        assert!(!rect.contains(10, 70));
    }

    #[test]
    fn intersection() {
        let a = Rect::new(0, 0, 100, 100);
        assert!(a.intersects(&Rect::new(50, 50, 100, 100)));
        assert!(
            !a.intersects(&Rect::new(100, 0, 10, 10)),
            "touching edges do not overlap"
        );
        assert!(!a.intersects(&Rect::new(0, 100, 10, 10)));
        assert!(!a.intersects(&Rect::new(-20, 0, 20, 10)));
        assert!(a.intersects(&Rect::new(-10, -10, 20, 20)));
    }

    #[test]
    fn rect_containment_and_fit() {
        let area = Rect::new(0, 0, 800, 600);
        assert!(area.contains_rect(&Rect::new(10, 10, 100, 100)));
        assert!(!area.contains_rect(&Rect::new(750, 10, 100, 100)));

        assert_eq!(
            area.fit(&Rect::new(750, 550, 100, 100)),
            Rect::new(700, 500, 100, 100)
        );
        assert_eq!(
            area.fit(&Rect::new(-50, -50, 100, 100)),
            Rect::new(0, 0, 100, 100)
        );
        assert_eq!(
            area.fit(&Rect::new(10, 10, 5000, 5000)),
            Rect::new(0, 0, 800, 600)
        );
    }
}
