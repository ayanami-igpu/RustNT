//! The desktop scene: wallpaper, windows, taskbar, dock, quick settings and
//! notification popups, drawn from the model crates with a theme.

use rustnt_settings::Settings;
use rustnt_shell::dock::{dock_layout, dock_width};
use rustnt_shell::notifications::{NotificationCenter, Urgency};
use rustnt_shell::pinned::PinnedApps;
use rustnt_shell::quick_settings::{tiles, Tile};
use rustnt_shell::taskbar::{panel_layout, taskbar_items};
use rustnt_theme::{Color, Theme};
use rustnt_wm::{Rect, Window, WindowManager};

use crate::canvas::{mix, Canvas};
use crate::font;
use crate::icons;

/// Draws the inside of a window. Arguments: the window, the canvas, the
/// content rectangle (below the title bar) and the theme.
pub type ContentPainter<'a> = &'a dyn Fn(&Window, &mut Canvas, &Rect, &Theme);

/// Everything needed to draw one frame.
pub struct DesktopView<'a> {
    /// Colors and metrics.
    pub theme: &'a Theme,
    /// Settings (taskbar position, dock options, ...).
    pub settings: &'a Settings,
    /// Windows.
    pub wm: &'a WindowManager,
    /// Pinned applications (taskbar and dock).
    pub pinned: &'a PinnedApps,
    /// Notifications.
    pub notifications: &'a NotificationCenter,
    /// The screen rectangle.
    pub screen: Rect,
    /// Pointer position for dock magnification, relative to the screen.
    pub pointer_x: Option<f64>,
    /// Clock text.
    pub clock: &'a str,
    /// Whether the quick settings panel is open.
    pub show_quick_settings: bool,
    /// Integer text scale (1 = 5x7 pixel glyphs).
    pub text_scale: u32,
    /// Optional window content painter.
    pub paint_content: Option<ContentPainter<'a>>,
}

fn hash(text: &str) -> u32 {
    let mut value: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        value ^= u32::from(byte);
        value = value.wrapping_mul(0x0100_0193);
    }
    value
}

fn hsv(h: f32, s: f32, v: f32) -> Color {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let channel = |value: f32| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgb(channel(r), channel(g), channel(b))
}

/// A stable color for an application id.
pub fn app_color(app_id: &str, theme: &Theme) -> Color {
    let v = if theme.mode == rustnt_theme::Mode::Dark {
        0.8
    } else {
        0.72
    };
    hsv((hash(app_id) % 360) as f32, 0.55, v)
}

/// The label drawn on an application icon: the first letter of the last part
/// of the id.
pub fn app_initial(app_id: &str) -> String {
    app_id
        .rsplit('.')
        .next()
        .and_then(|part| part.chars().next())
        .map_or_else(|| "?".to_string(), |c| c.to_ascii_uppercase().to_string())
}

fn on_color(background: Color) -> Color {
    let luminance = 0.299 * f32::from(background.r)
        + 0.587 * f32::from(background.g)
        + 0.114 * f32::from(background.b);
    if luminance > 140.0 {
        Color::rgb(20, 22, 30)
    } else {
        Color::rgb(245, 246, 250)
    }
}

/// Draws `text` at the largest scale up to `scale` that fits in `max_width`;
/// when even scale 1 does not fit, the text is cut and ends with `...`.
fn draw_fitted(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    text: &str,
    scale: u32,
    max_width: u32,
    color: Color,
) {
    let mut s = scale.max(1);
    while s > 1 && font::text_width(text, s) > max_width {
        s -= 1;
    }
    if font::text_width(text, s) <= max_width {
        canvas.draw_text(x, y, text, s, color);
        return;
    }
    let mut cut: String = text.to_string();
    while !cut.is_empty() && font::text_width(&format!("{cut}..."), s) > max_width {
        cut.pop();
    }
    canvas.draw_text(x, y, &format!("{cut}..."), s, color);
}

