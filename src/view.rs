//! Client identity and the mapping from pane cells to screen cells.
use crate::agent_links::Links;
use crate::scan::Hit;
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub struct Client {
    pub tty: String,
    pub pid: u32,
    pub session: String,
    pub window: String,
    pub pane: String,
    pub cwd: PathBuf,
}

#[derive(Debug, PartialEq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub cell_width: usize,
    pub cell_height: usize,
}

#[derive(Debug, PartialEq)]
pub struct Viewport {
    pub cols: usize,
    pub rows: usize,
    pub left: usize,
    pub top: usize,
    pub scroll: i64,
    pub offset_x: usize,
    pub offset_y: usize,
    pub in_mode: bool,
    pub alternate: bool,
}

#[derive(Debug, PartialEq)]
pub struct View {
    pub client: Client,
    pub links: Links,
    pub grid: Grid,
    pub pane: Viewport,
}

impl View {
    /// Convert a pane-relative hit into visible coordinates for the native overlay.
    pub fn position(&self, hit: &mut Hit) -> bool {
        let x = hit.col + self.pane.left;
        let y = hit.row + self.pane.top;
        if x < self.pane.offset_x || y < self.pane.offset_y {
            return false;
        }
        hit.col = x - self.pane.offset_x;
        hit.row = y - self.pane.offset_y;
        if hit.col >= self.grid.cols || hit.row >= self.grid.rows {
            return false;
        }
        // Wrapped rows start at the pane's left edge, which can be offscreen.
        hit.spans.retain_mut(|span| {
            let x = span.col + self.pane.left;
            let end = (x + span.width)
                .saturating_sub(self.pane.offset_x)
                .min(self.grid.cols);
            span.col = x.saturating_sub(self.pane.offset_x);
            span.row = span.row + self.pane.top - self.pane.offset_y;
            span.width = end.saturating_sub(span.col);
            span.width > 0 && span.row < self.grid.rows
        });
        !hit.spans.is_empty()
    }
}
