//! Marker handling, ported from `_block_re`, `fill_block`, `fill_inline` and `inline_keys` in
//! scripts/render_readme.py. Block markers are `<!-- name:start -->…<!-- name:end -->`; inline figures
//! are `<!-- n:key -->value<!-- /n -->`.

use regex::{Captures, Regex};
use std::collections::BTreeSet;

/// Replace the body of the first `name` block, keeping its opening and closing markers.
/// Returns the new text and whether the block was found. An empty `content` leaves the body as one blank line.
pub fn fill_block(text: &str, name: &str, content: &str) -> (String, bool) {
    let pat = format!(
        r"(?s)(<!--\s*{}:start\b[^>]*-->)(.*?)(<!--\s*{}:end\s*-->)",
        regex::escape(name),
        regex::escape(name)
    );
    let re = Regex::new(&pat).expect("escaped block name forms a valid regex");
    if !re.is_match(text) {
        return (text.to_string(), false);
    }
    let body = if content.is_empty() {
        "\n".to_string()
    } else {
        format!("\n{content}\n")
    };
    let out = re.replacen(text, 1, |c: &Captures| format!("{}{body}{}", &c[1], &c[3]));
    (out.into_owned(), true)
}

/// Replace the value of every `n:key` inline figure. Returns the new text and how many were replaced.
pub fn fill_inline(text: &str, key: &str, value: &str) -> (String, usize) {
    let pat = format!(
        r"(?s)(<!--\s*n:{}\s*-->)(.*?)(<!--\s*/n\s*-->)",
        regex::escape(key)
    );
    let re = Regex::new(&pat).expect("escaped key forms a valid regex");
    let count = re.find_iter(text).count();
    let out = re.replace_all(text, |c: &Captures| format!("{}{value}{}", &c[1], &c[3]));
    (out.into_owned(), count)
}

/// Every distinct inline key in the text, sorted.
pub fn inline_keys(text: &str) -> Vec<String> {
    let re = Regex::new(r"<!--\s*n:([\w.-]+)\s*-->").expect("valid regex");
    let keys: BTreeSet<String> = re.captures_iter(text).map(|c| c[1].to_string()).collect();
    keys.into_iter().collect()
}

/// Names of every `<!-- name:start -->` block the text carries, in page order, without duplicates.
pub fn block_names(text: &str) -> Vec<String> {
    let re = Regex::new(r"<!--\s*([\w.:-]+?):start\b").expect("valid regex");
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for c in re.captures_iter(text) {
        let name = c[1].to_string();
        if seen.insert(name.clone()) {
            out.push(name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_block_replaces_body_and_keeps_markers() {
        let text = "a\n<!-- survey:start -->\nold\n<!-- survey:end -->\nb";
        let (out, found) = fill_block(text, "survey", "new line");
        assert!(found);
        assert_eq!(
            out,
            "a\n<!-- survey:start -->\nnew line\n<!-- survey:end -->\nb"
        );
    }

    #[test]
    fn fill_block_empty_content_leaves_blank_line() {
        let text = "<!-- position:start -->x<!-- position:end -->";
        let (out, found) = fill_block(text, "position", "");
        assert!(found);
        assert_eq!(out, "<!-- position:start -->\n<!-- position:end -->");
    }

    #[test]
    fn fill_block_missing_block_is_reported() {
        let (out, found) = fill_block("no markers", "survey", "x");
        assert!(!found);
        assert_eq!(out, "no markers");
    }

    #[test]
    fn fill_block_does_not_treat_content_as_replacement_pattern() {
        // A `$1` in the content is literal text, not a capture reference.
        let text = "<!-- license:start -->\n<!-- license:end -->";
        let (out, _) = fill_block(text, "license", "cost $1 & $$");
        assert!(out.contains("cost $1 & $$"));
    }

    #[test]
    fn fill_block_name_is_matched_literally() {
        // `facts:Rust-sitemap` must not match `facts:Rust-sitemap-old` or a regex-special name.
        let text = "<!-- facts:Rust-sitemap-old:start -->o<!-- facts:Rust-sitemap-old:end -->\
                    <!-- facts:Rust-sitemap:start -->n<!-- facts:Rust-sitemap:end -->";
        let (out, found) = fill_block(text, "facts:Rust-sitemap", "new");
        assert!(found);
        assert!(out
            .contains("<!-- facts:Rust-sitemap-old:start -->o<!-- facts:Rust-sitemap-old:end -->"));
        assert!(
            out.contains("<!-- facts:Rust-sitemap:start -->\nnew\n<!-- facts:Rust-sitemap:end -->")
        );
    }

    #[test]
    fn fill_inline_replaces_every_occurrence() {
        let text = "<!-- n:edition_version -->0.1.2<!-- /n --> and <!-- n:edition_version -->0.1.2<!-- /n -->";
        let (out, count) = fill_inline(text, "edition_version", "0.1.3");
        assert_eq!(count, 2);
        assert_eq!(out, "<!-- n:edition_version -->0.1.3<!-- /n --> and <!-- n:edition_version -->0.1.3<!-- /n -->");
    }

    #[test]
    fn inline_keys_are_sorted_and_unique() {
        let text = "<!-- n:taken -->x<!-- /n --><!-- n:commits -->y<!-- /n --><!-- n:taken -->z<!-- /n -->";
        assert_eq!(
            inline_keys(text),
            vec!["commits".to_string(), "taken".to_string()]
        );
    }

    #[test]
    fn block_names_skip_inline_markers() {
        let text = "<!-- picture:hero:start --><!-- picture:hero:end --><!-- n:x -->1<!-- /n --><!-- survey:start -->";
        assert_eq!(
            block_names(text),
            vec!["picture:hero".to_string(), "survey".to_string()]
        );
    }
}
