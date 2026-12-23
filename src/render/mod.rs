//! Shared selection lifecycle. Each renderer owns its own input and drawing.
mod display;
mod native;
mod terminal;

pub use display::{check, start, Mode};
pub use native::key;
pub use terminal::popup;

use crate::action::Action;
use crate::config::Config;
use crate::scan::Hit;
use crate::selection::{Selection, Step};
use crate::tmux::{self, CaptureMode};
use crate::tracking::{self, Hint};
use crate::view::View;
use crate::Result;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(20);

struct Session {
    view: View,
    config: Config,
    capture_mode: CaptureMode,
    hints: Vec<Hint>,
    selection: Selection,
}

impl Session {
    fn start(view: View, config: Config, capture_mode: CaptureMode) -> Result<(Self, String)> {
        let capture = tmux::capture(&view, capture_mode)?;
        if capture.hits.is_empty() {
            return Err("No targets found in this pane.".into());
        }
        let session = Self {
            view,
            config,
            capture_mode,
            hints: tracking::assign(capture.hits),
            selection: Selection::default(),
        };
        Ok((session, capture.text))
    }

    fn press(&mut self, key: &str) -> Step {
        self.selection.press(&self.hints, key)
    }

    fn visible(&self) -> impl Iterator<Item = (&Hit, &str)> {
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
        let action = Action::resolve(chosen, &client.cwd, self.selection.copy);
        tmux::ensure_active(&self.view)?;
        action.run(client, dry)
    }
}