fn draw_window(canvas: &mut Canvas, view: &DesktopView<'_>, window: &Window, focused: bool) {
    let theme = view.theme;
    let s = view.text_scale.max(1);
    let r = window.rect;
    let radius = theme.corner_radius;
    let title_h = (font::GLYPH_HEIGHT + 7) * s;
    canvas.shadow(
        r.x,
        r.y,
        r.width,
        r.height,
        radius,
        if focused { 14 } else { 7 },
        110,
    );
    let border = if focused { theme.accent } else { theme.border };
    canvas.bordered_rounded_rect(
        r.x,
        r.y,
        r.width,
        r.height,
        radius,
        theme.background,
        border,
    );

    if r.width > 2 && r.height > title_h + 2 {
        let inner = r.width - 2;
        canvas.fill_rounded_rect(
            r.x + 1,
            r.y + 1,
            inner,
            title_h,
            radius.saturating_sub(1),
            theme.surface_alt,
        );
        let cover = radius.min(title_h);
        canvas.fill_rect(
            r.x + 1,
            r.y + 1 + (title_h - cover) as i32,
            inner,
            cover,
            theme.surface_alt,
        );

        let text_color = if focused {
            theme.text
        } else {
            theme.text_muted
        };
        let button_r = 3 * s;
        let buttons_w = button_r * 2 * 3 + 6 * s * 2 + 10 * s;
        let text_y = r.y + 1 + ((title_h - font::GLYPH_HEIGHT * s) / 2) as i32;
        draw_fitted(
            canvas,
            r.x + 8 * s as i32,
            text_y,
            &window.title,
            s,
            inner.saturating_sub(buttons_w + 8 * s),
            text_color,
        );

        let cy = r.y + 1 + (title_h / 2) as i32;
        let mut cx = r.x + r.width as i32 - 8 * s as i32 - button_r as i32;
        for color in [theme.danger, theme.success, theme.warning] {
            let shown = if focused {
                color
            } else {
                mix(color, theme.surface_alt, 150)
            };
            canvas.fill_circle(cx, cy, button_r, shown);
            cx -= (button_r * 2 + 6 * s) as i32;
        }

        let content = Rect::new(
            r.x + 1,
            r.y + 1 + title_h as i32,
            inner,
            r.height - title_h - 2,
        );
        if let Some(paint) = view.paint_content {
            paint(window, canvas, &content, theme);
        }
    }
}

fn draw_icon(canvas: &mut Canvas, x: i32, y: i32, size: u32, app_id: &str, view: &DesktopView<'_>) {
    let base = app_color(app_id, view.theme);
    let radius = (size / 4).min(view.theme.corner_radius + 4);
    canvas.fill_rounded_rect(x, y, size, size, radius, base);
    canvas.fill_rect(
        x,
        y + (size / 4) as i32,
        size,
        size / 4 + 1,
        Color::rgba(255, 255, 255, 0),
    );
    let ink = Color::rgb(255, 255, 255);
    match icons::icon_kind(app_id) {
        Some(kind) => icons::draw_icon(canvas, x, y, size, kind, ink),
        None => {
            let scale = (size / 14).max(1);
            canvas.draw_text_centered(
                x + size as i32 / 2,
                y + size as i32 / 2,
                &app_initial(app_id),
                scale,
                ink,
            );
        }
    }
}

