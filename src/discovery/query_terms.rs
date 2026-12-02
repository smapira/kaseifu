//! The Spotlight query terms for one Discovery run.
//!
//! Owner decision (2026-12-02): the body rule issue #51 decided is the product
//! standard. Discovery builds its `mdfind` query from the target document's own
//! body when that body yields terms, and from the file name and metadata when it
//! does not. There is no setting and no flag for this: it is how a query is
//! built.
//!
//! The body is read by [`crate::repo_policy::extract_text`], which owns the
//! format, size and encoding decisions (#42): `txt`, `md` and `markdown`, UTF-8,
//! at most 1 MiB. A [`crate::repo_policy::TextRefusal`] is not an error here; it
//! means "no body terms", so the fallback runs and a file the reader does not
//! read keeps the query it had before this rule existed.
//!
//! The rule itself - markup and entity references removed, NFKC, full lowercase,
//! tokens split on non-alphanumeric characters, English stopwords dropped before
//! the cap, the 20 most frequent terms with ties broken by term order - is
//! recorded in
//! `documents/plans/dev/20261201b-discovery-body-term-normalization.md`. The
//! benchmark imports these functions instead of keeping a copy, so the measured
//! rule and the shipped rule cannot drift apart.

use std::collections::BTreeMap;
use std::path::Path;

use unicode_normalization::UnicodeNormalization;

use super::search_terms::{extract_terms, normalize_terms};
use crate::models::file_context::NormalizedFileContext;
use crate::repo_policy::extract_text;

/// Number of distinct terms a body query carries (issue #51 D5).
///
/// The #51 rule applies the cap after the stopword filter and never pads a
/// shorter query. The older unsanitized body rule
/// ([`crate::benchmark::systems::spotlight_query`]) uses the same limit, which
/// keeps the two rules comparable on one input.
pub const BODY_QUERY_TERM_LIMIT: usize = 20;

/// Where one run's query terms came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryTermSource {
    /// The target document's own body.
    Body,
    /// The target's file name and metadata: the fallback when the body is
    /// unavailable or yields no term.
    NameAndMetadata,
}

impl QueryTermSource {
    /// The name diagnostics print.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Body => "body",
            Self::NameAndMetadata => "name-and-metadata",
        }
    }
}

/// The terms Discovery searches with, plus where they came from.
#[derive(Clone, PartialEq, Eq)]
pub struct QueryTerms {
    pub terms: Vec<String>,
    /// The source these terms actually came from, so a diagnostic can name it.
    pub source: QueryTermSource,
}

/// Never the terms: they can be words from the user's document body.
impl std::fmt::Debug for QueryTerms {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueryTerms")
            .field("source", &self.source.as_str())
            .field("term_count", &self.terms.len())
            .finish()
    }
}

/// Discovery's query terms for one target: the body rule, with the file name
/// and metadata as the fallback.
///
/// The fallback is computed only when it is used, so the body path never builds
/// (or logs) the file-name terms either.
pub fn query_terms(normalized: &NormalizedFileContext) -> QueryTerms {
    if let Some(terms) = body_query_terms(&normalized.target.path)
        && !terms.is_empty()
    {
        return QueryTerms {
            terms,
            source: QueryTermSource::Body,
        };
    }
    QueryTerms {
        terms: normalize_terms(&extract_terms(normalized)),
        source: QueryTermSource::NameAndMetadata,
    }
}

/// Body terms for one target document.
///
/// `None` is [`extract_text`]'s refusal - unsupported format, not a file, too
/// large, unreadable, not UTF-8, or empty - and means "no body terms".
/// `Some(vec![])` is a body that was read but had no eligible term after the
/// stopword filter. Both fall back; they are kept apart because they are
/// different facts about the file.
pub fn body_query_terms(path: &Path) -> Option<Vec<String>> {
    let text = extract_text(path).ok()?;
    Some(sanitized_body_terms(&text))
}

