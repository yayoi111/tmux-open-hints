//! Recover destinations that an agent renders as underlined text without OSC 8.
use crate::scan::ESCAPES;
use std::borrow::Cow;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Default, PartialEq)]
pub struct Links(HashMap<String, String>);

impl Links {
    pub fn read(command: &str, option: &str) -> Self {
        if option.is_empty() || option.len() > 8192 {
            return Self::default();
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut fields = option.split_ascii_whitespace();
        if fields.next() != Some(command) {
            return Self::default();
        }
        let expires = fields
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if expires <= now || expires - now > 900 {
            return Self::default();
        }
        // The hook uses this opaque session tag to retire its own records.
        fields.next();
        let mut links = HashMap::new();
        for field in fields {
            let Some((key, uri)) = field.split_once('=') else {
                continue;
            };
            if !key.is_ascii()
                || key.len() % 2 != 0
                || key.is_empty()
                || !uri.starts_with("file:///")
                || uri.starts_with("file:////")
                || !uri
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b":/_.~-%".contains(&b))
            {
                continue;
            }
            let Ok(bytes) = (0..key.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&key[i..i + 2], 16))
                .collect::<Result<Vec<_>, _>>()
            else {
                continue;
            };
            if let Ok(label) = String::from_utf8(bytes) {
                links.insert(label, uri.to_owned());
            }
        }
        Self(links)
    }

    /// Only annotate the private scan input. Neither renderer receives these escapes.
    /// Repeat the checks on every capture, including the one before dispatch.
    pub fn annotate<'a>(&self, raw: &'a str) -> Cow<'a, str> {
        if self.0.is_empty() {
            return Cow::Borrowed(raw);
        }
        let mut matches = Vec::new();
        let mut counts = HashMap::new();
        let (mut last, mut underline, mut linked) = (0, false, false);
        for cap in ESCAPES.captures_iter(raw).map(Some).chain([None]) {
            let end = cap
                .as_ref()
                .map_or(raw.len(), |c| c.get(0).unwrap().start());
            if underline && !linked && end > last {
                let label = raw[last..end].split('\n').next().unwrap();
                if let Some(uri) = self.0.get(label) {
                    *counts.entry(label).or_insert(0) += 1;
                    matches.push((last, label, uri));
                }
            }
            let Some(cap) = cap else { break };
            let m = cap.get(0).unwrap();
            if let Some(uri) = cap.get(1) {
                linked = !uri.as_str().is_empty();
            }
            // A color change can follow the underline before any text is drawn.
            underline = match m.as_str() {
                "\x1b[4m" | "\x1b[0;4m" => true,
                style if style.starts_with("\x1b[38;") => underline,
                style
                    if matches!(
                        style.as_bytes(),
                        [27, b'[', b'3' | b'9', b'0'..=b'7', b'm'] | [27, b'[', b'3', b'9', b'm']
                    ) =>
                {
                    underline
                }
                _ => false,
            };
            last = m.end();
        }
        let mut output = String::new();
        let mut from = 0;
        for (at, label, uri) in matches {
            if counts[label] != 1 {
                continue;
            }
            output.push_str(&raw[from..at]);
            output.push_str("\x1b]8;;");
            output.push_str(uri);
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
        assert_eq!(Links::read("agy", &option), Links::default());
        Links::read("codex", &option)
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
                .map(|h| (h.col, h.badge_width))
                .collect::<Vec<_>>(),
            [(2, 9), (15, 8), (27, 10)]
        );
        for (i, hit) in hits.iter().enumerate() {
            assert_eq!(hit.target, format!("file:///tmp/item%20{i}.html"));
        }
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
            Links::read("codex", "codex 1 old 41=file:///a"),
            Links::default()
        );
    }
}
