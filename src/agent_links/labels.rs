//! Find possible agent labels without consulting the session or filesystem.
use crate::scan::ESCAPES;

/// An italic heading may contain a link with its own underline.
/// The heading marker itself must be outside the underlined span.
fn heading_prefix(text: &str) -> bool {
    text.trim_start()
        .split_once(' ')
        .is_some_and(|(marker, _)| {
            (1..=6).contains(&marker.len()) && marker.bytes().all(|b| b == b'#')
        })
}

#[derive(Clone, Copy, Default)]
struct Style {
    underline: bool,
    italic: bool,
}

impl Style {
    fn after(mut self, escape: &str) -> Self {
        let Some(params) = escape
            .strip_prefix("\x1b[")
            .and_then(|s| s.strip_suffix('m'))
        else {
            return Self::default();
        };
        let mut fields = params.split(';');
        while let Some(field) = fields.next() {
            match field {
                "" | "0" => self = Self::default(),
                "3" | "23" => self.italic = field == "3",
                "24" | "4:0" => self.underline = false,
                "4" | "21" | "4:1" | "4:2" | "4:3" | "4:4" | "4:5" => self.underline = true,
                // Color components can have the same values as SGR attributes.
                "38" | "48" | "58" => {
                    let count = match fields.next() {
                        Some("2") => 3,
                        Some("5") => 1,
                        _ => return Self::default(),
                    };
                    if fields.nth(count - 1).is_none() {
                        return Self::default();
                    }
                }
                _ => {}
            }
        }
        self
    }
}

/// Text between terminal escapes. Offsets refer to the untouched capture.
struct Run<'a> {
    at: usize,
    text: &'a str,
    style: Style,
    linked: bool,
}

fn runs(raw: &str) -> impl Iterator<Item = Run<'_>> {
    let (mut at, mut style, mut linked) = (0, Style::default(), false);
    ESCAPES
        .captures_iter(raw)
        .map(Some)
        .chain([None])
        .filter_map(move |cap| {
            let escape = cap.as_ref().and_then(|c| c.get(0));
            let end = escape.map_or(raw.len(), |m| m.start());
            let text = &raw[at..end];
            let run = Run {
                at,
                text,
                style,
                linked,
            };
            if let Some(uri) = cap.as_ref().and_then(|c| c.get(1)) {
                linked = !uri.as_str().is_empty();
            }
            if let Some(m) = escape {
                style = style.after(m.as_str());
                at = m.end();
            }
            (!text.is_empty()).then_some(run)
        })
}

/// Native OSC 8 links already have destinations. For other underlines, keep
/// the heading context on the same logical line as its marker.
pub(super) fn candidates(raw: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut heading = false;
    runs(raw).filter_map(move |run| {
        let eligible = !run.linked && run.style.underline && (!run.style.italic || heading);
        let tail = if let Some((_, tail)) = run.text.rsplit_once('\n') {
            heading = false;
            tail
        } else {
            run.text
        };
        if !run.linked && run.style.italic && !run.style.underline && heading_prefix(tail) {
            heading = true;
        }
        let label = run.text.split('\n').next()?;
        (eligible && !label.is_empty()).then_some((run.at, label))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_hook_fixtures() {
        for case in include_str!("../../tests/label-styles.txt").lines() {
            let (expected, escaped) = case.split_once('|').unwrap();
            let raw = escaped.replace("\\e", "\x1b").replace("\\n", "\n");
            let found: Vec<_> = candidates(&raw).map(|(_, label)| label).collect();
            assert_eq!(
                found,
                expected.split_whitespace().collect::<Vec<_>>(),
                "{case}"
            );
        }
    }
}
