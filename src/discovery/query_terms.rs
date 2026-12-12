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
//! the body split into Han, Hiragana, Katakana and Latin/digit runs, Hiragana-only
//! runs dropped, English stopwords dropped before the cap, and the most frequent
//! terms with ties broken by term order - is recorded in
//! `documents/plans/dev/20261201b-discovery-body-term-normalization.md`, and the
//! split and the CJK term cap were revised for non-alphabetic scripts in
//! `documents/plans/dev/20261205c-non-ascii-proposal.md`. The benchmark imports
//! these functions instead of keeping a copy, so the measured rule and the shipped
//! rule cannot drift apart.

use std::collections::BTreeMap;
use std::path::Path;

use unicode_normalization::UnicodeNormalization;

use super::search_terms::{extract_terms, normalize_terms};
use crate::models::file_context::NormalizedFileContext;
use crate::repo_policy::extract_text;

/// Number of distinct terms a body query carries when the body yields no Han or
/// Katakana run (issue #51 D5).
///
/// The #51 rule applies the cap after the stopword filter and never pads a
/// shorter query. The older unsanitized body rule
/// ([`crate::benchmark::systems::spotlight_query`]) uses the same limit, which
/// keeps the two rules comparable on one input. A body that yields a Han or
/// Katakana run uses [`CJK_BODY_QUERY_TERM_LIMIT`] instead.
pub const BODY_QUERY_TERM_LIMIT: usize = 20;

/// Number of distinct body terms the second attempt carries when the first one
/// matched no file at all (issue #67 decision C, 2026-12-12).
///
/// `mdfind` ANDs the terms, so a body query is as strict as it is long: one word
/// the sibling does not share hides the sibling. The measured corpus
/// (`documents/plans/dev/20261212f-issue67-body-term-limit.md` §2.1-2.2) has
/// inputs whose sibling appears at three terms and disappears at five - raising
/// the cap to 5 left the test split at 2 of 6 while 3 reached 4 of 6 - so the
/// retry uses three. It is one retry per input and never a loop
/// ([`crate::discovery::scan_similar_files_with`]): a run that already matched
/// keeps its full term set, and a run that matched nothing gains one wider
/// query rather than a succession of them.
pub const BODY_QUERY_RETRY_TERM_LIMIT: usize = 3;

/// Number of distinct terms a body query carries when the body yields at least
/// one Han or Katakana run (`documents/plans/dev/20261205c-non-ascii-proposal.md`
/// R4).
///
/// `mdfind` ANDs the terms it is given, and the index segments each term again,
/// so the term count - not the split - is what makes a query strict: on the
/// measured four-document corpus a two-term query returned two files and a
/// three-term query returned one. Han and Katakana terms stay whole (R2), so a
/// CJK body yields few terms, and this cap keeps the query broad enough that the
/// documents sharing most of its words survive the AND.
pub const CJK_BODY_QUERY_TERM_LIMIT: usize = 3;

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

/// The body-query rule issue #51 decided, revised for non-alphabetic scripts in
/// `documents/plans/dev/20261205c-non-ascii-proposal.md`, and the product
/// standard since the owner's 2026-12-02 decision.
///
/// The body is split into Han, Hiragana, Katakana and Latin/digit runs (R1). Han,
/// Katakana and Latin/digit runs are terms as they stand when the body is also
/// written in Hiragana or Katakana, never character bigrams, because a mid-word
/// slice cannot match (R2): `京都` inside `東京都` and `ーヒ` inside `コーヒー` do
/// not match. Hiragana-only runs are dropped (R3) because particles, auxiliaries
/// and okurigana collect there; the cost is that a Hiragana-only content word
/// (`かんたん`) is lost. A body that yields a Han or Katakana run carries at most
/// [`CJK_BODY_QUERY_TERM_LIMIT`] terms, a body that does not carries up to
/// [`BODY_QUERY_TERM_LIMIT`] (R4).
///
/// Two revisions for scripts that mark no word boundary (issue #62, measured
/// 2026-12-12; numbers in `documents/plans/dev/20261212b-issue62-non-spacing-scripts.md`):
///
/// - A **Han-only body** - Han runs and no Hiragana and no Katakana, which is what
///   Chinese and a kanji-only Japanese heading look like - yields two-character Han
///   bigrams instead of one whole-run term (R5). One run this long is not a word the
///   index has, so the whole-run term matched nothing (0 of 1 sibling for Chinese,
///   while the same three bigrams ORed matched 1 of 1 and added no unrelated
///   document). A one-character Han run stays itself, because a bigram cannot be
///   made from it.
/// - A run containing **Thai** is dropped (R6). The index and the query side
///   segment Thai differently, so a whole-body term matched none of the seven
///   measured Thai documents - not even the one it came from - and every prefix
///   length measured was erratic (2 of 3 siblings at four characters, 0 of 3 at
///   seven, one body matching five documents of six). A Thai-only body therefore
///   yields no term and falls back to the file name and metadata.
///
/// A body with fewer eligible terms than the cap yields a shorter query and
/// nothing pads it; a body with none yields an empty one. This function states
/// the rule only - whether an empty result falls back to the file name and
/// metadata is [`query_terms`]'s decision.
pub fn sanitized_body_terms(text: &str) -> Vec<String> {
    let runs = body_runs(&strip_markup(text));
    let han_only = is_han_only_body(&runs);
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for (script, run) in &runs {
        if !script.keeps_term()
            || contains_thai(run)
            || is_english_stopword(run)
            || is_short_function_word(run)
        {
            continue;
        }
        for term in run_terms(*script, run, han_only) {
            *counts.entry(term).or_insert(0) += 1;
        }
    }
    let limit = if runs.iter().any(|(script, _)| script.is_cjk()) {
        CJK_BODY_QUERY_TERM_LIMIT
    } else {
        BODY_QUERY_TERM_LIMIT
    };
    top_terms(counts, limit)
}

