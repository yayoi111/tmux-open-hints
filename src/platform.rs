//! Run desktop commands on the tmux server, even for remote clients.
use crate::Result;
use std::env;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy)]
pub enum Desktop {
    MacOS,
    Freedesktop { wayland: bool, x11: bool },
}

#[derive(Debug, PartialEq)]
pub enum OpenResult {
    Opened,
    NoDesktop,
}

impl Desktop {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOS
        } else {
            Self::Freedesktop {
                wayland: env::var_os("WAYLAND_DISPLAY").is_some(),
                x11: env::var_os("DISPLAY").is_some(),
            }
        }
    }

    pub fn overlay(self) -> Option<PathBuf> {
        match self {
            Self::MacOS => {
                let helper = env::current_exe().ok()?.parent()?.join("JumpOverlay");
                helper.is_file().then_some(helper)
            }
            Self::Freedesktop { .. } => None,
        }
    }

    fn opener(self) -> &'static str {
        match self {
            Self::MacOS => "/usr/bin/open",
            Self::Freedesktop { .. } => "xdg-open",
        }
    }

    pub fn open(self, value: &str, dry: bool) -> Result<OpenResult> {
        let mut cmd = Command::new(self.opener());
        cmd.arg(value);
        if dry || matches!(self, Self::MacOS) {
            launch(cmd, dry)?;
            return Ok(OpenResult::Opened);
        }
        if matches!(
            self,
            Self::Freedesktop {
                wayland: false,
                x11: false
            }
        ) {
            return Ok(OpenResult::NoDesktop);
        }
        // Desktop viewers may outlive the popup.
        match cmd
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_) => Ok(OpenResult::Opened),
            Err(_) => Ok(OpenResult::NoDesktop),
        }
    }

    fn clipboards(self) -> Vec<&'static [&'static str]> {
        let mut programs: Vec<&[&str]> = Vec::new();
        match self {
            Self::MacOS => programs.push(&["/usr/bin/pbcopy"]),
            Self::Freedesktop { wayland, x11 } => {
                if wayland {
                    programs.push(&["wl-copy"]);
                }
                if x11 {
                    programs.push(&["xclip", "-selection", "clipboard"]);
                    programs.push(&["xsel", "--clipboard", "--input"]);
                }
            }
        }
        programs
    }

    pub fn copy(self, value: &str, command: &str) -> bool {
        if command.is_empty() {
            return self.clipboards().iter().any(|args| pipe_copy(args, value));
        }
        clipboard_args(command).is_some_and(|args| pipe_copy(&args, value))
    }
}

// tmux accepts shell code in copy-command. Only run known clipboard tools
// directly. An unsupported setting leaves the selection in the tmux buffer.
fn clipboard_args(command: &str) -> Option<Vec<&str>> {
    let args: Vec<_> = command.split_ascii_whitespace().collect();
    let (program, flags) = args.split_first()?;
    let path = Path::new(program);
    let name = path.file_name()?.to_str()?;
    if *program != name && !path.is_absolute() {
        return None;
    }
    match (name, flags) {
        ("pbcopy", [])
        | ("wl-copy", [] | ["-n" | "--trim-newline"])
        | ("xclip", [] | ["-selection", "clipboard"])
        | ("xsel", [] | ["--clipboard", "--input"] | ["-ib"]) => Some(args),
        _ => None,
    }
}

fn pipe_copy(args: &[&str], value: &str) -> bool {
    // Clipboard owners must outlive the popup's foreground process group.
    let Ok(mut child) = Command::new(args[0])
        .process_group(0)
        .args(&args[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .unwrap()
        .write_all(value.as_bytes())
        .is_ok();
    child.wait().is_ok_and(|s| s.success()) && wrote
}

pub fn launch(mut cmd: Command, dry: bool) -> Result<()> {
    if dry {
        let args: Vec<_> = std::iter::once(cmd.get_program())
            .chain(cmd.get_args())
            .collect();
        println!("ACTION {args:?}");
    } else if !cmd.output()?.status.success() {
        return Err("Could not open the selection.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_services_are_independent_of_the_terminal() {
        let programs = |desktop: Desktop| {
            desktop
                .clipboards()
                .into_iter()
                .map(|args| args[0])
                .collect::<Vec<_>>()
        };
        let unix = |wayland, x11| Desktop::Freedesktop { wayland, x11 };
        assert_eq!(Desktop::MacOS.opener(), "/usr/bin/open");
        assert_eq!(programs(Desktop::MacOS), ["/usr/bin/pbcopy"]);
        assert_eq!(unix(true, false).opener(), "xdg-open");
        assert_eq!(programs(unix(true, false)), ["wl-copy"]);
        assert_eq!(programs(unix(false, true)), ["xclip", "xsel"]);
        assert_eq!(programs(unix(true, true)), ["wl-copy", "xclip", "xsel"]);
        let headless = unix(false, false);
        assert!(headless.overlay().is_none());
        assert!(!headless.copy("sample", ""));
        assert_eq!(
            headless.open("https://example.org", false).unwrap(),
            OpenResult::NoDesktop
        );
    }

    #[test]
    fn copy_command_accepts_only_known_clipboard_invocations() {
        for command in [
            "pbcopy",
            "/usr/bin/pbcopy",
            "wl-copy -n",
            "xclip -selection clipboard",
            "xsel --clipboard --input",
        ] {
            assert_eq!(clipboard_args(command).unwrap().join(" "), command);
        }
        for command in [
            "",
            "./pbcopy",
            "sh",
            "pbcopy | cat",
            "pbcopy; echo hello",
            "wl-copy $(id)",
            "xclip -o",
            "pbcopy > /tmp/output",
        ] {
            assert!(clipboard_args(command).is_none(), "{command}");
        }
    }
}
