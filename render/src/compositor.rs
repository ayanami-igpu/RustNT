//! The compositor layer: blends per-window buffers onto the framebuffer.
//!
//! **Original method.** The desktop scene draws windows directly; this
//! module adds the missing compositor primitives so window buffers can be
//! rendered offscreen and blended onto the screen with per-layer opacity,
//! z-order, clipping and damage regions. The future Wayland/X11 bridge
//! renders each window into a [`WindowLayer`] and hands it here; this
//! keeps the compositing logic testable without a display server.

use crate::canvas::Canvas;
use rustnt_theme::Color;

/// One window's pixels plus its placement on screen.
#[derive(Debug, Clone)]
pub struct WindowLayer {
    /// The offscreen buffer. Fully transparent pixels (`a == 0`) are
    /// skipped during blending, so a buffer can have a shaped outline.
    pub buffer: Canvas,
    /// Screen-space position of the buffer's top-left corner.
    pub x: i32,
    pub y: i32,
    /// Layer opacity multiplier (255 = fully opaque); used for fades.
    pub opacity: u8,
    /// Whether the layer participates in compositing.
    pub visible: bool,
}

impl WindowLayer {
    /// Creates an opaque, visible layer at a position.
    pub fn new(buffer: Canvas, x: i32, y: i32) -> Self {
        Self {
            buffer,
            x,
            y,
            opacity: 255,
            visible: true,
        }
    }

    /// Sets the opacity multiplier (0-255).
    pub fn with_opacity(mut self, opacity: u8) -> Self {
        self.opacity = opacity;
        self
    }

    /// Hides or shows the layer.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// Statistics of one compositing pass, useful for tests and profiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompositeStats {
    /// Pixels that received at least one blended sample.
    pub blended: u64,
    /// Pixels touched within the damage region (equals `blended` when no
    /// region was given).
    pub damaged: u64,
    /// Layers that participated.
    pub layers: u32,
}

/// The compositor: a framebuffer plus an ordered layer list.
#[derive(Debug, Clone)]
pub struct Compositor {
    screen: Canvas,
    layers: Vec<WindowLayer>,
}

impl Compositor {
    /// Creates a compositor with a screen-sized framebuffer.
    pub fn new(width: u32, height: u32, background: Color) -> Self {
        Self {
            screen: Canvas::new(width, height, background),
            layers: Vec::new(),
        }
    }

    /// The framebuffer.
    pub fn screen(&self) -> &Canvas {
        &self.screen
    }

    /// Pushes a layer on top of the stack (last wins).
    pub fn push(&mut self, layer: WindowLayer) {
        self.layers.push(layer);
    }

    /// The number of registered layers, visible or not.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Blends every visible layer, bottom first, across the whole screen.
    pub fn composite(&mut self) -> CompositeStats {
        let full = Some((
            0i32,
            0i32,
            self.screen.width() as i32,
            self.screen.height() as i32,
        ));
        self.composite_region_opt(full)
    }

    /// Blends only inside the damage rectangle `(x, y, w, h)`.
    ///
    /// The result is identical to a full composite restricted to the
    /// region, which is what makes incremental repaints correct.
    pub fn composite_region(&mut self, x: i32, y: i32, w: i32, h: i32) -> CompositeStats {
        self.composite_region_opt(Some((x, y, w, h)))
    }

    fn composite_region_opt(&mut self, region: Option<(i32, i32, i32, i32)>) -> CompositeStats {
        let screen_w = self.screen.width() as i32;
        let screen_h = self.screen.height() as i32;
        let (rx, ry, rw, rh) = region.unwrap_or((0, 0, screen_w, screen_h));
        let (rx, ry, rw, rh) = clamp_region(rx, ry, rw, rh, screen_w, screen_h);
        let mut stats = CompositeStats::default();
        let layer_count = self.layers.len() as u32;
        // Collect the layer data first so the borrow checker lets us write
        // the framebuffer while reading buffers.
        let snapshot: Vec<(&Canvas, i32, i32, u8)> = self
            .layers
            .iter()
            .filter(|layer| layer.visible && layer.opacity > 0)
            .map(|layer| (&layer.buffer, layer.x, layer.y, layer.opacity))
            .collect();
        for layer in &snapshot {
            stats.layers += 1;
            let (buffer, lx, ly, opacity) = (layer.0, layer.1, layer.2, layer.3);
            let bw = buffer.width() as i32;
            let bh = buffer.height() as i32;
            // Intersect the buffer with the damage region and the screen.
            let x0 = rx.max(lx).max(0);
            let y0 = ry.max(ly).max(0);
            let x1 = (rx + rw).min(lx + bw).min(screen_w);
            let y1 = (ry + rh).min(ly + bh).min(screen_h);
            for py in y0..y1 {
                for px in x0..x1 {
                    if let Some(sample) = buffer.pixel(px - lx, py - ly) {
                        if sample.a == 0 {
                            continue;
                        }
                        let effective =
                            u8::try_from((u16::from(sample.a) * u16::from(opacity) / 255).min(255))
                                .unwrap_or(255);
                        if effective == 0 {
                            continue;
                        }
                        self.screen.blend_pixel(
                            px,
                            py,
                            Color::rgba(sample.r, sample.g, sample.b, effective),
                        );
                        stats.blended += 1;
                    }
                }
            }
        }
        stats.damaged = stats.blended;
        stats.layers = layer_count;
        stats
    }