fn draw_taskbar(canvas: &mut Canvas, view: &DesktopView<'_>, bar: &Rect) {
    let theme = view.theme;
    let s = view.text_scale.max(1);
    canvas.fill_rect(bar.x, bar.y, bar.width, bar.height, theme.surface);
    let top = view.settings.get_text("taskbar.position") != Some("top");
    let edge_y = if top {
        bar.y
    } else {
        bar.y + bar.height as i32 - 1
    };
    canvas.fill_rect(bar.x, edge_y, bar.width, 1, theme.border);

    let icon = (bar.height * 2 / 3).max(8);
    let gap = (icon / 4).max(2);
    let items = taskbar_items(view.pinned, view.wm);
    let total = (icon + gap) * (items.len() as u32 + 1);
    let center = view
        .settings
        .get_bool("taskbar.center_items")
        .unwrap_or(true);
    let mut x = if center {
        bar.x + (bar.width.saturating_sub(total) / 2) as i32
    } else {
        bar.x + gap as i32
    };
    let y = bar.y + (bar.height.saturating_sub(icon) / 2) as i32;

    // Start button.
    canvas.fill_rounded_rect(
        x,
        y,
        icon,
        icon,
        theme.corner_radius.min(icon / 2),
        theme.accent,
    );
    canvas.draw_text_centered(
        x + icon as i32 / 2,
        y + icon as i32 / 2,
        "A",
        (icon / 14).max(1),
        on_color(theme.accent),
    );
    x += (icon + gap) as i32;

    for item in &items {
        if item.active {
            canvas.fill_rounded_rect(
                x - 3,
                y - 3,
                icon + 6,
                icon + 6,
                theme.corner_radius,
                theme.surface_alt,
            );
        }
        draw_icon(canvas, x, y, icon, &item.app_id, view);
        if !item.windows.is_empty() {
            let (w, color) = if item.active {
                (icon / 2, theme.accent)
            } else {
                (icon / 5, theme.text_muted)
            };
            canvas.fill_rounded_rect(
                x + ((icon - w) / 2) as i32,
                bar.y + bar.height as i32 - 5,
                w.max(2),
                3,
                1,
                color,
            );
        }
        x += (icon + gap) as i32;
    }

    // Clock and notification badge on the right.
    let clock_w = font::text_width(view.clock, s) as i32;
    let tx = bar.x + bar.width as i32 - clock_w - 12 * s as i32;
    let ty = bar.y + ((bar.height.saturating_sub(font::GLYPH_HEIGHT * s)) / 2) as i32;
    canvas.draw_text(tx, ty, view.clock, s, theme.text);
    let unread = view.notifications.unread_count();
    if unread > 0 {
        let radius = 5 * s;
        let cx = tx - radius as i32 - 8 * s as i32;
        let cy = bar.y + bar.height as i32 / 2;
        canvas.fill_circle(cx, cy, radius, theme.accent);
        canvas.draw_text_centered(
            cx,
            cy,
            &unread.min(99).to_string(),
            1.max(s / 2),
            on_color(theme.accent),
        );
    }
}

fn draw_dock(canvas: &mut Canvas, view: &DesktopView<'_>, bar: &Rect) {
    if !view.settings.get_bool("dock.enabled").unwrap_or(true) || view.pinned.ids().is_empty() {
        return;
    }
    let theme = view.theme;
    let base = view
        .settings
        .get_int("dock.size")
        .unwrap_or(48)
        .clamp(24, 96) as f64;
    let max_scale = if view.settings.get_bool("dock.magnification").unwrap_or(true) {
        1.6
    } else {
        1.0
    };
    let spacing = 8.0;
    let count = view.pinned.ids().len();
    let rest_width = count as f64 * (base + spacing) - spacing;
    let screen_center = f64::from(view.screen.x) + f64::from(view.screen.width) / 2.0;
    let rest_left = screen_center - rest_width / 2.0;
    let pointer = view.pointer_x.map(|p| p - rest_left);
    let slots = dock_layout(count, base, spacing, pointer, max_scale);
    let width = dock_width(&slots);
    let left = screen_center - width / 2.0;

    let bar_on_bottom = view.settings.get_text("taskbar.position") != Some("top");
    let floor = if bar_on_bottom {
        bar.y - 12
    } else {
        view.screen.y + view.screen.height as i32 - 12
    };
    let pad = 10;
    let pill_h = base as u32 + 2 * pad as u32;
    canvas.fill_rounded_rect(
        left as i32 - pad,
        floor - pill_h as i32 + pad / 2,
        width as u32 + 2 * pad as u32,
        pill_h,
        theme.corner_radius + 6,
        Color::rgba(theme.surface.r, theme.surface.g, theme.surface.b, 215),
    );
    for (slot, app_id) in slots.iter().zip(view.pinned.ids()) {
        let size = slot.size.round() as u32;
        let x = (left + slot.x).round() as i32;
        let y = floor - size as i32;
        draw_icon(canvas, x, y, size, app_id, view);
        if !view
            .wm
            .windows_on(view.wm.current_desktop())
            .iter()
            .all(|w| &w.app_id != app_id)
        {
            canvas.fill_circle(x + size as i32 / 2, floor + pad / 2 - 3, 2, theme.accent);
        }
    }
}

