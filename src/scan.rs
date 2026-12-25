use crate::target::{Target, TargetKind};
use regex::Regex;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub row: usize,
    pub col: usize,
    pub width: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub row: usize,
    pub col: usize,
}

/// Geometry shared by both renderers. No destination data belongs here.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub position: Position,
    pub badge_width: usize,
    pub spans: Vec<Span>,
    pub before: usize,
    pub after: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub target: Target,
    pub layout: Layout,
}

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    // Exclude corner brackets, lenticular brackets and fullwidth punctuation.
    r#"(?i)(?P<url>(?:https?://|file:///|ssh://|git://|ftp://|git@)[^\s<>"\x60\u300C-\u3011\u3001\u3002\uFF0C\uFF01\uFF1F]+)"#,
    r#"|(?P<id>\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b"#,
    r#"|\b(?:[0-9]{1,3}\.){3}[0-9]{1,3}(?::[0-9]+)?\b|\b[0-9a-f]{7,64}\b"#,
    r#"|#[0-9a-f]{6}\b|\b0x[0-9a-f]+\b|\b[0-9]{4,}\b)"#,
    r#"|(?P<path>(?:(?:[\w@.+~-]+)?/[\w@.+~/-]+|[\w-]+(?:\.[\w+-]+)*\.[a-z][\w+-]{0,9})(?::[0-9]+(?::[0-9]+)?)?)"#
)).unwrap()
});
pub(crate) static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\]8;[^;\x07\x1b]*;([^\x07\x1b]*)(?:\x07|\x1b\\))")
        .unwrap()
});

// Japanese prose can start immediately after a URL. A browser may already
// have escaped the opening parenthesis when the URL is pasted back.
fn before_url_note(raw: &str) -> &str {
    static OPEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(https?://[^?#]+?)(?:（|%ef%bc%88)").unwrap());
    let Some(captures) = OPEN.captures(raw) else {
        return raw;
    };
    let base = captures.get(1).unwrap().as_str();
    let suffix = &raw[base.len()..];
    // Keep balanced parentheses in names like "資料（案）.pdf". A numbered
    // pull request ends at its number even for a short note like "（BE）".
    let pull = base
        .trim_end_matches('/')
        .rsplit_once("/pull/")
        .is_some_and(|(_, id)| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()));
    if !pull && (suffix.contains('）') || suffix.to_ascii_lowercase().contains("%ef%bc%89")) {
        return raw;
    }
    base
}

fn clean_url<'a>(prefix: &str, raw: &'a str) -> &'a str {
    let mut s =
        before_url_note(raw).trim_end_matches(['.', ',', '!', ';', ':', '\u{201d}', '\u{2019}']);
    if prefix.ends_with('\'') {
        s = s.strip_suffix('\'').unwrap_or(s);
    }
    for (left, right) in [('(', ')'), ('[', ']'), ('{', '}'), ('\u{ff08}', '\u{ff09}')] {
        let extra = s
            .matches(right)
            .count()
            .saturating_sub(s.matches(left).count());
        // An unwrapped URL may legitimately use ')' as its query value.
        let mut trim = if prefix.ends_with(left) {
            extra.min(1)
        } else {
            extra
        };
        while trim > 0 && s.ends_with(right) {
            let inner = s.strip_suffix(right).unwrap();
            if right == ')' && inner.ends_with('=') && !prefix.ends_with(left) {
                break;
            }
            s = inner;
            trim -= 1;
        }
    }
    s
}

fn decode(raw: &str) -> (String, Vec<(usize, usize, String)>) {
    let mut text = String::with_capacity(raw.len());
    let mut spans = Vec::new();
    let mut link: Option<(usize, &str)> = None;
    let mut last = 0;
    for cap in ESCAPES.captures_iter(raw) {
        let m = cap.get(0).unwrap();
        text.push_str(&raw[last..m.start()]);
        if let Some(uri) = cap.get(1) {
            if let Some((start, url)) = link.take() {
                if start < text.len() {
                    spans.push((start, text.len(), url.to_owned()));
                }
            }
            let url = uri.as_str();
            if url.starts_with("https://")
                || url.starts_with("http://")
                || url.starts_with("file:///")
            {
                link = Some((text.len(), url));
            }
        }
        last = m.end();
    }
    text.push_str(&raw[last..]);
    if let Some((start, url)) = link {
        if start < text.len() {
            spans.push((start, text.len(), url.into()));
        }
    }
    (text, spans)
}

