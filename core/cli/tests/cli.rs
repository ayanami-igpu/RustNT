//! Integration tests that run the real `rustnt` binary.

use std::process::Command;

fn rustnt(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rustnt"))
        .args(args)
        .output()
        .expect("the rustnt binary can be started")
}

#[test]
fn identity_exits_successfully() {
    let output = rustnt(&["identity"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Codename:   RustNT"),
        "stdout was: {stdout}"
    );
    assert!(stdout.contains("Version:    0.0"), "stdout was: {stdout}");
}

#[test]
fn unknown_command_exits_with_code_two_and_shows_usage() {
    let output = rustnt(&["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown or incomplete command 'frobnicate'"));
    assert!(stderr.contains("Usage: rustnt"));
}

#[test]
fn runtime_failures_exit_with_code_one() {
    let output = rustnt(&["pkg", "search", "/nonexistent/index.toml", "x"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot read"));
}
