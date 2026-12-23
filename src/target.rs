//! Types shared by matching and execution. Variant order determines hint priority.
use std::env;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TargetKind {
    Url,
    Path,
    Identifier,
}

#[derive(Debug, PartialEq)]
pub struct Location {
    pub line: u32,
    pub column: Option<u32>,
}

pub struct FileTarget {
    pub path: PathBuf,
    pub location: Option<Location>,
}

fn split_number(value: &str) -> Option<(&str, u32)> {
    let (prefix, number) = value.rsplit_once(':')?;
    Some((prefix, number.parse::<u32>().ok()?.max(1)))
}

impl FileTarget {
    pub fn parse(value: &str, cwd: &Path) -> Self {
        let (name, location) = match split_number(value) {
            None => (value, None),
            Some((prefix, last)) => {
                let (path, line, column) = match split_number(prefix) {
                    Some((path, line)) => (path, line, Some(last)),
                    None => (prefix, last, None),
                };
                (path, Some(Location { line, column }))
            }
        };
        let path = match name.strip_prefix("~/") {
            Some(rest) => PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(rest),
            None => cwd.join(name),
        };
        Self { path, location }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numeric_suffixes_describe_a_location() {
        let cwd = Path::new("/work");
        for (raw, name, expected) in [
            ("a:0:0", "a", Some((1, Some(1)))),
            ("a:20", "a", Some((20, None))),
            ("a:b:42:7", "a:b", Some((42, Some(7)))),
            ("a:b", "a:b", None),
        ] {
            let file = FileTarget::parse(raw, cwd);
            assert_eq!(file.path, cwd.join(name));
            assert_eq!(file.location.map(|l| (l.line, l.column)), expected);
        }
    }
}
