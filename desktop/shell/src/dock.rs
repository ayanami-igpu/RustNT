//! Dock layout with pointer magnification.
//!
//! Icons grow smoothly (cosine falloff) around the pointer and the whole row
//! widens to make room, like the macOS Dock. All values are in logical
//! pixels. The functions are pure so a renderer can call them every frame.

use std::f64::consts::PI;

/// How many icon pitches away from the pointer magnification fades to zero.
pub const MAGNIFICATION_RADIUS: f64 = 2.5;

/// Position and size of one dock icon. Icons are square.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockSlot {
    /// Left edge, measured from the left edge of the dock row.
    pub x: f64,
    /// Side length.
    pub size: f64,
}

/// Lays out `count` icons.
///
/// - `base_size`: icon size without magnification (at least 1).
/// - `spacing`: gap between icons (at least 0).
/// - `pointer_x`: pointer position along the row measured as if no icon was
///   magnified, or `None` when the pointer is away from the dock.
/// - `max_scale`: size multiplier directly under the pointer (at least 1).
pub fn dock_layout(
    count: usize,
    base_size: f64,
    spacing: f64,
    pointer_x: Option<f64>,
    max_scale: f64,
) -> Vec<DockSlot> {
    let base_size = base_size.max(1.0);
    let spacing = spacing.max(0.0);
    let max_scale = max_scale.max(1.0);
    let pitch = base_size + spacing;

    let mut slots = Vec::with_capacity(count);
    let mut x = 0.0;
    for index in 0..count {
        let scale = match pointer_x {
            Some(pointer) if max_scale > 1.0 => {
                let center = index as f64 * pitch + base_size / 2.0;
                let distance = (pointer - center).abs() / pitch;
                if distance >= MAGNIFICATION_RADIUS {
                    1.0
                } else {
                    1.0 + (max_scale - 1.0)
                        * 0.5
                        * (1.0 + (PI * distance / MAGNIFICATION_RADIUS).cos())
                }
            }
            _ => 1.0,
        };
        let size = base_size * scale;
        slots.push(DockSlot { x, size });
        x += size + spacing;
    }
    slots
}

/// Total width of a laid-out row.
pub fn dock_width(slots: &[DockSlot]) -> f64 {
    slots.last().map_or(0.0, |last| last.x + last.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn without_a_pointer_icons_are_uniform() {
        let slots = dock_layout(4, 50.0, 10.0, None, 2.0);
        assert_eq!(slots.len(), 4);
        for (index, slot) in slots.iter().enumerate() {
            assert!(close(slot.size, 50.0));
            assert!(close(slot.x, index as f64 * 60.0));
        }
        assert!(close(dock_width(&slots), 4.0 * 50.0 + 3.0 * 10.0));
    }

    #[test]
    fn the_icon_under_the_pointer_is_largest() {
        // The center of icon 2 at rest is 2 * 60 + 25 = 145.
        let slots = dock_layout(5, 50.0, 10.0, Some(145.0), 2.0);
        assert!(close(slots[2].size, 100.0));
        assert!(slots[2].size > slots[1].size && slots[2].size > slots[3].size);
        assert!(
            close(slots[1].size, slots[3].size),
            "magnification is symmetric"
        );
        assert!(slots[1].size > slots[0].size);
        assert!(close(slots[0].size, slots[4].size));
    }

    #[test]
    fn far_icons_keep_their_size_and_the_row_widens() {
        let slots = dock_layout(10, 50.0, 10.0, Some(25.0), 2.0);
        assert!(
            close(slots[9].size, 50.0),
            "beyond the radius nothing changes"
        );
        let plain = dock_width(&dock_layout(10, 50.0, 10.0, None, 2.0));
        assert!(dock_width(&slots) > plain);
    }

    #[test]
    fn icons_never_overlap_and_sizes_stay_in_range() {
        for pointer in [-100.0, 0.0, 33.0, 145.0, 290.0, 1000.0] {
            let slots = dock_layout(6, 48.0, 8.0, Some(pointer), 2.2);
            for pair in slots.windows(2) {
                assert!(close(pair[1].x, pair[0].x + pair[0].size + 8.0));
            }
            for slot in &slots {
                assert!(slot.size >= 48.0 - 1e-9 && slot.size <= 48.0 * 2.2 + 1e-9);
            }
        }
    }

    #[test]
    fn degenerate_inputs_are_handled() {
        assert!(dock_layout(0, 50.0, 10.0, Some(5.0), 2.0).is_empty());
        assert!(close(dock_width(&[]), 0.0));
        let no_zoom = dock_layout(3, 50.0, 10.0, Some(25.0), 1.0);
        assert!(no_zoom.iter().all(|slot| close(slot.size, 50.0)));
        let clamped = dock_layout(2, -5.0, -3.0, None, 0.1);
        assert!(clamped.iter().all(|slot| close(slot.size, 1.0)));
        assert!(close(clamped[1].x, 1.0));
    }
}
