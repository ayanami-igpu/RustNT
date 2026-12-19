//! Renders the desktop to a PNG using live data: real file listing, real
//! system statistics and a terminal session fed through the terminal engine.
//!
//! ```text
//! rustnt-desktop-preview [--theme NAME] [--out FILE] [--size WxH] [--dir PATH]
//! ```

use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustnt_files::listing::display_size;
use rustnt_files::{list_dir, Kind, SortKey, SortOrder};
use rustnt_memory::{format_bytes, MemInfo};
use rustnt_monitor::{view, Sampler, SortBy};
use rustnt_render::canvas::Canvas;
use rustnt_render::png;
use rustnt_render::scene::{render_desktop, DesktopView};
use rustnt_settings::Settings;
use rustnt_shell::notifications::{NotificationCenter, Urgency};
use rustnt_shell::pinned::PinnedApps;
use rustnt_terminal::{Color as TermColor, Terminal};
use rustnt_theme::{Color, Theme, ThemeManager};
use rustnt_wm::{Rect, SnapZone, Window, WindowManager};

struct Options {
    theme: String,
    out: String,
    width: u32,
    height: u32,
    dir: String,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        theme: "ayanami-dark".into(),
        out: "desktop-preview.png".into(),
        width: 1280,
        height: 720,
        dir: ".".into(),
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--theme" => options.theme = value("--theme")?,
            "--out" => options.out = value("--out")?,
            "--dir" => options.dir = value("--dir")?,
            "--size" => {
                let text = value("--size")?;
                let (w, h) = text.split_once('x').ok_or("size must look like 1280x720")?;
                options.width = w.parse().map_err(|_| format!("invalid width '{w}'"))?;
                options.height = h.parse().map_err(|_| format!("invalid height '{h}'"))?;
                if !(320..=7680).contains(&options.width) || !(240..=4320).contains(&options.height)
                {
                    return Err("size must be between 320x240 and 7680x4320".into());
                }
            }
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    Ok(options)
}

fn ansi(index: u8, theme: &Theme) -> Color {
    const BASIC: [(u8, u8, u8); 16] = [
        (0x1d, 0x1f, 0x2b),
        (0xe0, 0x5c, 0x5c),
        (0x4c, 0xc9, 0x8a),
        (0xe5, 0xb4, 0x4c),
        (0x5c, 0x9c, 0xf0),
        (0xb4, 0x7c, 0xe0),
        (0x4c, 0xc4, 0xc9),
        (0xd0, 0xd4, 0xe0),
        (0x5a, 0x60, 0x78),
        (0xff, 0x7b, 0x7b),
        (0x6c, 0xe0, 0xa4),
        (0xff, 0xcc, 0x66),
        (0x7c, 0xb4, 0xff),
        (0xcc, 0x9c, 0xff),
        (0x6c, 0xe0, 0xe4),
        (0xf2, 0xf4, 0xfa),
    ];
    let _ = theme;
    match index {
        0..=15 => {
            let (r, g, b) = BASIC[usize::from(index)];
            Color::rgb(r, g, b)
        }
        16..=231 => {
            let n = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color::rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        _ => {
            let v = 8 + (index - 232) * 10;
            Color::rgb(v, v, v)
        }
    }
}

fn term_color(color: TermColor, default: Color, theme: &Theme) -> Color {
    match color {
        TermColor::Default => default,
        TermColor::Indexed(n) => ansi(n, theme),
        TermColor::Rgb(r, g, b) => Color::rgb(r, g, b),
    }
}

fn paint_terminal(terminal: &Terminal, canvas: &mut Canvas, area: &Rect, theme: &Theme) {
    // Terminals keep a dark background in both themes so the ANSI palette stays readable.
    let bg = Color::rgb(0x14, 0x16, 0x1f);
    let default_fg = Color::rgb(0xe6, 0xe8, 0xf0);
    canvas.fill_rect(area.x, area.y, area.width, area.height, bg);
    let (cw, ch) = (6i32, 10i32);
    for row in 0..terminal.rows() {
        for col in 0..terminal.cols() {
            let Some(cell) = terminal.cell(row, col) else {
                continue;
            };
            let (x, y) = (area.x + 6 + col as i32 * cw, area.y + 6 + row as i32 * ch);
            if x + cw > area.x + area.width as i32 || y + ch > area.y + area.height as i32 {
                continue;
            }
            let (mut fg, mut cell_bg) = (
                term_color(cell.style.fg, default_fg, theme),
                term_color(cell.style.bg, bg, theme),
            );
            if cell.style.inverse {
                std::mem::swap(&mut fg, &mut cell_bg);
            }
            if cell_bg != bg {
                canvas.fill_rect(x, y - 1, cw as u32, ch as u32, cell_bg);
            }
            if cell.ch != ' ' {
                canvas.draw_text(x, y, &cell.ch.to_string(), 1, fg);
            }
        }
    }
}

fn folder_name(dir: &str) -> String {
    std::fs::canonicalize(dir)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| dir.to_string())
}