fn draw_quick_settings(canvas: &mut Canvas, view: &DesktopView<'_>, bar: &Rect) {
    let theme = view.theme;
    let s = view.text_scale.max(1);
    let all = tiles(view.settings);
    let col_w = 176u32;
    let pad = 12u32;
    let panel_w = col_w * 2 + pad * 3;
    let toggle_h = 14 * s + 12;
    let slider_h = font::GLYPH_HEIGHT * s + 22;
    let toggle_count = all
        .iter()
        .filter(|t| matches!(t, Tile::Toggle { .. }))
        .count() as u32;
    let slider_count = all.len() as u32 - toggle_count;
    let toggle_rows = toggle_count.div_ceil(2);
    let panel_h =
        pad + toggle_rows * (toggle_h + pad / 2) + slider_count * (slider_h + pad / 2) + pad / 2;
    let x = (view.screen.x + view.screen.width as i32 - panel_w as i32 - 12).max(view.screen.x);
    let y = if view.settings.get_text("taskbar.position") != Some("top") {
        bar.y - panel_h as i32 - 12
    } else {
        bar.y + bar.height as i32 + 12
    };
    canvas.shadow(x, y, panel_w, panel_h, theme.corner_radius + 4, 12, 100);
    canvas.bordered_rounded_rect(
        x,
        y,
        panel_w,
        panel_h,
        theme.corner_radius + 4,
        theme.surface,
        theme.border,
    );

    let top = y + pad as i32;
    let sliders_top = top + (toggle_rows * (toggle_h + pad / 2)) as i32;
    let (mut toggle_index, mut slider_index) = (0u32, 0u32);
    for tile in &all {
        match tile {
            Tile::Toggle { label, on, .. } => {
                let (col, row) = (toggle_index % 2, toggle_index / 2);
                let tx = x + pad as i32 + (col * (col_w + pad)) as i32;
                let ty = top + (row * (toggle_h + pad / 2)) as i32;
                let (fill, ink) = if *on {
                    (theme.accent, on_color(theme.accent))
                } else {
                    (theme.surface_alt, theme.text)
                };
                canvas.fill_rounded_rect(tx, ty, col_w, toggle_h, theme.corner_radius, fill);
                let text_y = ty + ((toggle_h - font::GLYPH_HEIGHT * s) / 2) as i32;
                draw_fitted(canvas, tx + 8, text_y, label, s, col_w - 16, ink);
                toggle_index += 1;
            }
            Tile::Slider {
                label,
                value,
                min,
                max,
                ..
            } => {
                let sy = sliders_top + (slider_index * (slider_h + pad / 2)) as i32;
                canvas.draw_text(x + pad as i32, sy, label, s, theme.text);
                let bar_y = sy + (font::GLYPH_HEIGHT * s + 8) as i32;
                let bar_w = panel_w - 2 * pad;
                canvas.fill_rounded_rect(x + pad as i32, bar_y, bar_w, 6, 3, theme.surface_alt);
                let span = (max - min).max(1);
                let filled =
                    ((value - min).clamp(0, span) as u64 * u64::from(bar_w) / span as u64) as u32;
                if filled > 0 {
                    canvas.fill_rounded_rect(
                        x + pad as i32,
                        bar_y,
                        filled.max(6),
                        6,
                        3,
                        theme.accent,
                    );
                }
                slider_index += 1;
            }
        }
    }
}

fn draw_notification(canvas: &mut Canvas, view: &DesktopView<'_>) {
    let Some(note) = view.notifications.all().find(|n| !n.read) else {
        return;
    };
    let theme = view.theme;
    let s = view.text_scale.max(1);
    let w = 380u32.min(view.screen.width.saturating_sub(24));
    let h = (font::GLYPH_HEIGHT * s) * 2 + 34;
    let x = view.screen.x + view.screen.width as i32 - w as i32 - 12;
    let y = view.screen.y + 12;
    let accent = if note.urgency == Urgency::Critical {
        theme.danger
    } else {
        theme.accent
    };
    canvas.shadow(x, y, w, h, theme.corner_radius, 10, 110);
    canvas.bordered_rounded_rect(x, y, w, h, theme.corner_radius, theme.surface, theme.border);
    canvas.fill_rounded_rect(x + 1, y + 1, 5, h - 2, 2, accent);
    draw_fitted(canvas, x + 16, y + 10, &note.summary, s, w - 28, theme.text);
    draw_fitted(
        canvas,
        x + 16,
        y + 20 + (font::GLYPH_HEIGHT * s) as i32,
        &note.body,
        s,
        w - 28,
        theme.text_muted,
    );
}

