//! Give each target a stable key and never recycle it during a selection.
use crate::scan::Hit;
use std::collections::HashMap;

#[derive(Debug, PartialEq)]
pub struct Hint {
    pub hit: Hit,
    pub code: String,
}

pub fn assign(hits: Vec<Hit>) -> Vec<Hint> {
    labels(hits.len())
        .into_iter()
        .zip(hits)
        .map(|(code, hit)| Hint { hit, code })
        .collect()
}

const KEYS: &[u8] = b"asdfqwerzxcvjklmiuopghtybn";

// Keep as many one-key hints as possible. Split only the last leaves.
fn labels(count: usize) -> Vec<String> {
    let mut keys: Vec<_> = KEYS.iter().map(|b| (*b as char).to_string()).collect();
    while keys.len() < count {
        let min = keys.iter().map(String::len).min().unwrap();
        let idx = keys.iter().rposition(|k| k.len() == min).unwrap();
        let prefix = keys.remove(idx);
        let n = KEYS.len().min(count - keys.len());
        keys.splice(
            idx..idx,
            KEYS[..n].iter().map(|c| format!("{prefix}{}", *c as char)),
        );
    }
    keys.truncate(count);
    keys
}

// Keys belong to the original targets. New output never inherits a key.
// Follow a moved target only if it is unique in both captures.
pub fn match_targets<'a>(before: &[Hint], after: &'a [Hit]) -> Vec<Option<&'a Hit>> {
    let mut counts = HashMap::new();
    let mut candidates = HashMap::new();
    for Hint { hit: h, .. } in before {
        *counts.entry((h.kind, h.target.as_str())).or_insert(0usize) += 1;
    }
    for h in after {
        candidates
            .entry((h.kind, h.target.as_str()))
            .or_insert_with(Vec::new)
            .push(h);
    }
    before
        .iter()
        .map(|Hint { hit: h, .. }| {
            let key = (h.kind, h.target.as_str());
            let choices = candidates.get(&key)?;
            if choices.len() == 1 && counts[&key] == 1 {
                return Some(choices[0]);
            }
            choices
                .iter()
                .copied()
                .find(|new| new.row == h.row && new.col == h.col)
        })
        .collect()
}

/// Keep codes paired with their targets, and reuse unchanged strings and spans.
pub fn refresh(hints: &mut Vec<Hint>, live: &[Hit]) -> bool {
    if hints.iter().map(|hint| &hint.hit).eq(live) {
        return false;
    }
    let mut matched = match_targets(hints, live).into_iter();
    let mut changed = false;
    hints.retain_mut(|hint| {
        let Some(next) = matched.next().flatten() else {
            changed = true;
            return false;
        };
        if &hint.hit != next {
            hint.hit.clone_from(next);
            changed = true;
        }
        true
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan;

    #[test]
    fn prefix_free() {
        for n in [1, 3, 26, 27, 52, 400, 800] {
            let codes = labels(n);
            assert_eq!(codes.len(), n);
            assert!(codes.iter().enumerate().all(|(i, x)| codes
                .iter()
                .enumerate()
                .all(|(j, y)| i == j || !x.starts_with(y))));
        }
    }

    #[test]
    fn replacement_at_the_same_cell_cannot_take_an_old_key() {
        let read = |text: &str| scan(text, text, 60, 1).unwrap();
        let mut hints = assign(read("https://e.org/old\n"));
        let replacement = read("https://e.org/new\n");
        assert_eq!(match_targets(&hints, &replacement), [None]);
        assert!(refresh(&mut hints, &replacement));
        assert!(hints.is_empty());
    }

    #[test]
    fn follow_only_surviving_targets_without_reassigning_keys() {
        let read = |text: &str| scan(text, text, 60, text.lines().count()).unwrap();
        let before = read("log\nhttps://e.org/a\nhttps://e.org/b\n");
        let after = read("https://e.org/b\nhttps://e.org/c\n");
        let moved = match_targets(&assign(before.clone()), &after);
        assert!(moved[0].is_none());
        let mut hints = assign(before.clone());
        assert!(refresh(&mut hints, &after));
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].code, "s");
        assert_eq!(hints[0].hit, after[0]);
        assert!(!refresh(&mut hints, &after));
        assert_eq!(moved[1], Some(&after[0]));
        let twice = read("https://e.org/a\nlog\nhttps://e.org/a\n");
        assert_eq!(match_targets(&assign(before.clone()), &twice), [None, None]);
        assert_eq!(match_targets(&assign(twice.clone()), &before), [None, None]);
        assert_eq!(
            match_targets(&assign(twice.clone()), &twice),
            [Some(&twice[0]), Some(&twice[1])]
        );
    }
}