// Map each physical row back to its byte offset in the joined line. A wide
// glyph at the right edge may leave an unused cell before a soft wrap.
fn row_offsets(
    text: &str,
    rows: &[&str],
    row: &mut usize,
    cols: usize,
) -> Option<Vec<(usize, usize)>> {
    let mut starts = Vec::new();
    let mut pos = 0;
    loop {
        let part = *rows.get(*row)?;
        starts.push((pos, *row));
        *row += 1;
        let tail = &text[pos..];
        if tail.trim_end_matches(' ') == part.trim_end_matches(' ') {
            break;
        }
        if !tail.starts_with(part) || part.is_empty() {
            return None;
        }
        pos += part.len();
        let pad = cols.saturating_sub(part.width());
        let spaces = text[pos..].bytes().take_while(|&b| b == b' ').count();
        pos += pad.min(spaces);
    }

    Some(starts)
}

// A joined line can span multiple screen rows. Only the visible label is
// measured, even when the embedded URI has a different length.
struct Line<'a> {
    text: &'a str,
    rows: &'a [&'a str],
    starts: Vec<(usize, usize)>,
    cols: usize,
}

impl Line<'_> {
    fn hit(&self, start: usize, end: usize, target: &str, kind: TargetKind) -> Option<Hit> {
        if target.is_empty() || target.len() > 8192 || target.chars().any(char::is_control) {
            return None;
        }
        let first = self.starts.partition_point(|&(at, _)| at <= start) - 1;
        let (begin, y) = self.starts[first];
        let line = self.rows[y];
        let prefix = &self.text[begin..start];
        let col = prefix.width();
        if col >= self.cols {
            return None;
        }
        // Build one underline per physical row from the visible label.
        // Its bytes need not match the URI of an embedded OSC 8 link.
        let mut spans = Vec::new();
        for &(at, row) in &self.starts[first..] {
            if at >= end {
                break;
            }
            let left = if row == y { col } else { 0 };
            let lo = start.max(at);
            let hi = end.min(at + self.rows[row].len());
            if lo < hi {
                let width = self.text[lo..hi].width().min(self.cols - left);
                if width > 0 {
                    spans.push(Span {
                        row,
                        col: left,
                        width,
                    });
                }
            }
        }
        let head = spans.first().filter(|s| s.row == y)?;

        let mut width = head.width;
        let before = prefix.bytes().rev().take_while(|&b| b == b' ').count();
        let after = if spans.len() > 1 {
            0
        } else if end >= begin + line.len() {
            self.cols.saturating_sub(col + width)
        } else {
            let suffix = &self.text[end..(begin + line.len()).min(self.text.len())];
            let (skip, space) = trailing_space(suffix, self.cols.saturating_sub(col + width));
            width += skip;
            space
        };
        Some(Hit {
            target: Target {
                kind,
                value: target.into(),
            },
            layout: Layout {
                position: Position { row: y, col },
                badge_width: width,
                spans,
                before,
                after,
            },
        })
    }
}

// A badge may occupy the gap following punctuation. The underline ends
// at the actual match, so punctuation is never highlighted or copied.
fn trailing_space(suffix: &str, remaining: usize) -> (usize, usize) {
    let rest = suffix.trim_start_matches([
        ')', ']', '}', ',', '.', '!', ';', ':', '"', '\'', '\u{3002}', '\u{ff09}', '\u{300d}',
        '\u{3001}', '\u{201d}', '\u{2019}',
    ]);
    let skip = suffix[..suffix.len() - rest.len()].width();
    let gap = if rest.trim_matches(' ').is_empty() {
        remaining.saturating_sub(skip)
    } else {
        rest.bytes().take_while(|&b| b == b' ').count()
    };
    if skip <= 5 && gap >= 2 {
        (skip, gap)
    } else {
        (0, suffix.bytes().take_while(|&b| b == b' ').count())
    }
}

#[cfg(test)]
pub fn scan(joined: &str, physical: &str, cols: usize, height: usize) -> Option<Vec<Hit>> {
    scan_with_links(joined, physical, cols, height, |_, _| false)
}