/// Whether the runs make this a Han-only body (R5): at least one Han run, and no
/// Hiragana and no Katakana anywhere.
///
/// This is a property of the script mix, not a language guess - nothing here reads
/// a dictionary. A Japanese body with any kana keeps the #55 rule; a kanji-only
/// Japanese body takes the bigram rule, which measured no worse on it (a whole-run
/// term matched 2 of 4 documents and its bigrams 3 of 4, with no unrelated
/// document either way).
fn is_han_only_body(runs: &[(RunScript, String)]) -> bool {
    let has_han = runs.iter().any(|(script, _)| *script == RunScript::Han);
    let has_kana = runs
        .iter()
        .any(|(script, _)| matches!(script, RunScript::Hiragana | RunScript::Katakana));
    has_han && !has_kana
}

/// The terms one run contributes: its two-character bigrams for a Han run of a
/// Han-only body, otherwise the run itself.
fn run_terms(script: RunScript, run: &str, han_only: bool) -> Vec<String> {
    if han_only && script == RunScript::Han && run.chars().count() > 1 {
        return han_bigrams(run);
    }
    vec![run.to_string()]
}

/// Every two-character window of `run`, in order and without repeats.
///
/// Windows overlap, so `我今天去公司开会` yields `我今` `今天` `天去` `去公` `公司`
/// `司开` `开会`. A window that starts mid-word cannot match, which is why this is
/// only used where a whole-run term is known not to match either (R5); the cap and
/// the frequency order then pick the terms that repeat.
fn han_bigrams(run: &str) -> Vec<String> {
    let chars: Vec<char> = run.chars().collect();
    let mut bigrams: Vec<String> = Vec::with_capacity(chars.len().saturating_sub(1));
    for window in chars.windows(2) {
        let bigram: String = window.iter().collect();
        if !bigrams.contains(&bigram) {
            bigrams.push(bigram);
        }
    }
    bigrams
}

/// Whether `run` contains a Thai character (U+0E00..=U+0E7F).
///
/// Such a run cannot become a term (R6). A run that mixes Thai with Latin is
/// dropped whole: the script split cannot tell where the Thai word ends, so the
/// Latin part cannot be trusted either.
fn contains_thai(run: &str) -> bool {
    run.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c))
}

/// Term selection shared by the #51 rule and the older unsanitized body rule:
/// count descending, then the term in `str` order (UTF-8 byte order, which is
/// code point order for valid UTF-8), then `limit`.
///
/// The limit is an argument because it is the caller's rule: the #51 rule has two
/// limits ([`BODY_QUERY_TERM_LIMIT`] and [`CJK_BODY_QUERY_TERM_LIMIT`]), the older
/// unsanitized rule has one.
pub(crate) fn top_terms(counts: BTreeMap<String, u32>, limit: usize) -> Vec<String> {
    let mut ranked: Vec<(u32, String)> = counts
        .into_iter()
        .map(|(term, count)| (count, term))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .take(limit)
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

/// The script a body run is written in (R1).
///
/// Latin, digits and every other alphanumeric script share [`Self::Other`],
/// because `report2026` is one token today and must stay one term: splitting
/// letters from digits would change every ASCII body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunScript {
    Han,
    Hiragana,
    Katakana,
    /// Latin, digits, and every other alphanumeric script (Thai, Greek, ...).
    Other,
}

