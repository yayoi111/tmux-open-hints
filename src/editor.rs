//! EDITOR names a single trusted executable. This module builds its arguments.
use crate::target::Location;
use crate::tmux;
use crate::Result;
use std::env;
use std::path::Path;
use std::process::Command;

pub fn command(window: &str, path: &Path, location: Option<&Location>) -> Result<Command> {
    let editor = env::var("EDITOR").unwrap_or_default();
    build(&editor, window, path, location)
}

fn executable_name(editor: &str) -> Result<&str> {
    if editor.trim().is_empty() {
        return Err("Set EDITOR to open file locations.".into());
    }
    let path = Path::new(editor);
    let bare_name = !editor.starts_with('-')
        && editor
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_+.".contains(&c));
    if !(bare_name || (path.is_absolute() && path.is_file())) {
        return Err("Use one executable name or absolute path in EDITOR, without flags.".into());
    }
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Invalid EDITOR executable.".into())
}

fn build(editor: &str, window: &str, path: &Path, location: Option<&Location>) -> Result<Command> {
    let name = executable_name(editor)?;
    let mut cmd = match name {
        "code" | "code-insiders" | "codium" | "cursor" | "zed" => Command::new(editor),
        _ => tmux::editor_window(window, name, editor),
    };
    let Some(Location { line, column }) = location else {
        if matches!(name, "nvim" | "vim") {
            cmd.arg("--");
        }
        cmd.arg(path);
        return Ok(cmd);
    };
    match name {
        "nvim" | "vim" => {
            let position = match column {
                Some(col) => format!("+call cursor({line},{col})"),
                None => format!("+{line}"),
            };
            cmd.arg(position).arg("--").arg(path);
        }
        "vi" | "nano" | "emacs" | "emacsclient" => {
            let position = match (name, column) {
                ("nano", Some(col)) => format!("+{line},{col}"),
                _ => format!("+{line}"),
            };
            cmd.arg(position).arg(path);
        }
        "code" | "code-insiders" | "codium" | "cursor" | "hx" | "zed" => {
            if !matches!(name, "hx" | "zed") {
                cmd.arg("--goto");
            }
            let address = match column {
                Some(col) => format!("{}:{line}:{col}", path.display()),
                None => format!("{}:{line}", path.display()),
            };
            cmd.arg(address);
        }
        _ => {
            // Editors without a known location syntax still receive the file.
            cmd.arg(path);
        }
    }
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(editor: &str) -> Vec<String> {
        let cmd = build(
            editor,
            "@5",
            Path::new("/tmp/a file"),
            Some(&Location {
                line: 12,
                column: Some(7),
            }),
        )
        .unwrap();
        std::iter::once(cmd.get_program())
            .chain(cmd.get_args())
            .map(|s| s.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn editor_arguments_preserve_spaces_and_location() {
        assert_eq!(
            args("nvim"),
            [
                "tmux",
                "new-window",
                "-a",
                "-t",
                "@5",
                "-n",
                "nvim",
                "nvim",
                "+call cursor(12,7)",
                "--",
                "/tmp/a file"
            ]
        );
        for editor in ["code", "cursor", "codium"] {
            assert_eq!(args(editor), [editor, "--goto", "/tmp/a file:12:7"]);
        }
        assert_eq!(args("hx").last().unwrap(), "/tmp/a file:12:7");
        assert_eq!(args("zed"), ["zed", "/tmp/a file:12:7"]);
        assert!(args("nano").ends_with(&["+12,7".into(), "/tmp/a file".into()]));
        let cmd = build(
            "vim",
            "@5",
            Path::new("/tmp/a file"),
            Some(&Location {
                line: 12,
                column: None,
            }),
        )
        .unwrap();
        assert!(cmd.get_args().any(|s| s == "+12"));
    }

    #[test]
    fn editor_is_one_program_and_the_file_is_a_separate_argument() {
        assert_eq!(
            args("my-editor"),
            [
                "tmux",
                "new-window",
                "-a",
                "-t",
                "@5",
                "-n",
                "my-editor",
                "my-editor",
                "/tmp/a file"
            ]
        );
        for invalid in [
            "",
            "  ",
            "code --wait",
            "nvim -u NONE",
            "./editor",
            "../editor",
            "-foo",
            ".",
            "..",
            "/",
        ] {
            assert!(executable_name(invalid).is_err(), "{invalid}");
        }
    }
}
