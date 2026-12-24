//! Decode a list-clients row, including the caller's focus and pane geometry.
use crate::agent_links::Links;
use crate::config::Config;
use crate::link_protocol::Scope;
use crate::view::{Client, Grid, View, Viewport};
use crate::Result;

// Resolve the active pane from the calling client. Targeting the original
// pane with -t would still succeed after a window switch.
pub(super) const FORMAT: &str = concat!(
    "#{client_tty}\t#{pane_id}\t#{client_pid}\t#{session_id}\t#{window_id}\t",
    "#{client_width}\t#{client_height}\t#{client_cell_width}\t#{client_cell_height}\t",
    "#{pane_width}\t#{pane_height}\t#{pane_left}\t#{pane_top}\t",
    "#{status-position}\t#{status}\t#{scroll_position}\t#{window_offset_x}\t#{window_offset_y}\t",
    "#{?pane_in_mode,#{pane_mode},0}\t#{alternate_on}\t#{@jump-theme}\t#{@jump-insets}\t#{@jump-renderer}\t",
    "#{pane_current_command}\t#{@jump-agent-links}\t#{pane_current_path}"
);

pub(super) fn parse(clients: &str, tty: &str, pane: &str) -> Result<(View, Config)> {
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
        in_mode: mode != "0",
        alternate: alternate == "1",
    };
    if pane.cols == 0 || pane.rows == 0 {
        return Err("The pane has no visible area.".into());
    }
    // Full-screen CLIs scroll their own transcript on the alternate screen.
    // tmux's scroll_position stays at zero while they do so.
    let links = match mode {
        "0" if !pane.alternate && pane.scroll == 0 => Links::read(command, options, Scope::Latest),
        "0" | "copy-mode" => Links::read(command, options, Scope::History),
        _ => Links::default(),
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

#[cfg(test)]
mod tests {
    use super::*;
    const ROW: &str = "/dev/tty1\t%3\t7\t$2\t@5\t100\t50\t8\t16\t40\t30\t10\t2\ttop\t2\t0\t0\t0\t0\t0\tmint\t\tauto\tcodex\t\t/work\tspace";

    #[test]
    fn view_identity_excludes_options_but_tracks_focus_and_layout() {
        let read = |row: &str| parse(row, "/dev/tty1", "%3").unwrap();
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
        assert!(parse(ROW, "/dev/tty2", "%3").is_err());
        assert!(parse(ROW, "/dev/tty1", "%4").is_err());
    }
}
