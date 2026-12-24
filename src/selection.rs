//! The same input state machine drives both rendering paths.
use crate::scan::Layout;
use crate::tracking::Hint;

/// The popup sends single bytes. tmux sends named keys over the socket.
#[derive(Debug, PartialEq)]
pub enum Key {
    Letter(char),
    Backspace,
    Cancel,
}

impl Key {
    pub fn decode(input: &[u8]) -> Self {
        match input {
            b"back" | [8] | [127] => Self::Backspace,
            [c] if c.is_ascii_alphabetic() => Self::Letter(char::from(*c)),
            _ => Self::Cancel,
        }
    }
}

#[derive(Default)]
pub struct Selection {
    prefix: String,
    pub copy: bool,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Redraw,
    Choose(usize),
    Cancel,
}

impl Selection {
    pub fn visible<'a>(
        &'a self,
        hints: &'a [Hint],
    ) -> impl Iterator<Item = (&'a Layout, &'a str)> + 'a {
        hints.iter().filter_map(|hint| {
            let suffix = hint.code.strip_prefix(&self.prefix)?;
            Some((&hint.hit.layout, suffix))
        })
    }

    pub fn press(&mut self, hints: &[Hint], key: Key) -> Step {
        match key {
            Key::Backspace if !self.prefix.is_empty() => {
                self.prefix.pop();
                if self.prefix.is_empty() {
                    self.copy = false;
                }
            }
            Key::Letter(c) => {
                self.copy |= c.is_ascii_uppercase();
                self.prefix.push(c.to_ascii_lowercase());
            }
            _ => return Step::Cancel,
        }
        if let Some(idx) = hints.iter().position(|hint| hint.code == self.prefix) {
            Step::Choose(idx)
        } else if self.visible(hints).next().is_some() {
            Step::Redraw
        } else {
            Step::Cancel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan;

    #[test]
    fn socket_and_popup_keys_have_identical_meanings() {
        for raw in [b"back".as_slice(), b"\x08", b"\x7f"] {
            assert_eq!(Key::decode(raw), Key::Backspace);
        }
        for raw in [b"cancel".as_slice(), b"\x1b", b"\x03", b"ab", b""] {
            assert_eq!(Key::decode(raw), Key::Cancel);
        }
    }

    #[test]
    fn uppercase_and_backspace_work_with_multi_letter_codes() {
        let hit = scan("abc1234\n", "abc1234\n", 30, 1).unwrap().remove(0);
        let hints = [Hint {
            hit,
            code: "ab".into(),
        }];
        let mut selection = Selection::default();
        assert_eq!(selection.press(&hints, Key::decode(b"A")), Step::Redraw);
        assert!(selection.copy);
        assert_eq!(selection.visible(&hints).next().unwrap().1, "b");
        assert_eq!(selection.press(&hints, Key::decode(b"back")), Step::Redraw);
        assert!(!selection.copy);
        assert_eq!(selection.press(&hints, Key::decode(b"a")), Step::Redraw);
        assert_eq!(selection.press(&hints, Key::decode(b"b")), Step::Choose(0));
        assert_eq!(
            Selection::default().press(&hints, Key::decode(b"cancel")),
            Step::Cancel
        );
    }
}
