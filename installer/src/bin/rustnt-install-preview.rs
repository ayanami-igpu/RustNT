//! Renders every page of the setup wizard to a PNG with the software renderer.
//!
//! ```text
//! rustnt-install-preview [--out-dir DIR]
//! ```
//!
//! The pictures come from the same [`Wizard`] state the terminal wizard uses,
//! with default choices. This is a preview of the graphical wizard, not an
//! interactive one.

use std::path::PathBuf;
use std::process::ExitCode;

use rustnt_installer::disk::Firmware;
use rustnt_installer::hardware::{DiskInfo, GpuVendor};
use rustnt_installer::wizard::{Page, Wizard};
use rustnt_render::canvas::Canvas;
use rustnt_render::png;
use rustnt_theme::Color;

const W: u32 = 960;
const H: u32 = 600;

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

const BG_TOP: Color = rgb(24, 26, 38);
const BG_BOTTOM: Color = rgb(12, 13, 20);
const CARD: Color = rgb(34, 37, 52);
const BORDER: Color = rgb(62, 67, 92);
const TEXT: Color = rgb(232, 234, 244);
const MUTED: Color = rgb(150, 156, 182);
const ACCENT: Color = rgb(122, 162, 247);
const ACCENT_TEXT: Color = rgb(12, 14, 24);

fn button(c: &mut Canvas, x: i32, y: i32, label: &str, primary: bool) {
    let w = 120;
    if primary {
        c.fill_rounded_rect(x, y, w, 36, 8, ACCENT);
        c.draw_text_centered(x + 60, y + 18, label, 2, ACCENT_TEXT);
    } else {
        c.bordered_rounded_rect(x, y, w, 36, 8, CARD, BORDER);
        c.draw_text_centered(x + 60, y + 18, label, 2, TEXT);
    }
}

fn lines_for(w: &Wizard, page: Page) -> Vec<String> {
    match page {
        Page::Welcome => vec![
            "Debian-based, Rust-first.".into(),
            "Every choice already has a working default.".into(),
            "Just press Next.".into(),
        ],
        Page::Region => vec![
            format!("Language:  {}", w.config.locale),
            format!("Time zone: {}", w.config.timezone),
            format!("Keyboard:  {}", w.config.keyboard),
        ],
        Page::Disk => w
            .disks
            .iter()
            .enumerate()
            .map(|(i, d)| {
                format!(
                    "{} {}",
                    if i == w.disk_index { "(x)" } else { "( )" },
                    d.describe()
                )
            })
            .collect(),
        Page::Software => {
            let s = &w.software;
            let mark = |on: bool| if on { "[x]" } else { "[ ]" };
            vec![
                format!("Kernel: {}", s.kernel.label()),
                format!("{} Firefox", mark(s.firefox)),
                format!("{} Google Chrome (proprietary)", mark(s.chrome)),
                format!("{} Wine for Windows apps", mark(s.wine)),
                format!("{} NVIDIA driver (proprietary)", mark(s.nvidia)),
                format!("{} Wi-Fi and hardware firmware", mark(s.firmware)),
                format!("{} Bluetooth", mark(s.bluetooth)),
                format!("{} Printing", mark(s.printing)),
            ]
        }
        Page::Account => vec![
            format!("Computer name: {}", w.config.hostname),
            format!("User name:     {}", w.config.username),
            "Password:      ********".into(),
            "Repeat:        ********".into(),
        ],
        Page::Review => {
            let mut v = w.summary();
            v.push("[x] I understand the disk will be erased".into());
            v
        }
        Page::Installing => vec![
            "Installing the base system...".into(),
            "This can take a while. Do not turn off the computer.".into(),
        ],
        Page::Done => vec![
            "AyanamiOS is installed.".into(),
            "Remove the install media and restart.".into(),
        ],
    }
}

fn render_page(w: &Wizard) -> Canvas {
    let mut c = Canvas::new(W, H, BG_BOTTOM);
    c.vertical_gradient(0, 0, W, H, BG_TOP, BG_BOTTOM);
    c.shadow(60, 40, W - 120, H - 80, 16, 18, 120);
    c.bordered_rounded_rect(60, 40, W - 120, H - 80, 16, CARD, BORDER);
    let (n, total) = w.progress();
    for i in 0..total {
        let x = 100 + i as i32 * 22;
        let color = if i < n { ACCENT } else { BORDER };
        c.fill_circle(x, 82, if i + 1 == n { 7 } else { 5 }, color);
    }
    c.draw_text(100, 112, w.page().title(), 4, TEXT);
    let lines = lines_for(w, w.page());
    let step = (290 / lines.len().max(1) as i32).clamp(18, 30);
    let mut y = 170;
    for line in lines {
        c.draw_text(100, y, &line, 2, TEXT);
        y += step;
    }
    c.draw_text(
        100,
        H as i32 - 118,
        &format!("Step {n} of {total}"),
        2,
        MUTED,
    );
    if w.page() > Page::Welcome && w.page() <= Page::Review {
        button(&mut c, W as i32 - 420, H as i32 - 112, "Back", false);
    }
    let label = match w.page() {
        Page::Review => "Install",
        Page::Installing => "Please wait",
        Page::Done => "Restart",
        _ => "Next",
    };
    button(
        &mut c,
        W as i32 - 280,
        H as i32 - 112,
        label,
        w.page() != Page::Installing,
    );
    c
}

fn main() -> ExitCode {
    let mut dir = PathBuf::from("docs/screenshots");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match (a.as_str(), args.next()) {
            ("--out-dir", Some(v)) => dir = PathBuf::from(v),
            _ => {
                eprintln!("usage: rustnt-install-preview [--out-dir DIR]");
                return ExitCode::from(2);
            }
        }
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("cannot create {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let disks = vec![DiskInfo {
        device: "/dev/nvme0n1".into(),
        size_bytes: 512 * 1024 * 1024 * 1024,
        model: "Example NVMe".into(),
        removable: false,
    }];
    let mut w = Wizard::new(disks, &[GpuVendor::Intel], Firmware::Uefi);
    w.set_password("example-pass", "example-pass");
    w.confirm_erase(true);
    loop {
        let file = dir.join(format!("installer-{}.png", w.progress().0));
        if let Err(e) = std::fs::write(&file, png::encode(&render_page(&w))) {
            eprintln!("cannot write {}: {e}", file.display());
            return ExitCode::FAILURE;
        }
        println!("wrote {}", file.display());
        if w.page() == Page::Done || w.next().is_err() {
            return ExitCode::SUCCESS;
        }
    }
}