// The second, unjoined capture supplies exact row boundaries even when a wide
// glyph was wrapped one cell early. Prefer losing a frame to guessing its row.
pub fn scan_with_links(
    joined: &str,
    physical: &str,
    cols: usize,
    height: usize,
    uses_editor: impl Fn(&str, &str) -> bool,
) -> Option<Vec<Hit>> {
    let rows: Vec<&str> = physical.split_terminator('\n').collect();
    if rows.len() != height || cols == 0 {
        return None;
    }
    let mut hits = Vec::new();
    let mut row = 0;
    for raw in joined.split_terminator('\n') {
        let (text, links) = decode(raw);

        let line = Line {
            text: &text,
            starts: row_offsets(&text, &rows, &mut row, cols)?,
            rows: &rows,
            cols,
        };
        let mut add = |start, end, target: &str, kind| {
            if let Some(hit) = line.hit(start, end, target, kind) {
                hits.push(hit);
            }
        };
        for (s, e, url) in &links {
            if uses_editor(&text[*s..*e], url) {
                add(*s, *e, url, TargetKind::EditorFile);
                continue;
            }
            // An auto-linker may escape the note in its OSC 8 URI but show
            // literal text. Never trim the destination behind a named link.
            let label = &text[*s..*e];
            if label == url || before_url_note(label) == before_url_note(url) {
                let raw = TOKENS
                    .find(url)
                    .filter(|m| m.start() == 0)
                    .map_or(url.as_str(), |m| m.as_str());
                let target = clean_url(&text[..*s], raw);
                add(*s, *s + target.len(), target, TargetKind::Url);
            } else {
                add(*s, *e, url, TargetKind::Url);
            }
        }
        for m in TOKENS.captures_iter(&text) {
            let whole = m.get(0).unwrap();
            let start = whole.start();
            if links.iter().any(|(s, e, _)| start < *e && whole.end() > *s) {
                continue;
            }
            let raw = whole.as_str();
            let (target, kind) = if m.name("url").is_some() {
                (clean_url(&text[..start], raw), TargetKind::Url)
            } else if m.name("id").is_some() {
                (raw, TargetKind::Identifier)
            } else {
                let path = raw.trim_end_matches('.');
                if path == "/" || path == "//" || !path.chars().any(char::is_alphanumeric) {
                    continue;
                }
                (path, TargetKind::Path)
            };
            add(start, start + target.len(), target, kind);
        }
    }
    if row != height {
        return None;
    }
    hits.sort_by_key(|h| (h.target.kind, h.layout.position));
    Some(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(line: &str) -> Vec<Hit> {
        scan(&format!("{line}\n"), &format!("{line}\n"), 180, 1).unwrap()
    }
    fn spans(hit: &Hit) -> Vec<(usize, usize, usize)> {
        hit.layout
            .spans
            .iter()
            .map(|s| (s.col, s.row, s.width))
            .collect()
    }

    #[test]
    fn prose_and_markdown() {
        for (line, want) in [
            ("(https://e.org/Foo_(Bar)).", "https://e.org/Foo_(Bar)"),
            ("[link](https://e.org/Foo_(Bar))", "https://e.org/Foo_(Bar)"),
            (
                "See \u{ff08}https://e.org/guide\u{ff09}\u{3002}",
                "https://e.org/guide",
            ),
            ("'https://e.org/it's'", "https://e.org/it's"),
            ("https://e.org/?q=)", "https://e.org/?q=)"),
            ("(https://e.org/?q=))", "https://e.org/?q=)"),
            (
                "http://localhost:5173/x?a=b&c=1",
                "http://localhost:5173/x?a=b&c=1",
            ),
            ("src/test.rs:42:2", "src/test.rs:42:2"),
            ("README.md:12", "README.md:12"),
            ("See refactor.diff.txt.", "refactor.diff.txt"),
            ("(notes.v2.txt:8:5)", "notes.v2.txt:8:5"),
        ] {
            let hit = &sample(line)[0];
            assert_eq!(hit.target.value, want);
            let col = line[..line.find(want).unwrap()].width();
            assert_eq!(spans(hit), [(col, 0, want.width())]);
        }
    }

    #[test]
    fn fullwidth_notes_end_the_url_and_underline() {
        assert_eq!(
            sample("https://example.org/guide（see details）")[0]
                .target
                .value,
            "https://example.org/guide"
        );
        let url = "https://github.com/example/repo/pull/12345";
        for note in ["（BE changes）", "%EF%BC%88BE", "%ef%bc%88BE", "（BE）"] {
            let plain = format!("  {url}{note}\n");
            let styled = format!("  \x1b[4m{url}\x1b[0m{note}\n");
            let hits = scan(&styled, &plain, 100, 1).unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].target.value, url);
            assert_eq!(spans(&hits[0]), [(2, 0, url.len())]);
        }
        let uri = format!("{url}%EF%BC%88BE");
        for visible in [&uri, &format!("{url}（BE")] {
            let marked = format!("\x1b]8;;{uri}\x1b\\{visible}\x1b]8;;\x1b\\\n");
            let hits = scan(&marked, &format!("{visible}\n"), 100, 1).unwrap();
            assert_eq!(hits[0].target.value, url);
            assert_eq!(spans(&hits[0]), [(0, 0, url.len())]);
        }
        let named = format!("\x1b]8;;{uri}\x1b\\PR\x1b]8;;\x1b\\\n");
        let hits = scan(&named, "PR\n", 100, 1).unwrap();
        assert_eq!(hits[0].target.value, uri);
        assert_eq!(spans(&hits[0]), [(0, 0, 2)]);
    }

    #[test]
    fn fullwidth_characters_in_destinations_are_preserved() {
        for url in [
            "https://example.org/%EF%BC%A1",
            "https://example.org/資料（案）.pdf",
            "https://example.org/docs%EF%BC%88v2%EF%BC%89",
            "https://example.org/search?q=%EF%BC%88BE",
            "https://example.org/pull/42#note（BE",
            "file:///tmp/notes%EF%BC%88BE",
        ] {
            assert_eq!(sample(url)[0].target.value, url);
        }
    }

    #[test]
    fn ansi_osc_and_columns() {
        let x = scan(
            "\u{ff21}\u{ff22} \x1b[33m\x1b]8;;https://e.org/pr/1\x1b\\#176\x1b]8;;\x1b\\\x1b[0m\n",
            "\u{ff21}\u{ff22} #176\n",
            50,
            1,
        )
        .unwrap();
        assert_eq!(x.len(), 1);
        assert_eq!(
            (x[0].target.value.as_str(), x[0].layout.position.col),
            ("https://e.org/pr/1", 5)
        );
        assert_eq!(spans(&x[0]), [(5, 0, 4)]);
    }

    #[test]
    fn pi_reply_links_keep_their_labels_and_local_destinations() {
        let raw = concat!(
            "Here is your \x1b[4m\x1b[38;5;4m\x1b]8;;file:///tmp/weekly.html\x1b\\",
            "HTML preview\x1b[0m\x1b]8;;\x1b\\ and ",
            "\x1b[4m\x1b[38;5;4m\x1b]8;;file:///tmp/weekly.csv\x1b\\",
            "CSV data\x1b[0m\x1b]8;;\x1b\\.\n"
        );
        let hits = scan(raw, "Here is your HTML preview and CSV data.\n", 80, 1).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].target.value, "file:///tmp/weekly.html");
        assert_eq!(spans(&hits[0]), [(13, 0, 12)]);
        assert_eq!(hits[1].target.value, "file:///tmp/weekly.csv");
        assert_eq!(spans(&hits[1]), [(30, 0, 8)]);
    }

    #[test]
    fn cli_auto_links_match_plain_ranges_without_changing_named_links() {
        let url = "https://example.org/atlas/pull/128";
        let plain = format!("  Preview   ({url}).\n");
        let marked = format!("  Preview   (\x1b]8;id=link;{url}).\x1b\\{url}).\x1b]8;;\x1b\\\n");
        let hits = scan(&marked, &plain, 80, 1).unwrap();
        assert_eq!(hits, scan(&plain, &plain, 80, 1).unwrap());
        assert_eq!(hits[0].target.value, url);
        let named = format!("\x1b]8;;{url}.\x1b\\PR\x1b]8;;\x1b\\\n");
        let named = scan(&named, "PR\n", 80, 1).unwrap();
        assert_eq!(named[0].target.value, format!("{url}."));
        assert_eq!(spans(&named[0]), [(0, 0, 2)]);
    }

    #[test]
    fn wrapping() {
        let x = scan(
            "https://abcd/xyz\nsrc/f.rs\n",
            "https://ab\ncd/xyz\nsrc/f.rs\n",
            10,
            3,
        )
        .unwrap();
        assert_eq!(x[0].target.value, "https://abcd/xyz");
        assert_eq!(spans(&x[0]), [(0, 0, 10), (0, 1, 6)]);
        assert_eq!(x[1].layout.position.row, 2);
    }

    #[test]
    fn wide_glyph_wrap_does_not_underline_padding_or_punctuation() {
        let x = scan(
            " (https://a\u{ff21}\u{ff22}\u{ff23}/abcdefgh)\u{3002}\n",
            " (https://a\n\u{ff21}\u{ff22}\u{ff23}/abcde\nfgh)\u{3002}\n",
            12,
            3,
        )
        .unwrap();
        assert_eq!(
            x[0].target.value,
            "https://a\u{ff21}\u{ff22}\u{ff23}/abcdefgh"
        );
        assert_eq!(spans(&x[0]), [(2, 0, 9), (0, 1, 12), (0, 2, 3)]);
    }
}
