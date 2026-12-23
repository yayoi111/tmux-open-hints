//! Each selection keeps the settings it started with.
#[derive(Debug)]
pub struct Config {
    pub theme: String,
    pub insets: String,
    pub renderer: String,
}

impl Config {
    pub fn new(theme: &str, insets: &str, renderer: &str) -> Self {
        Self {
            theme: theme_spec(theme).into(),
            insets: insets.into(),
            renderer: renderer.into(),
        }
    }
}

fn theme_spec(value: &str) -> &str {
    let value = value.trim();
    include_str!("../themes.txt")
        .lines()
        .filter_map(|line| line.split_once(' '))
        // The first preset is the default for both renderers.
        .find(|(name, _)| value.is_empty() || name.eq_ignore_ascii_case(value))
        .map_or(value, |(_, color)| color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_theme_presets_and_custom_colors() {
        assert_eq!(theme_spec(""), theme_spec("yellow"));
        assert_eq!(theme_spec("  "), theme_spec("yellow"));
        assert_eq!(theme_spec("  Mint "), "96EFCC");
        assert_eq!(
            theme_spec("#13263D #FFFFFF #AAAAAABB"),
            "#13263D #FFFFFF #AAAAAABB"
        );
        let mut keys = std::collections::HashSet::new();
        for line in include_str!("../themes.txt").lines() {
            let (name, hex) = line.split_once(' ').unwrap();
            assert!(keys.insert(name.as_bytes()[0]));
            assert_eq!(hex.len(), 6);
            assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}
