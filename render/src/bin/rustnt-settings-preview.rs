//! Renders the Settings window in the macOS System Settings style to a PNG.
//!
//! ```text
//! rustnt-settings-preview [--theme NAME] [--out FILE]
//! ```

use std::process::ExitCode;

use rustnt_render::canvas::Canvas;
use rustnt_render::png;
use rustnt_render::previews::paint_macos_settings;
use rustnt_render::scene::{render_desktop, DesktopView};
use rustnt_settings::Settings;
use rustnt_shell::notifications::NotificationCenter;
use rustnt_shell::pinned::PinnedApps;
use rustnt_theme::ThemeManager;
use rustnt_wm::{Rect, WindowManager};

fn main() -> ExitCode {
    let mut theme_name = "ayanami-dark".to_string();
    let mut out = "settings-preview.png".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--theme", Some(value)) => theme_name = value,
            ("--out", Some(value)) => out = value,
            _ => {
                eprintln!("usage: rustnt-settings-preview [--theme NAME] [--out FILE]");
                return ExitCode::from(2);
            }
        }
    }
    let themes = match ThemeManager::new() {
        Ok(themes) => themes,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let Some(theme) = themes.get(&theme_name) else {
        eprintln!(
            "error: unknown theme '{}'; available: {}",
            theme_name,
            themes.names().join(", ")
        );
        return ExitCode::from(2);
    };

    // One Settings window centered on the wallpaper. The macOS look: the
    // taskbar moves to the top as a menu bar strip and the dock stays at
    // the bottom with a few apps.
    let screen = Rect::new(0, 0, 1280, 720);
    let mut settings = Settings::with_defaults();
    let _ = settings.set_from_text("taskbar.position", "top");
    let _ = settings.set_from_text("dock.magnification", "off");
    let panel = rustnt_shell::taskbar::panel_layout(&settings, &screen);
    let mut wm = WindowManager::new(panel.work_area, 2);
    let work = panel.work_area;
    let width = work.width * 2 / 3;
    let height = work.height * 7 / 8;
    let _window = wm.open(
        "Settings",
        "org.ayanami.settings",
        Rect::new(
            work.x + (work.width - width) as i32 / 2,
            work.y + (work.height - height) as i32 / 3,
            width,
            height,
        ),
    );
    let pinned = PinnedApps::from_ids([
        "org.ayanami.files",
        "org.ayanami.terminal",
        "org.ayanami.monitor",
        "org.ayanami.settings",
        "org.ayanami.store",
    ]);
    let notifications = NotificationCenter::new(20);

    let dark = theme_name.contains("dark");
    let paint = |window: &rustnt_wm::Window,
                 canvas: &mut Canvas,
                 area: &Rect,
                 theme: &rustnt_theme::Theme| {
        if window.app_id == "org.ayanami.settings" {
            paint_macos_settings(dark, canvas, area, theme);
        }
    };
    let canvas = render_desktop(&DesktopView {
        theme,
        settings: &settings,
        wm: &wm,
        pinned: &pinned,
        notifications: &notifications,
        screen,
        pointer_x: None,
        clock: "00:00 UTC",
        show_quick_settings: false,
        text_scale: 2,
        paint_content: Some(&paint),
    });
    match std::fs::write(&out, png::encode(&canvas)) {
        Ok(()) => {
            println!("wrote {} ({}x{})", out, canvas.width(), canvas.height());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: cannot write '{}': {error}", out);
            ExitCode::from(1)
        }
    }
}
