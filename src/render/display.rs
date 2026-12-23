//! Pick a renderer for this invocation, without assuming a terminal brand.
use super::native;
use crate::platform::Desktop;
use crate::tmux;
use crate::view::View;
use crate::Result;
use std::fs::File;
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Auto,
    Terminal,
    Native,
    Test,
}

impl Mode {
    fn configured(value: &str) -> Self {
        match value {
            "terminal" => Self::Terminal,
            "native" => Self::Native,
            _ => Self::Auto,
        }
    }
}

pub(super) enum Output {
    Panel {
        helper: PathBuf,
        geometry: Vec<String>,
    },
    Test,
}

pub(super) enum Attempt {
    Finished,
    Unavailable(Box<dyn std::error::Error>),
}

pub fn start(pid: &str, tty: &str, pane: &str, requested: Option<Mode>) -> Result<()> {
    let (view, config) = tmux::read(tty, pane)?;
    if view.client.pid != pid.parse::<u32>()? {
        return Err("The active tmux client changed. Try again.".into());
    }
    let mode = requested.unwrap_or_else(|| Mode::configured(&config.renderer));
    let (cols, rows) = (view.pane.cols, view.pane.rows);
    route(
        mode,
        || {
            let output = if mode == Mode::Test {
                Output::Test
            } else {
                let Some(helper) = Desktop::current().overlay() else {
                    return Ok(Attempt::Unavailable(
                        "The macOS overlay is unavailable. Use the tmux popup.".into(),
                    ));
                };
                match geometry(&view) {
                    Ok(geometry) => Output::Panel { helper, geometry },
                    Err(reason) => return Ok(Attempt::Unavailable(reason)),
                }
            };
            native::run(view, config, output)
        },
        || {
            tmux::reset(tty);
            tmux::open_popup(tty, pane, &cols.to_string(), &rows.to_string())
        },
    )
}

// Only an unavailable display can fall back. Never replay a key or action.
fn route(
    mode: Mode,
    overlay: impl FnOnce() -> Result<Attempt>,
    popup: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if mode == Mode::Terminal {
        return popup();
    }
    match overlay()? {
        Attempt::Finished => Ok(()),
        Attempt::Unavailable(_) if mode == Mode::Auto => popup(),
        Attempt::Unavailable(reason) => Err(reason),
    }
}

pub fn check(tty: &str, pane: &str) -> Result<()> {
    let (view, _) = tmux::read(tty, pane)?;
    let capture = tmux::capture(&view, tmux::CaptureMode::Screen)?;
    println!(
        "{}x{}: {} targets, pixels {:?}",
        view.pane.cols,
        view.pane.rows,
        capture.hits.len(),
        geometry(&view).ok()
    );
    Ok(())
}

fn geometry(view: &View) -> Result<Vec<String>> {
    let g = &view.grid;
    let fd = File::open(&view.client.tty).map_err(|_| "Could not access the terminal.")?;
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: fd is open and ws is writable for the full ioctl call.
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::TIOCGWINSZ, &mut ws) } != 0 {
        return Err("Could not read the terminal size.".into());
    }
    let (pw, ph) = (ws.ws_xpixel as usize, ws.ws_ypixel as usize);
    if g.cols != ws.ws_col as usize || g.rows != ws.ws_row as usize {
        return Err("The terminal was resized. Try again.".into());
    }
    if g.cell_width < 4 || g.cell_height < 7 || pw == 0 || ph == 0 {
        return Err("The terminal did not report its size in pixels.".into());
    }
    Ok([pw, ph, g.cell_width, g.cell_height, g.cols, g.rows]
        .iter()
        .map(|v| v.to_string())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_depends_on_each_client_and_its_capabilities() {
        let unavailable = || Ok(Attempt::Unavailable("no grid".into()));
        assert!(route(
            Mode::configured("terminal"),
            || panic!("probed overlay"),
            || Ok(())
        )
        .is_ok());
        assert!(route(Mode::Auto, unavailable, || Ok(())).is_ok());
        assert!(route(
            Mode::Auto,
            || Ok(Attempt::Finished),
            || panic!("second display")
        )
        .is_ok());
        assert!(route(Mode::configured("native"), unavailable, || panic!(
            "forced native"
        ))
        .is_err());
        assert_eq!(Mode::configured("test-ui"), Mode::Auto);
    }

    #[test]
    fn failed_actions_are_never_replayed_in_a_popup() {
        let failure = || Err("open failed".into());
        let err = route(Mode::Auto, failure, || panic!("retried action")).unwrap_err();
        assert_eq!(err.to_string(), "open failed");
    }
}
