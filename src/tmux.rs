//! All communication with the tmux server.
use crate::agent_links::Links;
use crate::config::Config;
use crate::scan::{scan, Hit, ESCAPES};
use crate::target::{FileTarget, TargetKind};
use crate::view::{Client, Grid, View, Viewport};
use crate::Result;
use std::env;
use std::process::Command;

fn run(args: &[&str]) -> Result<String> {
    let out = Command::new("tmux").args(args).output()?;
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

// Resolve the active pane from the calling client. Targeting the original
// pane with -t would still succeed after a window switch.
const CLIENT_FORMAT: &str = concat!(
    "#{client_tty}\t#{pane_id}\t#{client_pid}\t#{session_id}\t#{window_id}\t",
    "#{client_width}\t#{client_height}\t#{client_cell_width}\t#{client_cell_height}\t",
    "#{pane_width}\t#{pane_height}\t#{pane_left}\t#{pane_top}\t",
    "#{status-position}\t#{status}\t#{scroll_position}\t#{window_offset_x}\t#{window_offset_y}\t",
    "#{pane_in_mode}\t#{alternate_on}\t#{@jump-theme}\t#{@jump-insets}\t#{@jump-renderer}\t",
    "#{pane_current_command}\t#{@jump-agent-links}\t#{pane_current_path}"
);

pub fn read(tty: &str, pane: &str) -> Result<(View, Config)> {
    let clients = run(&["list-clients", "-F", CLIENT_FORMAT])?;
    parse_client(&clients, tty, pane)
}

fn parse_client(clients: &str, tty: &str, pane: &str) -> Result<(View, Config)> {
    let row = clients
        .lines()
        .find(|row| row.split('\t').take(2).eq([tty, pane]))
        .ok_or("The active pane changed. Try again.")?;
    // Keep the working directory last so embedded tabs remain part of the path.
    let [tty, pane, pid, session, window, screen_cols, screen_rows, cell_width, cell_height,
        cols, rows, left, top, status_position, status, scroll, offset_x, offset_y, mode,
        alternate, theme, insets, renderer, command, options, cwd]: [&str; 26] =
        row.splitn(26, '\t').collect::<Vec<_>>().try_into()
        .map_err(|_| "tmux did not report the pane dimensions.")?;
    let status_rows = match (status_position, status) {
        ("top", "off" | "0") => 0,
        ("top", value) => value.parse().unwrap_or(1),
        _ => 0,
    };
    let client = Client {
        tty: tty.into(),
        pane: pane.into(),
        pid: pid.parse()?,
        session: session.into(),
        window: window.into(),
        cwd: cwd.into(),
    };
    let grid = Grid {
        cols: screen_cols.parse()?,
        rows: screen_rows.parse()?,
        cell_width: cell_width.parse().unwrap_or(0),
        cell_height: cell_height.parse().unwrap_or(0),
    };
    let pane = Viewport {
        cols: cols.parse()?,
        rows: rows.parse()?,
        left: left.parse()?,
        top: top.parse::<usize>()? + status_rows,
        scroll: scroll.parse().unwrap_or(0),
        offset_x: offset_x.parse().unwrap_or(0),
        offset_y: offset_y.parse().unwrap_or(0),
        in_mode: mode == "1",
        alternate: alternate == "1",
    };
    if pane.cols == 0 || pane.rows == 0 {
        return Err("The pane has no visible area.".into());
    }
    let links = if pane.in_mode || pane.scroll != 0 {
        Links::default()
    } else {
        Links::read(command, options)
    };
    Ok((
        View {
            client,
            grid,
            pane,
            links,
        },
        Config::new(theme, insets, renderer),
    ))
}

pub fn ensure_active(view: &View) -> Result<()> {
    let (current, _) = read(&view.client.tty, &view.client.pane)?;
    if current != *view {
        return Err("The active pane or layout changed. Try again.".into());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
/// Screen coordinates for hints over a live pane, or styled lines with
/// pane-relative coordinates for a snapshot.
pub enum CaptureMode {
    Screen,
    StyledPane,
}

pub struct Capture {
    pub hits: Vec<Hit>,
    pub text: String,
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
        if let Some((cut, _)) = output.match_indices('\n').nth(view.pane.rows - 1) {
            let (raw, joined) = output.split_at(cut + 1);
            let plain = ESCAPES.replace_all(raw, "");
            let annotated = view.links.annotate(joined);
            if let Some(mut hits) = scan(&annotated, &plain, view.pane.cols, view.pane.rows) {
                hits.retain_mut(|h| {
                    if h.kind == TargetKind::Path && !h.target.contains('/') {
                        let file = FileTarget::parse(&h.target, &view.client.cwd);
                        if file.location.is_none() && !file.path.exists() {
                            return false;
                        }
                    }
                    styled || view.position(h)
                });
                return Ok(Capture {
                    hits,
                    text: if styled { raw.into() } else { String::new() },
                });
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    const ROW: &str = "/dev/tty1\t%3\t7\t$2\t@5\t100\t50\t8\t16\t40\t30\t10\t2\ttop\t2\t0\t0\t0\t0\t0\tmint\t\tauto\tcodex\t\t/work\tspace";

    #[test]
    fn view_identity_excludes_options_but_tracks_focus_and_layout() {
        let read = |row: &str| parse_client(row, "/dev/tty1", "%3").unwrap();
        let (view, config) = read(ROW);
        assert_eq!(view.pane.top, 4);
        assert_eq!(view.client.cwd.to_str(), Some("/work\tspace"));
        let (other, changed) = read(&ROW.replace("mint\t", "yellow\t8 10 8 10"));
        assert_eq!(view, other);
        assert_ne!(config.theme, changed.theme);
        assert_ne!(config.insets, changed.insets);
        for (from, to) in [("@5", "@6"), ("$2", "$3"), ("work", "repo"), ("100", "99")] {
            assert_ne!(view, read(&ROW.replace(from, to)).0);
        }
        assert!(parse_client(ROW, "/dev/tty2", "%3").is_err());
        assert!(parse_client(ROW, "/dev/tty1", "%4").is_err());
    }
}
