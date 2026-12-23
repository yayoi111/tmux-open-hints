//! The same input state machine drives both rendering paths.
use crate::scan::Hit;
use crate::tracking::Hint;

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
    ) -> impl Iterator<Item = (&'a Hit, &'a str)> + 'a {
        hints.iter().filter_map(|hint| {
            let suffix = hint.code.strip_prefix(&self.prefix)?;
            Some((&hint.hit, suffix))
        })
    }

    pub fn press(&mut self, hints: &[Hint], key: &str) -> Step {
        if key == "back" && !self.prefix.is_empty() {
            self.prefix.pop();
            if self.prefix.is_empty() {
                self.copy = false;
            }
        } else if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
            self.copy |= key.as_bytes()[0].is_ascii_uppercase();
            self.prefix.push_str(&key.to_ascii_lowercase());
        } else {
            return Step::Cancel;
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
    fn uppercase_and_backspace_work_with_multi_letter_codes() {
        let hit = scan("abc1234\n", "abc1234\n", 30, 1).unwrap().remove(0);
        let hints = [Hint {
            hit,
            code: "ab".into(),
        }];
        let mut selection = Selection::default();
        assert_eq!(selection.press(&hints, "A"), Step::Redraw);
        assert!(selection.copy);
        assert_eq!(selection.visible(&hints).next().unwrap().1, "b");
        assert_eq!(selection.press(&hints, "back"), Step::Redraw);
        assert!(!selection.copy);
        assert_eq!(selection.press(&hints, "a"), Step::Redraw);
        assert_eq!(selection.press(&hints, "b"), Step::Choose(0));
        assert_eq!(Selection::default().press(&hints, "cancel"), Step::Cancel);
    }
}
