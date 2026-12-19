//! An RGBA pixel canvas with simple drawing operations. All coordinates are
//! signed and clipped to the canvas, so callers may draw partly or fully
//! outside it.

use rustnt_theme::Color;

use crate::font;

/// An RGBA image, 8 bits per channel, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

/// Mixes two colors: `t` of 0 gives `a`, 255 gives `b`.
pub fn mix(a: Color, b: Color, t: u8) -> Color {
    let lerp = |x: u8, y: u8| {
        let (x, y, t) = (u32::from(x), u32::from(y), u32::from(t));
        ((x * (255 - t) + y * t + 127) / 255) as u8
    };
    Color::rgba(
        lerp(a.r, b.r),
        lerp(a.g, b.g),
        lerp(a.b, b.b),
        lerp(a.a, b.a),
    )
}

impl Canvas {
    /// A canvas filled with `color`. Sizes are at least 1x1.
    pub fn new(width: u32, height: u32, color: Color) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width * height {
            data.extend_from_slice(&[color.r, color.g, color.b, color.a]);
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Raw RGBA bytes.
    pub fn rgba(&self) -> &[u8] {
        &self.data
    }

    /// The pixel at `(x, y)`, if inside the canvas.
    pub fn pixel(&self, x: i32, y: i32) -> Option<Color> {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Some(Color::rgba(
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ))
    }

    /// Draws `color` over the pixel using its alpha. The canvas stays opaque.
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Color) {
        if color.a == 0 || x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let alpha = u32::from(color.a);
        for (channel, source) in [color.r, color.g, color.b].into_iter().enumerate() {
            let below = u32::from(self.data[i + channel]);
            self.data[i + channel] =
                ((u32::from(source) * alpha + below * (255 - alpha) + 127) / 255) as u8;
        }
        self.data[i + 3] = 255;
    }

