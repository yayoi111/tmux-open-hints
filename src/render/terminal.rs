// A borderless tmux popup uses its own PTY. No input or escape sequences
// are written to the program running in the source pane.
use super::{Key, Renderer, Session};
use crate::scan::{Layout, ESCAPES};
use crate::tmux::{self, CaptureMode};
use crate::Result;
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

struct Palette {
    badge: String,
    line: String,
}

fn color(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if !matches!(s.len(), 6 | 8) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    // Terminal cells have no alpha channel.
    let n = u32::from_str_radix(&s[..6], 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

impl Palette {
    fn new(spec: &str) -> Result<Self> {
        let colors = spec
            .split_whitespace()
            .map(color)
            .collect::<Option<Vec<_>>>()
            .filter(|v| (1..=3).contains(&v.len()))
            .ok_or("Invalid @jump-theme. Choose a preset or hex colors.")?;
        let [r, g, b] = colors[0];
        let bright = 299 * r as u32 + 587 * g as u32 + 114 * b as u32 >= 140250;
        let [i, j, k] =
            colors
                .get(1)
                .copied()
                .unwrap_or(if bright { [19, 17, 13] } else { [255; 3] });
        let [x, y, z] = colors.get(2).copied().unwrap_or([r, g, b]);
        Ok(Self {
            badge: format!("\x1b[0;1;38;2;{i};{j};{k};48;2;{r};{g};{b}m"),
            line: format!("\x1b[4m\x1b[58:2::{x}:{y}:{z}m"),
        })
    }
}

// Preserve tmux SGR colors but don't replay OSC links or other controls.
fn paint_row(out: &mut String, row: &str, ranges: &[(usize, usize)], palette: &Palette) {
    let mut col = 0;
    let mut last = 0;
    let mut underlined = false;
    let mut ranges = ranges.iter().peekable();
    for escape in ESCAPES.find_iter(row).map(Some).chain([None]) {
        let end = escape.map_or(row.len(), |m| m.start());
        for glyph in row[last..end].graphemes(true) {
            if glyph.chars().any(char::is_control) {
                continue;
            }
            while ranges.peek().is_some_and(|s| s.1 <= col) {
                ranges.next();
            }
            let active = ranges.peek().is_some_and(|s| s.0 <= col);
            if active != underlined {
                out.push_str(if active { &palette.line } else { "\x1b[24;59m" });
                underlined = active;
            }
            out.push_str(glyph);
            col += glyph.width();
        }
        if let Some(m) = escape {
            let esc = m.as_str();
            if esc.starts_with("\x1b[") && esc.ends_with('m') {
                if underlined {
                    out.push_str("\x1b[24;59m");
                    underlined = false;
                }
                out.push_str(esc);
            }
            last = m.end();
        }
    }
    if underlined {
        out.push_str("\x1b[24;59m");
    }
}

struct Popup {
    raw: String,
    colors: Palette,
    cols: usize,
    rows: usize,
    input: io::StdinLock<'static>,
    output: io::StdoutLock<'static>,
}

impl Renderer for Popup {
    fn read_key(&mut self) -> Result<Option<Key>> {
        let mut byte = [0u8; 1];
        if self.input.read(&mut byte)? == 0 {
            return Ok(None);
        }
        Ok(Some(Key::decode(&byte)))
    }

    fn redraw<'a>(&mut self, visible: impl Iterator<Item = (&'a Layout, &'a str)>) -> Result<()> {
        let colors = &self.colors;
        let raw = &self.raw;
        let mut ranges = vec![Vec::new(); self.rows];
        let mut badges = String::new();
        let mut occupied = vec![vec![false; self.cols]; self.rows];
        for (layout, key) in visible {
            let position = layout.position;
            let n = key.len();
            let right = position.col + layout.badge_width;
            let used = &mut occupied[position.row];
            let mut places = Vec::new();
            if layout.before >= n {
                places.push(position.col - n - usize::from(layout.before > n));
            }
            if layout.after >= n {
                places.push(right + usize::from(layout.after > n));
            }
            places.extend([position.col, right.saturating_sub(n)]);
            let Some(x) = places
                .into_iter()
                .find(|&x| x + n <= self.cols && !used[x..x + n].contains(&true))
            else {
                continue;
            };
            used[x..x + n].fill(true);
            for span in &layout.spans {
                ranges[span.row].push((span.col, span.col + span.width));
            }
            let _ = write!(
                badges,
                "\x1b[{};{}H{}{}\x1b[0m",
                position.row + 1,
                x + 1,
                colors.badge,
                key
            );
        }
        let mut out = String::from("\x1b[?25l\x1b[?7l\x1b[0m\x1b[2J");
        for (y, (row, spans)) in raw.split_terminator('\n').zip(&mut ranges).enumerate() {
            spans.sort_unstable();
            let _ = write!(out, "\x1b[{};1H", y + 1);
            paint_row(&mut out, row, spans, colors);
        }
        out.push_str(&badges);
        self.output.write_all(out.as_bytes())?;
        self.output.flush()?;
        Ok(())
    }
}

struct RawInput(libc::termios);

impl RawInput {
    fn enter() -> io::Result<Self> {
        // SAFETY: tcgetattr initializes the whole termios on success. Both
        // tcsetattr calls use that same tty and a valid termios value.
        unsafe {
            let mut original = std::mem::MaybeUninit::uninit();
            if libc::tcgetattr(0, original.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let saved = original.assume_init();
            let mut raw = saved;
            libc::cfmakeraw(&mut raw);
            raw.c_cc[libc::VMIN] = 0;
            raw.c_cc[libc::VTIME] = 1;
            if libc::tcsetattr(0, libc::TCSANOW, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(saved))
        }
    }
}

impl Drop for RawInput {
    fn drop(&mut self) {
        let _ = io::stdout().write_all(b"\x1b[0m\x1b[?7h\x1b[?25h");
        // SAFETY: restore the attributes returned by tcgetattr on this PTY.
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &self.0);
        }
    }
}

