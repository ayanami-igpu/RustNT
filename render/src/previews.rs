//! Window content painters for the screenshot preview binaries.
//!
//! Two application styles live here:
//!
//! - [`paint_files_explorer`]: the Files window, styled after the Windows
//!   Explorer details view (toolbar with back/forward/up, address and search
//!   boxes, quick-access sidebar, `Name | Date modified | Type | Size`
//!   columns and a status bar).
//! - [`paint_macos_settings`]: the Settings window, styled after the macOS
//!   System Settings app (search field, icon sidebar and a settings pane with
//!   appearance cards, accent swatches and switches).
//!
//! The painters are data driven: the Files painter reads a real directory
//! through the file-manager engine, so previews always show live content.

use rustnt_files::{list_dir, Kind, SortKey, SortOrder};
use rustnt_theme::Color;
use rustnt_wm::Rect;

use crate::canvas::{mix, Canvas};
use crate::font;

/// The classic Explorer folder yellow.
const FOLDER_BODY: Color = Color::rgb(0xff, 0xc9, 0x4f);
/// The tab of the folder glyph, slightly darker than the body.
const FOLDER_TAB: Color = Color::rgb(0xe8, 0xa8, 0x3c);

/// macOS system accent colors (blue, purple, pink, red, orange, yellow,
/// green, graphite).
const ACCENTS: [Color; 8] = [
    Color::rgb(10, 132, 255),
    Color::rgb(191, 90, 242),
    Color::rgb(255, 55, 95),
    Color::rgb(255, 69, 58),
    Color::rgb(255, 159, 10),
    Color::rgb(255, 214, 10),
    Color::rgb(48, 209, 88),
    Color::rgb(142, 142, 147),
];

/// One entry of the macOS settings sidebar: label and round icon color.
const SIDEBAR: [(&str, Color); 12] = [
    ("Wi-Fi", Color::rgb(10, 132, 255)),
    ("Bluetooth", Color::rgb(10, 132, 255)),
    ("Network", Color::rgb(48, 209, 88)),
    ("General", Color::rgb(142, 142, 147)),
    ("Appearance", Color::rgb(191, 90, 242)),
    ("Accessibility", Color::rgb(10, 132, 255)),
    ("Control Center", Color::rgb(94, 92, 230)),
    ("Privacy & Security", Color::rgb(10, 132, 255)),
    ("Desktop & Dock", Color::rgb(142, 142, 147)),
    ("Displays", Color::rgb(10, 132, 255)),
    ("Wallpaper", Color::rgb(100, 210, 255)),
    ("Notifications", Color::rgb(255, 69, 58)),
];

/// The sidebar entry that the preview shows as selected.
const SELECTED_PANE: &str = "Appearance";

/// Converts whole days since the Unix epoch to a `(year, month, day)` civil
/// date (Howard Hinnant's algorithm, integer only).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Formats a Unix timestamp the way the Explorer date column does
/// (`12/23/2026 13:08`).
fn format_modified(secs: u64) -> String {
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let (h, min) = (secs % 86_400 / 3_600, secs % 3_600 / 60);
    format!("{m:02}/{d:02}/{y} {h:02}:{min:02}")
}

/// The Windows "Type" column text for an entry.
fn explorer_type(entry: &rustnt_files::Entry) -> &'static str {
    let extension = entry
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match entry.kind {
        Kind::Directory => "File folder",
        Kind::Symlink => "Shortcut",
        Kind::File => match extension.as_str() {
            "txt" | "md" | "log" => "Text Document",
            "toml" | "json" | "yaml" | "yml" => "Configuration File",
            "png" | "jpg" | "jpeg" | "gif" | "svg" => "Image File",
            "rs" => "Rust Source",
            "sh" => "Shell Script",
            "lock" => "Lock File",
            "zip" | "tar" | "gz" | "xz" => "Compressed File",
            _ => "File",
        },
        Kind::Other => "File",
    }
}

/// Draws a small Windows-style folder glyph (16x14) at `(x, y)`.
fn folder_glyph(canvas: &mut Canvas, x: i32, y: i32) {
    canvas.fill_rounded_rect(x, y + 1, 8, 6, 2, FOLDER_TAB);
    canvas.fill_rounded_rect(x, y + 4, 16, 11, 2, FOLDER_BODY);
}