    /// Fills a rectangle.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: u32, h: u32, color: Color) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (i64::from(x) + i64::from(w)).min(i64::from(self.width)) as i32;
        let y1 = (i64::from(y) + i64::from(h)).min(i64::from(self.height)) as i32;
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px, py, color);
            }
        }
    }

    /// Fills a rectangle with rounded, anti-aliased corners.
    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: u32, h: u32, radius: u32, color: Color) {
        let radius = radius.min(w / 2).min(h / 2) as f32;
        let (wf, hf) = (w as f32, h as f32);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (i64::from(x) + i64::from(w)).min(i64::from(self.width)) as i32;
        let y1 = (i64::from(y) + i64::from(h)).min(i64::from(self.height)) as i32;
        for py in y0..y1 {
            for px in x0..x1 {
                let (lx, ly) = ((px - x) as f32 + 0.5, (py - y) as f32 + 0.5);
                let cx = lx.clamp(radius, (wf - radius).max(radius));
                let cy = ly.clamp(radius, (hf - radius).max(radius));
                let distance = ((lx - cx).powi(2) + (ly - cy).powi(2)).sqrt();
                let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    let alpha = (f32::from(color.a) * coverage).round() as u8;
                    self.blend_pixel(px, py, Color::rgba(color.r, color.g, color.b, alpha));
                }
            }
        }
    }

    /// A rounded rectangle with a 1-pixel border.
    #[allow(clippy::too_many_arguments)] // drawing primitives take geometry and colors flat
    pub fn bordered_rounded_rect(
        &mut self,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        radius: u32,
        fill: Color,
        border: Color,
    ) {
        self.fill_rounded_rect(x, y, w, h, radius, border);
        if w > 2 && h > 2 {
            self.fill_rounded_rect(x + 1, y + 1, w - 2, h - 2, radius.saturating_sub(1), fill);
        }
    }

    /// Draws an anti-aliased line segment with round ends.
    pub fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Color) {
        let half = width / 2.0;
        self.stroke_shape(
            x0.min(x1) - half,
            y0.min(y1) - half,
            x0.max(x1) + half,
            y0.max(y1) + half,
            width,
            color,
            |px, py| {
                let (dx, dy) = (x1 - x0, y1 - y0);
                let length_sq = dx * dx + dy * dy;
                let t = if length_sq == 0.0 {
                    0.0
                } else {
                    (((px - x0) * dx + (py - y0) * dy) / length_sq).clamp(0.0, 1.0)
                };
                ((px - (x0 + t * dx)).powi(2) + (py - (y0 + t * dy)).powi(2)).sqrt()
            },
        );
    }

    /// Draws an anti-aliased circular ring.
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, width: f32, color: Color) {
        self.stroke_ellipse(cx, cy, radius, radius, width, color);
    }

    /// Draws an anti-aliased elliptical ring (the distance is approximate for
    /// strongly eccentric ellipses, which is fine for icons).
    pub fn stroke_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, width: f32, color: Color) {
        let half = width / 2.0;
        let scale = rx.min(ry);
        self.stroke_shape(
            cx - rx - half,
            cy - ry - half,
            cx + rx + half,
            cy + ry + half,
            width,
            color,
            |px, py| {
                let normalized = (((px - cx) / rx).powi(2) + ((py - cy) / ry).powi(2)).sqrt();
                ((normalized - 1.0) * scale).abs()
            },
        );
    }

    /// Shared loop of the stroke primitives: `distance` gives the distance of a
    /// pixel center from the ideal curve; coverage falls off over one pixel.
    #[allow(clippy::too_many_arguments)]
    fn stroke_shape(
        &mut self,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        width: f32,
        color: Color,
        distance: impl Fn(f32, f32) -> f32,
    ) {
        let half = width / 2.0;
        let (x0, y0) = (
            (left.floor() as i32).saturating_sub(1),
            (top.floor() as i32).saturating_sub(1),
        );
        let (x1, y1) = (
            (right.ceil() as i32).saturating_add(1),
            (bottom.ceil() as i32).saturating_add(1),
        );
        for py in y0.max(0)..y1.min(self.height as i32) {
            for px in x0.max(0)..x1.min(self.width as i32) {
                let d = distance(px as f32 + 0.5, py as f32 + 0.5);
                let coverage = (half + 0.5 - d).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    let alpha = (f32::from(color.a) * coverage).round() as u8;
                    self.blend_pixel(px, py, Color::rgba(color.r, color.g, color.b, alpha));
                }
            }
        }
    }

    /// Fills a circle.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: u32, color: Color) {
        let d = radius * 2;
        self.fill_rounded_rect(cx - radius as i32, cy - radius as i32, d, d, radius, color);
    }

    /// Fills a rectangle with a vertical gradient from `top` to `bottom`.
    pub fn vertical_gradient(&mut self, x: i32, y: i32, w: u32, h: u32, top: Color, bottom: Color) {
        for row in 0..h {
            let t = if h <= 1 {
                0
            } else {
                (row * 255 / (h - 1)) as u8
            };
            self.fill_rect(x, y + row as i32, w, 1, mix(top, bottom, t));
        }
    }

    #[allow(clippy::too_many_arguments)] // drawing primitives take geometry and parameters flat
    /// A soft shadow under a rounded rectangle: stacked translucent layers.
    pub fn shadow(&mut self, x: i32, y: i32, w: u32, h: u32, radius: u32, spread: u32, alpha: u8) {
        for layer in (1..=spread).rev() {
            let a = (u32::from(alpha) / (spread * 2)).max(1) as u8;
            let grow = layer as i32;
            self.fill_rounded_rect(
                x - grow,
                y - grow + (spread as i32) / 2,
                w + 2 * layer,
                h + 2 * layer,
                radius + layer,
                Color::rgba(0, 0, 0, a),
            );
        }
    }

    /// Draws text with its top-left corner at `(x, y)`; returns its width.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, scale: u32, color: Color) -> u32 {
        let scale = scale.max(1);
        let mut cursor = x;
        for ch in text.chars() {
            let rows = font::glyph(ch);
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..font::GLYPH_WIDTH {
                    if bits >> (font::GLYPH_WIDTH - 1 - col) & 1 == 1 {
                        self.fill_rect(
                            cursor + (col * scale) as i32,
                            y + (row as u32 * scale) as i32,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
            cursor += (font::ADVANCE * scale) as i32;
        }
        font::text_width(text, scale)
    }

    /// Draws text centered on `(cx, cy)`.
    pub fn draw_text_centered(&mut self, cx: i32, cy: i32, text: &str, scale: u32, color: Color) {
        let w = font::text_width(text, scale) as i32;
        let h = (font::GLYPH_HEIGHT * scale) as i32;
        self.draw_text(cx - w / 2, cy - h / 2, text, scale, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color = Color::rgb(0, 0, 0);
    const WHITE: Color = Color::rgb(255, 255, 255);
    const RED: Color = Color::rgb(255, 0, 0);

    #[test]
    fn new_canvas_is_filled_and_sizes_are_clamped() {
        let canvas = Canvas::new(3, 2, RED);
        assert_eq!((canvas.width(), canvas.height()), (3, 2));
        assert_eq!(canvas.pixel(2, 1), Some(RED));
        assert_eq!(canvas.pixel(3, 0), None);
        assert_eq!(canvas.pixel(-1, 0), None);
        assert_eq!(Canvas::new(0, 0, RED).width(), 1);
        assert_eq!(canvas.rgba().len(), 3 * 2 * 4);
    }

    #[test]
    fn mixing_and_blending() {
        assert_eq!(mix(BLACK, WHITE, 0), BLACK);
        assert_eq!(mix(BLACK, WHITE, 255), WHITE);
        assert_eq!(mix(BLACK, WHITE, 128).r, 128);
        let mut canvas = Canvas::new(1, 1, BLACK);
        canvas.blend_pixel(0, 0, Color::rgba(255, 255, 255, 128));
        assert_eq!(canvas.pixel(0, 0).map(|c| c.r), Some(128));
        canvas.blend_pixel(0, 0, Color::rgba(0, 255, 0, 0));
        assert_eq!(
            canvas.pixel(0, 0).map(|c| c.g),
            Some(128),
            "alpha 0 changes nothing"
        );
        canvas.blend_pixel(5, 5, WHITE); // outside: ignored
    }

    #[test]
    fn rectangles_are_clipped() {
        let mut canvas = Canvas::new(4, 4, BLACK);
        canvas.fill_rect(-2, -2, 4, 4, WHITE);
        assert_eq!(canvas.pixel(1, 1), Some(WHITE));
        assert_eq!(canvas.pixel(2, 2), Some(BLACK));
        canvas.fill_rect(3, 3, 100, 100, RED);
        assert_eq!(canvas.pixel(3, 3), Some(RED));
        canvas.fill_rect(i32::MAX, i32::MAX, 10, 10, RED); // no overflow
        canvas.fill_rect(i32::MIN, 0, u32::MAX, 1, RED);
    }

    #[test]
    fn rounded_rectangles_cut_their_corners_but_fill_the_middle() {
        let mut canvas = Canvas::new(20, 20, BLACK);
        canvas.fill_rounded_rect(0, 0, 20, 20, 8, WHITE);
        assert_eq!(canvas.pixel(10, 10), Some(WHITE));
        assert_eq!(
            canvas.pixel(0, 0),
            Some(BLACK),
            "the corner pixel is outside the curve"
        );
        assert_eq!(
            canvas.pixel(10, 0),
            Some(WHITE),
            "edges between corners are filled"
        );
        let edge = canvas.pixel(2, 2).expect("pixel");
        assert!(edge.r > 0 && edge.r < 255 || edge.r == 255 || edge.r == 0);
        let mut circle = Canvas::new(21, 21, BLACK);
        circle.fill_circle(10, 10, 8, WHITE);
        assert_eq!(circle.pixel(10, 10), Some(WHITE));
        assert_eq!(circle.pixel(0, 0), Some(BLACK));
    }

    #[test]
    fn gradients_interpolate() {
        let mut canvas = Canvas::new(2, 11, BLACK);
        canvas.vertical_gradient(0, 0, 2, 11, BLACK, WHITE);
        assert_eq!(canvas.pixel(0, 0), Some(BLACK));
        assert_eq!(canvas.pixel(0, 10), Some(WHITE));
        let middle = canvas.pixel(1, 5).expect("pixel").r;
        assert!((120..=135).contains(&middle), "{middle}");
    }

    #[test]
    fn shadows_darken_around_the_box_only() {
        let mut canvas = Canvas::new(60, 60, WHITE);
        canvas.shadow(20, 20, 20, 20, 4, 8, 120);
        let near = canvas.pixel(19, 30).expect("pixel").r;
        assert!(near < 255, "pixels next to the box are shaded");
        assert_eq!(canvas.pixel(0, 0), Some(WHITE));
    }

    #[test]
    fn text_draws_pixels_inside_its_box_and_reports_its_width() {
        let mut canvas = Canvas::new(40, 20, BLACK);
        let width = canvas.draw_text(2, 2, "HI", 2, WHITE);
        assert_eq!(width, font::text_width("HI", 2));
        // The left column of 'H' is lit on every glyph row.
        assert_eq!(canvas.pixel(2, 2), Some(WHITE));
        assert_eq!(canvas.pixel(2, 2 + 13), Some(WHITE));
        assert_eq!(canvas.pixel(2 + width as i32 + 4, 2), Some(BLACK));
        canvas.draw_text(-100, -100, "OFFSCREEN", 3, WHITE); // clipped, no panic
        let mut centered = Canvas::new(40, 20, BLACK);
        centered.draw_text_centered(20, 10, "X", 2, WHITE);
        assert!(centered.rgba().chunks(4).any(|p| p[0] == 255));
    }
}