impl RunScript {
    /// The class of `c`, or `None` for a character that separates runs.
    ///
    /// The ranges are the main blocks: Han is CJK Unified Ideographs, Extension A,
    /// the compatibility ideographs and the supplementary planes; Katakana also
    /// covers the phonetic extensions. Half-width forms need no range because
    /// NFKC has already folded them into the full-width ones.
    fn of(c: char) -> Option<Self> {
        match c as u32 {
            0x3040..=0x309F => Some(Self::Hiragana),
            0x30A0..=0x30FF | 0x31F0..=0x31FF => Some(Self::Katakana),
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F => {
                Some(Self::Han)
            }
            _ if c.is_alphanumeric() => Some(Self::Other),
            _ => None,
        }
    }

    /// Whether a run of this script can be a term. Hiragana collects particles,
    /// auxiliaries and okurigana (`に`, `の`, `います`), so it cannot (R3).
    fn keeps_term(self) -> bool {
        !matches!(self, Self::Hiragana)
    }

    /// Whether this script makes the body a CJK body for the term cap (R4).
    fn is_cjk(self) -> bool {
        matches!(self, Self::Han | Self::Katakana)
    }
}

/// Characters that cannot start a word, so they extend the run they follow: the
/// prolonged sound mark (`コーヒー`, `らーめん`) and the ideographic iteration
/// mark (`日々`).
const RUN_JOINERS: [char; 2] = ['\u{30FC}', '\u{3005}'];

/// Whether `term` is written in Han or Katakana: the scripts whose body terms
/// are ORed in the query instead of ANDed (`similarity::build_search_query`).
pub(crate) fn contains_cjk(term: &str) -> bool {
    term.chars()
        .any(|c| matches!(RunScript::of(c), Some(script) if script.is_cjk()))
}

/// NFKC (width, ligature and compatibility forms), lowercase, then the body split
/// into runs at script boundaries (R1).
///
/// A run ends at a character of another class and at every character that is not
/// alphanumeric. A [`RUN_JOINERS`] character joins the run it follows instead of
/// starting one, and separates when there is no run to join, so a leading `ー`
/// never becomes a term of its own.
///
/// `unicode-normalization` is the only Unicode dependency available, so there is
/// no case folding table (`to_lowercase` is the full lowercase mapping: final
/// sigma and `ß`/`ss` stay distinct) and no word segmentation - this is a script
/// split, not a word split. Both costs are recorded in the plan.
fn body_runs(text: &str) -> Vec<(RunScript, String)> {
    let normalized: String = text.nfkc().collect::<String>().to_lowercase();
    let mut closed: Vec<(RunScript, String)> = Vec::new();
    let mut open: Option<(RunScript, String)> = None;
    for c in normalized.chars() {
        if RUN_JOINERS.contains(&c) {
            if let Some((_, run)) = open.as_mut() {
                run.push(c);
            }
            continue;
        }
        let script = RunScript::of(c);
        match open.take() {
            Some((opened, mut run)) if Some(opened) == script => {
                run.push(c);
                open = Some((opened, run));
            }
            previous => {
                if let Some(previous) = previous {
                    closed.push(previous);
                }
                open = script.map(|script| (script, c.to_string()));
            }
        }
    }
    closed.extend(open);
    closed
}

/// Whether `run` is a short function word of a script that separates words with
/// spaces (issue #64).
///
/// English has a list; the two scripts below do not need one, because their
/// function words are the short ones and the measured boundary is enough. Measured
/// 2026-12-12 on an isolated indexed volume, one topic per language with a sibling
/// that shares every content word and lacks only the function word (3 documents
/// each, the third being the false-positive check):
///
/// | Language | Today | Function word dropped | This rule |
/// |---|---|---|---|
/// | Arabic (`في` kept / dropped) | 1 of 3 (sibling 0/1) | 2 of 3 (sibling 1/1) | 2 of 3 |
/// | Russian (`о` kept / dropped) | 1 of 3 (sibling 0/1) | 2 of 3 (sibling 1/1) | 2 of 3 |
/// | Vietnamese (`đá` kept / dropped) | 2 of 3 (sibling 1/1) | 2 of 3 | 2 of 3, no change |
///
/// So Arabic and Russian gain and Vietnamese does not, which is why the Latin
/// accented cases keep their terms: a rule that changed nothing would only cost
/// recall. The thresholds are the measured ones - two characters for Arabic, one
/// for Cyrillic - and only a run that is entirely letters of that script counts, so
/// a number, a mixed run or a longer content word is untouched. A dropped term can
/// only widen a space-separated query, which is what recovered the sibling.
fn is_short_function_word(run: &str) -> bool {
    let length = run.chars().count();
    if run.chars().all(is_arabic_letter) {
        return length <= 2;
    }
    if run.chars().all(is_cyrillic_letter) {
        return length <= 1;
    }
    false
}