/// Draws one frame.
pub fn render_desktop(view: &DesktopView<'_>) -> Canvas {
    let theme = view.theme;
    let screen = view.screen;
    let mut canvas = Canvas::new(screen.width, screen.height, theme.background);
    canvas.vertical_gradient(
        0,
        0,
        screen.width,
        screen.height,
        theme.background,
        mix(theme.background, theme.accent, 70),
    );

    let panel = panel_layout(view.settings, &screen);
    let current = view.wm.current_desktop();
    let focused = view.wm.focused();
    for window in view
        .wm
        .windows_on(current)
        .into_iter()
        .filter(|w| !w.minimized)
    {
        draw_window(&mut canvas, view, window, focused == Some(window.id));
    }
    draw_dock(&mut canvas, view, &panel.taskbar);
    draw_taskbar(&mut canvas, view, &panel.taskbar);
    if view.show_quick_settings {
        draw_quick_settings(&mut canvas, view, &panel.taskbar);
    }
    draw_notification(&mut canvas, view);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_settings::SettingValue;

    struct World {
        theme: Theme,
        settings: Settings,
        wm: WindowManager,
        pinned: PinnedApps,
        notes: NotificationCenter,
    }

    fn world() -> World {
        let theme = rustnt_theme::ThemeManager::new()
            .expect("themes")
            .active()
            .clone();
        let mut wm = WindowManager::new(Rect::new(0, 0, 640, 312), 2);
        wm.open("Files", "org.ayanami.files", Rect::new(30, 30, 260, 180));
        wm.open(
            "Terminal",
            "org.ayanami.terminal",
            Rect::new(200, 80, 300, 190),
        );
        World {
            theme,
            settings: Settings::with_defaults(),
            wm,
            pinned: PinnedApps::from_ids([
                "org.ayanami.files",
                "org.ayanami.terminal",
                "org.ayanami.settings",
            ]),
            notes: NotificationCenter::new(10),
        }
    }

    fn render(w: &World, quick: bool) -> Canvas {
        render_desktop(&DesktopView {
            theme: &w.theme,
            settings: &w.settings,
            wm: &w.wm,
            pinned: &w.pinned,
            notifications: &w.notes,
            screen: Rect::new(0, 0, 640, 360),
            pointer_x: None,
            clock: "12:34",
            show_quick_settings: quick,
            text_scale: 1,
            paint_content: None,
        })
    }

    #[test]
    fn app_identity_helpers_are_stable() {
        let theme = world().theme;
        assert_eq!(app_initial("org.ayanami.files"), "F");
        assert_eq!(app_initial("terminal"), "T");
        assert_eq!(app_initial(""), "?");
        assert_eq!(app_color("a", &theme), app_color("a", &theme));
        assert_ne!(
            app_color("org.ayanami.files", &theme),
            app_color("org.ayanami.terminal", &theme)
        );
    }

    #[test]
    fn frames_are_deterministic_and_have_the_right_size() {
        let w = world();
        let (a, b) = (render(&w, false), render(&w, false));
        assert_eq!(a, b);
        assert_eq!((a.width(), a.height()), (640, 360));
    }

    #[test]
    fn taskbar_windows_and_wallpaper_use_theme_colors() {
        let w = world();
        let canvas = render(&w, false);
        let bar = panel_layout(&w.settings, &Rect::new(0, 0, 640, 360)).taskbar;
        assert_eq!(
            canvas.pixel(4, bar.y + 10),
            Some(w.theme.surface),
            "taskbar background"
        );
        assert_eq!(
            canvas.pixel(4, bar.y),
            Some(w.theme.border),
            "taskbar edge line"
        );
        // The terminal window (top of the stack) is focused: accent border on its left edge.
        assert_eq!(canvas.pixel(200, 150), Some(w.theme.accent));
        // The files window is not focused: plain border.
        assert_eq!(canvas.pixel(30, 100), Some(w.theme.border));
        // Window body uses the background color.
        assert_eq!(canvas.pixel(60, 150), Some(w.theme.background));
        // Wallpaper top is the plain background.
        assert_eq!(canvas.pixel(600, 0), Some(w.theme.background));
    }

    #[test]
    fn minimized_windows_are_not_drawn() {
        let mut with = world();
        let id = with.wm.windows_on(0)[1].id;
        with.wm.minimize(id).expect("minimize");
        let mut without = world();
        let id = without.wm.windows_on(0)[1].id;
        without.wm.close(id).expect("close");
        // The taskbar differs (a running app indicator) but the window area is identical.
        let (a, b) = (render(&with, false), render(&without, false));
        for y in 0..300 {
            for x in 0..640 {
                assert_eq!(a.pixel(x, y), b.pixel(x, y), "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn settings_change_the_picture() {
        let mut w = world();
        let with_dock = render(&w, false);
        w.settings
            .set("dock.enabled", SettingValue::Bool(false))
            .expect("set");
        let without_dock = render(&w, false);
        assert_ne!(with_dock, without_dock);

        w.settings
            .set("taskbar.position", SettingValue::Text("top".into()))
            .expect("set");
        let top = render(&w, false);
        assert_eq!(
            top.pixel(4, 10),
            Some(w.theme.surface),
            "taskbar moved to the top"
        );
    }

    #[test]
    fn dock_magnification_follows_the_pointer() {
        let w = world();
        let draw = |pointer: Option<f64>| {
            render_desktop(&DesktopView {
                theme: &w.theme,
                settings: &w.settings,
                wm: &w.wm,
                pinned: &w.pinned,
                notifications: &w.notes,
                screen: Rect::new(0, 0, 640, 360),
                pointer_x: pointer,
                clock: "",
                show_quick_settings: false,
                text_scale: 1,
                paint_content: None,
            })
        };
        assert_ne!(draw(None), draw(Some(320.0)));
        assert_eq!(draw(Some(320.0)), draw(Some(320.0)));
    }

    #[test]
    fn notifications_and_quick_settings_appear_when_present() {
        let mut w = world();
        let plain = render(&w, false);
        w.notes
            .post("mail", "New mail", "Hello from Rei", Urgency::Normal, 1);
        let with_note = render(&w, false);
        assert_ne!(plain, with_note);
        // The accent strip of the popup sits at the top-right.
        assert_eq!(
            with_note.pixel(640 - 12 - 380 + 3, 40),
            Some(w.theme.accent)
        );
        w.notes.post(
            "alarm",
            "Disk full",
            "Free some space",
            Urgency::Critical,
            2,
        );
        assert_eq!(
            render(&w, false).pixel(640 - 12 - 380 + 3, 40),
            Some(w.theme.danger)
        );

        let panel = render(&w, true);
        assert_ne!(panel, render(&w, false));
        w.settings
            .set("quick.wifi", SettingValue::Bool(false))
            .expect("set");
        assert_ne!(render(&w, true), panel, "tile state is drawn");
    }

    #[test]
    fn content_painter_gets_the_area_below_the_title_bar() {
        let w = world();
        let paint = |window: &Window, canvas: &mut Canvas, area: &Rect, theme: &Theme| {
            if window.title == "Files" {
                canvas.fill_rect(area.x, area.y, area.width, area.height, theme.danger);
            }
        };
        let canvas = render_desktop(&DesktopView {
            theme: &w.theme,
            settings: &w.settings,
            wm: &w.wm,
            pinned: &w.pinned,
            notifications: &w.notes,
            screen: Rect::new(0, 0, 640, 360),
            pointer_x: None,
            clock: "",
            show_quick_settings: false,
            text_scale: 1,
            paint_content: Some(&paint),
        });
        assert_eq!(canvas.pixel(60, 150), Some(w.theme.danger));
        assert_eq!(
            canvas.pixel(60, 36),
            Some(w.theme.surface_alt),
            "title bar is not painted over"
        );
    }

    #[test]
    fn tiny_screens_and_scales_do_not_panic() {
        let w = world();
        for (width, height, scale) in [(1, 1, 1), (50, 40, 2), (120, 80, 3), (640, 360, 4)] {
            let canvas = render_desktop(&DesktopView {
                theme: &w.theme,
                settings: &w.settings,
                wm: &w.wm,
                pinned: &w.pinned,
                notifications: &w.notes,
                screen: Rect::new(0, 0, width, height),
                pointer_x: Some(10.0),
                clock: "00:00",
                show_quick_settings: true,
                text_scale: scale,
                paint_content: None,
            });
            assert_eq!((canvas.width(), canvas.height()), (width, height));
        }
    }
}
