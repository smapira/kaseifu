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
//! The #51 rule is the product standard and lives in `kaseifu::discovery`; the
//! unsanitized rule is the benchmark variant beside it, and both use the same
//! term selection and order. They differ in how they split and in the cap: the
//! #51 rule cuts the body at script boundaries and caps a body that yields a Han
//! or Katakana run at 3 terms, the unsanitized variant splits on non-alphanumeric
//! characters and keeps 20. The rule is recorded in
//! `documents/plans/dev/20261201b-discovery-body-term-normalization.md`, with the
//! split and the CJK cap in
//! `documents/plans/dev/20261205c-non-ascii-proposal.md`.

use kaseifu::benchmark::systems::spotlight_query;
use kaseifu::discovery::{BODY_QUERY_TERM_LIMIT, CJK_BODY_QUERY_TERM_LIMIT, sanitized_body_terms};

/// Synthetic bodies, each aimed at one part of the rule.
const BODIES: [(&str, &str); 5] = [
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
        "Japanese: script runs, Hiragana dropped, three terms",
        "東京都に住んでいます。東京の会社に通っています。",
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
    println!(
        "cap: {BODY_QUERY_TERM_LIMIT} distinct terms, or {CJK_BODY_QUERY_TERM_LIMIT} \
         when the body yields a Han or Katakana run; never padded"
    );
}

fn render(terms: &[String]) -> String {
    if terms.is_empty() {
        return "<empty query>".to_string();
    }
    terms.join(" ")
}