fn paint_files(dir: &str, canvas: &mut Canvas, area: &Rect, theme: &Theme) {
    canvas.draw_text(
        area.x + 10,
        area.y + 10,
        &format!("~/{}", folder_name(dir)),
        1,
        theme.text_muted,
    );
    canvas.fill_rect(
        area.x + 8,
        area.y + 24,
        area.width.saturating_sub(16),
        1,
        theme.border,
    );
    let entries = list_dir(dir, false, SortKey::Name, SortOrder::Ascending).unwrap_or_default();
    let mut y = area.y + 32;
    for entry in entries
        .iter()
        .take(((area.height.saturating_sub(40)) / 22) as usize)
    {
        let (color, tag) = match entry.kind {
            Kind::Directory => (theme.accent, "D"),
            Kind::Symlink => (theme.warning, "L"),
            _ => (theme.text_muted, "F"),
        };
        canvas.fill_rounded_rect(area.x + 12, y, 16, 16, 4, color);
        canvas.draw_text_centered(area.x + 20, y + 8, tag, 1, Color::rgb(20, 22, 30));
        canvas.draw_text(area.x + 38, y + 5, &entry.name, 1, theme.text);
        let size = display_size(entry);
        let w = rustnt_render::font::text_width(&size, 1) as i32;
        canvas.draw_text(
            area.x + area.width as i32 - 14 - w,
            y + 5,
            &size,
            1,
            theme.text_muted,
        );
        y += 22;
    }
}

fn bar(canvas: &mut Canvas, x: i32, y: i32, w: u32, ratio: f64, color: Color, theme: &Theme) {
    canvas.fill_rounded_rect(x, y, w, 10, 5, theme.surface_alt);
    let filled = (f64::from(w) * ratio.clamp(0.0, 1.0)) as u32;
    if filled > 0 {
        canvas.fill_rounded_rect(x, y, filled.max(10), 10, 5, color);
    }
}

struct MonitorData {
    cpu: f64,
    memory: MemInfo,
    rows: Vec<(u32, String, f64, u64)>,
}

fn paint_monitor(data: &MonitorData, canvas: &mut Canvas, area: &Rect, theme: &Theme) {
    let w = area.width.saturating_sub(24);
    let x = area.x + 12;
    canvas.draw_text(
        x,
        area.y + 12,
        &format!("CPU {:.0}%", data.cpu * 100.0),
        2,
        theme.text,
    );
    bar(canvas, x, area.y + 34, w, data.cpu, theme.accent, theme);
    let ratio = data.memory.usage_ratio();
    canvas.draw_text(
        x,
        area.y + 54,
        &format!(
            "MEMORY {} / {}",
            format_bytes(data.memory.used_bytes()),
            format_bytes(data.memory.total_bytes)
        ),
        1,
        theme.text,
    );
    bar(
        canvas,
        x,
        area.y + 68,
        w,
        ratio,
        if ratio > 0.85 {
            theme.danger
        } else {
            theme.success
        },
        theme,
    );
    canvas.draw_text(
        x,
        area.y + 92,
        "PID    NAME              MEM",
        1,
        theme.text_muted,
    );
    let mut y = area.y + 106;
    for (pid, name, _cpu, rss) in &data.rows {
        let name: String = name.chars().take(16).collect();
        canvas.draw_text(
            x,
            y,
            &format!("{pid:<6} {name:<17} {}", format_bytes(*rss)),
            1,
            theme.text,
        );
        y += 14;
    }
}

