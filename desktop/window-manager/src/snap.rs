//! Snap layouts: halves, quarters and thirds of the work area.
//!
//! Zones are computed with integer math so neighboring zones tile the work
//! area exactly, with no gaps or overlaps, even when the size does not divide
//! evenly.

use crate::geometry::Rect;

/// A region of the work area a window can be snapped to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapZone {
    /// The whole work area.
    Full,
    /// Left half.
    Left,
    /// Right half.
    Right,
    /// Top half.
    Top,
    /// Bottom half.
    Bottom,
    /// Top-left quarter.
    TopLeft,
    /// Top-right quarter.
    TopRight,
    /// Bottom-left quarter.
    BottomLeft,
    /// Bottom-right quarter.
    BottomRight,
    /// Left third.
    LeftThird,
    /// Middle third.
    CenterThird,
    /// Right third.
    RightThird,
    /// Left two thirds.
    LeftTwoThirds,
    /// Right two thirds.
    RightTwoThirds,
}

/// Start and end of a zone on a grid: `(columns, first, end, rows, first, end)`.
type GridSpan = (u32, u32, u32, u32, u32, u32);

impl SnapZone {
    /// Every zone.
    pub const ALL: [SnapZone; 14] = [
        SnapZone::Full,
        SnapZone::Left,
        SnapZone::Right,
        SnapZone::Top,
        SnapZone::Bottom,
        SnapZone::TopLeft,
        SnapZone::TopRight,
        SnapZone::BottomLeft,
        SnapZone::BottomRight,
        SnapZone::LeftThird,
        SnapZone::CenterThird,
        SnapZone::RightThird,
        SnapZone::LeftTwoThirds,
        SnapZone::RightTwoThirds,
    ];

    fn span(self) -> GridSpan {
        match self {
            Self::Full => (1, 0, 1, 1, 0, 1),
            Self::Left => (2, 0, 1, 1, 0, 1),
            Self::Right => (2, 1, 2, 1, 0, 1),
            Self::Top => (1, 0, 1, 2, 0, 1),
            Self::Bottom => (1, 0, 1, 2, 1, 2),
            Self::TopLeft => (2, 0, 1, 2, 0, 1),
            Self::TopRight => (2, 1, 2, 2, 0, 1),
            Self::BottomLeft => (2, 0, 1, 2, 1, 2),
            Self::BottomRight => (2, 1, 2, 2, 1, 2),
            Self::LeftThird => (3, 0, 1, 1, 0, 1),
            Self::CenterThird => (3, 1, 2, 1, 0, 1),
            Self::RightThird => (3, 2, 3, 1, 0, 1),
            Self::LeftTwoThirds => (3, 0, 2, 1, 0, 1),
            Self::RightTwoThirds => (3, 1, 3, 1, 0, 1),
        }
    }

    /// The rectangle of this zone inside a work area.
    pub fn rect_in(self, work_area: &Rect) -> Rect {
        let (columns, first_column, end_column, rows, first_row, end_row) = self.span();
        let left = offset(work_area.width, columns, first_column);
        let right = offset(work_area.width, columns, end_column);
        let top = offset(work_area.height, rows, first_row);
        let bottom = offset(work_area.height, rows, end_row);
        // Offsets never exceed the size, which itself fits the coordinate
        // range, so the sums below stay in range for realistic screens.
        Rect::new(
            work_area.x.saturating_add(left as i32),
            work_area.y.saturating_add(top as i32),
            right - left,
            bottom - top,
        )
    }
}

/// Position of grid line `index` when `total` pixels are split into `parts`.
fn offset(total: u32, parts: u32, index: u32) -> u32 {
    (u64::from(total) * u64::from(index) / u64::from(parts)) as u32
}

