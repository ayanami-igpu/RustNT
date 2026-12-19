//! Application icons drawn from shapes (lines, rings, rounded rectangles), so
//! they scale to any size and need no image files. The pictograms are original
//! designs: a folder, a terminal prompt, a pulse line, a gear, a shopping bag
//! and a globe.

use rustnt_theme::Color;

use crate::canvas::Canvas;

/// The pictograms available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    /// File manager.
    Files,
    /// Terminal.
    Terminal,
    /// System monitor.
    Monitor,
    /// Settings.
    Settings,
    /// App store.
    Store,
    /// Web browser.
    Browser,
}

/// Picks the pictogram for an application id from the last part of the id
/// (`org.ayanami.files` gives [`IconKind::Files`]).
pub fn icon_kind(app_id: &str) -> Option<IconKind> {
    let name = app_id.rsplit('.').next()?.to_ascii_lowercase();
    let kind = match name.as_str() {
        "files" | "file-manager" | "nautilus" | "thunar" => IconKind::Files,
        "terminal" | "console" | "xterm" => IconKind::Terminal,
        "monitor" | "system-monitor" | "top" => IconKind::Monitor,
        "settings" | "preferences" | "control-center" => IconKind::Settings,
        "store" | "app-store" | "software" => IconKind::Store,
        "browser" | "web" | "web-browser" => IconKind::Browser,
        _ => return None,
    };
    Some(kind)
}