fn clock() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{:02}:{:02} UTC", secs / 3600 % 24, secs / 60 % 60)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}\nusage: rustnt-desktop-preview [--theme NAME] [--out FILE] [--size WxH] [--dir PATH]");
            return ExitCode::from(2);
        }
    };
    let themes = match ThemeManager::new() {
        Ok(themes) => themes,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let Some(theme) = themes.get(&options.theme) else {
        eprintln!(
            "error: unknown theme '{}'; available: {}",
            options.theme,
            themes.names().join(", ")
        );
        return ExitCode::from(2);
    };

    // Live data.
    let mut sampler = Sampler::new();
    let mut snapshot = sampler.sample().ok();
    std::thread::sleep(Duration::from_millis(250));
    if let Ok(next) = sampler.sample() {
        snapshot = Some(next);
    }
    let monitor = snapshot.map(|s| MonitorData {
        cpu: s.cpu_usage,
        memory: s.memory.clone(),
        rows: view(&s.processes, "", SortBy::Memory, 14)
            .into_iter()
            .map(|r| {
                (
                    r.info.pid,
                    r.info.name.clone(),
                    r.cpu_percent,
                    r.info.resident_bytes,
                )
            })
            .collect(),
    });

    let mut terminal = Terminal::new(86, 30, 100);
    terminal.feed(b"\x1b[1;32mrei@ayanami\x1b[0m:\x1b[1;34m~\x1b[0m$ rustnt identity\r\n");
    terminal.feed(b"name       AyanamiOS (RustNT)\r\ncodename   RustNT\r\nversion    0.0\r\n\r\n");
    terminal.feed(b"\x1b[1;32mrei@ayanami\x1b[0m:\x1b[1;34m~\x1b[0m$ rustnt pkg search editor\r\n");
    terminal.feed(b"\x1b[33mno repository configured\x1b[0m\r\n\r\n");
    terminal.feed(b"\x1b[1;32mrei@ayanami\x1b[0m:\x1b[1;34m~\x1b[0m$ \x1b[7m \x1b[0m");

    // Windows.
    let screen = Rect::new(0, 0, options.width, options.height);
    let mut settings = Settings::with_defaults();
    let panel = rustnt_shell::taskbar::panel_layout(&settings, &screen);
    let mut wm = WindowManager::new(panel.work_area, 2);
    let (w, h) = (options.width as i32, options.height as i32);
    let files = wm.open(
        "Files",
        "org.ayanami.files",
        Rect::new(w / 32, h / 12, (w * 7 / 20) as u32, (h * 11 / 20) as u32),
    );
    let _ = wm.open(
        "System Monitor",
        "org.ayanami.monitor",
        Rect::new(
            w * 19 / 32,
            h / 12,
            (w * 11 / 32) as u32,
            (h * 11 / 20) as u32,
        ),
    );
    let term = wm.open(
        "Terminal",
        "org.ayanami.terminal",
        Rect::new(
            w * 3 / 16,
            h * 3 / 10,
            (w * 8 / 20) as u32,
            (h * 9 / 20) as u32,
        ),
    );
    let _ = (files, term, SnapZone::Left);
    let _ = settings.set_from_text("dock.magnification", "true");

    let mut notes = NotificationCenter::new(20);
    notes.post(
        "org.ayanami.updates",
        "System is up to date",
        "AyanamiOS 0.0 - desktop logic layer",
        Urgency::Normal,
        0,
    );
    let pinned = PinnedApps::from_ids([
        "org.ayanami.files",
        "org.ayanami.terminal",
        "org.ayanami.monitor",
        "org.ayanami.settings",
        "org.ayanami.store",
    ]);

    let paint = |window: &Window, canvas: &mut Canvas, area: &Rect, theme: &Theme| match window
        .app_id
        .as_str()
    {
        "org.ayanami.terminal" => paint_terminal(&terminal, canvas, area, theme),
        "org.ayanami.files" => paint_files(&options.dir, canvas, area, theme),
        "org.ayanami.monitor" => {
            if let Some(data) = &monitor {
                paint_monitor(data, canvas, area, theme);
            }
        }
        _ => {}
    };
    let canvas = render_desktop(&DesktopView {
        theme,
        settings: &settings,
        wm: &wm,
        pinned: &pinned,
        notifications: &notes,
        screen,
        pointer_x: Some(f64::from(options.width) * 0.42),
        clock: &clock(),
        show_quick_settings: false,
        text_scale: 2,
        paint_content: Some(&paint),
    });
    match std::fs::write(&options.out, png::encode(&canvas)) {
        Ok(()) => {
            println!(
                "wrote {} ({}x{})",
                options.out,
                canvas.width(),
                canvas.height()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: cannot write '{}': {error}", options.out);
            ExitCode::from(1)
        }
    }
}
