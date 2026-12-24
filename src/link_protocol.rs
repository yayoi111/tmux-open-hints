//! Decode the pane option written by LinkOption in scripts/agent-links.py.
//! Each group is "command fresh-until session [hex-label=file-URI ...]".
//! Groups are newest first, separated by '|'. A single group also covers
//! older helpers, which only stored the last answer.
//! An optional "edit:" before a file URI selects the editor. It never
//! becomes part of the URI shown to the scanner or copied by the user.
use std::collections::HashMap;
use std::str::SplitAsciiWhitespace;

const MAX_OPTION_BYTES: usize = 8192;
// The timestamp used to be the expiry. Keep it on the wire so links
// already in scrollback have the same age after an upgrade.
const FRESH_SECS: u64 = 15 * 60;
const MAX_AGE_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, PartialEq)]
pub struct Destination {
    pub uri: String,
    pub editor: bool,
    pub recheck: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Latest,
    History,
}

fn parse_record(field: &str) -> Option<(String, String, bool)> {
    let (key, uri) = field.split_once('=')?;
    let (uri, editor) = match uri.strip_prefix("edit:") {
        Some(file) => (file, true),
        None => (uri, false),
    };
    if !key.is_ascii()
        || key.is_empty()
        || key.len() % 2 != 0
        || !uri.starts_with("file:///")
        || uri.starts_with("file:////")
        || !uri
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":/_.~-%".contains(&b))
    {
        return None;
    }
    let bytes = (0..key.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&key[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Some((String::from_utf8(bytes).ok()?, uri.to_owned(), editor))
}

struct Group<'a> {
    session: &'a str,
    recheck: bool,
    records: SplitAsciiWhitespace<'a>,
}

impl<'a> Group<'a> {
    fn parse(raw: &'a str, command: &str, now: u64) -> Option<Self> {
        let mut fields = raw.split_ascii_whitespace();
        if fields.next()? != command {
            return None;
        }
        let timestamp = fields.next()?;
        if timestamp.len() > 12 || !timestamp.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let created = timestamp.parse::<u64>().ok()?.checked_sub(FRESH_SECS)?;
        let age = now.checked_sub(created)?;
        if age >= MAX_AGE_SECS {
            return None;
        }
        Some(Self {
            session: fields.next()?,
            recheck: age >= FRESH_SECS,
            records: fields,
        })
    }
}

pub fn decode(
    command: &str,
    option: &str,
    scope: Scope,
    now: u64,
) -> HashMap<String, Option<Destination>> {
    let mut links = HashMap::new();
    if option.len() > MAX_OPTION_BYTES || !option.is_ascii() {
        return links;
    }
    let mut groups = option.split('|');
    // Never promote an old reply when the latest header is absent or invalid.
    let Some(first) = groups
        .next()
        .and_then(|raw| Group::parse(raw, command, now))
    else {
        return links;
    };
    let session = first.session;
    let history = groups
        .filter_map(|raw| Group::parse(raw, command, now))
        .filter(|group| group.session == session);
    for group in std::iter::once(first).chain(history) {
        for (label, uri, editor) in group.records.filter_map(parse_record) {
            // Once ambiguous, the label stays blocked even if it appears again.
            links
                .entry(label)
                .and_modify(|old: &mut Option<Destination>| {
                    if old.as_ref().map(|d| (&d.uri, d.editor)) != Some((&uri, editor)) {
                        *old = None;
                    }
                })
                .or_insert(Some(Destination {
                    uri,
                    editor,
                    recheck: editor || group.recheck,
                }));
        }
        if scope == Scope::Latest {
            break;
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overnight_documents_require_revalidation_and_expire_after_one_day() {
        let created = 1_700_000_000_u64;
        let saved = "codex 1700000900 session 41=file:///tmp/refactor.diff.txt";
        let at = |age: u64| decode("codex", saved, Scope::History, created + age);
        assert!(!at(899)["A"].as_ref().unwrap().recheck);
        assert!(at(900)["A"].as_ref().unwrap().recheck);
        assert!(at(86_399)["A"].as_ref().unwrap().recheck);
        assert!(at(86_400).is_empty());
    }

    #[test]
    fn editor_route_is_local_only_and_keeps_the_original_uri() {
        let uri = "file:///tmp/Makefile";
        let option = format!("codex 1500 session 41=edit:{uri}");
        let links = decode("codex", &option, Scope::Latest, 1000);
        let destination = links["A"].as_ref().unwrap();
        assert!(destination.editor && destination.recheck);
        assert_eq!(destination.uri, uri);
        assert!(parse_record("41=edit:https://example.org").is_none());
        assert!(parse_record("41=edit:file://host/path").is_none());
        let mixed = format!("{option}|codex 1400 session 41={uri}");
        assert!(decode("codex", &mixed, Scope::History, 1000)["A"].is_none());
    }

    #[test]
    fn malformed_records_are_not_destinations() {
        for record in [
            "=file:///path",
            "4g=file:///path",
            "41=file:////host",
            "41=javascript:run",
            "41=file:///bad\x1b",
        ] {
            assert!(parse_record(record).is_none());
        }
    }
}
