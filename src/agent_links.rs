//! Recover destinations that an agent renders as underlined text without OSC 8.
mod labels;

use crate::link_protocol::{self, Destination, Scope};
use std::borrow::Cow;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Default, PartialEq)]
pub struct Links {
    destinations: HashMap<String, Option<Destination>>,
}

/// Decode the local URI produced by Path.as_uri() for the filesystem check.
/// Keep the original, escaped URI for opening and copying.
fn document_path(uri: &str) -> Option<String> {
    let mut parts = uri.strip_prefix("file://")?.split('%');
    let mut path = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let byte = u8::from_str_radix(part.get(..2)?, 16).ok()?;
        if byte == b'/' {
            return None;
        }
        path.push(byte);
        path.extend_from_slice(&part.as_bytes()[2..]);
    }
    let path = String::from_utf8(path).ok()?;
    if !path.starts_with('/') || path.starts_with("//") || path.chars().any(char::is_control) {
        return None;
    }
    Some(path)
}

pub fn checked_path(uri: &str) -> Option<PathBuf> {
    let path = PathBuf::from(document_path(uri)?);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 == 0).then_some(path)
}

impl Links {
    pub fn uses_editor(&self, label: &str, uri: &str) -> bool {
        matches!(self.destinations.get(label), Some(Some(file)) if file.editor && file.uri == uri)
    }