/// Draws the pictogram for `kind` inside the square at `(x, y)` with side
/// `size`, in the color `ink`.
pub fn draw_icon(canvas: &mut Canvas, x: i32, y: i32, size: u32, kind: IconKind, ink: Color) {
    let s = size as f32;
    let (ox, oy) = (x as f32, y as f32);
    let px = |u: f32| ox + u * s;
    let py = |v: f32| oy + v * s;
    let stroke = (s * 0.075).max(1.0);
    let rect = |canvas: &mut Canvas, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, color: Color| {
        canvas.fill_rounded_rect(
            px(x0).round() as i32,
            py(y0).round() as i32,
            ((x1 - x0) * s).round().max(1.0) as u32,
            ((y1 - y0) * s).round().max(1.0) as u32,
            (r * s).round() as u32,
            color,
        );
    };
    match kind {
        IconKind::Files => {
            let back = Color::rgba(ink.r, ink.g, ink.b, 200);
            rect(canvas, 0.2, 0.27, 0.45, 0.42, 0.04, back);
            rect(canvas, 0.2, 0.34, 0.8, 0.74, 0.06, ink);
            canvas.stroke_line(
                px(0.28),
                py(0.46),
                px(0.72),
                py(0.46),
                stroke * 0.6,
                Color::rgba(0, 0, 0, 40),
            );
        }
        IconKind::Terminal => {
            canvas.stroke_line(px(0.26), py(0.34), px(0.44), py(0.5), stroke, ink);
            canvas.stroke_line(px(0.44), py(0.5), px(0.26), py(0.66), stroke, ink);
            canvas.stroke_line(px(0.52), py(0.68), px(0.74), py(0.68), stroke, ink);
        }
        IconKind::Monitor => {
            let points = [
                (0.16, 0.56),
                (0.33, 0.56),
                (0.42, 0.28),
                (0.56, 0.74),
                (0.65, 0.5),
                (0.84, 0.5),
            ];
            for pair in points.windows(2) {
                canvas.stroke_line(
                    px(pair[0].0),
                    py(pair[0].1),
                    px(pair[1].0),
                    py(pair[1].1),
                    stroke,
                    ink,
                );
            }
        }
        IconKind::Settings => {
            for tooth in 0..8 {
                let angle = tooth as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = angle.sin_cos();
                canvas.stroke_line(
                    px(0.5 + 0.2 * cos),
                    py(0.5 + 0.2 * sin),
                    px(0.5 + 0.31 * cos),
                    py(0.5 + 0.31 * sin),
                    stroke * 1.5,
                    ink,
                );
            }
            canvas.stroke_circle(px(0.5), py(0.5), s * 0.21, stroke * 1.5, ink);
            canvas.stroke_circle(px(0.5), py(0.5), s * 0.075, stroke * 0.8, ink);
        }
        IconKind::Store => {
            canvas.stroke_ellipse(px(0.5), py(0.4), s * 0.13, s * 0.15, stroke, ink);
            rect(canvas, 0.25, 0.4, 0.75, 0.78, 0.07, ink);
            canvas.stroke_line(
                px(0.5),
                py(0.48),
                px(0.5),
                py(0.58),
                stroke * 0.7,
                Color::rgba(0, 0, 0, 60),
            );
        }
        IconKind::Browser => {
            canvas.stroke_circle(px(0.5), py(0.5), s * 0.28, stroke, ink);
            canvas.stroke_line(px(0.22), py(0.5), px(0.78), py(0.5), stroke * 0.8, ink);
            canvas.stroke_line(px(0.5), py(0.22), px(0.5), py(0.78), stroke * 0.8, ink);
            canvas.stroke_ellipse(px(0.5), py(0.5), s * 0.13, s * 0.28, stroke * 0.8, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [IconKind; 6] = [
        IconKind::Files,
        IconKind::Terminal,
        IconKind::Monitor,
        IconKind::Settings,
        IconKind::Store,
        IconKind::Browser,
    ];
    const BG: Color = Color::rgb(30, 60, 200);
    const WHITE: Color = Color::rgb(255, 255, 255);

    fn render(kind: IconKind, size: u32) -> Canvas {
        let mut canvas = Canvas::new(size, size, BG);
        draw_icon(&mut canvas, 0, 0, size, kind, WHITE);
        canvas
    }

    #[test]
    fn ids_map_to_pictograms() {
        assert_eq!(icon_kind("org.ayanami.files"), Some(IconKind::Files));
        assert_eq!(icon_kind("terminal"), Some(IconKind::Terminal));
        assert_eq!(icon_kind("org.ayanami.Monitor"), Some(IconKind::Monitor));
        assert_eq!(icon_kind("org.ayanami.settings"), Some(IconKind::Settings));
        assert_eq!(icon_kind("org.ayanami.store"), Some(IconKind::Store));
        assert_eq!(icon_kind("com.example.browser"), Some(IconKind::Browser));
        assert_eq!(icon_kind("org.example.unknown"), None);
        assert_eq!(icon_kind(""), None);
    }

    #[test]
    fn every_icon_draws_something_and_stays_inside_its_box() {
        for kind in KINDS {
            let mut canvas = Canvas::new(96, 96, BG);
            draw_icon(&mut canvas, 16, 16, 64, kind, WHITE);
            let lit = |x: i32, y: i32| canvas.pixel(x, y) != Some(BG);
            let inside = (16..80).any(|y| (16..80).any(|x| lit(x, y)));
            assert!(inside, "{kind:?} draws nothing");
            for y in 0..96 {
                for x in 0..96 {
                    if !(15..81).contains(&x) || !(15..81).contains(&y) {
                        assert!(!lit(x, y), "{kind:?} leaks outside at {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn icons_are_visually_distinct() {
        for (i, a) in KINDS.iter().enumerate() {
            for b in &KINDS[i + 1..] {
                assert_ne!(render(*a, 64), render(*b, 64), "{a:?} looks like {b:?}");
            }
        }
    }

    #[test]
    fn icons_scale_and_tiny_sizes_do_not_panic() {
        for kind in KINDS {
            for size in [1, 2, 5, 16, 128] {
                let _ = render(kind, size);
            }
            let mut canvas = Canvas::new(8, 8, BG);
            draw_icon(&mut canvas, -50, -50, 100, kind, WHITE); // partly off-canvas
            draw_icon(&mut canvas, i32::MAX - 5, 0, 40, kind, WHITE);
        }
    }

    #[test]
    fn strokes_are_anti_aliased() {
        let mut canvas = Canvas::new(40, 40, BG);
        canvas.stroke_line(5.0, 5.0, 35.0, 20.0, 3.0, WHITE);
        let soft = (0..40)
            .flat_map(|y| (0..40).map(move |x| (x, y)))
            .filter(|&(x, y)| canvas.pixel(x, y).is_some_and(|c| c != BG && c != WHITE));
        assert!(soft.count() > 10, "edges blend with the background");
        let mut ring = Canvas::new(40, 40, BG);
        ring.stroke_circle(20.0, 20.0, 12.0, 3.0, WHITE);
        assert_eq!(
            ring.pixel(20, 20),
            Some(BG),
            "the middle of a ring stays empty"
        );
        assert_eq!(
            ring.pixel(32, 20).map(|c| c.r > 200),
            Some(true),
            "the ring itself is drawn"
        );
    }
}
