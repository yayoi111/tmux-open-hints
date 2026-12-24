//! Turn the physical rows and joined lines of a single capture into hints.
use crate::scan::{scan_with_links, Hit, ESCAPES};
use crate::view::View;

#[derive(Clone, Copy, PartialEq)]
/// Screen coordinates for hints over a live pane, or styled lines with
/// pane-relative coordinates for a snapshot.
pub enum CaptureMode {
    Screen,
    StyledPane,
}

pub struct Capture {
    pub hits: Vec<Hit>,
    pub text: String,
}

pub(super) fn parse(view: &View, mode: CaptureMode, output: &str) -> Option<Capture> {
    let styled = mode == CaptureMode::StyledPane;
    let (cut, _) = output.match_indices('\n').nth(view.pane.rows - 1)?;
    let (raw, joined) = output.split_at(cut + 1);
    let plain = ESCAPES.replace_all(raw, "");
    let annotated = view.links.annotate(joined);
    let mut hits = scan_with_links(
        &annotated,
        &plain,
        view.pane.cols,
        view.pane.rows,
        |label, uri| view.links.uses_editor(label, uri),
    )?;
    hits.retain_mut(|hit| {
        hit.target.is_candidate(&view.client.cwd) && (styled || view.project(&mut hit.layout))
    });
    Some(Capture {
        hits,
        text: if styled { raw.into() } else { String::new() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::Position;

    #[test]
    fn both_modes_resolve_the_same_target_in_different_coordinate_spaces() {
        let view = View::fixture();
        let rows = "  \x1b[34mhttps://a\x1b[0m\nbcde/xyz\n\n";
        let output = format!("{rows}  https://abcde/xyz\n\n");
        let popup = parse(&view, CaptureMode::StyledPane, &output).unwrap();
        let native = parse(&view, CaptureMode::Screen, &output).unwrap();
        assert_eq!(popup.text, rows);
        assert!(native.text.is_empty());
        assert_eq!(popup.hits[0].target, native.hits[0].target);
        assert_eq!(popup.hits[0].layout.position, Position { col: 2, row: 0 });
        assert_eq!(native.hits[0].layout.position, Position { col: 15, row: 3 });
        assert_eq!(native.hits[0].layout.spans.len(), 2);
    }

    #[test]
    fn incomplete_or_mismatched_capture_requests_a_retry() {
        let view = View::fixture();
        for output in ["", "a\nb\n", "a\nb\nc\na\nb\nd\n"] {
            assert!(parse(&view, CaptureMode::Screen, output).is_none());
        }
    }
}