/// Draws a small document glyph (14x14) at `(x, y)`: a sheet with text lines.
fn file_glyph(canvas: &mut Canvas, x: i32, y: i32, theme: &rustnt_theme::Theme) {
    canvas.bordered_rounded_rect(
        x + 1,
        y + 1,
        14,
        14,
        2,
        Color::rgb(0xf6, 0xf7, 0xfb),
        theme.border,
    );
    for row in 0..3 {
        canvas.fill_rect(x + 4, y + 4 + row * 3, 8, 1, theme.text_muted);
    }
}

/// Draws a macOS switch (`on` = blue pill with the knob on the right).
fn macos_switch(canvas: &mut Canvas, x: i32, y: i32, on: bool, theme: &rustnt_theme::Theme) {
    let track = if on { ACCENTS[0] } else { theme.border };
    canvas.fill_rounded_rect(x, y, 26, 14, 7, track);
    let knob_x = if on { x + 14 } else { x + 2 };
    canvas.fill_circle(knob_x + 5, y + 7, 5, Color::rgb(0xff, 0xff, 0xff));
}

/// Draws a chevron pointing left (`false`) or right (`true`).
fn chevron(canvas: &mut Canvas, x: i32, y: i32, right: bool, color: Color) {
    let (x0, x1) = if right { (x, x + 6) } else { (x + 6, x) };
    canvas.stroke_line(x0 as f32, y as f32, x1 as f32, (y + 5) as f32, 1.5, color);
    canvas.stroke_line(
        x1 as f32,
        (y + 5) as f32,
        x0 as f32,
        (y + 10) as f32,
        1.5,
        color,
    );
}

/// The last path component of `dir`, used as the address-bar crumb.
fn folder_name(dir: &str) -> String {
    std::fs::canonicalize(dir)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| dir.to_string())
}