/// The body-query rule issue #51 decided, and the product standard since the
/// owner's 2026-12-02 decision.
///
/// A body with fewer than [`BODY_QUERY_TERM_LIMIT`] eligible terms yields a
/// shorter query and nothing pads it; a body with none yields an empty one.
/// This function states the rule only - whether an empty result falls back to
/// the file name and metadata is [`query_terms`]'s decision.
pub fn sanitized_body_terms(text: &str) -> Vec<String> {
    let stripped = strip_markup(text);
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for token in normalize_and_tokenize(&stripped) {
        if is_english_stopword(&token) {
            continue;
        }
        *counts.entry(token).or_insert(0) += 1;
    }
    top_terms(counts)
}

/// Term selection shared by the #51 rule and the older unsanitized body rule:
/// count descending, then the term in `str` order (UTF-8 byte order, which is
/// code point order for valid UTF-8), then the term cap.
pub(crate) fn top_terms(counts: BTreeMap<String, u32>) -> Vec<String> {
    let mut ranked: Vec<(u32, String)> = counts
        .into_iter()
        .map(|(term, count)| (count, term))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .take(BODY_QUERY_TERM_LIMIT)
        .map(|(_, term)| term)
        .collect()
}

/// SGML markup removed from body text (issue #51).
///
/// A tag-shaped span is `<`, an optional `/`, `!` or `?`, an ASCII letter, any
/// run without `<` or `>`, and the closing `>`. A comment is a span of its own
/// (`<!--` … `-->`), because it does not have that shape. An entity-shaped
/// span is `&`, two to ten ASCII alphanumerics or `#`, and `;`. Every removed
/// span becomes one space, so a tag between two words can never join them.
///
/// Text that only looks like markup stays text: `< 5` and `a < b` have no
/// closing shape, so the `<` survives and acts as a token separator later.
fn strip_markup(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let span = match chars[index] {
            '<' => tag_span_end(&chars, index),
            '&' => entity_span_end(&chars, index),
            _ => None,
        };
        match span {
            Some(end) => {
                out.push(' ');
                index = end;
            }
            None => {
                out.push(chars[index]);
                index += 1;
            }
        }
    }
    out
}

/// End (exclusive) of the tag-shaped span that starts at `chars[start]`.
fn tag_span_end(chars: &[char], start: usize) -> Option<usize> {
    if chars[start + 1..].starts_with(&['!', '-', '-']) {
        let mut cursor = start + 4;
        while cursor + 2 < chars.len() {
            if chars[cursor] == '-' && chars[cursor + 1] == '-' && chars[cursor + 2] == '>' {
                return Some(cursor + 3);
            }
            cursor += 1;
        }
        return None;
    }
    let mut cursor = start + 1;
    if matches!(chars.get(cursor), Some('/') | Some('!') | Some('?')) {
        cursor += 1;
    }
    if !chars.get(cursor).is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    while let Some(&c) = chars.get(cursor) {
        match c {
            '>' => return Some(cursor + 1),
            '<' => return None,
            _ => cursor += 1,
        }
    }
    None
}

/// End (exclusive) of the entity-shaped span that starts at `chars[start]`.
fn entity_span_end(chars: &[char], start: usize) -> Option<usize> {
    let mut cursor = start + 1;
    let mut name = 0;
    while let Some(&c) = chars.get(cursor) {
        if !(c.is_ascii_alphanumeric() || c == '#') {
            break;
        }
        name += 1;
        cursor += 1;
        if name > 10 {
            return None;
        }
    }
    if name < 2 || chars.get(cursor) != Some(&';') {
        return None;
    }
    Some(cursor + 1)
}