/// Whether `c` is a letter in the Arabic block (U+0600..=U+06FF).
fn is_arabic_letter(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c) && c.is_alphabetic()
}

/// Whether `c` is a letter in the Cyrillic block (U+0400..=U+04FF).
fn is_cyrillic_letter(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c) && c.is_alphabetic()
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
        assert!(!queries.is_empty(), "no search was sent");
        // A body query that matched nothing is asked once more with fewer terms
        // (issue #67 decision C), so a body may carry two searches. The rule
        // under test is the first one.
        assert!(
            queries.len() == 1 || (source == QueryTermSource::Body && queries.len() == 2),
            "a body query may be repeated once and nothing else: {queries:?}"
        );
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

    /// A format the body reader does not read (an image, a spreadsheet) keeps the
    /// query it had: the file name and metadata terms. A document container is
    /// read since issue #63; a container without a text layer falls back the same
    /// way, which `tests/v142_document_body_text_test.rs` covers on macOS.
    #[test]
    fn a_format_the_reader_does_not_read_falls_back_to_name_and_metadata() {
        let scratch = Scratch::new("media-fallback");
        let sheet = scratch.write("report-2026.xlsx", b"PK\x03\x04 not text");
        let image = scratch.write("IMG_3020.png", b"\x89PNG not text");
        let cases = [
            (
                sheet,
                "report-2026.xlsx",
                "xlsx",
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
                "{extension}: the reader does not read this format"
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
                "a Han run of a kana body is one term, however long",
                "東京都庁 の 東京",
                &["東京", "東京都庁"],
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

    // -----------------------------------------------------------------------
    // The split for non-alphabetic scripts (issue #55 follow-up)
    // -----------------------------------------------------------------------

    fn runs(parts: &[(RunScript, &str)]) -> Vec<(RunScript, String)> {
        parts
            .iter()
            .map(|(script, run)| (*script, (*run).to_string()))
            .collect()
    }

    /// The splitter, not the rule: runs, their scripts and the separators. A run
    /// ends at another script and at every non-alphanumeric character; Latin and
    /// digits share a class so an ASCII body tokenizes exactly as before.
    #[test]
    fn the_body_splits_at_script_boundaries() {
        assert_eq!(
            body_runs("東京都に住んでいます。Café2026 コーヒー 駅"),
            runs(&[
                (RunScript::Han, "東京都"),
                (RunScript::Hiragana, "に"),
                (RunScript::Han, "住"),
                (RunScript::Hiragana, "んでいます"),
                (RunScript::Other, "café2026"),
                (RunScript::Katakana, "コーヒー"),
                (RunScript::Han, "駅"),
            ])
        );
    }

    /// `ー` and `々` cannot start a word: they extend the run they follow, and a
    /// leading `ー` separates instead of becoming a term of its own.
    #[test]
    fn the_prolonged_sound_mark_and_iteration_mark_join_their_run() {
        assert_eq!(
            body_runs("コーヒー"),
            runs(&[(RunScript::Katakana, "コーヒー")])
        );
        assert_eq!(
            body_runs("らーめん"),
            runs(&[(RunScript::Hiragana, "らーめん")])
        );
        assert_eq!(body_runs("日々"), runs(&[(RunScript::Han, "日々")]));
        assert_eq!(body_runs("ーコ"), runs(&[(RunScript::Katakana, "コ")]));
    }

    /// The worked examples of `documents/plans/dev/20261205c-non-ascii-proposal.md`
    /// §5, term by term: the script split (R1), whole runs and never bigrams (R2),
    /// Hiragana dropped (R3) and the CJK cap (R4).
    ///
    /// The first row is the plan's own sentence, but not the plan's expected
    /// terms. R1-R3 also yield `住` and `通` there: each is a single-Han run in
    /// front of its okurigana, exactly like `飲` of `飲みます` and `駅`, which the
    /// plan requires. Dropping them would take a dictionary or a reading of
    /// okurigana, both outside the plan's scope (§7), so this test pins what the
    /// rule yields and the difference is recorded in the plan.
    #[test]
    fn the_worked_examples_of_the_non_ascii_rule() {
        let cases: [(&str, &str, &[&str]); 7] = [
            (
                "a sentence splits into its runs, ties by code point",
                "東京都に住んでいます。東京の会社に通っています。",
                &["会社", "住", "東京"],
            ),
            (
                "the #51 fixture is Han-only, so #62 R5 yields bigrams",
                "東京都庁 東京都庁 東京",
                &["東京", "京都", "都庁"],
            ),
            (
                "the cap takes the first three, ties by code point",
                "café ōsaka 東京ファイル",
                &["café", "ōsaka", "ファイル"],
            ),
            ("a single Han character is a term", "駅", &["駅"]),
            (
                "a Han run of one character survives its okurigana",
                "飲みます",
                &["飲"],
            ),
            ("Hiragana only yields no term", "かんたん", &[]),
            ("Hiragana particles yield no term", "にはのを", &[]),
        ];
        for (name, body, expected) in cases {
            assert_eq!(
                sanitized_body_terms(body),
                expected.to_vec(),
                "fixture: {name}"
            );
        }
    }

    /// An ASCII body yields exactly what it did before this rule: every
    /// non-alphanumeric character separates, digits stay inside their run, and
    /// the cap stays at [`BODY_QUERY_TERM_LIMIT`] because no run is CJK.
    #[test]
    fn an_ascii_body_keeps_its_terms_and_order() {
        assert_eq!(
            sanitized_body_terms("report2026 Report2026 - harbour.tide, harbour_tide"),
            vec!["harbour", "report2026", "tide"],
            "digits stay in their word, one term per given word"
        );
        assert_eq!(
            sanitized_body_terms("harbour lantern tide beacon"),
            vec!["beacon", "harbour", "lantern", "tide"],
            "a Latin body keeps all four: the cap of 3 is a CJK rule"
        );
    }

    /// R4: the cap is 3 once the body yields a Han or Katakana run, and the #51
    /// ranking still decides which three - frequency first, then code point
    /// order.
    #[test]
    fn a_cjk_body_caps_at_three_terms() {
        assert_eq!(CJK_BODY_QUERY_TERM_LIMIT, 3);
        assert_eq!(
            sanitized_body_terms("漢字 東京 大阪 京都 名古屋 の"),
            vec!["京都", "名古屋", "大阪"],
            "five Han runs, three kept, ties by code point"
        );
        assert_eq!(
            sanitized_body_terms("アルファ ベータ ガンマ デルタ"),
            vec!["アルファ", "ガンマ", "デルタ"],
            "Katakana alone makes a body a CJK body"
        );
        assert_eq!(
            sanitized_body_terms("東京 東京 大阪 京都 名古屋 漢字 の"),
            vec!["東京", "京都", "名古屋"],
            "frequency first, then the code point order"
        );
        assert_eq!(
            sanitized_body_terms("harbour lantern tide beacon コーヒー"),
            vec!["beacon", "harbour", "lantern"],
            "one Katakana run caps a Latin body too"
        );
    }

    /// Issue #62 R5: a Han-only body (Han runs, no Hiragana, no Katakana) yields
    /// two-character bigrams, and the ordinary CJK cap of three picks the terms
    /// that repeat. Measured 2026-12-12: the whole-body term of
    /// `我今天去公司开会` retrieved none of the sibling documents (0 of 1) while
    /// three bigrams retrieved the one sharing a two-character word (1 of 1) and
    /// added no unrelated document.
    #[test]
    fn a_han_only_body_yields_two_character_bigrams() {
        // Ties are broken by the term in byte order, so a generated list can carry
        // a mid-word slice (`去公` of `去公司`). In the OR shape that cannot
        // suppress a matching term - it only fails to add one - which is why the
        // measured query below still retrieved the sibling document.
        assert_eq!(
            sanitized_body_terms("我今天去公司开会"),
            vec!["今天", "公司", "去公"],
            "one whole-run term becomes its bigrams, capped at three"
        );
        assert_eq!(
            sanitized_body_terms("我今天去公司开会。今天公司开会。"),
            vec!["今天", "公司", "司开"],
            "the bigrams shared by both sentences rank first"
        );
        assert_eq!(
            sanitized_body_terms("駅"),
            vec!["駅"],
            "a one-character Han run stays itself: no bigram can be made from it"
        );
        assert_eq!(
            sanitized_body_terms("駅舎"),
            vec!["駅舎"],
            "a two-character Han run is its own single bigram"
        );
    }

    /// R5 is switched on by the script mix, not by a language guess: any kana
    /// keeps the #55 rule (whole runs), which is what every Japanese body with
    /// okurigana or particles looks like.
    #[test]
    fn a_body_with_kana_keeps_whole_han_runs() {
        assert_eq!(
            sanitized_body_terms("東京都に住んでいます。東京の会社に通っています。"),
            vec!["会社", "住", "東京"],
            "the #55 worked example is unchanged by #62"
        );
        assert_eq!(
            sanitized_body_terms("東京都庁のコーヒー"),
            vec!["コーヒー", "東京都庁"],
            "a long Han run is not split when the body has Hiragana and Katakana"
        );
    }

    /// Issue #62 R6: a Thai run is dropped, because the index and the query side
    /// segment Thai differently - the whole-body term matched 0 of 7 measured Thai
    /// documents, not even the one it came from - so a Thai-only body falls back
    /// to the file name and metadata instead of sending a term that cannot match.
    #[test]
    fn a_thai_body_yields_no_term_and_falls_back() {
        assert!(
            sanitized_body_terms("รายงานประจำปีสำนักงาน").is_empty(),
            "Thai alone yields no term"
        );
        assert_eq!(
            sanitized_body_terms("รายงาน harbour"),
            vec!["harbour"],
            "a Thai run is dropped and the Latin run beside it is kept"
        );

        let scratch = Scratch::new("thai-fallback");
        let path = scratch.write("note.txt", "รายงานประจำปีสำนักงาน\n".as_bytes());
        let (query, source) = query_for(context(&path, "note.txt", "txt", &["F:note"]));
        assert_eq!(
            source,
            QueryTermSource::NameAndMetadata,
            "a Thai-only body falls back rather than sending an unmatchable term"
        );
        assert!(
            query.contains("note"),
            "the file name carries the query: {query}"
        );
    }

    /// The Han-only body reaches the search boundary as an OR of content
    /// predicates - the shape #55 chose for CJK terms - so the change is in the
    /// terms only and not in the query builder.
    #[test]
    fn a_han_only_text_target_queries_with_ored_bigrams() {
        let scratch = Scratch::new("han-only-query");
        let path = scratch.write("note.txt", "我今天去公司开会\n".as_bytes());
        let (query, source) = query_for(context(&path, "note.txt", "txt", &["F:note"]));
        assert_eq!(source, QueryTermSource::Body);
        assert_eq!(
            query,
            "kMDItemTextContent == '今天' || kMDItemTextContent == '公司' || kMDItemTextContent == '去公'",
            "three bigrams, ORed, each a whole content predicate"
        );
    }

    /// Issue #64: the short function words of Arabic and Russian are dropped, the
    /// Vietnamese accented words are not (measured: no change), and the boundaries
    /// are the measured ones.
    #[test]
    fn short_function_words_are_dropped_where_measured() {
        assert_eq!(
            sanitized_body_terms("في الرياض تقرير سنوي"),
            vec!["الرياض", "تقرير", "سنوي"],
            "Arabic: a two-character particle is dropped, content words stay"
        );
        assert_eq!(
            sanitized_body_terms("о погоде москва прогноз"),
            vec!["москва", "погоде", "прогноз"],
            "Cyrillic: a one-character preposition is dropped"
        );
        assert_eq!(
            sanitized_body_terms("cà phê sữa đá"),
            vec!["cà", "phê", "sữa", "đá"],
            "Vietnamese: no rule, because dropping đá changed nothing in measurement"
        );
        assert_eq!(
            sanitized_body_terms("на москва"),
            vec!["москва", "на"],
            "Cyrillic two-character words are kept: the measured boundary is one"
        );
        assert_eq!(
            sanitized_body_terms("لا ٢٠٢٦ تقرير"),
            vec!["تقرير", "٢٠٢٦"],
            "Arabic: a numeral run is not a function word"
        );
        assert_eq!(
            sanitized_body_terms("コーヒー 東京"),
            vec!["コーヒー", "東京"],
            "Han and Katakana are untouched by this rule"
        );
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
