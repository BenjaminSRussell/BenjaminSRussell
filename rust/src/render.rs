//! Fill the README's inline figures from stats.json. Block regions (pictures, position, contact, notices,
//! survey, facts, license) are not ported yet: they are left exactly as written, and the caller is told which ones.

use crate::figures::figures;
use crate::markers::{block_names, fill_inline, inline_keys};
use serde_json::Value;

/// Blocks the Python renderer fills but this crate does not yet.
const NOT_PORTED_PREFIXES: &[&str] = &[
    "picture",
    "position",
    "contact",
    "notices",
    "survey",
    "facts",
    "license",
    "figures",
    "instruments",
    "log_lede",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub text: String,
    /// Inline keys the README uses that stats.json does not supply; left as written.
    pub missing_figures: Vec<String>,
    /// Block regions present in the README that this crate does not fill; left as written.
    pub blocks_not_ported: Vec<String>,
}

/// Apply every inline `n:key` figure that stats.json supplies.
pub fn render(readme: &str, stats: &Value) -> Rendered {
    let figs = figures(stats);
    let mut text = readme.to_string();
    let mut missing = Vec::new();
    for key in inline_keys(readme) {
        match figs.get(&key) {
            Some(value) => text = fill_inline(&text, &key, value).0,
            None => missing.push(key),
        }
    }
    let blocks_not_ported = block_names(readme)
        .into_iter()
        .filter(|name| {
            let head = name.split(':').next().unwrap_or("");
            NOT_PORTED_PREFIXES.contains(&head)
        })
        .collect();
    Rendered {
        text,
        missing_figures: missing,
        blocks_not_ported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stale_inline_value_is_rewritten() {
        let readme = "v<!-- n:edition_version -->0.1.2<!-- /n --> on <!-- n:edition_date -->7 Nov 2025<!-- /n -->";
        let stats = json!({"edition": {"version": "0.1.3", "date": "2025-11-08"}});
        let r = render(readme, &stats);
        assert_eq!(r.text, "v<!-- n:edition_version -->0.1.3<!-- /n --> on <!-- n:edition_date -->8 Nov 2025<!-- /n -->");
        assert!(r.missing_figures.is_empty());
    }

    #[test]
    fn unknown_key_is_reported_and_left_alone() {
        let readme = "<!-- n:no_such_key -->x<!-- /n -->";
        let r = render(readme, &json!({}));
        assert_eq!(r.text, readme);
        assert_eq!(r.missing_figures, vec!["no_such_key".to_string()]);
    }

    #[test]
    fn block_regions_are_listed_not_touched() {
        let readme = "<!-- survey:start -->keep me<!-- survey:end -->";
        let r = render(readme, &json!({}));
        assert_eq!(r.text, readme);
        assert_eq!(r.blocks_not_ported, vec!["survey".to_string()]);
    }
}