    pub fn read(command: &str, option: &str, scope: Scope) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::read_at(command, option, scope, now)
    }

    fn read_at(command: &str, option: &str, scope: Scope, now: u64) -> Self {
        Self {
            destinations: link_protocol::decode(command, option, scope, now),
        }
    }

    /// Only annotate the private scan input. Neither renderer receives these escapes.
    /// Repeat the checks on every capture, including the one before dispatch.
    pub fn annotate<'a>(&self, raw: &'a str) -> Cow<'a, str> {
        if self.destinations.is_empty() {
            return Cow::Borrowed(raw);
        }
        let mut matches = Vec::new();
        let mut counts = HashMap::new();
        for (at, label) in labels::candidates(raw) {
            if let Some(Some(destination)) = self.destinations.get(label) {
                *counts.entry(label).or_insert(0) += 1;
                matches.push((at, label, destination));
            }
        }
        let mut output = String::new();
        let mut from = 0;
        for (at, label, destination) in matches {
            if counts[label] != 1
                || (destination.recheck && checked_path(&destination.uri).is_none())
            {
                continue;
            }
            output.push_str(&raw[from..at]);
            output.push_str("\x1b]8;;");
            output.push_str(&destination.uri);
            output.push_str("\x1b\\");
            output.push_str(label);
            output.push_str("\x1b]8;;\x1b\\");
            from = at + label.len();
        }
        if output.is_empty() {
            return Cow::Borrowed(raw);
        }
        output.push_str(&raw[from..]);
        Cow::Owned(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan;

    fn links(labels: &[&str]) -> Links {
        let end = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 600;
        let mut option = format!("codex {end} test");
        for (i, label) in labels.iter().enumerate() {
            let key = label
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            option.push_str(&format!(" {key}=file:///tmp/item%20{i}.html"));
        }
        assert_eq!(Links::read("agy", &option, Scope::Latest), Links::default());
        Links::read("codex", &option, Scope::Latest)
    }

    #[test]
    fn wire_format_matches_the_python_writer() {
        let mut options = include_str!("../tests/agent-links.txt").lines();
        let mut read =
            |scope| Links::read_at("codex", options.next().unwrap(), scope, 1_700_000_010);
        let first = read(Scope::Latest);
        let history = read(Scope::History);
        let empty = read(Scope::Latest);
        assert!(first
            .annotate("\x1b[4mPreview")
            .contains("file:///tmp/old.html"));
        assert_eq!(history.annotate("\x1b[4mPreview"), "\x1b[4mPreview");
        assert!(history
            .annotate("\x1b[4mChart \u{2605}")
            .contains("file:///tmp/a%20b.png"));
        assert!(history
            .annotate("\x1b[4mData")
            .contains("file:///tmp/report%7Cdata.csv"));
        assert_eq!(empty, Links::default());
    }

    #[test]
    fn history_is_scoped_to_one_command_and_session() {
        let option = concat!(
            "codex 1500 session 41=file:///new",
            "|codex 1400 session 42=file:///report",
            "|codex 1300 session 42=file:///report",
            "|codex 1200 session 41=file:///old",
            "|codex 1100 session 41=file:///new",
            "|other 1300 session 43=file:///other",
            "|codex 1300 different 44=file:///different",
            "|codex 1 session 45=file:///expired",
            "|codex 1901 session 46=file:///future"
        );
        let latest = Links::read_at("codex", option, Scope::Latest, 1000);
        let history = Links::read_at("codex", option, Scope::History, 1000);
        let a = "\x1b[4mA\x1b[0m";
        let b = "\x1b[4mB\x1b[0m";
        assert!(latest.annotate(a).contains("file:///new"));
        assert_eq!(latest.annotate(b), b);
        assert_eq!(history.annotate(a), a);
        assert!(history.annotate(b).contains("file:///report"));
        assert_eq!(history.destinations.len(), 2);
        let expired = Links::read_at("codex", option, Scope::History, 600 + 24 * 3600);
        assert_eq!(expired, Links::default());
    }

    #[test]
    fn empty_latest_reply_keeps_history_but_invalid_headers_do_not() {
        let read = |header: &str, scope| {
            let option = format!("{header}|codex 1300 session 41=file:///report");
            Links::read_at("codex", &option, scope, 1000)
        };
        let header = "codex 1400 session";
        assert_eq!(read(header, Scope::Latest), Links::default());
        assert_ne!(read(header, Scope::History), Links::default());
        for bad in [
            "",
            "codex 1400",
            "other 1400 session",
            "codex 1 session",
            "codex x session",
        ] {
            assert_eq!(read(bad, Scope::History), Links::default());
        }
    }

    #[test]
    fn document_paths_keep_escaped_spaces_and_unicode() {
        assert_eq!(
            document_path("file:///tmp/report%20%E2%98%85%25.txt").as_deref(),
            Some("/tmp/report \u{2605}%.txt")
        );
        for uri in [
            "file://remote/a.txt",
            "file:////host/a.txt",
            "file:///x%0A",
            "file:///x%2F",
            "file:///x%ff",
            "file:///x%2",
            "file:///x%xx",
        ] {
            assert!(document_path(uri).is_none());
        }
    }

    #[test]
    fn wide_labels_keep_their_visible_coordinates() {
        let names = [
            "HTML \u{30c7}\u{30e2}",
            "PNG \u{753b}\u{50cf}",
            "\u{5b9f}\u{6e2c}\u{30c7}\u{30fc}\u{30bf}",
        ];
        let separator = " \u{ff5c} ";
        let plain = format!("  {}\n", names.join(separator));
        let marked = names.map(|label| format!("\x1b[4m\x1b[38;2;99;168;248m{label}\x1b[0m"));
        let raw = format!("  {}\n", marked.join(separator));
        let annotated = links(&names).annotate(&raw);
        let hits = scan(&annotated, &plain, 80, 1).unwrap();
        assert_eq!(
            hits.iter()
                .map(|h| (h.layout.position.col, h.layout.badge_width))
                .collect::<Vec<_>>(),
            [(2, 9), (15, 8), (27, 10)]
        );
        for (i, hit) in hits.iter().enumerate() {
            assert_eq!(hit.target.value, format!("file:///tmp/item%20{i}.html"));
        }
    }

    #[test]
    fn italic_heading_requires_a_separate_link_underline() {
        let label = "\u{1f4ca} API dashboard";
        let labels = links(&[label]);
        let prefix = "\x1b[1;3m\x1b[38;2;194;134;63m### ";
        let link = format!("\x1b[4m\x1b[38;2;99;168;248m{label}\x1b[0m");
        let raw = format!("  {prefix}{link}\n");
        let hits = scan(&labels.annotate(&raw), &format!("  ### {label}\n"), 80, 1).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].target.value, "file:///tmp/item%200.html");
        assert_eq!(hits[0].layout.position.col, 6);
        assert_eq!(hits[0].layout.badge_width, 16);
        let repeated = raw.repeat(2);
        assert_eq!(labels.annotate(&repeated), repeated);
    }

    #[test]
    fn skip_ambiguous_labels_and_keep_real_links() {
        let labels = links(&["Report"]);
        let single = "\x1b[0;4m\x1b[34mReport\x1b[0m";
        assert!(labels.annotate(single).contains("file:///"));
        for raw in [
            "Report",
            "\x1b[4m\x1b[24mReport\x1b[0m",
            "\x1b[4mLonger Report\x1b[0m",
            "\x1b]8;;https://example.org\x1b\\\x1b[4mReport\x1b[0m\x1b]8;;\x1b\\",
            &format!("{single} {single}"),
        ] {
            assert_eq!(labels.annotate(raw), raw);
        }
        assert_eq!(
            Links::read("codex", "codex 1 old 41=file:///a", Scope::Latest),
            Links::default()
        );
    }
}