/// NFKC (width, ligature and compatibility forms), then lowercase, then every
/// character that is not alphanumeric is a separator.
///
/// `unicode-normalization` is the only Unicode dependency available, so there is
/// no case folding table and no word segmentation: `to_lowercase` is the full
/// lowercase mapping (final sigma and `ß`/`ss` stay distinct) and a script
/// without spaces stays one token. Both costs are recorded in the plan.
fn normalize_and_tokenize(text: &str) -> Vec<String> {
    let normalized: String = text.nfkc().collect::<String>().to_lowercase();
    normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// English function words dropped from a body query (issue #51).
///
/// Sorted and lowercase ASCII so [`is_english_stopword`] can binary-search it; a
/// test pins both properties, because an unsorted list would silently stop
/// matching after an edit.
const ENGLISH_STOPWORDS: &[&str] = &[
    "a",
    "about",
    "above",
    "after",
    "again",
    "against",
    "all",
    "also",
    "am",
    "an",
    "and",
    "any",
    "are",
    "as",
    "at",
    "be",
    "because",
    "been",
    "before",
    "being",
    "below",
    "between",
    "both",
    "but",
    "by",
    "can",
    "could",
    "did",
    "do",
    "does",
    "doing",
    "done",
    "down",
    "during",
    "each",
    "few",
    "for",
    "from",
    "further",
    "had",
    "has",
    "have",
    "having",
    "he",
    "her",
    "here",
    "hers",
    "herself",
    "him",
    "himself",
    "his",
    "how",
    "however",
    "i",
    "if",
    "in",
    "into",
    "is",
    "it",
    "its",
    "itself",
    "just",
    "me",
    "more",
    "most",
    "my",
    "myself",
    "no",
    "nor",
    "not",
    "now",
    "of",
    "off",
    "on",
    "once",
    "only",
    "or",
    "other",
    "our",
    "ours",
    "ourselves",
    "out",
    "over",
    "own",
    "same",
    "she",
    "should",
    "so",
    "some",
    "such",
    "than",
    "that",
    "the",
    "their",
    "theirs",
    "them",
    "themselves",
    "then",
    "there",
    "these",
    "they",
    "this",
    "those",
    "through",
    "to",
    "too",
    "under",
    "until",
    "up",
    "very",
    "was",
    "we",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "whom",
    "why",
    "will",
    "with",
    "would",
    "you",
    "your",
    "yours",
    "yourself",
    "yourselves",
];

/// Whether `term` is on the English stopword list. `term` is already lowercased
/// by [`normalize_and_tokenize`].
fn is_english_stopword(term: &str) -> bool {
    ENGLISH_STOPWORDS.binary_search(&term).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::file_context::TargetFile;
    use std::cell::RefCell;
    use std::path::PathBuf;

    /// A scratch directory under the build tree.
    ///
    /// It is inside `target/` rather than `std::env::temp_dir()` because on
    /// macOS the temporary directory's first component is one kaseifu's
    /// destination rules exclude, and the discovery assertions below run the
    /// real aggregation.
    struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        fn new(tag: &str) -> Self {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("tmp")
                .join(format!("kaseifu-query-terms-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("scratch directory");
            Self { root }
        }

        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.root.join(name);
            std::fs::write(&path, bytes).expect("scratch file");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// A target the way the pipeline shapes one: the file-name words ride
    /// along as `F:` signals, which is what the fallback searches with.
    fn context(
        path: &Path,
        name: &str,
        extension: &str,
        signals: &[&str],
    ) -> NormalizedFileContext {
        NormalizedFileContext {
            target: TargetFile {
                path: path.to_path_buf(),
                filename: name.to_string(),
                extension: Some(extension.to_string()),
                ..Default::default()
            },
            semantic_signals: signals.iter().map(|signal| signal.to_string()).collect(),
            parent_directory: path
                .parent()
                .map(|parent| parent.to_string_lossy().to_string())
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    fn sorted(mut terms: Vec<String>) -> Vec<String> {
        terms.sort();
        terms
    }

    /// The single query Discovery sends for this target, with the source its
    /// terms came from.
    fn query_for(normalized: NormalizedFileContext) -> (String, QueryTermSource) {
        let source = query_terms(&normalized).source;
        let queries: RefCell<Vec<String>> = RefCell::new(Vec::new());
        crate::discovery::discover_with_outcome(normalized, |query, _limit| {
            queries.borrow_mut().push(query.to_string());
            Ok(Vec::new())
        })
        .expect("discovery runs");
        let queries = queries.borrow();
        assert_eq!(queries.len(), 1, "exactly one search: {queries:?}");
        (queries[0].clone(), source)
    }

    fn query_words(query: &str) -> Vec<String> {
        sorted(query.split(' ').map(str::to_string).collect())
    }

    // -----------------------------------------------------------------------
    // The body first, the file name and metadata second
    // -----------------------------------------------------------------------

    /// The owner's decision: a `.txt` and a `.md` target query with their own
    /// body, and the file name is not what reaches Spotlight.
    #[test]
    fn a_text_target_queries_with_its_own_body_terms() {
        let scratch = Scratch::new("text-body");
        for extension in ["txt", "md"] {
            let name = format!("report-2026.{extension}");
            let path = scratch.write(&name, b"The harbour at night.\nThe lantern and the tide.\n");
            let (query, source) =
                query_for(context(&path, &name, extension, &["F:report", "F:2026"]));
            assert_eq!(source, QueryTermSource::Body, "{extension}");
            assert_eq!(
                query, "harbour lantern night tide",
                "the body terms, in the rule's order: {extension}"
            );
            assert!(
                !query_words(&query).iter().any(|word| word == "report"),
                "the file name is not the source here: {query}"
            );
        }
    }

    /// A format the body reader does not read (a PDF, an image) keeps the query
    /// it had: the file name and metadata terms.
    #[test]
    fn a_pdf_or_image_target_falls_back_to_name_and_metadata() {
        let scratch = Scratch::new("media-fallback");
        let pdf = scratch.write("report-2026.pdf", b"%PDF-1.4 not text");
        let image = scratch.write("IMG_3020.png", b"\x89PNG not text");
        let cases = [
            (
                pdf,
                "report-2026.pdf",
                "pdf",
                vec!["2026".to_string(), "report".to_string()],
            ),
            (
                image,
                "IMG_3020.png",
                "png",
                vec!["3020".to_string(), "IMG".to_string()],
            ),
        ];
        for (path, name, extension, expected) in cases {
            assert_eq!(
                body_query_terms(&path),
                None,
                "{extension}: the reader refuses a media format"
            );
            let signals: Vec<String> = expected.iter().map(|term| format!("F:{term}")).collect();
            let signal_refs: Vec<&str> = signals.iter().map(String::as_str).collect();
            let normalized = context(&path, name, extension, &signal_refs);
            let terms = query_terms(&normalized);
            assert_eq!(
                terms.source,
                QueryTermSource::NameAndMetadata,
                "{extension}"
            );
            assert_eq!(sorted(terms.terms), expected, "{extension}");

            // The search boundary receives a query built from those terms: the
            // plain word list, or the image-scoped form the product uses for a
            // picture.
            let (query, source) = query_for(normalized);
            assert_eq!(source, QueryTermSource::NameAndMetadata, "{extension}");
            for term in &expected {
                assert!(
                    query.contains(term.as_str()),
                    "{extension}: {term} must reach the query: {query}"
                );
            }
        }
    }

    /// Every refusal the body reader can answer with is "no body terms", and
    /// each of them falls back instead of failing the run.
    #[test]
    fn every_refusal_falls_back_to_name_and_metadata() {
        let scratch = Scratch::new("refusals");
        let non_utf8 = scratch.write("latent.txt", b"harbour caf\xFF lantern");
        let empty = scratch.write("blank.txt", b"");
        let oversized = scratch.write("huge.txt", &vec![b'a'; (1 << 20) + 1]);
        let unsupported = scratch.write("scan.pdf", b"%PDF-1.4 not text");
        let directory = scratch.root.join("notes.txt");
        std::fs::create_dir_all(directory.join("inner")).expect("directory target");

        let cases = [
            (non_utf8, "latent.txt", "txt", "not UTF-8"),
            (empty, "blank.txt", "txt", "empty"),
            (oversized, "huge.txt", "txt", "over the 1 MiB cap"),
            (unsupported, "scan.pdf", "pdf", "unsupported format"),
            (directory, "notes.txt", "txt", "not a file"),
        ];
        for (path, name, extension, reason) in cases {
            assert_eq!(
                body_query_terms(&path),
                None,
                "{reason}: no body terms, so the fallback runs"
            );
            let (query, source) = query_for(context(&path, name, extension, &["F:latent"]));
            assert_eq!(source, QueryTermSource::NameAndMetadata, "{reason}");
            assert_eq!(
                query_words(&query),
                vec!["latent".to_string()],
                "{reason}: the file-name term is still searched"
            );
        }
    }

    /// A body that is read but has no eligible term is the same fallback: markup
    /// and stopwords alone do not make a query.
    #[test]
    fn a_body_of_stopwords_and_markup_falls_back_to_name_and_metadata() {
        let scratch = Scratch::new("no-eligible-term");
        let path = scratch.write(
            "note.md",
            b"<P>The and of it</P> <!-- nothing here --> &amp; \n",
        );
        assert_eq!(
            body_query_terms(&path),
            Some(Vec::new()),
            "the body was read, but no term survived"
        );
        let (query, source) = query_for(context(&path, "note.md", "md", &["F:note"]));
        assert_eq!(source, QueryTermSource::NameAndMetadata);
        assert_eq!(query_words(&query), vec!["note".to_string()], "{query}");
    }

    /// A file with no text at all keeps today's behaviour instead of losing its
    /// candidates: no body, no signals, no query, no search.
    #[test]
    fn a_target_with_no_text_and_no_signals_searches_nothing() {
        let scratch = Scratch::new("no-terms");
        let path = scratch.write("untitled.png", b"\x89PNG not text");
        let normalized = context(&path, "untitled.png", "png", &[]);
        assert_eq!(query_terms(&normalized).terms, Vec::<String>::new());
        let searched = RefCell::new(false);
        crate::discovery::discover_with_outcome(normalized.clone(), |_query, _limit| {
            *searched.borrow_mut() = true;
            Ok(Vec::new())
        })
        .expect("discovery runs");
        assert!(!searched.into_inner(), "no terms means no search");
    }

    /// The same document yields the same query on every call: the body rule sorts
    /// explicitly, so it does not depend on map iteration order.
    #[test]
    fn the_body_query_is_identical_on_every_call() {
        let scratch = Scratch::new("determinism");
        let path = scratch.write(
            "note.txt",
            b"lantern harbour lantern tide harbour tide lantern",
        );
        let normalized = context(&path, "note.txt", "txt", &["F:note"]);
        let first = query_terms(&normalized);
        assert_eq!(first.source, QueryTermSource::Body);
        assert_eq!(first.terms, vec!["lantern", "harbour", "tide"]);
        for _ in 0..8 {
            assert_eq!(query_terms(&normalized), first, "same terms, same order");
        }
        let (query, _) = query_for(normalized);
        assert_eq!(query, first.terms.join(" "));
    }

    /// A body-derived query is never printed: the diagnostic carries the source
    /// and the count, which is what the debug log shows.
    #[test]
    fn the_diagnostic_form_never_carries_the_terms() {
        let scratch = Scratch::new("debug");
        let path = scratch.write("note.txt", b"harbour lantern tide");
        let terms = query_terms(&context(&path, "note.txt", "txt", &["F:note"]));
        let shown = format!("{terms:?}");
        assert!(shown.contains("body"), "{shown}");
        assert!(shown.contains("term_count: 3"), "{shown}");
        for word in ["harbour", "lantern", "tide", "note"] {
            assert!(!shown.contains(word), "the words stay out: {shown}");
        }
    }

    // -----------------------------------------------------------------------
    // The rule itself (issue #51), pinned
    // -----------------------------------------------------------------------

    /// The stopword list is binary-searched, so it must stay sorted and
    /// lowercase: an unsorted edit would silently stop filtering.
    #[test]
    fn english_stopword_list_is_sorted_and_lowercase() {
        let mut previous = "";
        for term in ENGLISH_STOPWORDS {
            assert!(
                term.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
                "stopwords are lowercase ASCII: {term}"
            );
            assert!(previous < *term, "{previous:?} must sort before {term:?}");
            previous = term;
        }
        assert!(is_english_stopword("the"));
        assert!(!is_english_stopword("lantern"));
        assert!(!is_english_stopword(""));
    }

    /// Issue #51, the pinned fixtures: punctuation, SGML tags (nested and
    /// tag-like text), entities, comments and stopwords. Each row states the
    /// exact terms and the order the rule must produce.
    #[test]
    fn markup_stopword_and_punctuation_fixtures() {
        let cases: [(&str, &str, &[&str]); 8] = [
            (
                "punctuation separates only",
                "Harbour, lantern; tide! Harbour (lantern) tide? harbour -- lantern.",
                &["harbour", "lantern", "tide"],
            ),
            (
                "nested SGML tags",
                "<HEADLINE>Lantern tide</HEADLINE><P>harbour lantern</P>",
                &["lantern", "harbour", "tide"],
            ),
            (
                "tag-like text is not markup",
                "if x < y then y > x",
                &["x", "y"],
            ),
            (
                "a removed tag never joins two words",
                "lantern</TITLE><P>tide",
                &["lantern", "tide"],
            ),
            (
                "entities are markup, not words",
                "harbour &amp; tide &amp; harbour",
                &["harbour", "tide"],
            ),
            (
                "a comment is markup",
                "harbour <!-- lantern tide --> lantern",
                &["harbour", "lantern"],
            ),
            (
                "stopwords are dropped before selection",
                "the lantern of the harbour and the tide",
                &["harbour", "lantern", "tide"],
            ),
            (
                "frequency first, then the term",
                "tide tide harbour harbour lantern",
                &["harbour", "tide", "lantern"],
            ),
        ];
        for (name, body, expected) in cases {
            let terms = sanitized_body_terms(body);
            assert_eq!(terms, expected.to_vec(), "fixture: {name}");
            assert_eq!(terms, sanitized_body_terms(body), "deterministic: {name}");
        }
    }

    /// Issue #51, the Unicode fixtures: NFKC folds width and ligature forms,
    /// lowercase folds case, non-ASCII tokens are kept, and the tie-break is
    /// code point order across scripts.
    #[test]
    fn unicode_and_mixed_script_fixtures() {
        let cases: [(&str, &str, &[&str]); 4] = [
            (
                "accents are kept, not stripped",
                "café café naïve",
                &["café", "naïve"],
            ),
            (
                "full-width and ligature forms fold together",
                "Ｆｕｌｌ ﬁle ﬁle Ｆｕｌｌ",
                &["file", "full"],
            ),
            (
                "non-ASCII scripts are tokens, tie-break by code point",
                "東京 東京 Ōsaka ōsaka",
                &["ōsaka", "東京"],
            ),
            (
                "a script without spaces stays one token",
                "東京都庁 東京都庁 東京",
                &["東京都庁", "東京"],
            ),
        ];
        for (name, body, expected) in cases {
            assert_eq!(
                sanitized_body_terms(body),
                expected.to_vec(),
                "fixture: {name}"
            );
        }
    }

    /// Issue #51: a body with no eligible term yields an empty query. Nothing
    /// pads it with markup tokens, stopwords or file name terms.
    #[test]
    fn the_rule_is_empty_when_no_term_is_eligible() {
        for body in [
            "",
            "   \n\t  ",
            "<P> </P><!-- nothing -->",
            "the and of to",
            "&amp; &quot; &#160;",
            "!?.,;:--()",
        ] {
            assert!(
                sanitized_body_terms(body).is_empty(),
                "no eligible term in {body:?}"
            );
        }
    }

    /// Issue #51: fewer than 20 eligible terms give a shorter query, and a body
    /// with more than 20 gives exactly 20, in a stable order.
    #[test]
    fn the_rule_caps_at_twenty_terms_without_padding() {
        let short = sanitized_body_terms("lantern lantern tide harbour");
        assert_eq!(
            short,
            vec!["lantern", "harbour", "tide"],
            "three eligible terms stay three: no padding to 20"
        );
        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu \
                    xi omicron pi rho sigma tau upsilon phi chi psi omega";
        let terms = sanitized_body_terms(long);
        assert_eq!(terms.len(), BODY_QUERY_TERM_LIMIT);
        assert_eq!(
            terms,
            vec![
                "alpha", "beta", "chi", "delta", "epsilon", "eta", "gamma", "iota", "kappa",
                "lambda", "mu", "nu", "omega", "omicron", "phi", "pi", "psi", "rho", "sigma",
                "tau"
            ],
            "equal counts fall back to term order, then the cap applies"
        );
        assert_eq!(terms, sanitized_body_terms(long), "deterministic");
        assert!(terms.len() <= BODY_QUERY_TERM_LIMIT);
    }
}