pub fn popup(tty: &str, pane: &str) -> Result<()> {
    let (view, config) = tmux::read(tty, pane)?;
    let (cols, rows) = (view.pane.cols, view.pane.rows);
    let (session, raw) = Session::start(view, CaptureMode::StyledPane)?;
    let colors = Palette::new(&config.theme)?;
    let _raw_input = RawInput::enter()?;
    let mut popup = Popup {
        raw,
        colors,
        cols,
        rows,
        input: io::stdin().lock(),
        output: io::stdout().lock(),
    };
    popup.redraw(session.visible())?;
    session.run(popup, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_theme_and_opaque_fallback() {
        assert_eq!(color("#FF9900CC"), Some([255, 153, 0]));
        assert_eq!(color("nothex"), None);
        assert!(Palette::new("").is_err());
        assert!(Palette::new("121212")
            .unwrap()
            .badge
            .contains("38;2;255;255;255"));
        assert!(Palette::new("ffffff 121212 adbeef")
            .unwrap()
            .line
            .contains("173:190:239"));
        assert!(Palette::new("123456 000000 broken").is_err());
    }

    #[test]
    fn skips_osc_and_keeps_color_and_wide_character_alignment() {
        let palette = Palette::new(&crate::config::Config::new("", "", "").theme).unwrap();
        let mut out = String::new();
        let row = "\u{ff21} \x1b[36m\x1b]8;;https://example.org\x1b\\docs\x1b]8;;\x1b\\.";
        paint_row(&mut out, row, &[(3, 7)], &palette);
        assert!(!out.contains("example.org"));
        assert!(out.contains(&format!("\x1b[36m{}docs\x1b[24;59m.", palette.line)));
    }

    #[test]
    fn underline_starts_after_combining_marks_and_joined_emoji() {
        let palette = Palette::new("121212").unwrap();
        let prefix = "e\u{301} \u{1f469}\u{200d}\u{1f4bb} ";
        let mut out = String::new();
        paint_row(&mut out, &format!("{prefix}link."), &[(5, 9)], &palette);
        assert_eq!(out, format!("{prefix}{}link\x1b[24;59m.", palette.line));
    }
}