/// Paints the Files window in a Windows Explorer details-view style.
pub fn paint_files_explorer(
    dir: &str,
    canvas: &mut Canvas,
    area: &Rect,
    theme: &rustnt_theme::Theme,
) {
    let (ax, ay) = (area.x, area.y);
    let (w, h) = (area.width as i32, area.height as i32);
    if w < 120 || h < 60 {
        return;
    }

    // Command bar ("New", clipboard actions and view controls).
    canvas.fill_rect(ax + 1, ay + 1, (w - 2) as u32, 22, theme.surface_alt);
    let commands = [
        "+ New", "Cut", "Copy", "Paste", "Rename", "Delete", "Sort", "View",
    ];
    let mut cx = ax + 10;
    for (index, command) in commands.iter().enumerate() {
        let width = font::text_width(command, 1) as i32;
        if cx + width + 8 > ax + w {
            break;
        }
        canvas.draw_text(
            cx,
            ay + 8,
            command,
            1,
            if index == 0 {
                theme.text
            } else {
                theme.text_muted
            },
        );
        cx += width + 18;
    }
    canvas.fill_rect(ax + 1, ay + 23, (w - 2) as u32, 1, theme.border);

    // Toolbar: back / forward / up chevrons plus address and search boxes.
    let ty = ay + 26;
    let ink = theme.text_muted;
    chevron(canvas, ax + 10, ty + 4, false, theme.text);
    chevron(canvas, ax + 26, ty + 4, true, ink);
    canvas.stroke_line(
        (ax + 44) as f32,
        (ty + 15) as f32,
        (ax + 44) as f32,
        (ty + 3) as f32,
        1.5,
        ink,
    );
    canvas.stroke_line(
        (ax + 40) as f32,
        (ty + 7) as f32,
        (ax + 44) as f32,
        (ty + 3) as f32,
        1.5,
        ink,
    );
    canvas.stroke_line(
        (ax + 48) as f32,
        (ty + 7) as f32,
        (ax + 44) as f32,
        (ty + 3) as f32,
        1.5,
        ink,
    );

    let search_w = 100.min(w * 2 / 9);
    let address_w = w - 64 - search_w - 26;
    canvas.bordered_rounded_rect(
        ax + 62,
        ty + 1,
        address_w as u32,
        20,
        9,
        theme.background,
        theme.border,
    );
    let crumb = format!(
        "THIS PC > LOCAL DISK (C:) > USERS > REI > {}",
        folder_name(dir).to_ascii_uppercase()
    );
    canvas.draw_text(ax + 72, ty + 8, &crumb, 1, theme.text);
    let search_x = ax + 62 + address_w + 10;
    canvas.bordered_rounded_rect(
        search_x,
        ty + 1,
        search_w as u32,
        20,
        9,
        theme.background,
        theme.border,
    );
    canvas.draw_text(search_x + 8, ty + 8, "SEARCH", 1, theme.text_muted);
    let mag_cx = search_x + search_w - 14;
    canvas.stroke_circle(mag_cx as f32, (ty + 10) as f32, 3.5, 1.5, theme.text_muted);
    canvas.stroke_line(
        (mag_cx + 3) as f32,
        (ty + 13) as f32,
        (mag_cx + 5) as f32,
        (ty + 15) as f32,
        1.5,
        theme.text_muted,
    );
    canvas.fill_rect(ax + 1, ty + 24, (w - 2) as u32, 1, theme.border);

    // Sidebar: quick access pinned folders and This PC with a drive bar.
    let sidebar_w = if w >= 420 { 150 } else { 110 };
    let by = ty + 26;
    canvas.fill_rect(
        ax + 1,
        by,
        sidebar_w as u32,
        (h - (by - ay) - 18) as u32,
        theme.surface_alt,
    );
    canvas.fill_rect(
        ax + sidebar_w,
        by,
        1,
        (h - (by - ay) - 18) as u32,
        theme.border,
    );
    let mut sy = by + 8;
    canvas.draw_text(ax + 10, sy, "QUICK ACCESS", 1, theme.text_muted);
    sy += 16;
    let current = folder_name(dir);
    let pinned: [(&str, bool); 6] = [
        (current.as_str(), true),
        ("Desktop", false),
        ("Downloads", false),
        ("Documents", false),
        ("Pictures", false),
        ("Music", false),
    ];
    for (name, selected) in pinned {
        if sy + 18 > ay + h - 18 {
            break;
        }
        if selected {
            let label = format!("{name} ");
            let width = font::text_width(&label, 1) as u32 + 34;
            canvas.fill_rounded_rect(
                ax + 6,
                sy,
                width.min((sidebar_w - 12) as u32),
                18,
                4,
                mix(theme.accent, theme.surface_alt, 150),
            );
        }
        folder_glyph(canvas, ax + 12, sy + 3);
        canvas.draw_text(ax + 34, sy + 5, name, 1, theme.text);
        sy += 20;
    }
    sy += 6;
    if sy + 44 < ay + h - 18 {
        canvas.draw_text(ax + 10, sy, "THIS PC", 1, theme.text_muted);
        sy += 18;
        canvas.bordered_rounded_rect(
            ax + 12,
            sy + 1,
            14,
            10,
            2,
            theme.background,
            theme.text_muted,
        );
        canvas.fill_rect(
            ax + 14,
            sy + 3,
            10,
            6,
            mix(theme.accent, theme.surface_alt, 90),
        );
        canvas.draw_text(ax + 34, sy, "LOCAL DISK (C:)", 1, theme.text);
        sy += 16;
        canvas.fill_rounded_rect(ax + 12, sy, (sidebar_w - 24) as u32, 6, 3, theme.background);
        canvas.fill_rounded_rect(
            ax + 12,
            sy,
            ((sidebar_w - 24) * 3 / 10) as u32,
            6,
            3,
            ACCENTS[0],
        );
        sy += 10;
        canvas.draw_text(ax + 12, sy, "142 GB FREE OF 512 GB", 1, theme.text_muted);
    }

    // Details list: column header, then entries.
    let lx = ax + sidebar_w + 2;
    let lw = w - sidebar_w - 4;
    let header_y = by;
    canvas.draw_text(lx + 28, header_y + 6, "NAME", 1, theme.text_muted);
    canvas.draw_text(
        lx + lw * 8 / 20,
        header_y + 6,
        "DATE MODIFIED",
        1,
        theme.text_muted,
    );
    canvas.draw_text(
        lx + lw * 72 / 100,
        header_y + 6,
        "TYPE",
        1,
        theme.text_muted,
    );
    canvas.draw_text(
        lx + lw - 12 - font::text_width("SIZE", 1) as i32,
        header_y + 6,
        "SIZE",
        1,
        theme.text_muted,
    );
    canvas.fill_rect(lx, header_y + 16, lw as u32, 1, theme.border);

    let entries = list_dir(dir, false, SortKey::Name, SortOrder::Ascending).unwrap_or_default();
    let row_h = 18;
    let visible = ((h - (header_y - ay) - 16 - 18) as usize)
        .checked_div(row_h as usize)
        .unwrap_or(0);
    let mut row_y = header_y + 18;
    let rows = entries.iter().take(visible).enumerate();
    for (index, entry) in rows {
        if index == 0 {
            canvas.fill_rounded_rect(
                lx + 2,
                row_y,
                (lw - 6) as u32,
                row_h as u32,
                3,
                mix(theme.accent, theme.background, 190),
            );
        }
        match entry.kind {
            Kind::Directory => folder_glyph(canvas, lx + 8, row_y + 2),
            _ => file_glyph(canvas, lx + 7, row_y + 2, theme),
        }
        canvas.draw_text(lx + 28, row_y + 5, &entry.name, 1, theme.text);
        let modified = entry
            .modified
            .map(format_modified)
            .unwrap_or_else(|| "--".to_string());
        canvas.draw_text(lx + lw * 8 / 20, row_y + 5, &modified, 1, theme.text_muted);
        canvas.draw_text(
            lx + lw * 72 / 100,
            row_y + 5,
            explorer_type(entry),
            1,
            theme.text_muted,
        );
        let size = rustnt_files::listing::display_size(entry);
        if !size.is_empty() {
            let width = font::text_width(&size, 1) as i32;
            canvas.draw_text(lx + lw - 12 - width, row_y + 5, &size, 1, theme.text_muted);
        }
        row_y += row_h;
    }

    // Status bar.
    canvas.fill_rect(ax + 1, ay + h - 17, (w - 2) as u32, 1, theme.border);
    let count = entries.len();
    let status = if count == 1 {
        "1 ITEM".to_string()
    } else {
        format!("{count} ITEMS")
    };
    canvas.draw_text(ax + 10, ay + h - 12, &status, 1, theme.text_muted);
    canvas.draw_text(
        ax + sidebar_w + 12,
        ay + h - 12,
        "1 ITEM SELECTED",
        1,
        theme.text_muted,
    );
}

