//! The five D2D systems: kaseifu's own Discovery, BM25, TF-IDF cosine,
//! standalone Spotlight order, and a seeded Random baseline.
//!
//! kaseifu is not reimplemented here: the search terms, the Spotlight query,
//! the per-document score and the self-exclusion all come from the product
//! code. What this module adds is the *exit point* (documents, before the
//! folder aggregation) and one deterministic ordering, because Discovery has
//! no document-level ordering of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use unicode_normalization::UnicodeNormalization;

use super::scatter::ScatterManifest;
use super::{keyed_rng, normalize_path};
use crate::classifier::jev::FILE_CHOICE_MAX_CANDIDATES;
use crate::models::SimilarFile;
use crate::models::decision::DecisionContext;
use crate::models::file_context::NormalizedFileContext;

/// Which system a run evaluates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Kaseifu,
    Bm25,
    TfIdf,
    Spotlight,
    Random,
    Jev,
}

impl System {
    pub fn parse(text: &str) -> Result<Self> {
        match text.to_ascii_lowercase().as_str() {
            "kaseifu" => Ok(Self::Kaseifu),
            "bm25" => Ok(Self::Bm25),
            "tfidf" => Ok(Self::TfIdf),
            "spotlight" => Ok(Self::Spotlight),
            "random" => Ok(Self::Random),
            "jev" => Ok(Self::Jev),
            other => anyhow::bail!(
                "unknown system: {other} (expected kaseifu, bm25, tfidf, spotlight, random or jev)"
            ),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Kaseifu => "kaseifu",
            Self::Bm25 => "bm25",
            Self::TfIdf => "tfidf",
            Self::Spotlight => "spotlight",
            Self::Random => "random",
            Self::Jev => "jev",
        }
    }

    /// Stable name of the retrieval/index mechanism, recorded in the report.
    pub fn index_name(&self) -> &'static str {
        match self {
            Self::Kaseifu => "kaseifu-discovery",
            Self::Bm25 => "bm25-inverted-index",
            Self::TfIdf => "tfidf-cosine",
            Self::Spotlight => "spotlight-mdfind-order",
            Self::Random => "none",
            Self::Jev => "jev-file-choice-rerank",
        }
    }

    /// Whether this system needs a ready Spotlight index. Discovery,
    /// standalone Spotlight, and the Jev rerank (over a Spotlight top-20
    /// candidate set) query mdfind; the body-only and seeded systems do not.
    pub fn requires_spotlight_gate(&self) -> bool {
        matches!(self, Self::Kaseifu | Self::Spotlight | Self::Jev)
    }

    /// What the system may look at, recorded next to the score so the
    /// comparison is never read as a same-information comparison.
    pub fn information_source(&self) -> &'static str {
        match self {
            Self::Kaseifu => {
                "kaseifu Discovery: Spotlight query from file name and metadata terms, document score from file name and extension"
            }
            Self::Bm25 => {
                "document body text of every corpus document (inverted index, BM25); body text read as UTF-8 with invalid bytes replaced"
            }
            Self::TfIdf => {
                "document body text of every corpus document (in-memory TF-IDF cosine); body text read as UTF-8 with invalid bytes replaced"
            }
            Self::Spotlight => {
                "input body terms searched with Spotlight; ranking is returned mdfind order (no numeric score); body text read as UTF-8 with invalid bytes replaced"
            }
            Self::Random => "no content; seeded uniform choice over the corpus",
            Self::Jev => JEV_INFORMATION_SOURCE_METADATA,
        }
    }
}

/// Information source recorded for a Jev run that sends metadata only (the
/// default: no body text leaves the machine).
pub const JEV_INFORMATION_SOURCE_METADATA: &str = "target filename/extension/type plus up to 20 Spotlight candidate filenames reranked by Jev choice probabilities (metadata-only request: no body text sent to the model; candidate bodies never sent)";

/// Information source recorded for a Jev run with `--jev-include-body`: only
/// the target document body is added.
pub const JEV_INFORMATION_SOURCE_BODY: &str = "target filename/extension/type, the target document <TEXT> body, plus up to 20 Spotlight candidate filenames reranked by Jev choice probabilities (candidate bodies, full paths and qrels never sent)";

/// The information source a Jev report must record for the chosen payload
/// mode. `System::information_source` returns the metadata-only text; the live
/// runner overrides it with this function's result.
pub fn jev_information_source(include_body: bool) -> &'static str {
    if include_body {
        JEV_INFORMATION_SOURCE_BODY
    } else {
        JEV_INFORMATION_SOURCE_METADATA
    }
}

/// One corpus document with its real path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRef {
    pub doc_id: String,
    pub path: PathBuf,
}

/// The scattered corpus as a lookup table (doc id <-> path).
#[derive(Debug, Clone, Default)]
pub struct Corpus {
    root: PathBuf,
    docs: Vec<DocRef>,
    by_id: BTreeMap<String, usize>,
    by_path: BTreeMap<String, usize>,
}

impl Corpus {
    pub fn from_manifest(manifest: &ScatterManifest) -> Self {
        let root = PathBuf::from(&manifest.root);
        let mut docs: Vec<DocRef> = manifest
            .files
            .iter()
            .map(|file| DocRef {
                doc_id: file.doc_id.clone(),
                path: root.join(&file.relative_path),
            })
            .collect();
        docs.sort_by(|a, b| a.doc_id.cmp(&b.doc_id));
        let mut by_id = BTreeMap::new();
        let mut by_path = BTreeMap::new();
        for (index, doc) in docs.iter().enumerate() {
            by_id.insert(doc.doc_id.clone(), index);
            by_path.insert(
                normalize_path(&doc.path).to_string_lossy().to_string(),
                index,
            );
        }
        Self {
            root,
            docs,
            by_id,
            by_path,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn docs(&self) -> &[DocRef] {
        &self.docs
    }

    pub fn doc_id_of(&self, doc_id: &str) -> Option<&DocRef> {
        self.by_id.get(doc_id).map(|index| &self.docs[*index])
    }

    /// doc id of a real path, after normalization (symlinked spellings map to
    /// the same document).
    pub fn doc_id_of_path(&self, path: &Path) -> Option<&str> {
        let key = normalize_path(path).to_string_lossy().to_string();
        self.by_path
            .get(&key)
            .map(|index| self.docs[*index].doc_id.as_str())
    }

    pub fn paths_for(&self, doc_ids: &[String]) -> Vec<(String, Option<PathBuf>)> {
        doc_ids
            .iter()
            .map(|doc_id| {
                (
                    doc_id.clone(),
                    self.doc_id_of(doc_id).map(|doc| doc.path.clone()),
                )
            })
            .collect()
    }
}

/// One top-1 decision.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Prediction {
    /// `None` when the system returned no usable candidate.
    pub doc_id: Option<String>,
    /// Ranked candidate document ids, input excluded, truncated to the
    /// requested candidate limit. `doc_id` is the first entry when non-empty.
    pub candidates: Vec<String>,
    /// Full number of positive candidates before truncation.
    pub candidate_count: usize,
    /// Search terms produced for this input (diagnostics).
    pub terms: usize,
}

/// kaseifu's D2D prediction, taken from the document level of Discovery.
///
/// The steps mirror `discovery::discover_with` exactly
/// (`src/discovery/mod.rs:68-85`): the same term extraction, the same search
/// boundary signature, the same per-document scoring, and the same
/// self-exclusion. Only the return point differs: this stops before the folder
/// aggregation, because a folder ranking is not a document ranking.
pub fn predict_kaseifu<F>(input: &Path, corpus: &Corpus, search: F) -> Result<Prediction>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    predict_kaseifu_with_limit(input, corpus, search, super::DEFAULT_CANDIDATE_K)
}

/// Which terms Kaseifu Discovery searches with in the benchmark.
///
/// [`DiscoveryTermSource::Metadata`] is the product behaviour: the same file
/// name and metadata terms the app builds. [`DiscoveryTermSource::Body`]
/// replaces only the term source with the document's `<TEXT>` body; the search,
/// the containment test and the document ranking stay the product machinery, so
/// a hit is still not a body-only ranking result.
///
/// This is a benchmark variant of an experiment (issue #47), not a product
/// option: `crate::discovery::extract_terms` is untouched.
///
/// Issue #51 adds [`Self::BodySanitized`] beside [`Self::Body`] instead of
/// changing it: the reviewed normalization rule is a separate variant, so the
/// first body rule stays measurable and the product default is untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryTermSource {
    Metadata,
    Body,
    BodySanitized,
}

impl DiscoveryTermSource {
    pub fn parse(text: &str) -> Result<Self> {
        match text.to_ascii_lowercase().as_str() {
            "metadata" => Ok(Self::Metadata),
            "body" => Ok(Self::Body),
            "body-sanitized" => Ok(Self::BodySanitized),
            other => anyhow::bail!(
                "unknown discovery term source: {other} (expected metadata, body or body-sanitized)"
            ),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Body => "body",
            Self::BodySanitized => "body-sanitized",
        }
    }

    /// Whether the terms come from the document body. Both body variants share
    /// the empty-term rule and the recorded information source.
    pub fn uses_body(self) -> bool {
        matches!(self, Self::Body | Self::BodySanitized)
    }
}

/// Information source recorded for the benchmark-only body-term variant. The
/// search and the document ranking stay the product machinery; only the query
/// terms change, so a hit is not a body-only ranking result.
pub const KASEIFU_BODY_INFORMATION_SOURCE: &str = "kaseifu Discovery with document body terms: top body tokens from the existing Spotlight body query builder searched with the product Discovery search; document score from file name and extension";

/// Replacement for the last fixed constraint when the body variant runs: the
/// generic line says kaseifu has no body-text query terms, which is false here.
pub const KASEIFU_BODY_CONSTRAINT: &str = "this run sources kaseifu Discovery query terms from the document body, while its document score still uses file name and extension; a hit is therefore not a body-only ranking result";

/// Information source recorded for the sanitized body variant (issue #51). Same
/// search, same document score; only the term rule differs from
/// [`KASEIFU_BODY_INFORMATION_SOURCE`].
pub const KASEIFU_BODY_SANITIZED_INFORMATION_SOURCE: &str = "kaseifu Discovery with sanitized document body terms: markup removed, NFKC + lowercase, Unicode-aware tokens, English stopwords dropped, top body tokens searched with the product Discovery search; document score from file name and extension";

