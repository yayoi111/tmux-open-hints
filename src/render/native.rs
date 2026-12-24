//! Live overlay protocol and client-specific key socket.
use super::display::{Attempt, Output};
use super::{Key, Renderer, Session};
use crate::config::Config;
use crate::scan::Layout;
use crate::tmux::{self, CaptureMode};
use crate::view::View;
use crate::Result;
use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::{fs::DirBuilderExt, net::UnixDatagram};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn dir() -> Result<PathBuf> {
    Ok(env::current_exe()?.parent().unwrap().to_path_buf())
}

fn socket(client: u32) -> Result<PathBuf> {
    let path = dir()?.join(".run");
    if !path.exists() {
        fs::DirBuilder::new().mode(0o700).create(&path)?;
    }
    Ok(path.join(format!("{client}.sock")))
}

struct Guard {
    tty: String,
    path: PathBuf,
    overlay: Option<Child>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(mut child) = self.overlay.take() {
            drop(child.stdin.take());
            let _ = child.wait();
        }
        let _ = fs::remove_file(&self.path);
        tmux::reset(&self.tty);
    }
}

pub fn key(pid: &str, tty: &str, key: &str) -> Result<()> {
    let path = socket(pid.parse()?)?;
    let sock = UnixDatagram::unbound()?;
    for _ in 0..20 {
        if sock.send_to(key.as_bytes(), &path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    tmux::reset(tty);
    Ok(())
}

// The renderer sees only letter codes and cell positions, never pane contents.
fn frame<'a>(visible: impl Iterator<Item = (&'a Layout, &'a str)>) -> String {
    let mut s = String::new();
    for (layout, rest) in visible {
        s.push_str(&format!(
            "{} {} {} {} {} {}",
            layout.position.col,
            layout.position.row,
            layout.badge_width,
            layout.before,
            layout.after,
            rest
        ));
        for span in &layout.spans {
            s.push_str(&format!(" {} {} {}", span.col, span.row, span.width));
        }
        s.push(';');
    }
    s.push('\n');
    s
}

fn start_overlay(
    guard: &mut Guard,
    client_pid: u32,
    config: &Config,
    initial: &str,
    helper: PathBuf,
    geometry: Vec<String>,
) -> Result<()> {
    let child = Command::new(helper)
        .args(geometry)
        .env("TMUX_JUMP_CLIENT_PID", client_pid.to_string())
        .env("TMUX_JUMP_THEME", &config.theme)
        .env("TMUX_JUMP_INSETS", &config.insets)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "Could not start JumpOverlay.")?;
    let child = guard.overlay.insert(child);
    let write_result = child.stdin.as_mut().unwrap().write_all(initial.as_bytes());
    let mut result = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut result)?;
    if let Some(reason) = result.trim().strip_prefix("error: ") {
        return Err(reason.to_owned().into());
    }
    write_result?;
    if result.trim() != "ready" {
        return Err("JumpOverlay stopped early.".into());
    }
    Ok(())
}

pub(super) fn run(view: View, config: Config, output: Output) -> Result<Attempt> {
    let path = socket(view.client.pid)?;
    if let Ok(s) = UnixDatagram::unbound() {
        if s.send_to(b"cancel", &path).is_ok() {
            return Ok(Attempt::Finished);
        }
    }
    let _ = fs::remove_file(&path);
    let rx = UnixDatagram::bind(&path)?;
    let mut guard = Guard {
        path,
        tty: view.client.tty.clone(),
        overlay: None,
    };
    rx.set_read_timeout(Some(Duration::from_millis(95)))?;

    let (session, _) = Session::start(view, CaptureMode::Screen)?;
    let initial = frame(session.visible());
    let dry = matches!(output, Output::Test);
    match output {
        Output::Test => println!("FRAME {}", initial.trim()),
        Output::Panel { helper, geometry } => {
            if let Err(problem) = start_overlay(
                &mut guard,
                session.view.client.pid,
                &config,
                &initial,
                helper,
                geometry,
            ) {
                // Escape can arrive while the helper checks the foreground window.
                drop(guard);
                rx.set_nonblocking(true)?;
                let mut pending = [0; 32];
                while let Ok(n) = rx.recv(&mut pending) {
                    if &pending[..n] == b"cancel" {
                        return Ok(Attempt::Finished);
                    }
                }
                return Ok(Attempt::Unavailable(problem));
            }
        }
    }
    session.run(Native { guard, rx }, dry)?;
    Ok(Attempt::Finished)
}

struct Native {
    guard: Guard,
    rx: UnixDatagram,
}

impl Renderer for Native {
    fn read_key(&mut self) -> Result<Option<Key>> {
        if let Some(child) = self.guard.overlay.as_mut() {
            if child.try_wait()?.is_some() {
                return Ok(Some(Key::Cancel));
            }
        }
        let mut buf = [0u8; 32];
        match self.rx.recv(&mut buf) {
            Ok(n) => Ok(Some(Key::decode(&buf[..n]))),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(e.into()),
        }
    }

    fn redraw<'a>(&mut self, visible: impl Iterator<Item = (&'a Layout, &'a str)>) -> Result<()> {
        let msg = frame(visible);
        if let Some(child) = self.guard.overlay.as_mut() {
            child.stdin.as_mut().unwrap().write_all(msg.as_bytes())?;
        } else {
            println!("FRAME {}", msg.trim());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::frame;
    use crate::scan::scan;
    use crate::view::View;

    #[test]
    fn opaque_jump_target_is_not_given_to_panel() {
        let input = "(https://example.org/p).\n";
        let hits = scan(input, input, 45, 1).unwrap();
        assert!(hits[0].layout.after >= 3);
        assert_eq!(
            hits[0].layout.badge_width,
            hits[0].layout.spans[0].width + 2
        );
        assert!(!frame(hits.iter().map(|h| &h.layout).zip(["a"])).contains("example"));
    }

    #[test]
    fn wrapped_ranges_follow_pane_offsets_and_key_filter() {
        let mut hits = scan(
            "  https://abcde/xyz\nsrc/a.rs\n",
            "  https://a\nbcde/xyz\nsrc/a.rs\n",
            11,
            3,
        )
        .unwrap();

        let mut view = View::fixture();
        let mut clipped = hits.clone();
        hits.retain_mut(|h| view.project(&mut h.layout));
        assert_eq!(
            frame(hits.iter().take(1).map(|h| &h.layout).zip(["a"])),
            "15 3 9 2 0 a 15 3 9 13 4 8;\n"
        );
        assert_eq!(
            frame(hits.iter().skip(1).map(|h| &h.layout).zip(["d"])),
            "13 5 8 0 3 d 13 5 8;\n"
        );
        view.pane.offset_x = 15;
        view.grid.cols = 7;
        clipped.retain_mut(|h| view.project(&mut h.layout));
        assert_eq!(
            frame(clipped.iter().take(1).map(|h| &h.layout).zip(["a"])),
            "0 3 9 2 0 a 0 3 7 0 4 6;\n"
        );
    }
}