/// Paints the Settings window in a macOS System Settings style.
pub fn paint_macos_settings(
    dark: bool,
    canvas: &mut Canvas,
    area: &Rect,
    theme: &rustnt_theme::Theme,
) {
    let (ax, ay) = (area.x, area.y);
    let (w, h) = (area.width as i32, area.height as i32);
    if w < 120 || h < 60 {
        return;
    }

    // Sidebar with search field and section list.
    let sidebar_w = if w >= 560 { 170 } else { 130 };
    canvas.fill_rect(
        ax + 1,
        ay + 1,
        (sidebar_w - 1) as u32,
        (h - 2) as u32,
        theme.surface_alt,
    );
    canvas.fill_rect(ax + sidebar_w, ay + 1, 1, (h - 2) as u32, theme.border);
    canvas.bordered_rounded_rect(
        ax + 10,
        ay + 10,
        (sidebar_w - 20) as u32,
        18,
        9,
        theme.background,
        theme.border,
    );
    canvas.draw_text(ax + 20, ay + 16, "SEARCH", 1, theme.text_muted);

    let row_h = 24;
    let mut y = ay + 36;
    for (name, color) in SIDEBAR {
        if y + row_h > ay + h - 30 {
            break;
        }
        let selected = name == SELECTED_PANE;
        if selected {
            canvas.fill_rounded_rect(
                ax + 8,
                y - 3,
                (sidebar_w - 16) as u32,
                row_h as u32,
                6,
                ACCENTS[0],
            );
        }
        canvas.fill_circle(ax + 20, y + row_h / 2 - 3, 8, color);
        // A small white pictogram hint inside the circle.
        canvas.fill_circle(
            ax + 20,
            y + row_h / 2 - 3,
            3,
            mix(color, Color::rgb(255, 255, 255), 200),
        );
        let label = name.to_ascii_uppercase();
        canvas.draw_text(
            ax + 36,
            y + row_h / 2 - 6,
            &label,
            1,
            if selected {
                Color::rgb(255, 255, 255)
            } else {
                theme.text
            },
        );
        y += row_h;
    }
    canvas.draw_text(ax + 10, ay + h - 24, "REI", 1, theme.text);
    canvas.draw_text(ax + 10, ay + h - 14, "LOCAL ACCOUNT", 1, theme.text_muted);

    // Pane: Appearance with cards, accent swatches and switches.
    let px = ax + sidebar_w + 20;
    let pw = w - sidebar_w - 40;
    let mut py = ay + 12;
    canvas.draw_text(px, py, "Appearance", 2, theme.text);
    py += 30;
    canvas.draw_text(px, py, "APPEARANCE", 1, theme.text_muted);
    py += 14;

    let (card_w, card_h, gap) = (66, 44, 12);
    let selected_card = if dark { 1 } else { 0 };
    for (index, name) in ["Light", "Dark", "Auto"].iter().enumerate() {
        let cx = px + index as i32 * (card_w + gap);
        let selected = index == selected_card;
        let border = if selected { theme.accent } else { theme.border };
        canvas.bordered_rounded_rect(
            cx,
            py,
            card_w as u32,
            card_h as u32,
            6,
            mix(theme.background, theme.surface_alt, 110),
            border,
        );
        if selected {
            canvas.bordered_rounded_rect(
                cx - 1,
                py - 1,
                (card_w + 2) as u32,
                (card_h + 2) as u32,
                7,
                theme.background,
                theme.accent,
            );
        }
        // Miniature window preview inside the card.
        let preview_bg = if index == 1 || (index == 2 && dark) {
            Color::rgb(0x2a, 0x2d, 0x3a)
        } else {
            Color::rgb(0xf4, 0xf5, 0xf9)
        };
        canvas.bordered_rounded_rect(
            cx + 10,
            py + 8,
            (card_w - 20) as u32,
            (card_h - 16) as u32,
            3,
            preview_bg,
            theme.border,
        );
        canvas.fill_rect(
            cx + 10,
            py + 8,
            (card_w - 20) as u32,
            6,
            mix(preview_bg, theme.border, 120),
        );
        canvas.fill_circle(cx + 16, py + 11, 1, theme.accent);
        canvas.draw_text_centered(cx + card_w / 2, py + card_h + 8, name, 1, theme.text);
    }
    py += card_h + 26;

    canvas.draw_text(px, py, "ACCENT COLOR", 1, theme.text_muted);
    py += 16;
    for (index, color) in ACCENTS.iter().enumerate() {
        let cx = px + index as i32 * 24;
        if index == 0 {
            canvas.stroke_circle((cx + 7) as f32, (py + 7) as f32, 10.0, 2.0, theme.text);
        }
        canvas.fill_circle(cx + 7, py + 7, 7, *color);
    }
    py += 28;

    let card_h = 60;
    canvas.fill_rounded_rect(px, py, pw as u32, card_h, 8, theme.surface_alt);
    canvas.draw_text(px + 12, py + 12, "SHOW SCROLL BARS", 1, theme.text);
    canvas.draw_text(px + 12, py + 38, "ALLOW WALLPAPER TINTING", 1, theme.text);
    macos_switch(canvas, px + pw - 40, py + 8, true, theme);
    macos_switch(canvas, px + pw - 40, py + 34, false, theme);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_testutil::TempDir;

    fn theme() -> rustnt_theme::Theme {
        rustnt_theme::Theme::parse(rustnt_theme::BUILTIN_DARK).expect("builtin theme")
    }

    #[test]
    fn dates_convert_from_the_epoch() {
        assert_eq!(format_modified(0), "01/01/1970 00:00");
        assert_eq!(format_modified(1_764_246_495), "11/27/2025 12:28");
    }

    #[test]
    fn explorer_types_match_extensions() {
        let dir = TempDir::new("preview-types").expect("tempdir");
        dir.write("note.txt", "hi").expect("write");
        dir.write("pic.png", "x").expect("write");
        let entries =
            list_dir(dir.path(), false, SortKey::Name, SortOrder::Ascending).expect("list");
        let types: Vec<&str> = entries.iter().map(explorer_type).collect();
        assert_eq!(types, vec!["Text Document", "Image File"]);
    }

    #[test]
    fn painters_render_a_live_directory_without_panic() {
        let dir = TempDir::new("preview-paint").expect("tempdir");
        dir.write("a.txt", "x").expect("write");
        let area = Rect::new(0, 0, 520, 300);
        for dark in [true, false] {
            let mut canvas = Canvas::new(area.width, area.height, Color::rgb(0, 0, 0));
            paint_files_explorer(
                dir.path().to_str().expect("utf8 path"),
                &mut canvas,
                &area,
                &theme(),
            );
            let mut settings = Canvas::new(area.width, area.height, Color::rgb(0, 0, 0));
            paint_macos_settings(dark, &mut settings, &area, &theme());
        }
    }

    #[test]
    fn painters_ignore_tiny_areas() {
        let area = Rect::new(0, 0, 60, 30);
        let mut canvas = Canvas::new(area.width, area.height, Color::rgb(0, 0, 0));
        paint_files_explorer(".", &mut canvas, &area, &theme());
        paint_macos_settings(true, &mut canvas, &area, &theme());
    }
}
