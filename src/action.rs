//! Decide what the selection means before creating any child process.
use crate::platform::{launch, Desktop, OpenResult};
use crate::target::{FileTarget, Location, Target, TargetKind};
use crate::tmux;
use crate::view::Client;
use crate::Result;
use crate::{agent_links, editor};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Action {
    Copy(String),
    Open(String),
    Edit {
        path: PathBuf,
        location: Option<Location>,
    },
}

impl Action {
    pub fn resolve(target: &Target, cwd: &Path, copy: bool) -> Self {
        let value = &target.value;
        if copy {
            return Self::Copy(value.clone());
        }
        match target.kind {
            TargetKind::Url => {
                let lower = value.to_ascii_lowercase();
                if ["https://", "http://", "file:///"]
                    .iter()
                    .any(|scheme| lower.starts_with(scheme))
                {
                    return Self::Open(value.clone());
                }
            }
            TargetKind::EditorFile => {
                if let Some(path) = agent_links::checked_path(value) {
                    return Self::Edit {
                        path,
                        location: None,
                    };
                }
            }
            TargetKind::Path => {
                let FileTarget { path, location } = FileTarget::parse(value, cwd);
                // A file location explicitly requests an editor, even for a new buffer.
                if let Some(location) = location.filter(|_| path.is_file() || !path.exists()) {
                    return Self::Edit {
                        path,
                        location: Some(location),
                    };
                }
                if path.exists() {
                    return Self::Open(path.to_string_lossy().into_owned());
                }
            }
            TargetKind::Identifier => {}
        }
        Self::Copy(value.clone())
    }

    pub fn run(self, client: &Client, dry: bool) -> Result<()> {
        match self {
            Self::Copy(value) => {
                if dry {
                    println!("ACTION {:?}", ["copy", &value]);
                } else {
                    tmux::set_buffer(&value)?;
                    let copied = tmux::copy_command()
                        .is_ok_and(|command| Desktop::current().copy(&value, command.trim()));
                    let message = if copied {
                        "Copied"
                    } else {
                        "Copied to the tmux buffer only"
                    };
                    tmux::tell(&client.tty, message);
                }
                Ok(())
            }
            Self::Edit { path, location } => launch(
                editor::command(&client.window, &path, location.as_ref())?,
                dry,
            ),
            Self::Open(value) => open(&value, client, dry),
        }
    }
}

fn open(value: &str, client: &Client, dry: bool) -> Result<()> {
    if Desktop::current().open(value, dry)? == OpenResult::NoDesktop {
        tmux::set_buffer(value)?;
        tmux::tell(
            &client.tty,
            "No desktop opener available. Copied to the tmux buffer.",
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan;

    fn action(raw: &str, copy: bool) -> Action {
        let line = format!("{raw}\n");
        let hits = scan(&line, &line, 80, 1).unwrap();
        Action::resolve(&hits[0].target, Path::new(env!("CARGO_MANIFEST_DIR")), copy)
    }

    #[test]
    fn choose_action_before_building_a_command() {
        let raw = "src/main.rs:12:7";
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs");
        assert_eq!(
            action(raw, false),
            Action::Edit {
                path,
                location: Some(Location {
                    line: 12,
                    column: Some(7)
                })
            }
        );
        assert_eq!(action(raw, true), Action::Copy(raw.into()));
        assert_eq!(
            action("(https://example.org/p).", false),
            Action::Open("https://example.org/p".into())
        );
        for raw in ["ssh://example.org", "abc1234", "missing/file.rs"] {
            assert_eq!(action(raw, false), Action::Copy(raw.into()));
        }
    }

    #[test]
    fn explicit_locations_open_new_buffers_but_shift_copies_verbatim() {
        for raw in ["missing/file.rs:42:7", "missing.rs:42"] {
            assert!(matches!(action(raw, false), Action::Edit { .. }));
            assert_eq!(action(raw, true), Action::Copy(raw.into()));
        }
    }
}