/// Constraint line for the sanitized body variant: the generic line is false
/// here for the same reason as [`KASEIFU_BODY_CONSTRAINT`].
pub const KASEIFU_BODY_SANITIZED_CONSTRAINT: &str = "this run sources kaseifu Discovery query terms from the sanitized document body (markup removed, English stopwords dropped), while its document score still uses file name and extension; a hit is therefore not a body-only ranking result";

/// kaseifu prediction with an explicit candidate limit; the old entry point
/// keeps the historical default.
pub fn predict_kaseifu_with_limit<F>(
    input: &Path,
    corpus: &Corpus,
    search: F,
    candidate_limit: usize,
) -> Result<Prediction>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    predict_kaseifu_with_source(
        input,
        corpus,
        DiscoveryTermSource::Metadata,
        search,
        candidate_limit,
    )
}

/// kaseifu prediction with an explicit term source. Both variants share the
/// search, containment, ranking and self-exclusion code below.
pub fn predict_kaseifu_with_source<F>(
    input: &Path,
    corpus: &Corpus,
    term_source: DiscoveryTermSource,
    search: F,
    candidate_limit: usize,
) -> Result<Prediction>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    let observed = crate::context::builder::build(input)?;
    let normalized: NormalizedFileContext = crate::normalize::normalize_with_options(
        observed,
        &crate::context::image_metadata::MetadataOptions::default(),
    )?;
    let terms = match term_source {
        DiscoveryTermSource::Metadata => {
            let raw_terms = crate::discovery::extract_terms(&normalized);
            crate::discovery::normalize_terms(&raw_terms)
        }
        DiscoveryTermSource::Body => discovery_body_terms(&normalized.target.path)?,
        DiscoveryTermSource::BodySanitized => {
            discovery_body_sanitized_terms(&normalized.target.path)?
        }
    };
    // A body that yields no terms is an empty prediction, not a reason to fall
    // back to the metadata terms: that would mix the two variants.
    if term_source.uses_body() && terms.is_empty() {
        return Ok(Prediction::default());
    }
    // The hit window is enforced inside `find_similar_files_with` through the
    // search closure's limit (the product passes MAX_SPOTLIGHT_HITS there).
    let files = crate::discovery::find_similar_files_with(
        &terms,
        &normalized.target.filename,
        normalized.target.extension.as_deref(),
        &normalized.target.path,
        &normalized.parent_directory,
        search,
    )?;
    let candidates: Vec<SimilarFile> = corpus_candidates(files, corpus);
    let ranked = rank_documents(candidates);
    let source_doc_id = corpus.doc_id_of_path(input).map(str::to_string);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut ranked_ids: Vec<String> = ranked
        .iter()
        .filter_map(|file| corpus.doc_id_of_path(&file.path).map(str::to_string))
        .filter(|doc_id| {
            Some(doc_id.as_str()) != source_doc_id.as_deref() && seen.insert(doc_id.clone())
        })
        .collect();
    let candidate_count = ranked_ids.len();
    let doc_id = ranked_ids.first().cloned();
    ranked_ids.truncate(candidate_limit);
    Ok(Prediction {
        doc_id,
        candidates: ranked_ids,
        candidate_count,
        terms: terms.len(),
    })
}

/// Search terms from a document's `<TEXT>` body, reusing the existing body
/// query builder (top tokens, ties alphabetical).
pub fn discovery_body_terms(path: &Path) -> Result<Vec<String>> {
    let Some(body) = corpus_document_body(path)? else {
        return Ok(Vec::new());
    };
    Ok(spotlight_query(&body)
        .split_whitespace()
        .map(str::to_string)
        .collect())
}

/// Search terms from a document's `<TEXT>` body under the reviewed
/// normalization rule (issue #51). The body is read by the same extractor as
/// [`discovery_body_terms`]; only the token and term rule differs.
pub fn discovery_body_sanitized_terms(path: &Path) -> Result<Vec<String>> {
    let Some(body) = corpus_document_body(path)? else {
        return Ok(Vec::new());
    };
    Ok(sanitized_body_terms(&body))
}

/// The decided body-query rule (issue #51): markup removed, NFKC + lowercase,
/// Unicode-aware tokens, English stopwords dropped, then the top 20 distinct
/// terms by frequency with alphabetical ties.
///
/// The reasons and the rejected alternatives are recorded in
/// `documents/plans/dev/20261201b-discovery-body-term-normalization.md`. A body
/// with fewer than 20 eligible terms yields a shorter query, and a body with
/// none yields an empty one; nothing falls back to file name or metadata terms.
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

/// SGML markup removed from body text (issue #51).
///
/// A tag-shaped span is `<`, an optional `/`, `!` or `?`, an ASCII letter, any
/// run without `<` or `>`, and the closing `>`. A comment is a span of its own
/// (`<!--` … `-->`), because it does not have that shape. An entity-shaped span
/// is `&`, two to ten ASCII alphanumerics or `#`, and `;`. Every removed span
/// becomes one space, so a tag between two words can never join them.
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

/// English function words dropped from a sanitized body query (issue #51).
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

/// Keep only documents of this corpus, without the input document itself.
///
/// The containment test is the isolation guarantee of the request (section 6):
/// a hit is only evidence when, after normalization, it lives inside the
/// corpus.
fn corpus_candidates(files: Vec<SimilarFile>, corpus: &Corpus) -> Vec<SimilarFile> {
    let root = corpus.root();
    files
        .into_iter()
        .filter(|file| super::is_inside(root, &file.path))
        .filter(|file| corpus.doc_id_of_path(&file.path).is_some())
        .collect()
}

/// Document order: score descending, then older evidence, then path.
///
/// This is the ordering rule the product already uses for directories
/// (`src/discovery/candidates.rs:89-101`) applied to documents. No score is
/// recomputed and nothing is reweighted; the sort is the only thing this
/// harness defines, because Discovery returns documents in `mdfind` order.
pub fn rank_documents(mut files: Vec<SimilarFile>) -> Vec<SimilarFile> {
    files.sort_by(|a, b| {
        b.similarity_score
            .partial_cmp(&a.similarity_score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| mtime_key(a).cmp(&mtime_key(b)))
            .then_with(|| a.path.cmp(&b.path))
    });
    files
}

fn mtime_key(file: &SimilarFile) -> i64 {
    file.modified_at
        .as_ref()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .map(|time| time.timestamp())
        .unwrap_or(i64::MAX)
}

/// BM25 parameters. The request asks for a standard implementation; these are
/// the standard defaults (k1 = 1.2, b = 0.75), documented in the plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bm25Params {
    pub k1: f64,
    pub b: f64,
}

impl Default for Bm25Params {
    fn default() -> Self {
        Self { k1: 1.2, b: 0.75 }
    }
}

/// In-memory inverted index over the scattered corpus.
pub struct Bm25Index {
    doc_ids: Vec<String>,
    lengths: Vec<u32>,
    postings: BTreeMap<String, Vec<(u32, u32)>>,
    avgdl: f64,
    params: Bm25Params,
    indexed_docs: usize,
}

impl Bm25Index {
    /// Read and index the corpus. `max_docs` bounds the index (0 = all).
    pub fn build(corpus: &Corpus, max_docs: usize, params: Bm25Params) -> Result<Self> {
        let mut postings: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
        let mut lengths: Vec<u32> = Vec::new();
        let mut doc_ids: Vec<String> = Vec::new();
        let limit = if max_docs == 0 {
            corpus.len()
        } else {
            max_docs.min(corpus.len())
        };
        for doc in corpus.docs().iter().take(limit) {
            let text = read_corpus_text(&doc.path)?;
            let tokens = tokenize(&text);
            let index = doc_ids.len() as u32;
            lengths.push(tokens.len() as u32);
            doc_ids.push(doc.doc_id.clone());
            let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
            for token in &tokens {
                *counts.entry(token.as_str()).or_insert(0) += 1;
            }
            for (token, count) in counts {
                postings
                    .entry(token.to_string())
                    .or_default()
                    .push((index, count));
            }
        }
        let total: u64 = lengths.iter().map(|length| u64::from(*length)).sum();
        let avgdl = if lengths.is_empty() {
            0.0
        } else {
            total as f64 / lengths.len() as f64
        };
        Ok(Self {
            indexed_docs: doc_ids.len(),
            doc_ids,
            lengths,
            postings,
            avgdl,
            params,
        })
    }

    pub fn indexed_docs(&self) -> usize {
        self.indexed_docs
    }

    pub fn terms(&self) -> usize {
        self.postings.len()
    }

    /// Top-1 by BM25 score over the query document's own body terms.
    pub fn predict(&self, source_doc_id: &str, corpus: &Corpus) -> Prediction {
        self.predict_with_limit(source_doc_id, corpus, super::DEFAULT_CANDIDATE_K)
    }

    /// This scorer's order over a frozen shortlist (issue #44).
    ///
    /// The scores are the ones the full ranking uses; only the candidate set is
    /// restricted. The full ranking is materialised to rank a 20-document
    /// shortlist, which costs about what `predict_with_limit` already costs per
    /// input. That is acceptable for an offline comparison, and it avoids a
    /// second scoring loop that could drift from the published numbers.
    pub fn rank_shortlist(
        &self,
        source_doc_id: &str,
        corpus: &Corpus,
        shortlist: &[String],
    ) -> Vec<String> {
        let full = self.predict_with_limit(source_doc_id, corpus, usize::MAX);
        rank_by_full_order(&full.candidates, shortlist)
    }

    /// Restrict the prediction to the frozen shortlist (issue #44).
    ///
    /// The result keeps every offered document, in this scorer's order, so the
    /// caller can compare lists position by position.
    pub fn predict_shortlist(
        &self,
        source_doc_id: &str,
        corpus: &Corpus,
        shortlist: &[&DocRef],
        candidate_limit: usize,
    ) -> Prediction {
        predict_over_shortlist(
            |ids| self.rank_shortlist(source_doc_id, corpus, ids),
            shortlist,
            candidate_limit,
        )
    }