    /// A stable FNV-1a hash of the framebuffer, for regression tests and
    /// frame diffing.
    pub fn checksum(&self) -> u32 {
        let mut hash: u32 = 0x811c_9dc5;
        for byte in self.screen.rgba().iter() {
            hash ^= u32::from(*byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        hash
    }
}

fn clamp_region(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    screen_w: i32,
    screen_h: i32,
) -> (i32, i32, i32, i32) {
    let rx = x.clamp(0, screen_w);
    let ry = y.clamp(0, screen_h);
    let rw = w.clamp(0, screen_w - rx);
    let rh = h.clamp(0, screen_h - ry);
    (rx, ry, rw, rh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, color: Color) -> Canvas {
        Canvas::new(w, h, color)
    }

    #[test]
    fn later_layers_win_in_stacking_order() {
        let mut compositor = Compositor::new(4, 4, Color::rgb(0, 0, 0));
        compositor.push(WindowLayer::new(solid(4, 4, Color::rgb(255, 0, 0)), 0, 0));
        compositor.push(WindowLayer::new(solid(4, 4, Color::rgb(0, 255, 0)), 0, 0));
        compositor.composite();
        let pixel = compositor.screen().pixel(2, 2).expect("pixel");
        assert_eq!(pixel, Color::rgb(0, 255, 0));
    }

    #[test]
    fn transparency_lets_lower_layers_show_through() {
        let mut compositor = Compositor::new(2, 2, Color::rgb(0, 0, 255));
        let mut buffer = solid(2, 2, Color::rgb(255, 255, 255));
        // Paint only one opaque pixel; the rest stay at alpha 255 from
        // Canvas::new, so clear them to transparent first via fill with a=0.
        buffer.blend_pixel(0, 0, Color::rgba(255, 255, 255, 255));
        compositor.push(WindowLayer::new(
            Canvas::new(2, 2, Color::rgba(0, 0, 0, 0)),
            0,
            0,
        ));
        compositor.composite();
        let pixel = compositor.screen().pixel(1, 1).expect("pixel");
        assert_eq!(pixel, Color::rgb(0, 0, 255), "background survives");
    }

    #[test]
    fn opacity_fades_toward_the_background() {
        let background = Color::rgb(0, 0, 0);
        let mut compositor = Compositor::new(1, 1, background);
        compositor
            .push(WindowLayer::new(solid(1, 1, Color::rgb(255, 255, 255)), 0, 0).with_opacity(128));
        compositor.composite();
        let pixel = compositor.screen().pixel(0, 0).expect("pixel");
        assert!(
            pixel.r > 100 && pixel.r < 160,
            "half opacity must mix the channels, got {}",
            pixel.r
        );
    }

    #[test]
    fn offscreen_layers_are_clipped_without_panics() {
        let mut compositor = Compositor::new(4, 4, Color::rgb(10, 10, 10));
        compositor.push(WindowLayer::new(solid(8, 8, Color::rgb(200, 0, 0)), -4, -4));
        let stats = compositor.composite();
        assert_eq!(stats.blended, 16, "only the on-screen quarter is drawn");
        let pixel = compositor.screen().pixel(0, 0).expect("pixel");
        assert_eq!(pixel, Color::rgb(200, 0, 0));
    }

    #[test]
    fn damage_region_matches_full_composite() {
        let mut full = Compositor::new(6, 6, Color::rgb(0, 0, 0));
        full.push(WindowLayer::new(solid(4, 4, Color::rgb(255, 0, 0)), 1, 1));
        full.push(WindowLayer::new(solid(4, 4, Color::rgb(0, 0, 255)), 3, 3));
        full.composite();
        let mut incremental = Compositor::new(6, 6, Color::rgb(0, 0, 0));
        incremental.push(WindowLayer::new(solid(4, 4, Color::rgb(255, 0, 0)), 1, 1));
        incremental.push(WindowLayer::new(solid(4, 4, Color::rgb(0, 0, 255)), 3, 3));
        // First paint only the top-left part, then the rest.
        incremental.composite_region(0, 0, 3, 3);
        incremental.composite_region(3, 0, 3, 6);
        incremental.composite_region(0, 3, 3, 3);
        assert_eq!(full.checksum(), incremental.checksum());
    }

    #[test]
    fn hidden_and_transparent_layers_do_not_draw() {
        let mut compositor = Compositor::new(2, 2, Color::rgb(1, 2, 3));
        compositor.push(
            WindowLayer::new(solid(2, 2, Color::rgb(255, 255, 255)), 0, 0).with_visible(false),
        );
        compositor
            .push(WindowLayer::new(solid(2, 2, Color::rgb(255, 255, 255)), 0, 0).with_opacity(0));
        let stats = compositor.composite();
        assert_eq!(stats.blended, 0);
        assert_eq!(stats.layers, 2);
        assert_eq!(
            compositor.screen().pixel(0, 0).expect("pixel"),
            Color::rgb(1, 2, 3)
        );
    }

    #[test]
    fn checksum_is_stable_and_sensitive() {
        let mut compositor = Compositor::new(3, 3, Color::rgb(0, 0, 0));
        let before = compositor.checksum();
        compositor.push(WindowLayer::new(
            solid(1, 1, Color::rgb(255, 255, 255)),
            0,
            0,
        ));
        compositor.composite();
        let after = compositor.checksum();
        assert_ne!(before, after);
        assert_eq!(after, {
            let mut again = Compositor::new(3, 3, Color::rgb(0, 0, 0));
            again.push(WindowLayer::new(
                solid(1, 1, Color::rgb(255, 255, 255)),
                0,
                0,
            ));
            again.composite();
            again.checksum()
        });
    }
}
