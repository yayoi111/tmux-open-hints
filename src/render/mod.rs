//! Shared selection lifecycle. Each renderer owns its own input and drawing.
mod display;
mod native;
mod terminal;

pub use display::{check, start, Mode};
pub use native::key;
pub use terminal::popup;

use crate::action::Action;
use crate::scan::{Hit, Layout};
use crate::selection::{Key, Selection, Step};
use crate::tmux::{self, CaptureMode};
use crate::tracking::{self, Hint};
use crate::view::View;
use crate::Result;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(20);

/// The backend handles transport and drawing. Only the session chooses a target.
trait Renderer {
    /// Return None when the input poll times out.
    fn read_key(&mut self) -> Result<Option<Key>>;
    fn redraw<'a>(&mut self, visible: impl Iterator<Item = (&'a Layout, &'a str)>) -> Result<()>;
}

struct Session {
    view: View,
    capture_mode: CaptureMode,
    hints: Vec<Hint>,
    selection: Selection,
}

impl Session {
    fn start(view: View, capture_mode: CaptureMode) -> Result<(Self, String)> {
        let capture = tmux::capture(&view, capture_mode)?;
        if capture.hits.is_empty() {
            return Err("No targets found in this pane.".into());
        }
        let session = Self {
            view,
            capture_mode,
            hints: tracking::assign(capture.hits),
            selection: Selection::default(),
        };
        Ok((session, capture.text))
    }

    /// The initial frame is already on screen. Only the live overlay can
    /// move its hints independently of the text underneath them.
    fn choose(&mut self, renderer: &mut impl Renderer) -> Result<Option<usize>> {
        let started = Instant::now();
        let mut refreshed = started;
        while started.elapsed() < TIMEOUT {
            if let Some(key) = renderer.read_key()? {
                match self.selection.press(&self.hints, key) {
                    Step::Choose(index) => return Ok(Some(index)),
                    Step::Cancel => break,
                    Step::Redraw => {}
                }
            } else {
                if self.capture_mode != CaptureMode::Screen
                    || refreshed.elapsed() < Duration::from_millis(175)
                {
                    continue;
                }
                refreshed = Instant::now();
                if !self.refresh()? {
                    continue;
                }
            }
            renderer.redraw(self.visible())?;
        }
        Ok(None)
    }

    fn run(mut self, mut renderer: impl Renderer, dry: bool) -> Result<()> {
        let chosen = self.choose(&mut renderer)?;
        // Release the native panel and key table before launching an action.
        drop(renderer);
        if let Some(index) = chosen {
            self.dispatch(index, dry)?;
        }
        Ok(())
    }

    fn visible(&self) -> impl Iterator<Item = (&Layout, &str)> {
        self.selection.visible(&self.hints)
    }

    fn live_hits(&self) -> Result<Vec<Hit>> {
        tmux::ensure_active(&self.view)?;
        Ok(tmux::capture(&self.view, self.capture_mode)?.hits)
    }

    fn refresh(&mut self) -> Result<bool> {
        let live = self.live_hits()?;
        let changed = tracking::refresh(&mut self.hints, &live);
        if self.visible().next().is_none() {
            return Err("The selection changed. Try again.".into());
        }
        Ok(changed)
    }

    fn dispatch(&self, index: usize, dry: bool) -> Result<()> {
        let live = self.live_hits()?;
        let chosen = tracking::match_targets(&self.hints, &live)[index]
            .ok_or("The selection changed. Try again.")?;
        let client = &self.view.client;
        let action = Action::resolve(&chosen.target, &client.cwd, self.selection.copy);
        tmux::ensure_active(&self.view)?;
        action.run(client, dry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan;

    struct Script {
        input: std::vec::IntoIter<Option<Key>>,
        frames: Vec<Vec<String>>,
    }

    impl Renderer for Script {
        fn read_key(&mut self) -> Result<Option<Key>> {
            Ok(self.input.next().expect("Unexpected input request"))
        }

        fn redraw<'a>(
            &mut self,
            visible: impl Iterator<Item = (&'a Layout, &'a str)>,
        ) -> Result<()> {
            self.frames
                .push(visible.map(|(_, code)| code.to_owned()).collect());
            Ok(())
        }
    }

    #[test]
    fn idle_polls_keep_the_frame_and_backspace_resets_copy() {
        let text = "abcdef1\n";
        let hit = scan(text, text, 11, 1).unwrap().remove(0);
        let mut session = Session {
            view: View::fixture(),
            capture_mode: CaptureMode::StyledPane,
            hints: vec![Hint {
                code: "ab".into(),
                hit,
            }],
            selection: Selection::default(),
        };
        let mut script = Script {
            input: vec![
                None,
                Some(Key::Letter('A')),
                Some(Key::Backspace),
                Some(Key::Letter('a')),
                None,
                Some(Key::Letter('b')),
            ]
            .into_iter(),
            frames: Vec::new(),
        };
        assert_eq!(session.choose(&mut script).unwrap(), Some(0));
        assert_eq!(script.frames, [["b"], ["ab"], ["b"]]);
        assert!(!session.selection.copy);
    }
}