    /// Ranked positive BM25 candidates, truncated to `candidate_limit`.
    pub fn predict_with_limit(
        &self,
        source_doc_id: &str,
        corpus: &Corpus,
        candidate_limit: usize,
    ) -> Prediction {
        let Some(source) = corpus.doc_id_of(source_doc_id) else {
            return Prediction::default();
        };
        let Ok(text) = read_corpus_text(&source.path) else {
            return Prediction::default();
        };
        let mut query: BTreeSet<String> = BTreeSet::new();
        for token in tokenize(&text) {
            query.insert(token);
        }
        let mut scores: BTreeMap<u32, f64> = BTreeMap::new();
        let total = self.doc_ids.len() as f64;
        for term in &query {
            let Some(postings) = self.postings.get(term) else {
                continue;
            };
            let document_frequency = postings.len() as f64;
            let idf = (1.0 + (total - document_frequency + 0.5) / (document_frequency + 0.5)).ln();
            for (index, frequency) in postings {
                let length = f64::from(self.lengths[*index as usize]);
                let denominator = f64::from(*frequency)
                    + self.params.k1 * (1.0 - self.params.b + self.params.b * length / self.avgdl);
                if denominator <= 0.0 {
                    continue;
                }
                let score = idf * (f64::from(*frequency) * (self.params.k1 + 1.0)) / denominator;
                *scores.entry(*index).or_insert(0.0) += score;
            }
        }

        let mut ranked: Vec<(f64, &str)> = scores
            .into_iter()
            .filter_map(|(index, score)| {
                let doc_id = self.doc_ids[index as usize].as_str();
                (score > 0.0 && doc_id != source_doc_id).then_some((score, doc_id))
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(b.1))
        });
        let candidate_count = ranked.len();
        let doc_id = ranked.first().map(|(_, doc_id)| doc_id.to_string());
        let candidates = ranked
            .into_iter()
            .take(candidate_limit)
            .map(|(_, doc_id)| doc_id.to_string())
            .collect();
        Prediction {
            doc_id,
            candidates,
            candidate_count,
            terms: query.len(),
        }
    }
}

/// Decoding note recorded in the report for body-reading systems.
pub const BODY_DECODING: &str = "body text read as UTF-8 with invalid bytes replaced";

/// Read a corpus document as lossy UTF-8. The corpus is byte-preserving SGML
/// and is not guaranteed to be valid UTF-8; invalid bytes become U+FFFD while
/// the source file is never modified.
pub fn read_corpus_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("cannot read corpus document {}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Opening `<TEXT>` tag of a TREC SGML document (matched case-insensitively).
const OPEN_TEXT_TAG: &str = "<text>";

/// Closing `</TEXT>` tag (matched case-insensitively).
const CLOSE_TEXT_TAG: &str = "</text>";

/// Body text of a TREC SGML document: the contents of every `<TEXT>` section.
///
/// The scan is case-insensitive and deterministic (source order). What the
/// guarantee actually is, since a comment that promises more than the code does
/// is how a reviewed payload stops matching its description (issue #40):
///
/// - Text **outside** every `<TEXT>` section is never returned, so a `<DOCNO>`
///   or a `<HEADLINE>` that sits beside `<TEXT>` (the FT shape) cannot leak in.
/// - Text **inside** a `<TEXT>` section is returned as written, including inner
///   markup: a collection that nests `<HEADLINE>`, `<TITLE>` or `<P>` inside
///   `<TEXT>` keeps those tags in the body. Nothing is stripped, decoded or
///   normalised, so what travels is exactly what the file says.
/// - Sections end at the first `</TEXT>` after their open tag. A nested
///   `<TEXT>` is therefore not tracked: the outer section stops at the inner
///   close tag, and the remainder of the outer section is treated as outside
///   any section and dropped.
/// - An unclosed trailing `<TEXT>` is excluded, so a malformed document degrades
///   to "no body" rather than sending wrapper markup or a truncated body.
///
/// Multiple closed sections are trimmed, empty ones dropped, and the rest joined
/// with a blank line.
///
/// `None` means "no body": the caller keeps that request metadata-only. Section
/// content is not normalised beyond trimming: inner markup such as `<P>` is
/// kept, and the only decoding change is [`read_corpus_text`]'s lossy UTF-8
/// handling (invalid bytes become U+FFFD; the source file is untouched).
///
/// Excluding inner markup (or the docno a collection repeats inside `<TEXT>`)
/// would change what a reviewed payload carries, so it is a separate decision
/// rather than a quiet edit here.
pub fn trec_text_body(text: &str) -> Option<String> {
    // `to_ascii_lowercase` only rewrites ASCII bytes, so every offset found in
    // the lowered copy is a valid byte offset in `text`.
    let lower = text.to_ascii_lowercase();
    let mut sections: Vec<&str> = Vec::new();
    let mut cursor = 0usize;
    while let Some(open) = lower[cursor..].find(OPEN_TEXT_TAG).map(|at| cursor + at) {
        let content_start = open + OPEN_TEXT_TAG.len();
        let Some(close) = lower[content_start..]
            .find(CLOSE_TEXT_TAG)
            .map(|at| content_start + at)
        else {
            break;
        };
        let section = text[content_start..close].trim();
        if !section.is_empty() {
            sections.push(section);
        }
        cursor = close + CLOSE_TEXT_TAG.len();
    }
    (!sections.is_empty()).then(|| sections.join("\n\n"))
}

/// `<TEXT>` body of one corpus document, or `None` when it has none.
///
/// The file is read through [`read_corpus_text`] (lossy UTF-8: invalid bytes
/// become U+FFFD, the source file is never modified), so the body matches what
/// the body-reading systems see and a document with non-UTF-8 bytes still
/// yields a body.
pub fn corpus_document_body(path: &Path) -> Result<Option<String>> {
    Ok(trec_text_body(&read_corpus_text(path)?))
}

/// Split on anything that is not an ASCII alphanumeric and lowercase it.
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_lowercase())
        .collect()
}

/// In-memory TF-IDF cosine index over the scattered corpus.
pub struct TfIdfIndex {
    doc_ids: Vec<String>,
    postings: BTreeMap<String, Vec<(u32, u32)>>,
    doc_norms: Vec<f64>,
    indexed_docs: usize,
}

impl TfIdfIndex {
    /// Read and index the corpus. `max_docs` is the same guard as BM25
    /// (0 = every document).
    pub fn build(corpus: &Corpus, max_docs: usize) -> Result<Self> {
        let limit = if max_docs == 0 {
            corpus.len()
        } else {
            max_docs.min(corpus.len())
        };
        let mut doc_ids: Vec<String> = Vec::new();
        let mut postings: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
        for doc in corpus.docs().iter().take(limit) {
            let text = read_corpus_text(&doc.path)?;
            let index = doc_ids.len() as u32;
            let mut term_counts: BTreeMap<String, u32> = BTreeMap::new();
            for token in tokenize(&text) {
                *term_counts.entry(token).or_insert(0) += 1;
            }
            doc_ids.push(doc.doc_id.clone());
            for (term, count) in term_counts {
                postings.entry(term).or_default().push((index, count));
            }
        }
        let total = doc_ids.len() as f64;
        let mut norms_sq = vec![0.0f64; doc_ids.len()];
        for entries in postings.values() {
            let frequency = entries.len() as f64;
            let weight = ((total + 1.0) / (frequency + 1.0)).ln() + 1.0;
            for (index, tf) in entries {
                let value = f64::from(*tf) * weight;
                norms_sq[*index as usize] += value * value;
            }
        }
        let doc_norms = norms_sq.into_iter().map(f64::sqrt).collect();
        Ok(Self {
            indexed_docs: doc_ids.len(),
            doc_ids,
            postings,
            doc_norms,
        })
    }

    pub fn indexed_docs(&self) -> usize {
        self.indexed_docs
    }

    pub fn terms(&self) -> usize {
        self.postings.len()
    }

    /// Ranked positive cosine candidates, truncated to `candidate_limit`.
    pub fn predict(&self, source_doc_id: &str, corpus: &Corpus) -> Prediction {
        self.predict_with_limit(source_doc_id, corpus, super::DEFAULT_CANDIDATE_K)
    }

    /// This scorer's order over a frozen shortlist (issue #44); see
    /// [`Bm25Index::rank_shortlist`] for the cost note.
    pub fn rank_shortlist(
        &self,
        source_doc_id: &str,
        corpus: &Corpus,
        shortlist: &[String],
    ) -> Vec<String> {
        let full = self.predict_with_limit(source_doc_id, corpus, usize::MAX);
        rank_by_full_order(&full.candidates, shortlist)
    }

    /// Restrict the prediction to the frozen shortlist (issue #44); see
    /// [`Bm25Index::predict_shortlist`].
    pub fn predict_shortlist(
        &self,
        source_doc_id: &str,
        corpus: &Corpus,
        shortlist: &[&DocRef],
        candidate_limit: usize,
    ) -> Prediction {
        predict_over_shortlist(
            |ids| self.rank_shortlist(source_doc_id, corpus, ids),
            shortlist,
            candidate_limit,
        )
    }

    pub fn predict_with_limit(
        &self,
        source_doc_id: &str,
        corpus: &Corpus,
        candidate_limit: usize,
    ) -> Prediction {
        let Some(source) = corpus.doc_id_of(source_doc_id) else {
            return Prediction::default();
        };
        let Ok(text) = read_corpus_text(&source.path) else {
            return Prediction::default();
        };
        let mut query_counts: BTreeMap<String, u32> = BTreeMap::new();
        for token in tokenize(&text) {
            *query_counts.entry(token).or_insert(0) += 1;
        }
        let mut query_norm_sq = 0.0f64;
        for (term, count) in &query_counts {
            if let Some(entries) = self.postings.get(term) {
                let frequency = entries.len() as f64;
                let idf = ((self.doc_ids.len() as f64 + 1.0) / (frequency + 1.0)).ln() + 1.0;
                let value = f64::from(*count) * idf;
                query_norm_sq += value * value;
            }
        }
        let query_norm = query_norm_sq.sqrt();
        if query_norm == 0.0 {
            return Prediction::default();
        }
        let mut dot = vec![0.0f64; self.doc_ids.len()];
        for (term, count) in &query_counts {
            let Some(entries) = self.postings.get(term) else {
                continue;
            };
            let frequency = entries.len() as f64;
            let idf = ((self.doc_ids.len() as f64 + 1.0) / (frequency + 1.0)).ln() + 1.0;
            let query_weight = f64::from(*count) * idf;
            for (index, tf) in entries {
                dot[*index as usize] += query_weight * f64::from(*tf) * idf;
            }
        }
        let mut ranked: Vec<(f64, &str)> = Vec::new();
        for (index, value) in dot.into_iter().enumerate() {
            let doc_norm = self.doc_norms[index];
            if value <= 0.0 || doc_norm == 0.0 {
                continue;
            }
            let doc_id = self.doc_ids[index].as_str();
            if doc_id == source_doc_id {
                continue;
            }
            ranked.push((value / (query_norm * doc_norm), doc_id));
        }
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(b.1))
        });
        let candidate_count = ranked.len();
        let doc_id = ranked.first().map(|(_, doc_id)| doc_id.to_string());
        let candidates = ranked
            .into_iter()
            .take(candidate_limit)
            .map(|(_, doc_id)| doc_id.to_string())
            .collect();
        Prediction {
            doc_id,
            candidates,
            candidate_count,
            terms: query_counts.len(),
        }
    }
}

