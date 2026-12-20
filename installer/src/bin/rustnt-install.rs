//! Terminal setup wizard. Press Enter on every question to accept the default.
//!
//! This only *plans*: it writes a reviewable shell script and never partitions
//! or installs anything. Usage: `rustnt-install [--out FILE] [--mirror URL]`.

use std::io::{self, BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use rustnt_installer::hardware::{detect_firmware, list_disks, parse_gpus};
use rustnt_installer::plan::render_script;
use rustnt_installer::software::Kernel;
use rustnt_installer::wizard::{Page, Wizard, DEFAULT_MIRROR};

fn ask(prompt: &str, default: &str) -> String {
    print!("{prompt} [{default}]: ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    // End of input counts as "accept the default".
    match io::stdin().lock().read_line(&mut line) {
        Ok(n) if n > 0 && !line.trim().is_empty() => line.trim().to_string(),
        _ => default.to_string(),
    }
}

fn ask_yes(prompt: &str, default: bool) -> bool {
    let answer = ask(prompt, if default { "Y/n" } else { "y/N" });
    match answer.to_ascii_lowercase().as_str() {
        "y" | "yes" => true,
        "n" | "no" => false,
        _ => default,
    }
}

fn ask_secret(prompt: &str) -> String {
    let hide = Command::new("stty")
        .arg("-echo")
        .stdin(Stdio::inherit())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    print!("{prompt}: ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line).unwrap_or(0);
    if hide {
        let _ = Command::new("stty")
            .arg("echo")
            .stdin(Stdio::inherit())
            .status();
        println!();
    }
    if read == 0 {
        eprintln!("\nInput ended before a password was entered.");
        std::process::exit(1);
    }
    line.trim_end_matches(['\r', '\n']).to_string()
}

fn show_error(e: impl std::fmt::Display) {
    println!("  ! {e}\n");
}

fn main() {
    let mut out = "rustnt-install-plan.sh".to_string();
    let mut mirror = DEFAULT_MIRROR.to_string();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match (a.as_str(), args.next()) {
            ("--out", Some(v)) => out = v,
            ("--mirror", Some(v)) => mirror = v,
            _ => {
                eprintln!("usage: rustnt-install [--out FILE] [--mirror URL]");
                std::process::exit(2);
            }
        }
    }

    let lspci = Command::new("lspci")
        .arg("-nn")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut w = Wizard::new(
        list_disks(Path::new("/sys/block")),
        &parse_gpus(&lspci),
        detect_firmware(),
    );

    println!("AyanamiOS (RustNT) setup. Press Enter to accept the value in [brackets].");
    println!("This wizard only writes a plan script; it does not touch your disk.\n");
    loop {
        let (n, total) = w.progress();
        let page = w.page();
        println!("== Step {n}/{total}: {} ==", page.title());
        match page {
            Page::Welcome => {
                println!("Debian-based, Rust-first. Next is all you need.");
            }
            Page::Region => {
                w.config.locale = ask("Language (locale)", &w.config.locale.clone());
                w.config.timezone = ask("Time zone", &w.config.timezone.clone());
                w.config.keyboard = ask("Keyboard layout", &w.config.keyboard.clone());
            }
            Page::Disk => {
                for (i, d) in w.disks.iter().enumerate() {
                    println!("  {}) {}{}", i + 1, d.describe(), if d.usable() { "" } else { "  (too small)" });
                }
                if w.disks.is_empty() {
                    println!("  no disks found");
                } else {
                    let pick = ask("Install on disk number", &(w.disk_index + 1).to_string());
                    if let Ok(i) = pick.parse::<usize>() {
                        if (1..=w.disks.len()).contains(&i) {
                            w.disk_index = i - 1;
                        }
                    }
                }
            }
            Page::Software => {
                for (i, k) in Kernel::ALL.iter().enumerate() {
                    println!("  kernel {}) {}", i + 1, k.label());
                }
                let k = ask("Kernel number", "1");
                if let Ok(i) = k.parse::<usize>() {
                    if (1..=Kernel::ALL.len()).contains(&i) {
                        w.software.kernel = Kernel::ALL[i - 1];
                    }
                }
                let s = &mut w.software;
                s.firefox = ask_yes("Install Firefox", s.firefox);
                s.chrome = ask_yes("Install Google Chrome (proprietary)", s.chrome);
                s.wine = ask_yes("Install Wine for Windows apps", s.wine);
                s.nvidia = ask_yes("Install NVIDIA driver (proprietary)", s.nvidia);
                s.firmware = ask_yes("Install Wi-Fi and hardware firmware", s.firmware);
                s.bluetooth = ask_yes("Install Bluetooth", s.bluetooth);
                s.printing = ask_yes("Install printing", s.printing);
            }
            Page::Account => {
                w.config.hostname = ask("Computer name", &w.config.hostname.clone());
                w.config.username = ask("Your user name", &w.config.username.clone());
                let p = ask_secret("Password (min 8 characters)");
                let c = ask_secret("Repeat password");
                w.set_password(&p, &c);
            }
            Page::Review => {
                for line in w.summary() {
                    println!("  {line}");
                }
                let yes = ask_yes("Erase the disk above and plan the installation", false);
                w.confirm_erase(yes);
            }
            Page::Installing => {
                match w.build_plan(&mirror) {
                    Ok(steps) => match std::fs::write(&out, render_script(&steps)) {
                        Ok(()) => println!(
                            "Wrote {} steps to {out}. Read it, then run it as root from a live system:\n  sudo sh {out}\nThe password is not in the script; set it afterwards with `chroot /mnt/rustnt-target passwd {}`.",
                            steps.len(),
                            w.config.username
                        ),
                        Err(e) => {
                            show_error(format!("cannot write {out}: {e}"));
                            std::process::exit(1);
                        }
                    },
                    Err(e) => {
                        show_error(e);
                        std::process::exit(1);
                    }
                }
            }
            Page::Done => {
                println!("Nothing was installed by this wizard.");
                return;
            }
        }
        if let Err(e) = w.next() {
            show_error(e);
        }
        println!();
    }
}