/// Picks the zone for a pointer that is dragging a window near an edge, like
/// Windows 11 and most tiling-capable desktops:
///
/// - corners snap to quarters,
/// - the left and right edges snap to halves,
/// - the top edge snaps to full screen,
/// - the bottom edge alone does nothing.
///
/// `margin` is the width in pixels of the sensitive border. Returns `None`
/// when the pointer is not near an edge or is outside the work area.
pub fn zone_at_point(work_area: &Rect, x: i32, y: i32, margin: u32) -> Option<SnapZone> {
    if !work_area.contains(x, y) {
        return None;
    }
    let margin = i64::from(margin);
    let near_left = i64::from(x) < i64::from(work_area.x) + margin;
    let near_right = i64::from(x) >= work_area.right() - margin;
    let near_top = i64::from(y) < i64::from(work_area.y) + margin;
    let near_bottom = i64::from(y) >= work_area.bottom() - margin;

    match (near_left, near_right, near_top, near_bottom) {
        (true, _, true, _) => Some(SnapZone::TopLeft),
        (_, true, true, _) => Some(SnapZone::TopRight),
        (true, _, _, true) => Some(SnapZone::BottomLeft),
        (_, true, _, true) => Some(SnapZone::BottomRight),
        (true, _, _, _) => Some(SnapZone::Left),
        (_, true, _, _) => Some(SnapZone::Right),
        (_, _, true, _) => Some(SnapZone::Full),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_and_quarters_on_an_even_screen() {
        let area = Rect::new(0, 0, 1920, 1080);
        assert_eq!(SnapZone::Full.rect_in(&area), area);
        assert_eq!(SnapZone::Left.rect_in(&area), Rect::new(0, 0, 960, 1080));
        assert_eq!(SnapZone::Right.rect_in(&area), Rect::new(960, 0, 960, 1080));
        assert_eq!(SnapZone::Top.rect_in(&area), Rect::new(0, 0, 1920, 540));
        assert_eq!(
            SnapZone::Bottom.rect_in(&area),
            Rect::new(0, 540, 1920, 540)
        );
        assert_eq!(
            SnapZone::BottomRight.rect_in(&area),
            Rect::new(960, 540, 960, 540)
        );
    }

    #[test]
    fn zones_respect_the_work_area_origin() {
        let area = Rect::new(0, 48, 1000, 700);
        assert_eq!(SnapZone::TopLeft.rect_in(&area), Rect::new(0, 48, 500, 350));
        assert_eq!(
            SnapZone::BottomRight.rect_in(&area),
            Rect::new(500, 398, 500, 350)
        );
    }

    #[test]
    fn thirds_tile_exactly_even_when_not_divisible() {
        let area = Rect::new(5, 0, 1000, 600);
        let left = SnapZone::LeftThird.rect_in(&area);
        let center = SnapZone::CenterThird.rect_in(&area);
        let right = SnapZone::RightThird.rect_in(&area);
        assert_eq!(left.right(), i64::from(center.x));
        assert_eq!(center.right(), i64::from(right.x));
        assert_eq!(right.right(), area.right());
        assert_eq!(left.width + center.width + right.width, 1000);
    }

    #[test]
    fn two_thirds_zones_cover_the_matching_thirds() {
        let area = Rect::new(0, 0, 1000, 600);
        let left_two = SnapZone::LeftTwoThirds.rect_in(&area);
        assert_eq!(left_two.x, 0);
        assert_eq!(
            left_two.right(),
            SnapZone::CenterThird.rect_in(&area).right()
        );
        let right_two = SnapZone::RightTwoThirds.rect_in(&area);
        assert_eq!(right_two.x, SnapZone::CenterThird.rect_in(&area).x);
        assert_eq!(right_two.right(), area.right());
    }

    #[test]
    fn every_zone_fits_inside_the_work_area() {
        let area = Rect::new(-100, 20, 1357, 771);
        for zone in SnapZone::ALL {
            let rect = zone.rect_in(&area);
            assert!(area.contains_rect(&rect), "{zone:?} -> {rect:?}");
            assert!(rect.width > 0 && rect.height > 0);
        }
    }

    #[test]
    fn complementary_zones_do_not_overlap() {
        let area = Rect::new(0, 0, 1001, 601);
        let pairs = [
            (SnapZone::Left, SnapZone::Right),
            (SnapZone::Top, SnapZone::Bottom),
            (SnapZone::TopLeft, SnapZone::TopRight),
            (SnapZone::TopLeft, SnapZone::BottomLeft),
            (SnapZone::TopLeft, SnapZone::BottomRight),
            (SnapZone::LeftThird, SnapZone::CenterThird),
            (SnapZone::LeftTwoThirds, SnapZone::RightThird),
        ];
        for (first, second) in pairs {
            assert!(
                !first.rect_in(&area).intersects(&second.rect_in(&area)),
                "{first:?} overlaps {second:?}"
            );
        }
    }

    #[test]
    fn drag_to_edge_picks_zones() {
        let area = Rect::new(0, 0, 1000, 600);
        assert_eq!(zone_at_point(&area, 2, 300, 8), Some(SnapZone::Left));
        assert_eq!(zone_at_point(&area, 997, 300, 8), Some(SnapZone::Right));
        assert_eq!(zone_at_point(&area, 500, 3, 8), Some(SnapZone::Full));
        assert_eq!(zone_at_point(&area, 2, 2, 8), Some(SnapZone::TopLeft));
        assert_eq!(zone_at_point(&area, 998, 2, 8), Some(SnapZone::TopRight));
        assert_eq!(zone_at_point(&area, 2, 598, 8), Some(SnapZone::BottomLeft));
        assert_eq!(
            zone_at_point(&area, 998, 598, 8),
            Some(SnapZone::BottomRight)
        );
        assert_eq!(
            zone_at_point(&area, 500, 598, 8),
            None,
            "bottom edge alone does nothing"
        );
        assert_eq!(zone_at_point(&area, 500, 300, 8), None);
        assert_eq!(
            zone_at_point(&area, -5, 300, 8),
            None,
            "outside the work area"
        );
    }
}