/// One candidate-list normalization: the canonical ids, plus the counts that
/// say how much of the offered list had to be dropped to get them (issue #32).
///
/// The counts are aggregate only and carry no per-document content: a report can
/// say "three repeats were dropped" but never which document repeated. The ids
/// stay in `doc_ids`, which the payload and the shortlist consume but no report
/// serializes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CanonicalCandidates {
    /// The canonical list: what the payload offers and the rerank resolves
    /// `C01..` against.
    pub doc_ids: Vec<String>,
    /// Entries dropped because they were the input document itself.
    pub dropped_source: usize,
    /// Entries dropped because an earlier entry already had the same id,
    /// including an earlier entry that was itself dropped.
    pub dropped_duplicates: usize,
    /// Entries dropped because the corpus does not hold the id.
    pub dropped_unknown: usize,
}

/// The one canonical candidate list every consumer uses (issues #32, #44).
///
/// The Jev payload, the Jev rerank shortlist and the same-candidate comparison
/// all have to be about the *same* documents in the *same* positions, so the
/// rules live here once instead of once per consumer:
///
/// - the order is the offered (Spotlight / manifest) order;
/// - the source document is never its own candidate;
/// - an id the corpus does not hold is dropped rather than offered;
/// - a repeated id keeps its first position only;
/// - at most `limit` ids remain.
///
/// Returning doc ids (not basenames) keeps the positional mapping `C01..`
/// honest: position *i* of this list is the document the model's `C{i+1:02}`
/// names, which is what a duplicate used to break.
///
/// The counting is part of this single pass rather than a second walk of the same
/// list: an entry is counted under the first rule that drops it, so the counts
/// and the list cannot disagree. Entries past `limit` are not counted, because
/// the cap ends the walk — the counts describe the entries the builder examined.
pub fn select_canonical_candidates(
    corpus: &Corpus,
    source_doc_id: &str,
    offered: &[String],
    limit: usize,
) -> CanonicalCandidates {
    let mut selection = CanonicalCandidates::default();
    if limit == 0 {
        return selection;
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for doc_id in offered {
        if doc_id == source_doc_id {
            selection.dropped_source += 1;
            continue;
        }
        if !seen.insert(doc_id.as_str()) {
            selection.dropped_duplicates += 1;
            continue;
        }
        if corpus.doc_id_of(doc_id).is_none() {
            selection.dropped_unknown += 1;
            continue;
        }
        selection.doc_ids.push(doc_id.clone());
        if selection.doc_ids.len() >= limit {
            break;
        }
    }
    selection
}

/// [`select_canonical_candidates`] for a caller that only needs the list.
pub fn canonical_candidates(
    corpus: &Corpus,
    source_doc_id: &str,
    offered: &[String],
    limit: usize,
) -> Vec<String> {
    select_canonical_candidates(corpus, source_doc_id, offered, limit).doc_ids
}

/// The corpus documents of a canonical list, in the same order.
///
/// A caller that already holds a [`CanonicalCandidates`] uses this instead of
/// filtering the list a second time.
pub fn canonical_docs<'a>(corpus: &'a Corpus, doc_ids: &[String]) -> Vec<&'a DocRef> {
    doc_ids
        .iter()
        .filter_map(|doc_id| corpus.doc_id_of(doc_id))
        .collect()
}

/// The frozen candidate list of one input as corpus documents, for a scorer that
/// has to rank exactly the list another system produced (issue #44).
///
/// It applies the same filter as the Jev payload ([`canonical_candidates`] with
/// the file-choice cap), so a `--shortlist` run and the Jev rerank see the same
/// documents in the same positions.
pub fn canonical_shortlist<'a>(
    corpus: &'a Corpus,
    source_doc_id: &str,
    offered: &[String],
) -> Vec<&'a DocRef> {
    canonical_docs(
        corpus,
        &canonical_candidates(corpus, source_doc_id, offered, FILE_CHOICE_MAX_CANDIDATES),
    )
}

/// The file-name spellings a file-choice payload offers, in the same order as
/// [`canonical_candidates`].
///
/// A corpus document without a file name falls back to its doc id so a position
/// is never silently missing.
pub fn canonical_basenames(corpus: &Corpus, doc_ids: &[String]) -> Vec<String> {
    doc_ids
        .iter()
        .map(|doc_id| {
            corpus
                .doc_id_of(doc_id)
                .and_then(|doc| doc.path.file_name())
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| doc_id.clone())
        })
        .collect()
}

/// Rank a frozen shortlist by one local scorer (issue #44).
///
/// The shortlist is the canonical candidate list of one input, so a comparison
/// asks "which of *these* documents does this scorer put first" rather than
/// letting the scorer bring its own candidates. The traits keep that explicit:
/// each implementation may only reorder the list it is given.
pub trait ShortlistRanker {
    /// The shortlist in this scorer's order. Must be a permutation of `shortlist`.
    fn rank(&self, source_doc_id: &str, corpus: &Corpus, shortlist: &[String]) -> Vec<String>;
}

/// Spotlight's own order: the shortlist is already what it returned, so a
/// reranker that is Spotlight itself changes nothing.
pub struct SpotlightOrder;

impl ShortlistRanker for Bm25Index {
    fn rank(&self, source_doc_id: &str, corpus: &Corpus, shortlist: &[String]) -> Vec<String> {
        self.rank_shortlist(source_doc_id, corpus, shortlist)
    }
}

impl ShortlistRanker for TfIdfIndex {
    fn rank(&self, source_doc_id: &str, corpus: &Corpus, shortlist: &[String]) -> Vec<String> {
        self.rank_shortlist(source_doc_id, corpus, shortlist)
    }
}

impl ShortlistRanker for SpotlightOrder {
    fn rank(&self, _source_doc_id: &str, _corpus: &Corpus, shortlist: &[String]) -> Vec<String> {
        shortlist.to_vec()
    }
}

/// Rank `shortlist` by the positions it holds in a full ranking.
///
/// A shortlist document the scorer did not rank (score 0, or excluded) keeps its
/// shortlist position after every ranked one, so the result is always a
/// permutation of the input and the caller can compare lists position by
/// position.
pub fn rank_by_full_order(full_ranking: &[String], shortlist: &[String]) -> Vec<String> {
    let mut position: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, doc_id) in full_ranking.iter().enumerate() {
        position.entry(doc_id.as_str()).or_insert(index);
    }
    let mut ordered: Vec<(Option<usize>, usize, &String)> = shortlist
        .iter()
        .enumerate()
        .map(|(order, doc_id)| (position.get(doc_id.as_str()).copied(), order, doc_id))
        .collect();
    ordered.sort_by(|a, b| match (a.0, b.0) {
        (Some(left), Some(right)) => left.cmp(&right).then_with(|| a.1.cmp(&b.1)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.1.cmp(&b.1),
    });
    ordered
        .into_iter()
        .map(|(_, _, doc_id)| doc_id.clone())
        .collect()
}

/// Build a prediction from a scorer's order over a frozen shortlist.
///
/// `rank` receives the offered doc ids and must return a permutation of them,
/// so the prediction never adds or drops a document (issue #44). The first
/// element is the top-1; `candidates` is that same order truncated to the
/// candidate cap; `candidate_count` is the shortlist size, zero scores included.
fn predict_over_shortlist<F>(rank: F, shortlist: &[&DocRef], candidate_limit: usize) -> Prediction
where
    F: FnOnce(&[String]) -> Vec<String>,
{
    if shortlist.is_empty() {
        return Prediction::default();
    }
    let offered: Vec<String> = shortlist.iter().map(|doc| doc.doc_id.clone()).collect();
    let ordered = rank(&offered);
    let candidate_count = offered.len();
    let doc_id = ordered.first().cloned();
    let candidates = ordered.into_iter().take(candidate_limit).collect();
    Prediction {
        doc_id,
        candidates,
        candidate_count,
        terms: 0,
    }
}

/// Number of body terms used as a standalone Spotlight query.
pub const SPOTLIGHT_QUERY_TERMS: usize = 20;
/// Bounded full hit window requested from the Spotlight search. The candidate
/// list is truncated later; this window keeps `candidate_count` a
/// pre-truncation count, like BM25, TF-IDF and kaseifu.
pub const SPOTLIGHT_SEARCH_HITS: usize = 10_000;

/// Deterministic body query: top token counts, ties alphabetical.
pub fn spotlight_query(text: &str) -> String {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for token in tokenize(text) {
        *counts.entry(token).or_insert(0) += 1;
    }
    top_terms(counts).join(" ")
}

/// Term selection shared by both body variants: count descending, then the term
/// in `str` order (UTF-8 byte order, which is code point order for valid UTF-8),
/// then the 20-term cap. One rule for both variants keeps their ordering
/// comparable, which is what the #51 comparison needs.
fn top_terms(counts: BTreeMap<String, u32>) -> Vec<String> {
    let mut ranked: Vec<(u32, String)> = counts
        .into_iter()
        .map(|(term, count)| (count, term))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .take(SPOTLIGHT_QUERY_TERMS)
        .map(|(_, term)| term)
        .collect()
}

/// Standalone Spotlight: search with deterministic body terms, map the
/// returned paths to corpus ids in the order the search returned them.
pub fn predict_spotlight<F>(
    corpus: &Corpus,
    source_doc_id: &str,
    candidate_limit: usize,
    search: F,
) -> Result<Prediction>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    let Some(source) = corpus.doc_id_of(source_doc_id) else {
        return Ok(Prediction::default());
    };
    let Ok(text) = read_corpus_text(&source.path) else {
        return Ok(Prediction::default());
    };
    let query = spotlight_query(&text);
    if query.is_empty() {
        return Ok(Prediction::default());
    }
    let hits = search(&query, SPOTLIGHT_SEARCH_HITS)?;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut ranked: Vec<String> = Vec::new();
    for hit in hits {
        let path = Path::new(&hit);
        if !super::is_inside(corpus.root(), path) {
            continue;
        }
        let Some(doc_id) = corpus.doc_id_of_path(path) else {
            continue;
        };
        if doc_id == source_doc_id || !seen.insert(doc_id.to_string()) {
            continue;
        }
        ranked.push(doc_id.to_string());
    }
    let candidate_count = ranked.len();
    let doc_id = ranked.first().cloned();
    ranked.truncate(candidate_limit);
    Ok(Prediction {
        doc_id,
        candidates: ranked,
        candidate_count,
        terms: query.split_whitespace().count(),
    })
}

