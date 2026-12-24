//! All communication with the tmux server.
mod capture;
mod client;

pub use capture::{Capture, CaptureMode};

use crate::config::Config;
use crate::view::View;
use crate::Result;
use std::env;
use std::process::Command;

fn run(args: &[&str]) -> Result<String> {
    // Hooks and key bindings can run with a non-UTF-8 locale.
    let out = Command::new("tmux").arg("-u").args(args).output()?;
    if !out.status.success() {
        return Err(match args[0] {
            "capture-pane" => "Could not read the pane contents.",
            "display-message" => "Could not get the tmux pane details.",
            "set-buffer" => "Could not save the selection to the tmux buffer.",
            _ => "The tmux command failed.",
        }
        .into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

pub fn tell(tty: &str, msg: &str) {
    let _ = run(&["display-message", "-c", tty, &format!("Jump · {msg}")]);
}

pub fn read(tty: &str, pane: &str) -> Result<(View, Config)> {
    let clients = run(&["list-clients", "-F", client::FORMAT])?;
    client::parse(&clients, tty, pane)
}

pub fn ensure_active(view: &View) -> Result<()> {
    let (current, _) = read(&view.client.tty, &view.client.pane)?;
    if current != *view {
        return Err("The active pane or layout changed. Try again.".into());
    }
    Ok(())
}

pub fn capture(view: &View, capture_mode: CaptureMode) -> Result<Capture> {
    let styled = capture_mode == CaptureMode::StyledPane;
    let start = (-view.pane.scroll).to_string();
    let end = (view.pane.rows as i64 - view.pane.scroll - 1).to_string();
    // Issue both reads to tmux in one command queue. The first output
    // contains exactly 'rows' physical lines, the second joins soft wraps.
    for _ in 0..2 {
        let output = run(&[
            "capture-pane",
            if styled { "-ep" } else { "-p" },
            "-t",
            &view.client.pane,
            "-S",
            &start,
            "-E",
            &end,
            ";",
            "capture-pane",
            "-epJ",
            "-t",
            &view.client.pane,
            "-S",
            &start,
            "-E",
            &end,
        ])?;
        if let Some(frame) = capture::parse(view, capture_mode, &output) {
            return Ok(frame);
        }
    }
    Err("The pane changed during the scan. Try again.".into())
}

pub fn set_buffer(value: &str) -> Result<()> {
    run(&["set-buffer", "--", value])?;
    Ok(())
}

pub fn copy_command() -> Result<String> {
    run(&["show-options", "-sv", "copy-command"])
}

pub fn editor_window(window: &str, name: &str, editor: &str) -> Command {
    let mut cmd = Command::new("tmux");
    cmd.args(["new-window", "-a", "-t", window, "-n", name, editor]);
    cmd
}

pub fn reset(tty: &str) {
    if run(&["display-message", "-p", "-c", tty, "#{client_key_table}"])
        .is_ok_and(|s| s.trim() == "jump-hint")
    {
        let _ = run(&["switch-client", "-c", tty, "-T", "root"]);
    }
}

pub fn open_popup(tty: &str, pane: &str, width: &str, height: &str) -> Result<()> {
    // tmux 3.3 takes one shell command and literal dimensions. Pass the
    // installation path and client details separately from the command.
    let status = Command::new("tmux")
        .args([
            "display-popup",
            "-BE",
            "-c",
            tty,
            "-t",
            pane,
            "-x",
            "P",
            "-y",
            "P",
        ])
        .args(["-w", width, "-h", height])
        .arg("-e")
        .arg(format!("JUMP_BIN={}", env::current_exe()?.display()))
        .arg("-e")
        .arg(format!("JUMP_TTY={tty}"))
        .arg("-e")
        .arg(format!("JUMP_PANE={pane}"))
        .arg(r#"exec "$JUMP_BIN" popup "$JUMP_TTY" "$JUMP_PANE""#)
        .status()?;
    if !status.success() {
        return Err("Could not open the tmux popup.".into());
    }
    Ok(())
}
