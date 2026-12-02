//! Prints the Discovery body query for a synthetic body under both body rules.
//!
//! ```text
//! cargo run --example discovery_body_query
//! ```
//!
//! This is the index-free half of the issue #51 comparison: it shows the terms
//! and their order for the `body` and `body-sanitized` variants on the same
//! input, so the difference between the two rules can be read without a corpus,
//! a Spotlight index or a guest VM. It reads no file and writes nothing: every
//! body below is synthetic, and no TREC document text is used.
//!
//! The rule itself is recorded in
//! `documents/plans/dev/20261201b-discovery-body-term-normalization.md`.

use kaseifu::benchmark::systems::{SPOTLIGHT_QUERY_TERMS, sanitized_body_terms, spotlight_query};

/// Synthetic bodies, each aimed at one part of the rule.
const BODIES: [(&str, &str); 4] = [
    (
        "clean ASCII: the two rules must agree",
        "harbour lantern harbour tide lantern harbour",
    ),
    (
        "markup and stopwords: what the sanitized rule removes",
        "<HEADLINE>The harbour at night</HEADLINE> the the <P>lantern of the tide</P>",
    ),
    (
        "Unicode and mixed scripts",
        "café café 東京 東京 Ōsaka ōsaka Ｆｕｌｌ ﬁle",
    ),
    (
        "no eligible term at all",
        "<P>the and of</P> <!-- nothing -->",
    ),
];

fn main() {
    for (name, body) in BODIES {
        let body_terms: Vec<String> = spotlight_query(body)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let sanitized = sanitized_body_terms(body);
        println!("{name}");
        println!(
            "  body            ({}): {}",
            body_terms.len(),
            render(&body_terms)
        );
        println!(
            "  body-sanitized  ({}): {}",
            sanitized.len(),
            render(&sanitized)
        );
        println!();
    }
    println!("cap: {SPOTLIGHT_QUERY_TERMS} distinct terms, never padded");
}

fn render(terms: &[String]) -> String {
    if terms.is_empty() {
        return "<empty query>".to_string();
    }
    terms.join(" ")
}