/// File type sent for every file-choice target (all corpus files are `.txt`).
pub const JEV_FILE_TYPE: &str = "text/plain";

/// Jev rerank outcome for one input: the model's choice plus the full choice
/// distribution. The choice is a positional candidate id (`C01`...) or `NONE`;
/// `None` means the model returned no usable choice.
#[derive(Debug, Clone, Default)]
pub struct JevRerank {
    pub choice: Option<String>,
    pub probabilities: BTreeMap<String, f64>,
    /// Reported input tokens, when usage telemetry was available.
    pub input_tokens: Option<u64>,
}

/// Jev file-choice rerank over a fixed Spotlight candidate set.
///
/// `offered` is the Spotlight order (full paths are never sent: only
/// basenames reach the model). The first [`FILE_CHOICE_MAX_CANDIDATES`]
/// documents after input-exclusion and deduplication are offered; the
/// rerank closure maps the file-choice context to a choice plus
/// probabilities. The model's explicit non-NONE choice is the top-1
/// answer, as the Choice API contract names the selection the answer; the
/// remaining candidates follow probability descending with ties broken by
/// the offered (Spotlight) order. Because at most 20 candidates exist,
/// recall@K for K > 20 is identical to recall@20 by construction, and a
/// non-empty prediction always has `doc_id` as its first candidate, so
/// hit@1 equals recall@1 whenever candidate K >= 1.
///
/// `NONE` (or no choice) is a no-result decision, not an error: the
/// prediction is empty but `candidate_count` still records the offered
/// set size. An unknown choice id or probability key is an error.
///
/// The model's explicit non-NONE choice, as the offered document id, or
/// `None` for `NONE`/absent choices. Validation above guarantees a
/// non-NONE choice names an offered position.
fn choice_doc_id(
    choice: Option<&str>,
    positional: &[String],
    shortlist: &[&DocRef],
) -> Option<String> {
    let id = choice.filter(|id| *id != "NONE")?;
    let index = positional.iter().position(|candidate| candidate == id)?;
    shortlist.get(index).map(|doc| doc.doc_id.clone())
}
pub fn predict_jev_rerank(
    corpus: &Corpus,
    source_doc_id: &str,
    candidate_limit: usize,
    offered: &[String],
    rerank: &dyn Fn(&DecisionContext) -> Result<JevRerank>,
) -> Result<Prediction> {
    // One builder for the payload and for this rerank (issue #32): the offered
    // set is exactly what the model was shown, so its `C01..` positions resolve
    // to the same documents here as they do in `jev_live_inputs`.
    let doc_ids = canonical_candidates(corpus, source_doc_id, offered, FILE_CHOICE_MAX_CANDIDATES);
    if doc_ids.is_empty() {
        return Ok(Prediction::default());
    }
    let shortlist: Vec<&DocRef> = doc_ids
        .iter()
        .filter_map(|doc_id| corpus.doc_id_of(doc_id))
        .collect();
    let Some(source) = corpus.doc_id_of(source_doc_id) else {
        return Ok(Prediction::default());
    };
    let target_name = source
        .path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| source.doc_id.clone());
    let extension = source
        .path
        .extension()
        .map(|ext| ext.to_string_lossy().to_string());
    let basenames: Vec<String> = canonical_basenames(corpus, &doc_ids);
    let context = DecisionContext::from_file_choice(
        target_name,
        extension,
        Some(JEV_FILE_TYPE.to_string()),
        &basenames,
    );
    let outcome = rerank(&context)?;
    let positional: Vec<String> = (1..=shortlist.len())
        .map(|index| format!("C{index:02}"))
        .collect();
    if let Some(choice) = outcome.choice.as_deref()
        && choice != "NONE"
        && !positional.contains(&choice.to_string())
    {
        anyhow::bail!("jev returned an unoffered choice: {choice}");
    }
    for key in outcome.probabilities.keys() {
        if key != "NONE" && !positional.contains(key) {
            anyhow::bail!("jev returned probabilities for an unoffered choice: {key}");
        }
    }
    let mut ranked: Vec<(f64, usize)> = positional
        .iter()
        .enumerate()
        .map(|(order, id)| (outcome.probabilities.get(id).copied().unwrap_or(0.0), order))
        .collect();
    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    let candidate_count = shortlist.len();
    let mut ordered: Vec<String> = ranked
        .into_iter()
        .map(|(_, order)| shortlist[order].doc_id.clone())
        .collect();
    // The explicit choice is the top-1 answer; it moves ahead of the
    // probability order while the rest keep their ranked relative order.
    // `doc_id` is therefore always the first candidate when present.
    if let Some(top) = choice_doc_id(outcome.choice.as_deref(), &positional, &shortlist) {
        ordered.retain(|doc_id| doc_id != &top);
        ordered.insert(0, top);
    }
    let is_none = outcome
        .choice
        .as_deref()
        .is_none_or(|choice| choice == "NONE");
    if is_none {
        return Ok(Prediction {
            doc_id: None,
            candidates: Vec::new(),
            candidate_count,
            terms: candidate_count,
        });
    }
    let doc_id = ordered.first().cloned();
    let candidates = ordered.into_iter().take(candidate_limit).collect();
    Ok(Prediction {
        doc_id,
        candidates,
        candidate_count,
        terms: candidate_count,
    })
}

/// Seeded Random baseline: one uniform choice over the other corpus documents.
///
/// The stream is keyed by the source doc id, so the choice does not depend on
/// the order inputs are visited in.
pub fn predict_random(corpus: &Corpus, source_doc_id: &str, seed: u64) -> Prediction {
    let pool: Vec<&str> = corpus
        .docs()
        .iter()
        .map(|doc| doc.doc_id.as_str())
        .filter(|doc_id| *doc_id != source_doc_id)
        .collect();
    if pool.is_empty() {
        return Prediction::default();
    }
    let mut rng = keyed_rng(seed, source_doc_id);
    let index = rng.next_below(pool.len());
    let candidate = pool[index].to_string();
    Prediction {
        doc_id: Some(candidate.clone()),
        candidates: vec![candidate],
        candidate_count: 1,
        terms: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn similar(path: &str, score: f64, modified: Option<&str>) -> SimilarFile {
        SimilarFile {
            path: PathBuf::from(path),
            parent_directory: String::new(),
            matched_terms: Vec::new(),
            similarity_score: score,
            filename_similarity: score,
            token_similarity: score,
            extension_match: 1.0,
            modified_at: modified.map(str::to_string),
        }
    }

    #[test]
    fn system_parsing_is_strict() {
        assert_eq!(System::parse("kaseifu").unwrap(), System::Kaseifu);
        assert_eq!(System::parse("BM25").unwrap(), System::Bm25);
        assert_eq!(System::parse("tfidf").unwrap(), System::TfIdf);
        assert_eq!(System::parse("Spotlight").unwrap(), System::Spotlight);
        assert_eq!(System::parse("random").unwrap(), System::Random);
        assert!(System::parse("oracle").is_err());
        assert_eq!(System::Random.as_str(), "random");
        assert_eq!(System::TfIdf.index_name(), "tfidf-cosine");
        assert_eq!(System::Spotlight.index_name(), "spotlight-mdfind-order");
        assert!(System::Kaseifu.requires_spotlight_gate());
        assert!(System::Spotlight.requires_spotlight_gate());
        assert!(!System::Bm25.requires_spotlight_gate());
        assert!(!System::TfIdf.requires_spotlight_gate());
        assert!(!System::Random.requires_spotlight_gate());
    }

    #[test]
    fn document_ranking_is_score_then_age_then_path() {
        let ranked = rank_documents(vec![
            similar("/c/b.txt", 0.50, Some("2020-01-01T00:00:00Z")),
            similar("/c/a.txt", 0.50, Some("2019-01-01T00:00:00Z")),
            similar("/c/z.txt", 0.90, Some("2021-01-01T00:00:00Z")),
            similar("/c/c.txt", 0.50, None),
        ]);
        let order: Vec<String> = ranked
            .iter()
            .map(|file| file.path.to_string_lossy().to_string())
            .collect();
        assert_eq!(
            order,
            vec!["/c/z.txt", "/c/a.txt", "/c/b.txt", "/c/c.txt"],
            "highest score first, then older, then path, then missing date last"
        );
    }

    #[test]
    fn tokenizer_is_ascii_alphanumeric_lowercase() {
        assert_eq!(tokenize("Hello, World! 42\n"), vec!["hello", "world", "42"]);
        assert!(tokenize("...").is_empty());
    }

    /// Issue #32 / #44: the canonical list is what both the payload and the
    /// rerank see, so a duplicate or an unknown id cannot shift a position.
    #[test]
    fn canonical_candidates_are_manifest_order_deduped_and_capped() {
        let manifest = test_manifest("");
        let corpus = Corpus::from_manifest(&manifest);

        let offered = vec![
            "DOC-002".to_string(),
            "DOC-002".to_string(), // repeat: keeps the first position only
            "DOC-001".to_string(), // the source: never its own candidate
            "DOC-999".to_string(), // not in the corpus: dropped, not counted
            "DOC-003".to_string(),
        ];
        assert_eq!(
            canonical_candidates(&corpus, "DOC-001", &offered, 20),
            vec!["DOC-002".to_string(), "DOC-003".to_string()]
        );

        // The cap applies after the other rules, so a duplicate cannot use up a
        // slot that a real candidate would have taken.
        assert_eq!(
            canonical_candidates(&corpus, "DOC-001", &offered, 1),
            vec!["DOC-002".to_string()]
        );

        // A list with nothing usable is empty rather than an error.
        assert!(canonical_candidates(&corpus, "DOC-001", &["DOC-001".to_string()], 20).is_empty());
        assert!(canonical_candidates(&corpus, "DOC-001", &[], 20).is_empty());
    }

    /// Issue #32: the same pass that builds the list counts what it dropped, so
    /// a run can record that its sidecar was normalized without naming a
    /// document. An entry is counted under the first rule that drops it.
    #[test]
    fn canonical_candidates_count_what_they_drop() {
        let manifest = test_manifest("");
        let corpus = Corpus::from_manifest(&manifest);
        let offered = vec![
            "DOC-002".to_string(),
            "DOC-002".to_string(), // repeat of the first position
            "DOC-001".to_string(), // the source document
            "DOC-001".to_string(), // the source again: still a source drop
            "DOC-999".to_string(), // not in the corpus
            "DOC-999".to_string(), // repeat of an entry that was already dropped
            "DOC-003".to_string(),
        ];

        let selection = select_canonical_candidates(&corpus, "DOC-001", &offered, 20);
        assert_eq!(
            selection.doc_ids,
            vec!["DOC-002".to_string(), "DOC-003".to_string()],
            "the canonical list is unchanged by counting it"
        );
        assert_eq!(selection.dropped_duplicates, 2);
        assert_eq!(selection.dropped_unknown, 1);
        assert_eq!(selection.dropped_source, 2);

        // A sidecar that agrees with the corpus reports nothing dropped.
        let clean = select_canonical_candidates(
            &corpus,
            "DOC-001",
            &["DOC-002".to_string(), "DOC-003".to_string()],
            20,
        );
        assert_eq!(
            clean,
            CanonicalCandidates {
                doc_ids: vec!["DOC-002".to_string(), "DOC-003".to_string()],
                ..CanonicalCandidates::default()
            }
        );

        // The cap ends the walk, so an entry it never reaches is not a drop: the
        // counts describe the entries the builder examined.
        let capped = select_canonical_candidates(&corpus, "DOC-001", &offered, 1);
        assert_eq!(capped.doc_ids, vec!["DOC-002".to_string()]);
        assert_eq!(
            (
                capped.dropped_duplicates,
                capped.dropped_unknown,
                capped.dropped_source
            ),
            (0, 0, 0),
            "the cap stops before the repeat, the source and the unknown id"
        );

        // A list that normalizes to nothing still explains itself.
        let nothing = select_canonical_candidates(&corpus, "DOC-001", &["DOC-001".to_string()], 20);
        assert!(nothing.doc_ids.is_empty());
        assert_eq!(nothing.dropped_source, 1);
    }

    /// The cap the payload actually uses: 25 offered documents keep the first
    /// 20 in order, and the cap is counted after the other rules.
    #[test]
    fn canonical_candidates_honours_the_file_choice_cap() {
        let mut manifest = test_manifest("");
        manifest.files = (1..=25)
            .map(|index| super::super::scatter::ScatterFile {
                doc_id: format!("DOC-{index:03}"),
                relative_path: format!("f{index}.txt"),
                sha256: "x".to_string(),
                bytes: 1,
                mtime_unix: 0,
            })
            .collect();
        let corpus = Corpus::from_manifest(&manifest);
        let offered: Vec<String> = (1..=25).map(|index| format!("DOC-{index:03}")).collect();

        let built = canonical_candidates(
            &corpus,
            "DOC-001",
            &offered,
            crate::classifier::jev::FILE_CHOICE_MAX_CANDIDATES,
        );
        assert_eq!(built.len(), 20, "the payload never offers more than 20");
        assert_eq!(built.first().map(String::as_str), Some("DOC-002"));
        assert_eq!(built.last().map(String::as_str), Some("DOC-021"));

        assert!(canonical_candidates(&corpus, "DOC-001", &offered, 0).is_empty());
    }

    /// The file-name spellings line up position for position with the ids.
    #[test]
    fn canonical_basenames_follow_the_same_positions() {
        let manifest = test_manifest("");
        let corpus = Corpus::from_manifest(&manifest);
        let ids = canonical_candidates(
            &corpus,
            "DOC-001",
            &[
                "DOC-003".to_string(),
                "DOC-002".to_string(),
                "DOC-002".to_string(),
            ],
            20,
        );
        assert_eq!(ids, vec!["DOC-003".to_string(), "DOC-002".to_string()]);
        assert_eq!(
            canonical_basenames(&corpus, &ids),
            vec!["f3.txt".to_string(), "f2.txt".to_string()]
        );
    }

    /// Issue #44: a ranker only ever reorders the list it is given, and every
    /// element comes back exactly once.
    #[test]
    fn a_shortlist_ranking_is_a_permutation_and_keeps_unranked_last() {
        let shortlist = vec![
            "DOC-3".to_string(),
            "DOC-1".to_string(),
            "DOC-2".to_string(),
        ];
        assert_eq!(
            rank_by_full_order(&["DOC-2".to_string(), "DOC-3".to_string()], &shortlist),
            vec![
                "DOC-2".to_string(),
                "DOC-3".to_string(),
                "DOC-1".to_string()
            ],
            "ranked first in score order, then the unranked in shortlist order"
        );
        assert_eq!(
            rank_by_full_order(&[], &shortlist),
            shortlist,
            "nothing ranked: the shortlist order is kept"
        );

        let mut sorted = rank_by_full_order(
            &[
                "DOC-1".to_string(),
                "DOC-2".to_string(),
                "DOC-3".to_string(),
            ],
            &shortlist,
        );
        sorted.sort();
        let mut expected = shortlist.clone();
        expected.sort();
        assert_eq!(sorted, expected, "no document is added or lost");
    }

    /// Spotlight's own order is the shortlist order: a comparison baseline.
    #[test]
    fn spotlight_order_returns_the_shortlist_unchanged() {
        let manifest = test_manifest("");
        let corpus = Corpus::from_manifest(&manifest);
        let shortlist = vec!["DOC-002".to_string(), "DOC-001".to_string()];
        assert_eq!(
            SpotlightOrder.rank("DOC-003", &corpus, &shortlist),
            shortlist
        );
    }

    #[test]
    fn random_is_seeded_and_excludes_the_source() {
        let manifest = test_manifest("");
        let corpus = Corpus::from_manifest(&manifest);
        let first = predict_random(&corpus, "DOC-001", 42);
        let second = predict_random(&corpus, "DOC-001", 42);
        let other = predict_random(&corpus, "DOC-001", 43);
        assert_eq!(first, second);
        assert_ne!(first.doc_id, other.doc_id);
        assert_ne!(first.doc_id.as_deref(), Some("DOC-001"));
        assert_eq!(
            first.candidate_count, 1,
            "Random returns exactly one positive candidate, not the whole pool"
        );
        assert_eq!(first.candidates, vec![first.doc_id.clone().unwrap()]);
    }

    fn test_manifest(root: &str) -> ScatterManifest {
        ScatterManifest {
            benchmark: "test".to_string(),
            algorithm: "test".to_string(),
            strategy: "flat".to_string(),
            seed: 42,
            directory_count: 1,
            filename_strategy: "test".to_string(),
            timestamp_strategy: "fixed".to_string(),
            fixed_mtime_unix: 0,
            birthtime_settable: false,
            birthtime_note: String::new(),
            birthtime_observed_unix: None,
            root: root.to_string(),
            selector: "test".to_string(),
            files: (1..=3)
                .map(|index| super::super::scatter::ScatterFile {
                    doc_id: format!("DOC-{index:03}"),
                    relative_path: format!("f{index}.txt"),
                    sha256: "x".to_string(),
                    bytes: 1,
                    mtime_unix: 0,
                })
                .collect(),
            missing_doc_ids: Vec::new(),
            total_bytes: 3,
            tree_sha256: "x".to_string(),
            manifest_sha256: "x".to_string(),
        }
    }

    #[test]
    fn corpus_lookup_survives_symlinked_spellings() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-corpus-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "body\n").unwrap();
        let manifest = test_manifest(&dir.to_string_lossy());
        let corpus = Corpus::from_manifest(&manifest);
        assert_eq!(corpus.len(), 3);
        let direct = dir.join("f1.txt");
        assert_eq!(corpus.doc_id_of_path(&direct), Some("DOC-001"));
        let indirect = dir.join(".").join("f1.txt");
        assert_eq!(corpus.doc_id_of_path(&indirect), Some("DOC-001"));
        assert_eq!(corpus.doc_id_of_path(Path::new("/elsewhere/f1.txt")), None);
        assert!(corpus.doc_id_of("DOC-002").is_some());
        assert_eq!(corpus.paths_for(&["DOC-002".to_string()]).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn trec_body_reads_every_text_section_case_insensitively() {
        let doc = "<DOC>\n<DOCNO>FT-1</DOCNO>\n<HEADLINE>head words</HEADLINE>\n\
                   <Text>alpha beta</Text>\n<text>gamma\n\ndelta</text>\n</DOC>\n";
        assert_eq!(
            trec_text_body(doc).as_deref(),
            Some("alpha beta\n\ngamma\n\ndelta"),
            "sections keep source order and never include the docno or headline"
        );
    }

    #[test]
    fn trec_body_has_a_safe_value_for_missing_empty_and_unclosed_tags() {
        assert_eq!(trec_text_body("<DOC>\n<DOCNO>X</DOCNO>\n</DOC>\n"), None);
        assert_eq!(trec_text_body("<DOC>\n<TEXT>\n \n</TEXT>\n</DOC>"), None);
        assert_eq!(trec_text_body("<DOC>\n<TEXT>\nunclosed body\n"), None);
        assert_eq!(
            trec_text_body("<TEXT>first</TEXT>\n<TEXT>second").as_deref(),
            Some("first"),
            "a closed section is kept; the unclosed tail is not guessed"
        );
        assert_eq!(trec_text_body("plain text without tags"), None);
    }

    /// Issue #40: the guarantee is "outside a closed `<TEXT>` is never
    /// returned", not "no markup is returned". These two shapes pin what
    /// actually happens so a future edit cannot widen the comment again.
    #[test]
    fn trec_body_keeps_inner_markup_and_a_nested_text_stops_at_the_inner_close() {
        assert_eq!(
            trec_text_body("<DOC>\n<DOCNO>FT911-1</DOCNO>\n<HEADLINE>a son</HEADLINE>\n<TEXT>body</TEXT>\n</DOC>")
                .as_deref(),
            Some("body"),
            "the headline sits beside <TEXT>, so it stays out"
        );
        assert_eq!(
            trec_text_body(
                "<DOC>\n<TEXT>\n<HEADLINE>a son</HEADLINE>\n<P>body</P>\n</TEXT>\n</DOC>"
            )
            .as_deref(),
            Some("<HEADLINE>a son</HEADLINE>\n<P>body</P>"),
            "inner markup is returned as written"
        );
        assert_eq!(
            trec_text_body("<TEXT>outer<TEXT>inner</TEXT>tail</TEXT>").as_deref(),
            Some("outer<TEXT>inner"),
            "a nested <TEXT> is not tracked: the outer section ends at the inner close"
        );
        assert_eq!(
            trec_text_body("<TEXT>outer<TEXT>inner</TEXT>tail</TEXT>\n<TEXT>second</TEXT>")
                .as_deref(),
            Some("outer<TEXT>inner\n\nsecond"),
            "the dropped outer tail is not sent, and the next section is kept"
        );
    }

    #[test]
    fn corpus_document_body_replaces_invalid_utf8_bytes() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-lossy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lossy.txt");
        std::fs::write(&path, b"<DOC>\n<TEXT>alpha \xFF beta</TEXT>\n</DOC>\n").unwrap();
        assert_eq!(
            corpus_document_body(&path).unwrap().as_deref(),
            Some("alpha \u{fffd} beta"),
            "invalid UTF-8 becomes U+FFFD, never a lost body"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corpus_document_body_reads_the_file_and_reports_absence() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-body-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let with_body = dir.join("with.txt");
        std::fs::write(&with_body, "<DOC>\n<TEXT>alpha body</TEXT>\n</DOC>\n").unwrap();
        assert_eq!(
            corpus_document_body(&with_body).unwrap().as_deref(),
            Some("alpha body")
        );
        let without = dir.join("without.txt");
        std::fs::write(&without, "<DOC>\n<DOCNO>X</DOCNO>\n</DOC>\n").unwrap();
        assert_eq!(corpus_document_body(&without).unwrap(), None);
        assert!(corpus_document_body(&dir.join("missing.txt")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Issue #47: the body variant takes its terms from the document text, so a
    /// name that carries no content word cannot hide the body, and the same
    /// document always yields the same terms.
    #[test]
    fn discovery_body_terms_come_from_the_body_and_are_deterministic() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-dterms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("DOCNO-1.txt");
        std::fs::write(
            &file,
            "<DOC>\n<TEXT>harbour lantern harbour tide lantern harbour</TEXT>\n</DOC>\n",
        )
        .unwrap();
        let first = discovery_body_terms(&file).unwrap();
        assert!(!first.is_empty(), "the body must yield terms");
        assert!(
            first.iter().all(|term| !term.contains("docno")),
            "the file name is not a term source here: {first:?}"
        );
        assert_eq!(first, discovery_body_terms(&file).unwrap(), "deterministic");
        let without = dir.join("empty.txt");
        std::fs::write(&without, "<DOC>\n<DOCNO>X</DOCNO>\n</DOC>\n").unwrap();
        assert!(discovery_body_terms(&without).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Issue #51: the sanitized variant is a distinct term source, so both body
    /// rules and the product default stay selectable and named apart.
    #[test]
    fn discovery_term_sources_parse_and_name_themselves() {
        assert_eq!(
            DiscoveryTermSource::parse("body-sanitized").unwrap(),
            DiscoveryTermSource::BodySanitized
        );
        assert_eq!(
            DiscoveryTermSource::parse("BODY-SANITIZED").unwrap(),
            DiscoveryTermSource::BodySanitized,
            "the flag value is case-insensitive, like the other sources"
        );
        assert_eq!(
            DiscoveryTermSource::parse("body").unwrap(),
            DiscoveryTermSource::Body,
            "the first body rule keeps its own value"
        );
        assert_eq!(
            DiscoveryTermSource::BodySanitized.as_str(),
            "body-sanitized"
        );
        assert_eq!(DiscoveryTermSource::Body.as_str(), "body");
        assert_eq!(DiscoveryTermSource::Metadata.as_str(), "metadata");
        assert!(!DiscoveryTermSource::Metadata.uses_body());
        assert!(DiscoveryTermSource::Body.uses_body());
        assert!(DiscoveryTermSource::BodySanitized.uses_body());
        let error = DiscoveryTermSource::parse("body-clean").unwrap_err();
        assert!(
            error.to_string().contains("body-sanitized"),
            "the error names the accepted values: {error}"
        );
    }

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

    /// Issue #51, the pinned fixtures: punctuation, SGML tags inside `<TEXT>`
    /// (nested and tag-like text), entities, comments and stopwords. Each row
    /// states the exact terms and the order the rule must produce.
    #[test]
    fn sanitized_body_query_pins_markup_stopword_and_punctuation_fixtures() {
        let cases: [(&str, &str, &[&str]); 8] = [
            (
                "punctuation separates only",
                "Harbour, lantern; tide! Harbour (lantern) tide? harbour -- lantern.",
                &["harbour", "lantern", "tide"],
            ),
            (
                "nested SGML tags inside TEXT",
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
    fn sanitized_body_query_pins_unicode_and_mixed_script_fixtures() {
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
    fn sanitized_body_query_is_empty_when_no_term_is_eligible() {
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
    fn sanitized_body_query_caps_at_twenty_terms_without_padding() {
        let short = sanitized_body_terms("lantern lantern tide harbour");
        assert_eq!(
            short,
            vec!["lantern", "harbour", "tide"],
            "three eligible terms stay three: no padding to 20"
        );
        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu \
                    xi omicron pi rho sigma tau upsilon phi chi psi omega";
        let terms = sanitized_body_terms(long);
        assert_eq!(terms.len(), SPOTLIGHT_QUERY_TERMS);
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
        assert!(terms.len() <= SPOTLIGHT_QUERY_TERMS);
    }

    /// Issue #51: the file-level path reads `<TEXT>`, drops the markup and the
    /// stopwords inside it, and never falls back to file name or metadata terms
    /// when the body has nothing eligible.
    #[test]
    fn sanitized_body_terms_read_text_and_never_fall_back() {
        let dir =
            std::env::temp_dir().join(format!("kaseifu-bench-sdterms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("f1.txt");
        std::fs::write(
            &file,
            "<DOC>\n<DOCNO>DOCNO-9</DOCNO>\n<TEXT>\n<HEADLINE>lantern tide</HEADLINE>\n\
             <P>the harbour lantern the</P>\n</TEXT>\n</DOC>\n",
        )
        .unwrap();
        let terms = discovery_body_sanitized_terms(&file).unwrap();
        assert_eq!(terms, vec!["lantern", "harbour", "tide"]);
        for absent in ["docno", "headline", "the", "f1", "txt"] {
            assert!(
                !terms.iter().any(|term| term == absent),
                "{absent} is not a term: {terms:?}"
            );
        }
        assert_eq!(
            terms,
            discovery_body_sanitized_terms(&file).unwrap(),
            "deterministic"
        );

        let stopwords_only = dir.join("f2.txt");
        std::fs::write(
            &stopwords_only,
            "<DOC>\n<TEXT>the of and the</TEXT>\n</DOC>\n",
        )
        .unwrap();
        assert!(
            discovery_body_sanitized_terms(&stopwords_only)
                .unwrap()
                .is_empty()
        );
        let no_text = dir.join("f3.txt");
        std::fs::write(&no_text, "<DOC>\n<DOCNO>DOCNO-9</DOCNO>\n</DOC>\n").unwrap();
        assert!(discovery_body_sanitized_terms(&no_text).unwrap().is_empty());

        // The empty-term rule is the shared one: an empty body is an empty
        // prediction, and the search is never called with metadata terms.
        std::fs::write(&file, "<DOC>\n<TEXT>the of and the</TEXT>\n</DOC>\n").unwrap();
        let corpus = Corpus::from_manifest(&test_manifest(&dir.to_string_lossy()));
        let prediction = predict_kaseifu_with_source(
            &file,
            &corpus,
            DiscoveryTermSource::BodySanitized,
            |_, _| panic!("no search: an empty body query must not fall back"),
            10,
        )
        .unwrap();
        assert_eq!(prediction, Prediction::default());
        assert_eq!(prediction.terms, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Issue #51, the part of the comparison that needs no Spotlight index: the
    /// two body variants agree on a body that needs no sanitization and differ
    /// exactly where the rule acts. It is an equivalence check, not a result.
    #[test]
    fn body_and_sanitized_variants_agree_only_on_clean_bodies() {
        let clean = "harbour lantern harbour tide lantern harbour";
        let body_terms: Vec<String> = spotlight_query(clean)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        assert_eq!(body_terms, sanitized_body_terms(clean));

        let dirty = "<HEADLINE>The harbour</HEADLINE> the the lantern";
        let body_terms: Vec<String> = spotlight_query(dirty)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        assert!(
            body_terms.iter().any(|term| term == "the"),
            "the first body rule keeps stopwords: {body_terms:?}"
        );
        assert!(
            body_terms.iter().any(|term| term == "headline"),
            "the first body rule keeps tag names: {body_terms:?}"
        );
        assert_eq!(sanitized_body_terms(dirty), vec!["harbour", "lantern"]);
    }

    #[test]
    fn bm25_indexes_and_prefers_the_body_overlap() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-bm25-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "apple banana cherry\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "apple banana\n").unwrap();
        std::fs::write(dir.join("f3.txt"), "zebra yak xylophone\n").unwrap();
        let mut manifest = test_manifest(&dir.to_string_lossy());
        manifest.files[1].relative_path = "f2.txt".to_string();
        let corpus = Corpus::from_manifest(&manifest);
        let index = Bm25Index::build(&corpus, 0, Bm25Params::default()).unwrap();
        assert_eq!(index.indexed_docs(), 3);
        assert!(index.terms() > 0);
        let prediction = index.predict("DOC-002", &corpus);
        assert_eq!(prediction.doc_id.as_deref(), Some("DOC-001"));
        assert!(prediction.candidate_count >= 1);
        assert_eq!(prediction.doc_id, prediction.candidates.first().cloned());
        let limited = index.predict_with_limit("DOC-002", &corpus, 1);
        assert_eq!(limited.candidate_count, prediction.candidate_count);
        assert_eq!(limited.candidates.len(), 1);
        assert_eq!(limited.doc_id, limited.candidates.first().cloned());
        // Deterministic: same index, same corpus, same answer.
        assert_eq!(prediction, index.predict("DOC-002", &corpus));
        // An unknown source yields nothing rather than a fabricated answer.
        assert_eq!(index.predict("DOC-999", &corpus), Prediction::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bm25_candidates_are_truncated_and_tied_by_id() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-bm25k-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "alpha\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "alpha\n").unwrap();
        std::fs::write(dir.join("f3.txt"), "alpha\n").unwrap();
        let manifest = test_manifest(&dir.to_string_lossy());
        let corpus = Corpus::from_manifest(&manifest);
        let index = Bm25Index::build(&corpus, 0, Bm25Params::default()).unwrap();
        let prediction = index.predict_with_limit("DOC-002", &corpus, 1);
        assert_eq!(prediction.candidate_count, 2);
        assert_eq!(prediction.candidates, vec!["DOC-001"]);
        assert_eq!(prediction.doc_id.as_deref(), Some("DOC-001"));
        let full = index.predict_with_limit("DOC-002", &corpus, 10);
        assert_eq!(full.candidates, vec!["DOC-001", "DOC-003"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tfidf_ranks_by_body_overlap_and_truncates() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-tfidf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "alpha shared\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "alpha\n").unwrap();
        std::fs::write(dir.join("f3.txt"), "alpha shared\n").unwrap();
        let manifest = test_manifest(&dir.to_string_lossy());
        let corpus = Corpus::from_manifest(&manifest);
        let index = TfIdfIndex::build(&corpus, 0).unwrap();
        assert_eq!(index.indexed_docs(), 3);
        assert!(index.terms() > 0);
        let prediction = index.predict_with_limit("DOC-002", &corpus, 10);
        assert_eq!(prediction.candidate_count, 2);
        assert_eq!(prediction.candidates, vec!["DOC-001", "DOC-003"]);
        assert_eq!(prediction.doc_id.as_deref(), Some("DOC-001"));
        let limited = index.predict_with_limit("DOC-002", &corpus, 1);
        assert_eq!(limited.candidate_count, 2);
        assert_eq!(limited.candidates, vec!["DOC-001"]);
        std::fs::write(dir.join("f2.txt"), "\n").unwrap();
        assert_eq!(index.predict("DOC-002", &corpus), Prediction::default());
        assert_eq!(index.predict("DOC-999", &corpus), Prediction::default());
        let empty = TfIdfIndex::build(&corpus, 1).unwrap();
        assert_eq!(empty.indexed_docs(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_utf8_corpus_documents_are_read_lossily() {
        // A different directory name from `corpus_document_body_replaces_invalid_utf8_bytes`:
        // both used `kaseifu-bench-lossy-<pid>`, so whichever test ran second
        // deleted the other's fixture and the suite failed intermittently
        // (found while verifying #36/#38/#40).
        let dir =
            std::env::temp_dir().join(format!("kaseifu-bench-lossy-corpus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), b"alpha beta\n").unwrap();
        std::fs::write(dir.join("f2.txt"), b"alpha \xff beta\n").unwrap();
        std::fs::write(dir.join("f3.txt"), b"zulu\n").unwrap();
        assert_eq!(
            read_corpus_text(&dir.join("f2.txt")).unwrap(),
            "alpha \u{fffd} beta\n"
        );
        let manifest = test_manifest(&dir.to_string_lossy());
        let corpus = Corpus::from_manifest(&manifest);

        let bm25 = Bm25Index::build(&corpus, 0, Bm25Params::default()).expect("BM25 build");
        let bm25_prediction = bm25.predict_with_limit("DOC-001", &corpus, 10);
        assert_eq!(bm25_prediction.doc_id.as_deref(), Some("DOC-002"));
        assert!(bm25_prediction.candidates.contains(&"DOC-002".to_string()));

        let tfidf = TfIdfIndex::build(&corpus, 0).expect("TF-IDF build");
        let tfidf_prediction = tfidf.predict_with_limit("DOC-001", &corpus, 10);
        assert_eq!(tfidf_prediction.doc_id.as_deref(), Some("DOC-002"));
        assert!(tfidf_prediction.candidates.contains(&"DOC-002".to_string()));

        let target = dir.join("f1.txt").to_string_lossy().to_string();
        let observed = std::cell::RefCell::new(Vec::<(String, usize)>::new());
        let spotlight = predict_spotlight(&corpus, "DOC-002", 10, |query, limit| {
            observed.borrow_mut().push((query.to_string(), limit));
            Ok(vec![target.clone()])
        })
        .expect("Spotlight prediction");
        assert_eq!(spotlight.candidates, vec!["DOC-001"]);
        let observed = observed.borrow();
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].1, SPOTLIGHT_SEARCH_HITS);
        assert!(observed[0].0.contains("alpha"));
        assert!(observed[0].0.contains("beta"));

        assert!(System::Bm25.information_source().contains(BODY_DECODING));
        assert!(System::TfIdf.information_source().contains(BODY_DECODING));
        assert!(
            System::Spotlight
                .information_source()
                .contains(BODY_DECODING)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn spotlight_query_and_order_are_deterministic() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-spot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "alpha alpha beta\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "delta\n").unwrap();
        std::fs::write(dir.join("f3.txt"), "epsilon\n").unwrap();
        let manifest = test_manifest(&dir.to_string_lossy());
        let corpus = Corpus::from_manifest(&manifest);
        let f1 = dir.join("f1.txt").to_string_lossy().to_string();
        let f2 = dir.join("f2.txt").to_string_lossy().to_string();
        let f3 = dir.join("f3.txt").to_string_lossy().to_string();
        let outside = "/tmp/not-the-corpus/hit.txt".to_string();
        let observed = std::cell::RefCell::new(Vec::<(String, usize)>::new());
        let prediction = predict_spotlight(&corpus, "DOC-001", 5, |query, limit| {
            observed.borrow_mut().push((query.to_string(), limit));
            Ok(vec![
                f3.clone(),
                f1.clone(),
                outside.clone(),
                f3.clone(),
                f2.clone(),
            ])
        })
        .unwrap();
        assert_eq!(prediction.candidates, vec!["DOC-003", "DOC-002"]);
        assert_eq!(prediction.candidate_count, 2);
        assert_eq!(prediction.doc_id.as_deref(), Some("DOC-003"));
        assert_eq!(prediction.terms, 2);
        let observed = observed.borrow();
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].0, "alpha beta");
        assert_eq!(observed[0].1, SPOTLIGHT_SEARCH_HITS);
        let limited = predict_spotlight(&corpus, "DOC-001", 1, |_query, _limit| {
            Ok(vec![f3.clone(), f2.clone()])
        })
        .unwrap();
        assert_eq!(limited.candidate_count, 2);
        assert_eq!(limited.candidates, vec!["DOC-003"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn spotlight_candidate_count_is_pre_truncation() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-spotk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut manifest = test_manifest(&dir.to_string_lossy());
        for index in 4..=6 {
            let relative_path = format!("f{index}.txt");
            std::fs::write(dir.join(&relative_path), "alpha\n").unwrap();
            manifest.files.push(super::super::scatter::ScatterFile {
                doc_id: format!("DOC-{index:03}"),
                relative_path,
                sha256: "x".to_string(),
                bytes: 1,
                mtime_unix: 0,
            });
            manifest.total_bytes += 1;
        }
        std::fs::write(dir.join("f1.txt"), "alpha beta\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "alpha\n").unwrap();
        std::fs::write(dir.join("f3.txt"), "alpha\n").unwrap();
        let corpus = Corpus::from_manifest(&manifest);
        let hits: Vec<String> = (2..=6)
            .map(|index| {
                dir.join(format!("f{index}.txt"))
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        let prediction = predict_spotlight(&corpus, "DOC-001", 2, |_query, limit| {
            assert_eq!(limit, SPOTLIGHT_SEARCH_HITS);
            Ok(hits.clone())
        })
        .unwrap();
        assert_eq!(prediction.candidate_count, 5);
        assert_eq!(prediction.candidates, vec!["DOC-002", "DOC-003"]);
        assert_eq!(prediction.doc_id, prediction.candidates.first().cloned());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn spotlight_empty_body_and_no_hits_return_empty_candidates() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-spot0-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "   \n").unwrap();
        let manifest = test_manifest(&dir.to_string_lossy());
        let corpus = Corpus::from_manifest(&manifest);
        let called = std::cell::Cell::new(0u32);
        let prediction = predict_spotlight(&corpus, "DOC-001", 10, |_query, _limit| {
            called.set(called.get() + 1);
            Ok(vec![])
        })
        .unwrap();
        assert_eq!(called.get(), 0);
        assert_eq!(prediction, Prediction::default());
        std::fs::write(dir.join("f1.txt"), "alpha\n").unwrap();
        let prediction = predict_spotlight(&corpus, "DOC-001", 10, |_query, _limit| {
            called.set(called.get() + 1);
            Ok(vec![])
        })
        .unwrap();
        assert_eq!(called.get(), 1);
        assert_eq!(prediction.doc_id, None);
        assert!(prediction.candidates.is_empty());
        assert_eq!(prediction.candidate_count, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// Issue #44: BM25 and TF-IDF can score the frozen shortlist, and the order
    /// they return is their own full-ranking order restricted to that list.
    #[test]
    fn local_scorers_reorder_a_frozen_shortlist_without_bringing_their_own() {
        let dir =
            std::env::temp_dir().join(format!("kaseifu-bench-shortlist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "alpha beta gamma\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "alpha alpha alpha\n").unwrap();
        std::fs::write(dir.join("f3.txt"), "zulu\n").unwrap();
        let corpus = Corpus::from_manifest(&test_manifest(&dir.to_string_lossy()));

        let bm25 = Bm25Index::build(&corpus, 0, Bm25Params::default()).unwrap();
        let tfidf = TfIdfIndex::build(&corpus, 0).unwrap();
        // A shortlist in the *wrong* order, as a Spotlight list would arrive.
        let shortlist = vec!["DOC-003".to_string(), "DOC-002".to_string()];

        for ranked in [
            bm25.rank_shortlist("DOC-001", &corpus, &shortlist),
            tfidf.rank_shortlist("DOC-001", &corpus, &shortlist),
        ] {
            assert_eq!(
                ranked,
                vec!["DOC-002".to_string(), "DOC-003".to_string()],
                "DOC-002 shares the query terms, so it comes first"
            );
            let mut sorted = ranked.clone();
            sorted.sort();
            let mut expected = shortlist.clone();
            expected.sort();
            assert_eq!(sorted, expected, "only the given documents are ranked");
        }

        // A shortlist the scorer cannot order keeps its own order.
        let unrelated = vec!["DOC-003".to_string()];
        assert_eq!(
            bm25.rank_shortlist("DOC-001", &corpus, &unrelated),
            unrelated
        );
        assert!(bm25.rank_shortlist("DOC-001", &corpus, &[]).is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bm25_without_overlap_returns_no_candidate() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-bm25n-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f1.txt"), "alpha one\n").unwrap();
        std::fs::write(dir.join("f2.txt"), "zulu two\n").unwrap();
        let mut manifest = test_manifest(&dir.to_string_lossy());
        manifest.files.truncate(2);
        let corpus = Corpus::from_manifest(&manifest);
        let index = Bm25Index::build(&corpus, 0, Bm25Params::default()).unwrap();
        let prediction = index.predict("DOC-001", &corpus);
        assert_eq!(prediction.doc_id, None);
        assert_eq!(prediction.candidate_count, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
