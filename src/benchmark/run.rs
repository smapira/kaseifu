//! Evaluation run: manifest + corpus -> predictions -> Hit@1/recall@K -> JSON/CSV.
//!
//! Nothing here writes to the corpus. The only files this module creates are
//! the run report and its per-input CSV, both under the workspace `runs/`
//! directory.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::gate::IndexReport;
use super::qrels::{D2dManifest, DatasetInfo, ManifestEntry, Qrels};
use super::scatter::ScatterManifest;
use super::systems::{
    Bm25Index, Bm25Params, Corpus, DiscoveryRankOrder, DiscoveryTermSource, DocRef, JevRerank,
    KASEIFU_BODY_CONSTRAINT, KASEIFU_BODY_SANITIZED_CONSTRAINT, KASEIFU_METADATA_ONLY_CONSTRAINT,
    Prediction, System, TfIdfIndex, canonical_candidates, canonical_docs, predict_jev_rerank,
    predict_kaseifu_with_source, predict_random, predict_spotlight,
};
use super::{
    BENCHMARK_ID, CONSTRAINTS, DEFAULT_CANDIDATE_K, MacOsVersion, Toolchain, Workspace,
    ensure_inside, macos_version, now_rfc3339, timestamp_tag, toolchain,
};
use crate::classifier::jev::{FILE_CHOICE_MAX_CANDIDATES, FileChoiceAnswer, JevError};
use crate::models::decision::DecisionContext;

/// One evaluated input, in CSV column order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputResult {
    pub source_doc_id: String,
    /// Empty when the system returned no candidate.
    pub predicted_doc_id: String,
    pub hit: bool,
    pub latency_ms: u64,
    pub candidate_count: usize,
    /// Ranked candidate ids after input exclusion and candidate-K truncation.
    /// Not part of the five-column CSV.
    #[serde(default)]
    pub candidates: Vec<String>,
}

/// Summary statistics recorded for latency and candidate counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Distribution {
    pub mean: f64,
    pub median: f64,
    pub p95: f64,
    pub max: f64,
}

/// Shortlist-restricted metrics. Present only when `--shortlist` is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortlistStats {
    /// SHA-256 of the candidate sidecar that supplied the frozen lists.
    pub sidecar_sha256: String,
    /// Source documents the sidecar holds a list for.
    pub sidecar_inputs: usize,
    /// Evaluated inputs whose canonical shortlist was non-empty.
    pub inputs_with_shortlist: usize,
    /// Inputs whose shortlist contained at least one ground-truth document:
    /// the best Hit@1 a perfect reranker could reach.
    pub inputs_with_shortlist_truth: usize,
    /// Hit@1 over inputs with a non-empty shortlist (0 when none).
    pub hit_at_1_given_shortlist: f64,
    /// `inputs_with_shortlist_truth / evaluated`: the shortlist ceiling.
    pub shortlist_ceiling: f64,
}

/// The four keys the request fixes for `results`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunResults {
    pub evaluated: usize,
    pub hits: usize,
    pub hit_at_1: f64,
    pub coverage: f64,
    /// Mean recall over evaluated inputs, keyed by threshold strings. Only
    /// thresholds <= the requested candidate K are present.
    #[serde(default)]
    pub recall_at_k: BTreeMap<String, f64>,
    /// Present only for a `--shortlist` run, so every other report is
    /// byte-identical to before the option existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortlist: Option<ShortlistStats>,
}

/// The secondary metrics of the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Auxiliary {
    pub no_result_rate: f64,
    pub latency_ms: Distribution,
    pub candidate_count: Distribution,
}

/// How the corpus was laid out, recorded next to the score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScatteringInfo {
    pub strategy: String,
    pub seed: u64,
    pub directory_count: usize,
    pub filename_strategy: String,
    pub timestamp_strategy: String,
}

/// Counts that explain a low coverage without guessing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostics {
    pub inputs: usize,
    pub inputs_with_empty_terms: usize,
    pub inputs_with_zero_candidates: usize,
    pub skipped_missing_input: usize,
    /// Aggregate Jev live-call telemetry (`None` for every other system).
    /// Old reports without this field still parse.
    #[serde(default)]
    pub jev_live: Option<JevLiveStats>,
    /// Query-term statistics for a Kaseifu Discovery run (issue #44): an
    /// explicit `--discovery-terms` run names the rule it pinned, and a run on
    /// the product path names the source its inputs actually took. Every other
    /// system records no block, so its report is byte-identical to before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_terms: Option<DiscoveryTermStats>,
    /// Aggregate normalization of the candidate sidecar this run consumed
    /// (issue #32). `None` for a run that takes no sidecar, so a report from
    /// before the field existed still parses and a run without candidates keeps
    /// its shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_normalization: Option<CandidateNormalization>,
    /// Directly timed body index for a BM25/TF-IDF run (issue #44). `None` for
    /// every other system, so those reports keep their shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_index: Option<BodyIndexStats>,
}

/// The body index a BM25 or TF-IDF run built, measured rather than inferred
/// (issue #44).
///
/// The benchmark instruction asks for index build time measured separately from
/// query latency, and for the index size. Both are recorded here from the build
/// itself: `build_ms` is a timer around the corpus read and index construction
/// (no query work is inside it), and `index_bytes` is the payload the built
/// structure holds. Query latency stays in `auxiliary.latency_ms`, so the two
/// figures are never derived from one another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyIndexStats {
    /// The system whose index this is: `bm25` or `tfidf`.
    pub system: String,
    /// Wall-clock milliseconds spent reading the corpus and building the
    /// index, timed around the build alone.
    pub build_ms: u64,
    /// Documents the index holds (equal to `settings.*.indexed_docs`).
    pub indexed_docs: usize,
    /// Distinct terms in the index.
    pub terms: usize,
    /// Term-document pairs in the postings lists.
    pub postings: usize,
    /// Bytes the index's own fields occupy: term text, posting pairs, the
    /// per-document arrays and the document ids. Counted from the structure's
    /// lengths, not the allocator's capacity, so the same corpus and
    /// `--bm25-max-docs` record the same value. `max RSS` is the separate
    /// process figure.
    pub index_bytes: u64,
}

/// How much of a candidate sidecar the canonical builder had to normalize for
/// one run (issue #32).
///
/// The sidecar is normalized rather than refused — a repeated id keeps one
/// position and an id the corpus does not hold is dropped — so the run records
/// what it dropped instead of doing it silently. Aggregate counts only: a doc
/// id, a basename or a body would be per-document information and stays in the
/// private artifacts.
///
/// A run that consumed a candidate sidecar always records this, with zeros when
/// nothing was dropped. `None` therefore means "this run took no sidecar",
/// which is the distinction a caller needs to read a clean sidecar correctly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateNormalization {
    /// Entries dropped because they repeated an earlier id.
    pub dropped_duplicates: usize,
    /// Entries dropped because the corpus does not hold the id.
    pub dropped_unknown: usize,
    /// Entries dropped because they were the input document itself.
    pub dropped_source: usize,
}

impl CandidateNormalization {
    /// Count one input's normalization.
    pub fn record(&mut self, selection: &super::systems::CanonicalCandidates) {
        self.dropped_duplicates += selection.dropped_duplicates;
        self.dropped_unknown += selection.dropped_unknown;
        self.dropped_source += selection.dropped_source;
    }

    /// Whether the sidecar needed no normalization. Used to keep the operator
    /// summary of a clean run exactly as long as it was.
    pub fn is_clean(&self) -> bool {
        *self == Self::default()
    }
}

/// Query-term statistics for one Kaseifu Discovery run: how many terms
/// Discovery actually searched with, per input (issue #47), and where they came
/// from (issue #44).
///
/// A run with `--discovery-terms` records the rule it pinned. A run on the
/// product path has no single named rule - it takes the target's body when the
/// body yields terms and its file name and metadata when it does not - so its
/// `source` names what the evaluated inputs actually used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryTermStats {
    /// The term source recorded for this run: a pinned rule (`metadata`,
    /// `metadata-sorted`, `metadata-word-filter`, `body`, `body-sanitized`), or,
    /// on the product path, the observed source(s) - `body`,
    /// `name-and-metadata`, or `body+name-and-metadata` when the inputs'
    /// fallback split them.
    pub source: String,
    /// `terms` distribution over the evaluated inputs.
    pub terms: Distribution,
    /// Inputs where Discovery produced no query term at all.
    pub inputs_with_empty_terms: usize,
}

/// Why an answer that arrived still violated the file-choice contract. Only
/// the kind is kept: the choice or key the model returned is untrusted text
/// that can echo a document name or a candidate basename, so the value is
/// never recorded or printed (issue #31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JevInvalidResponseKind {
    /// `choice` is neither `NONE` nor one of the offered positional ids.
    UnofferedChoice,
    /// A `probabilities` key is neither `NONE` nor one of the offered ids.
    UnofferedProbabilityKey,
}

impl JevInvalidResponseKind {
    /// Fixed wording for diagnostics. Never the value the model sent.
    pub fn describe(self) -> &'static str {
        match self {
            Self::UnofferedChoice => "choice outside the offered ids",
            Self::UnofferedProbabilityKey => "probabilities key outside the offered ids",
        }
    }
}

/// Why a live run stopped before the manifest was exhausted. Aggregate only: a
/// fixed vocabulary, never text taken from a response (issue #31). Recorded in
/// [`JevLiveStats::stop_reason`], which a stopped run now persists together with
/// the rows it completed (issue #30).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JevStopReason {
    /// The API rejected our credentials (HTTP 401/403).
    Authentication,
    /// The API rejected the request (other HTTP 4xx).
    Api,
    /// The API failed (HTTP 5xx).
    Server,
    /// The adapter is not configured.
    Configuration,
    /// Three consecutive transport failures.
    TransportFailures,
    /// An answer arrived but violated the file-choice contract.
    InvalidResponse,
}

impl JevStopReason {
    /// The recorded label, identical to the serialized value, so a printed stop
    /// reason and the report field cannot drift apart (issue #30).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authentication => "authentication",
            Self::Api => "api",
            Self::Server => "server",
            Self::Configuration => "configuration",
            Self::TransportFailures => "transport-failures",
            Self::InvalidResponse => "invalid-response",
        }
    }
}

/// Aggregate Jev live-call telemetry: counts and reported usage only, never
/// document bodies, prompts, or credentials. The pilot policy is one HTTP
/// attempt per input with no retries, so attempts always equal requests.
/// Nothing here is capped: request counts, payload bytes and reported tokens
/// are recorded so the projected and actual cost stay visible.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JevLiveStats {
    pub requests: usize,
    /// Calls that produced no valid response at all (network, timeout, DNS).
    /// Three consecutive ones stop the run. Reports written before issue #31
    /// held one `failed` count that mixed both kinds; it reads back here.
    #[serde(default, alias = "failed")]
    pub transport_failures: usize,
    /// Answers that arrived but violated the answer contract (an unoffered
    /// choice or probability key), kept apart from transport failures so the
    /// aggregate says which one happened (issue #31). The run stops on the
    /// first one, so this stays at most one.
    #[serde(default)]
    pub invalid_responses: usize,
    pub none_count: usize,
    /// Eligible inputs whose `<TEXT>` body could not be extracted and were
    /// sent metadata-only. Zero when body inclusion is off.
    #[serde(default)]
    pub inputs_without_body: usize,
    /// Manifest inputs skipped because they had no candidate set: no request
    /// was sent for them and they are not evaluated rows (issue #33). A plan
    /// where every input is like this is refused before any call.
    #[serde(default)]
    pub inputs_without_candidates: usize,
    pub input_tokens_reported: u64,
    /// Conservative token upper bound (one token per payload byte).
    pub token_upper_bound: u64,
    /// Projected spend for the byte upper bound at the approved price.
    pub estimated_spend_usd: f64,
    /// Spend implied by the tokens the API actually reported.
    #[serde(default)]
    pub reported_spend_usd: f64,
    /// Set when the run stopped before the manifest was exhausted; `None` for
    /// a completed run. This is the report's run status as well as the reason:
    /// a reader must not have to infer "stopped" from a log line, and a report
    /// written before issue #30 (no such field) reads back as completed, which
    /// is what it was (a stopped run wrote no report at all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<JevStopReason>,
}

impl JevLiveStats {
    /// Whether the run stopped before the manifest was exhausted. The report
    /// carries partial rows in that case, so a completed run and a stopped one
    /// are never confused (issue #30).
    pub fn is_stopped(&self) -> bool {
        self.stop_reason.is_some()
    }
}

/// One prepared live input: manifest order, file-choice context, and the
/// exact payload byte buffer the live call sends. The dry-run writes this
/// same buffer to disk, so preflight hash/size describe the wire bytes.
#[derive(Clone)]
pub struct JevLiveInput {
    pub source_doc_id: String,
    pub context: DecisionContext,
    pub payload: Vec<u8>,
    pub payload_sha256: String,
}

impl std::fmt::Debug for JevLiveInput {
    /// Redacted: this struct is the one place where a per-document id, the
    /// candidate basenames and the request bytes (including the target body in
    /// body mode) meet. Debug output can reach logs, panic messages and test
    /// failures, and TREC-derived per-document information stays private, so
    /// only aggregate facts are printed: the size and digest of the bytes, the
    /// payload mode, and how many candidates were offered (issue #40).
    ///
    /// The digest is the same one the live call logs, so a line from a run can
    /// still be matched to its Debug output without printing an id.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JevLiveInput")
            .field("source_doc_id", &"<redacted>")
            .field("payload_bytes", &self.payload.len())
            .field("payload_sha256", &self.payload_sha256)
            .field("body_included", &self.body_included())
            .field("candidate_count", &self.context.candidates().len())
            .finish()
    }
}

impl JevLiveInput {
    /// Whether this request carries the target document body.
    pub fn body_included(&self) -> bool {
        self.context.target_body().is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestRef {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorpusInfo {
    pub files: usize,
    pub bytes: u64,
    pub tree_sha256: String,
    pub missing_documents: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotlightRecord {
    pub ready: bool,
    pub checked_at: String,
    pub indexing_enabled: Option<bool>,
    pub mdutil_volume_root: String,
    pub mdutil_data_volume: String,
    pub samples_total: usize,
    pub samples_found_by_name: usize,
    pub samples_found_by_content: usize,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bm25Settings {
    pub k1: f64,
    pub b: f64,
    pub indexed_docs: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TfIdfSettings {
    pub indexed_docs: usize,
    pub max_docs: usize,
    pub tokenizer: String,
}

impl Default for TfIdfSettings {
    fn default() -> Self {
        Self {
            indexed_docs: 0,
            max_docs: 0,
            tokenizer: "ascii-alphanumeric-lowercase".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub seed: u64,
    pub timeout_ms: u64,
    pub max_spotlight_hits: usize,
    pub search_scope: String,
    pub image_metadata_spotlight: bool,
    pub image_metadata_exif_fallback: bool,
    #[serde(default = "default_candidate_k")]
    pub candidate_k: usize,
    #[serde(default)]
    pub gate_required: bool,
    #[serde(default)]
    pub index_name: String,
    pub bm25: Bm25Settings,
    #[serde(default)]
    pub tfidf: TfIdfSettings,
}

fn default_candidate_k() -> usize {
    DEFAULT_CANDIDATE_K
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reproducibility {
    pub kaseifu_commit: String,
    pub kaseifu_commit_dirty: bool,
    pub rust_version: String,
    pub dataset: DatasetInfo,
    pub corpus: CorpusInfo,
    pub manifest: ManifestRef,
    pub macos: MacOsVersion,
    pub spotlight: SpotlightRecord,
    pub settings: Settings,
    pub information_source: String,
    pub started_at: String,
    pub finished_at: String,
    pub timeouts: usize,
}

/// The whole run report (the JSON file written per run).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunReport {
    pub benchmark: String,
    pub metric: String,
    pub system: String,
    pub results: RunResults,
    pub auxiliary: Auxiliary,
    pub scattering: ScatteringInfo,
    pub diagnostics: Diagnostics,
    pub reproducibility: Reproducibility,
    pub constraints: Vec<String>,
}

/// Everything a run needs, passed in so tests can drive it with fixtures.
pub struct RunRequest<'a> {
    pub workspace: &'a Workspace,
    pub manifest: &'a D2dManifest,
    /// File the manifest was read from, recorded in the report.
    pub manifest_path: PathBuf,
    pub scatter: &'a ScatterManifest,
    pub qrels: &'a Qrels,
    pub gate: &'a IndexReport,
    pub system: System,
    pub seed: u64,
    pub bm25: Bm25Params,
    pub bm25_max_docs: usize,
    pub candidate_k: usize,
    pub timeout_ms: u64,
    /// Benchmark-only term source for Kaseifu Discovery (issue #47). `None` is
    /// the product path (the body first, the file name and metadata as its
    /// fallback, since the owner made the #51 body rule the standard); the other
    /// values pin one term rule for the experiment.
    pub discovery_terms: Option<DiscoveryTermSource>,
    /// Document order for the kaseifu document-level exit (issue #47 V4).
    /// [`DiscoveryRankOrder::ScoreMtimePath`] is the order this harness has
    /// always used; the other value is the experiment variant.
    pub discovery_rank: DiscoveryRankOrder,
    /// Timeouts counted by the caller's search, read when the report is built.
    /// `None` when the search does not count them (injected test searches).
    pub timeout_counter: Option<&'a AtomicUsize>,
}

/// Report plus per-input rows.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    pub report: RunReport,
    pub rows: Vec<InputResult>,
}

/// Jev rerank inputs for one evaluation: the fixed Spotlight candidate set
/// per source document plus the rerank closure. `None` means no Jev path;
/// `System::Jev` with `None` is refused rather than silently degraded.
pub struct JevHooks<'a> {
    /// Source doc id -> Spotlight-ordered candidate doc ids (top-20 window).
    pub candidates: &'a BTreeMap<String, Vec<String>>,
    /// Maps a file-choice context to a choice plus probabilities.
    pub rerank: &'a dyn Fn(&DecisionContext) -> Result<JevRerank>,
}

/// A loaded Spotlight candidate sidecar used as a frozen shortlist for
/// BM25/TF-IDF. The map is the same source-doc-id -> ranked-ids shape the Jev
/// rerank consumes; `canonical_candidates` applies the identical filtering.
pub struct ShortlistSource {
    pub candidates: BTreeMap<String, Vec<String>>,
    pub sha256: String,
}

/// Run one system over the frozen manifest.
///
/// The gate is checked here as well as by the caller: a run against an
/// incomplete index is refused, not scored.
pub fn evaluate<F>(request: &RunRequest<'_>, search: F) -> Result<RunOutcome>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    evaluate_with_jev_hooks(request, search, None)
}

/// Evaluation with an optional Jev rerank path. `System::Jev` requires
/// `Some(hooks)`; every other system ignores the hooks.
pub fn evaluate_with_jev_hooks<F>(
    request: &RunRequest<'_>,
    search: F,
    jev: Option<&JevHooks<'_>>,
) -> Result<RunOutcome>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    evaluate_inner(request, search, jev, None)
}

/// Evaluation restricted to a frozen Spotlight shortlist (BM25/TF-IDF only;
/// the CLI rejects every other system before reaching this point).
pub fn evaluate_with_shortlist<F>(
    request: &RunRequest<'_>,
    search: F,
    shortlist: &ShortlistSource,
) -> Result<RunOutcome>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    evaluate_inner(request, search, None, Some(shortlist))
}

fn evaluate_inner<F>(
    request: &RunRequest<'_>,
    search: F,
    jev: Option<&JevHooks<'_>>,
    shortlist: Option<&ShortlistSource>,
) -> Result<RunOutcome>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    if request.candidate_k == 0 {
        anyhow::bail!("candidate-k must be at least 1");
    }
    if request.system.requires_spotlight_gate() && !request.gate.ready {
        anyhow::bail!(
            "refusing to evaluate: the Spotlight index is not ready ({} reason(s)); run check-index first",
            request.gate.reasons.len()
        );
    }
    let started_at = now_rfc3339();
    let corpus = Corpus::from_manifest(request.scatter);
    // Issue #44: the build is timed on its own, so index-build time is a
    // measurement and never a subtraction of query latency from wall time.
    let build_started = Instant::now();
    let body_index = build_body_index_if_needed(request, &corpus)?;
    let body_index_stats = body_index.as_ref().map(|index| BodyIndexStats {
        system: request.system.as_str().to_string(),
        build_ms: build_started.elapsed().as_millis() as u64,
        indexed_docs: index.indexed_docs(),
        terms: index.terms(),
        postings: index.postings(),
        index_bytes: index.index_bytes(),
    });

    let mut tally = EvaluationTally::default();
    let entry_context = EvaluationContext {
        request,
        corpus: &corpus,
        body_index: &body_index,
        search: &search,
        jev,
        shortlist,
    };
    for entry in &request.manifest.entries {
        evaluate_entry(&entry_context, entry, &mut tally)?;
    }

    if tally.rows.is_empty() {
        anyhow::bail!(
            "nothing to evaluate: no manifest input has a file in the corpus ({} skipped). Scatter the corpus first.",
            tally.skipped_missing_input
        );
    }

    let shortlist_stats = shortlist.map(|source| {
        shortlist_stats(
            &tally.rows,
            &tally.shortlist_sizes,
            &tally.shortlist_truth,
            source,
        )
    });
    let recall = recall_at_k(&tally.rows, &tally.truths, request.candidate_k);
    let mut report = build_report(
        request,
        &corpus,
        &body_index,
        tally.rows.clone(),
        ScoreSummary {
            recall,
            shortlist: shortlist_stats,
        },
        RunCounts {
            skipped_missing_input: tally.skipped_missing_input,
            inputs_with_empty_terms: tally.inputs_with_empty_terms,
            term_counts: tally.term_counts,
            term_sources: tally.term_sources,
            body_index: body_index_stats,
        },
        Timestamps {
            started_at,
            finished_at: now_rfc3339(),
        },
    );
    // A `--shortlist` run consumes a candidate sidecar too, so it records the
    // same normalization counts as a live Jev run; every other system keeps the
    // field absent (issue #32).
    if shortlist.is_some() {
        report.diagnostics.candidate_normalization = Some(tally.normalization);
    }
    Ok(RunOutcome {
        report,
        rows: tally.rows,
    })
}

/// The per-run values every manifest entry shares. `evaluate_entry` only reads
/// these and writes into the tally, so the loop body stays a sequence of steps
/// instead of a nest of conditions.
struct EvaluationContext<'a, F> {
    request: &'a RunRequest<'a>,
    corpus: &'a Corpus,
    body_index: &'a Option<BodyIndex>,
    search: &'a F,
    jev: Option<&'a JevHooks<'a>>,
    shortlist: Option<&'a ShortlistSource>,
}

/// Running totals for one evaluation pass. The report is built from these once
/// every input has been read, so a skipped or missing input costs a counter
/// rather than a branch in the caller.
#[derive(Default)]
struct EvaluationTally {
    rows: Vec<InputResult>,
    truths: Vec<BTreeSet<String>>,
    /// Shortlist sizes and truth flags, in evaluated input order, aligned with
    /// `rows` for [`shortlist_stats`].
    shortlist_sizes: Vec<usize>,
    shortlist_truth: Vec<bool>,
    skipped_missing_input: usize,
    inputs_with_empty_terms: usize,
    term_counts: Vec<f64>,
    /// Issue #44: the product path's source is a fact about the run, not a
    /// flag, so it is counted per input and reported once.
    term_sources: BTreeMap<&'static str, usize>,
    normalization: CandidateNormalization,
}

impl EvaluationTally {
    /// The canonical shortlist for one input, or `None` when the run has no
    /// `--shortlist` sidecar.
    ///
    /// Issue #32: the same builder the Jev payload uses, and the counts it
    /// returns are what the report records instead of the ids.
    fn canonical_for<'a>(
        &mut self,
        corpus: &'a Corpus,
        entry: &ManifestEntry,
        shortlist: Option<&ShortlistSource>,
    ) -> Option<Vec<&'a DocRef>> {
        let source = shortlist?;
        let offered: &[String] = source
            .candidates
            .get(&entry.source_doc_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let selection = super::systems::select_canonical_candidates(
            corpus,
            &entry.source_doc_id,
            offered,
            FILE_CHOICE_MAX_CANDIDATES,
        );
        self.normalization.record(&selection);
        Some(canonical_docs(corpus, &selection.doc_ids))
    }

    /// Only `--system kaseifu` reports where its query terms came from.
    fn record_terms(&mut self, prediction: &Prediction) {
        if prediction.terms == 0 {
            self.inputs_with_empty_terms += 1;
        }
        self.term_counts.push(prediction.terms as f64);
        if let Some(source) = prediction.term_source {
            *self.term_sources.entry(source.as_str()).or_insert(0) += 1;
        }
    }

    fn record_shortlist(&mut self, canonical: Option<&[&DocRef]>, truth: &BTreeSet<String>) {
        let Some(canonical) = canonical else {
            return;
        };
        self.shortlist_sizes.push(canonical.len());
        self.shortlist_truth
            .push(canonical.iter().any(|doc| truth.contains(&doc.doc_id)));
    }
}

/// Score one manifest entry and fold the result into the tally.
///
/// An input whose file is missing from the corpus is counted and skipped: a
/// corpus subset is a supported run, not an error.
fn evaluate_entry<F>(
    context: &EvaluationContext<'_, F>,
    entry: &ManifestEntry,
    tally: &mut EvaluationTally,
) -> Result<()>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    let Some(path) = context
        .corpus
        .doc_id_of(&entry.source_doc_id)
        .map(|doc| doc.path.clone())
    else {
        tally.skipped_missing_input += 1;
        return Ok(());
    };
    ensure_inside(context.corpus.root(), &path)?;
    let truth = ground_truth_set(context.request.qrels, entry)?;
    let canonical = tally.canonical_for(context.corpus, entry, context.shortlist);
    let (prediction, latency_ms) = predict_one(
        context.request,
        context.corpus,
        context.body_index,
        &path,
        context.search,
        canonical.as_deref(),
        context.jev,
    )?;
    if context.request.system == System::Kaseifu {
        tally.record_terms(&prediction);
    }
    tally.record_shortlist(canonical.as_deref(), &truth);
    tally.rows.push(InputResult {
        source_doc_id: entry.source_doc_id.clone(),
        predicted_doc_id: prediction.doc_id.clone().unwrap_or_default(),
        hit: prediction_is_hit(&prediction, &truth),
        latency_ms,
        candidate_count: prediction.candidate_count,
        candidates: prediction.candidates,
    });
    tally.truths.push(truth);
    Ok(())
}

/// Aggregate shortlist metrics. `sizes` and `has_truth` are in evaluated
/// input order and aligned with `rows`.
fn shortlist_stats(
    rows: &[InputResult],
    sizes: &[usize],
    has_truth: &[bool],
    source: &ShortlistSource,
) -> ShortlistStats {
    let inputs_with_shortlist = sizes.iter().filter(|size| **size > 0).count();
    let inputs_with_shortlist_truth = has_truth.iter().filter(|hit| **hit).count();
    let hits_given = rows
        .iter()
        .zip(sizes)
        .filter(|(row, size)| **size > 0 && row.hit)
        .count();
    ShortlistStats {
        sidecar_sha256: source.sha256.clone(),
        sidecar_inputs: source.candidates.len(),
        inputs_with_shortlist,
        inputs_with_shortlist_truth,
        hit_at_1_given_shortlist: ratio(hits_given, inputs_with_shortlist),
        shortlist_ceiling: ratio(inputs_with_shortlist_truth, rows.len()),
    }
}

/// The body index used by the non-Spotlight retrieval systems.
enum BodyIndex {
    Bm25(Bm25Index),
    TfIdf(TfIdfIndex),
}

impl BodyIndex {
    fn indexed_docs(&self) -> usize {
        match self {
            Self::Bm25(index) => index.indexed_docs(),
            Self::TfIdf(index) => index.indexed_docs(),
        }
    }

    fn terms(&self) -> usize {
        match self {
            Self::Bm25(index) => index.terms(),
            Self::TfIdf(index) => index.terms(),
        }
    }

    fn postings(&self) -> usize {
        match self {
            Self::Bm25(index) => index.postings(),
            Self::TfIdf(index) => index.postings(),
        }
    }

    fn index_bytes(&self) -> u64 {
        match self {
            Self::Bm25(index) => index.index_bytes(),
            Self::TfIdf(index) => index.index_bytes(),
        }
    }
}

fn build_body_index_if_needed(
    request: &RunRequest<'_>,
    corpus: &Corpus,
) -> Result<Option<BodyIndex>> {
    match request.system {
        System::Bm25 => Ok(Some(BodyIndex::Bm25(Bm25Index::build(
            corpus,
            request.bm25_max_docs,
            request.bm25,
        )?))),
        System::TfIdf => Ok(Some(BodyIndex::TfIdf(TfIdfIndex::build(
            corpus,
            request.bm25_max_docs,
        )?))),
        _ => Ok(None),
    }
}

/// One prediction, timed. The timer covers the real work of the system for
/// this input (observation, search, ranking).
fn predict_one<F>(
    request: &RunRequest<'_>,
    corpus: &Corpus,
    body_index: &Option<BodyIndex>,
    path: &Path,
    search: &F,
    shortlist: Option<&[&DocRef]>,
    jev: Option<&JevHooks<'_>>,
) -> Result<(Prediction, u64)>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    if request.system == System::Kaseifu {
        let started = Instant::now();
        let prediction = predict_kaseifu_with_source(
            path,
            corpus,
            request.discovery_terms,
            request.discovery_rank,
            search,
            request.candidate_k,
        )?;
        return Ok((prediction, started.elapsed().as_millis() as u64));
    }
    let source_doc_id = corpus
        .doc_id_of_path(path)
        .context("input document is not part of the corpus")?
        .to_string();
    let started = Instant::now();
    let prediction = predict_ranked(
        request,
        corpus,
        body_index,
        &source_doc_id,
        search,
        shortlist,
        jev,
    )?;
    Ok((prediction, started.elapsed().as_millis() as u64))
}

/// Dispatch for the ranked (non-kaseifu) systems. kaseifu is resolved by the
/// caller; its arm below is dead by construction and kept explicit so a
/// future refactor cannot silently route it elsewhere.
fn predict_ranked<F>(
    request: &RunRequest<'_>,
    corpus: &Corpus,
    body_index: &Option<BodyIndex>,
    source_doc_id: &str,
    search: &F,
    shortlist: Option<&[&DocRef]>,
    jev: Option<&JevHooks<'_>>,
) -> Result<Prediction>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    match request.system {
        System::Bm25 => Ok(predict_body_index(
            body_index,
            true,
            corpus,
            source_doc_id,
            request.candidate_k,
            shortlist,
        )),
        System::TfIdf => Ok(predict_body_index(
            body_index,
            false,
            corpus,
            source_doc_id,
            request.candidate_k,
            shortlist,
        )),
        System::Spotlight => predict_spotlight(corpus, source_doc_id, request.candidate_k, search),
        System::Random => Ok(predict_random(corpus, source_doc_id, request.seed)),
        System::Jev => predict_jev(request, corpus, source_doc_id, jev),
        System::Kaseifu => Ok(Prediction::default()),
    }
}

/// BM25/TF-IDF prediction from a prebuilt body index; empty when the index
/// for the requested system was not built.
fn predict_body_index(
    body_index: &Option<BodyIndex>,
    want_bm25: bool,
    corpus: &Corpus,
    source_doc_id: &str,
    candidate_k: usize,
    shortlist: Option<&[&DocRef]>,
) -> Prediction {
    match (want_bm25, body_index) {
        (true, Some(BodyIndex::Bm25(index))) => match shortlist {
            Some(shortlist) => {
                index.predict_shortlist(source_doc_id, corpus, shortlist, candidate_k)
            }
            None => index.predict_with_limit(source_doc_id, corpus, candidate_k),
        },
        (false, Some(BodyIndex::TfIdf(index))) => match shortlist {
            Some(shortlist) => {
                index.predict_shortlist(source_doc_id, corpus, shortlist, candidate_k)
            }
            None => index.predict_with_limit(source_doc_id, corpus, candidate_k),
        },
        _ => Prediction::default(),
    }
}

/// Jev file-choice rerank for one input. `None` hooks are refused rather
/// than silently degraded to another system.
fn predict_jev(
    request: &RunRequest<'_>,
    corpus: &Corpus,
    source_doc_id: &str,
    jev: Option<&JevHooks<'_>>,
) -> Result<Prediction> {
    let Some(hooks) = jev else {
        anyhow::bail!(
            "system jev needs a Spotlight candidate set and a rerank closure (use evaluate_with_jev_hooks or the payload dry-run)"
        );
    };
    let empty: Vec<String> = Vec::new();
    let offered = hooks.candidates.get(source_doc_id).unwrap_or(&empty);
    predict_jev_rerank(
        corpus,
        source_doc_id,
        request.candidate_k,
        offered,
        hooks.rerank,
    )
}

/// The complete ground-truth set for one input, with the manifest size check.
pub fn ground_truth_set(
    qrels: &Qrels,
    entry: &super::qrels::ManifestEntry,
) -> Result<BTreeSet<String>> {
    if let Some(ids) = &entry.ground_truth_doc_ids {
        if ids.len() != entry.ground_truth_size {
            anyhow::bail!(
                "ground truth size mismatch for {}: manifest {} vs embedded {}",
                entry.source_doc_id,
                entry.ground_truth_size,
                ids.len()
            );
        }
        return Ok(ids.iter().cloned().collect());
    }
    let truth = qrels.ground_truth(&entry.source_doc_id);
    if truth.len() != entry.ground_truth_size {
        anyhow::bail!(
            "ground truth size mismatch for {}: manifest {} vs qrels {}",
            entry.source_doc_id,
            entry.ground_truth_size,
            truth.len()
        );
    }
    Ok(truth.into_iter().map(str::to_string).collect())
}

/// Whether the top prediction is ground truth, independent of candidate
/// truncation.
fn prediction_is_hit(prediction: &Prediction, truth: &BTreeSet<String>) -> bool {
    prediction
        .doc_id
        .as_deref()
        .is_some_and(|doc_id| !doc_id.is_empty() && truth.contains(doc_id))
}

/// Ground-truth membership for the top prediction.
pub fn ground_truth_contains(
    qrels: &Qrels,
    entry: &super::qrels::ManifestEntry,
    prediction: &Prediction,
) -> Result<bool> {
    let Some(predicted) = prediction.doc_id.as_deref() else {
        return Ok(false);
    };
    let truth = ground_truth_set(qrels, entry)?;
    Ok(truth.contains(predicted))
}

/// Inputs that were not evaluated, plus the diagnostic that explains a low
/// coverage without guessing at it.
struct RunCounts {
    skipped_missing_input: usize,
    inputs_with_empty_terms: usize,
    term_counts: Vec<f64>,
    /// Of `term_counts`, the source each input took, counted by the name the
    /// report uses. Pinned runs leave it empty: their one rule is the request's.
    term_sources: BTreeMap<&'static str, usize>,
    /// Directly timed body index for a BM25/TF-IDF run (issue #44); `None`
    /// when the run built no index. Kept here so the report builder keeps its
    /// argument count.
    body_index: Option<BodyIndexStats>,
}

/// Report timestamps, kept together so the report builder stays readable.
struct Timestamps {
    started_at: String,
    finished_at: String,
}

/// Metrics computed from the finished rows, passed to the report builder as
/// one value so the builder keeps a readable argument count.
struct ScoreSummary {
    recall: BTreeMap<String, f64>,
    shortlist: Option<ShortlistStats>,
}

fn build_report(
    request: &RunRequest<'_>,
    corpus: &Corpus,
    body_index: &Option<BodyIndex>,
    rows: Vec<InputResult>,
    scores: ScoreSummary,
    counts: RunCounts,
    stamps: Timestamps,
) -> RunReport {
    let inputs = rows.len();
    let search_scope = corpus.root().to_string_lossy().to_string();
    let chain = toolchain();
    let mut results = run_results_with_recall(&rows, scores.recall);
    results.shortlist = scores.shortlist;
    RunReport {
        benchmark: BENCHMARK_ID.to_string(),
        metric: "hit@1".to_string(),
        system: request.system.as_str().to_string(),
        results,
        auxiliary: auxiliary_of(&rows),
        scattering: scattering_of(request.scatter),
        diagnostics: Diagnostics {
            inputs,
            inputs_with_empty_terms: counts.inputs_with_empty_terms,
            inputs_with_zero_candidates: rows.iter().filter(|row| row.candidate_count == 0).count(),
            skipped_missing_input: counts.skipped_missing_input,
            jev_live: None,
            discovery_terms: (request.system == System::Kaseifu).then(|| DiscoveryTermStats {
                source: discovery_terms_source(request.discovery_terms, &counts.term_sources),
                terms: distribution(&counts.term_counts),
                inputs_with_empty_terms: counts.inputs_with_empty_terms,
            }),
            candidate_normalization: None,
            body_index: counts.body_index,
        },
        reproducibility: reproduce(
            request,
            body_index,
            &chain,
            search_scope,
            stamps.started_at,
            stamps.finished_at,
        ),
        constraints: constraints_for(request.discovery_terms),
    }
}

/// The source the term block names. A pinned run names its rule. The product
/// path has none, so it names the sources its inputs took: one name when they
/// agreed, both joined with `+` when a body's fallback split them - a run that
/// fell back is not reported as if every input read its body.
fn discovery_terms_source(
    pinned: Option<DiscoveryTermSource>,
    observed: &BTreeMap<&'static str, usize>,
) -> String {
    match pinned {
        Some(source) => source.as_str().to_string(),
        None => observed.keys().copied().collect::<Vec<_>>().join("+"),
    }
}

/// Constraint texts for this run: the fixed five, except that the last line
/// describes the actual term source. The product path reads the body first, and
/// a metadata-only run does not, so those two report different lines; the body
/// variants name their own rule.
fn constraints_for(discovery_terms: Option<DiscoveryTermSource>) -> Vec<String> {
    let mut lines: Vec<String> = CONSTRAINT_LINES
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    match discovery_terms {
        Some(DiscoveryTermSource::Body) => lines[4] = KASEIFU_BODY_CONSTRAINT.to_string(),
        Some(DiscoveryTermSource::BodySanitized) => {
            lines[4] = KASEIFU_BODY_SANITIZED_CONSTRAINT.to_string()
        }
        Some(DiscoveryTermSource::Metadata)
        | Some(DiscoveryTermSource::MetadataSorted)
        | Some(DiscoveryTermSource::MetadataWordFilter) => {
            lines[4] = KASEIFU_METADATA_ONLY_CONSTRAINT.to_string()
        }
        None => {}
    }
    lines
}

/// Constraint texts, owned once so JSON, `compare` and tests agree.
pub const CONSTRAINT_LINES: [&str; 5] = CONSTRAINTS;

/// Recall thresholds reported by every run.
pub const RECALL_THRESHOLDS: [usize; 6] = [1, 5, 10, 20, 50, 100];

pub fn run_results(rows: &[InputResult]) -> RunResults {
    run_results_with_recall(rows, BTreeMap::new())
}

pub fn run_results_with_recall(
    rows: &[InputResult],
    recall_at_k: BTreeMap<String, f64>,
) -> RunResults {
    let evaluated = rows.len();
    let hits = rows.iter().filter(|row| row.hit).count();
    let with_result = rows
        .iter()
        .filter(|row| !row.predicted_doc_id.is_empty())
        .count();
    RunResults {
        evaluated,
        hits,
        hit_at_1: ratio(hits, evaluated),
        coverage: ratio(with_result, evaluated),
        recall_at_k,
        shortlist: None,
    }
}

/// Mean recall for each threshold <= `candidate_k`. An input is recalled at K
/// when its ground-truth set intersects the first K candidate ids.
pub fn recall_at_k(
    rows: &[InputResult],
    truths: &[BTreeSet<String>],
    candidate_k: usize,
) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    if rows.is_empty() || rows.len() != truths.len() {
        return out;
    }
    for threshold in RECALL_THRESHOLDS {
        if threshold > candidate_k {
            continue;
        }
        let recalled = rows
            .iter()
            .zip(truths)
            .filter(|(row, truth)| {
                row.candidates
                    .iter()
                    .take(threshold)
                    .any(|doc_id| truth.contains(doc_id))
            })
            .count();
        out.insert(threshold.to_string(), ratio(recalled, rows.len()));
    }
    out
}

pub fn auxiliary_of(rows: &[InputResult]) -> Auxiliary {
    let latency: Vec<f64> = rows.iter().map(|row| row.latency_ms as f64).collect();
    let candidates: Vec<f64> = rows.iter().map(|row| row.candidate_count as f64).collect();
    Auxiliary {
        no_result_rate: 1.0 - run_results(rows).coverage,
        latency_ms: distribution(&latency),
        candidate_count: distribution(&candidates),
    }
}

/// `hits / evaluated`, and 0.0 when nothing was evaluated (never NaN).
fn ratio(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f64 / denominator as f64
    }
}

/// Mean, median, nearest-rank p95 and max; all zero for an empty slice.
pub fn distribution(values: &[f64]) -> Distribution {
    if values.is_empty() {
        return Distribution {
            mean: 0.0,
            median: 0.0,
            p95: 0.0,
            max: 0.0,
        };
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let sum: f64 = sorted.iter().sum();
    let rank = ((sorted.len() as f64 * 0.95).ceil() as usize).clamp(1, sorted.len()) - 1;
    Distribution {
        mean: sum / sorted.len() as f64,
        median: sorted[sorted.len() / 2],
        p95: sorted[rank],
        max: sorted[sorted.len() - 1],
    }
}

/// What this run actually looked at. A term-source variant is a different
/// information source from the product path, so the report must say so; the
/// product path is body-first with the file name and metadata fallback.
fn information_source_of(request: &RunRequest<'_>) -> String {
    information_source_for(
        request.system,
        request.discovery_terms,
        request.discovery_rank,
    )
}

/// The recorded information source for a system, an explicit term source and a
/// document order, split out so the report text is testable without a whole
/// request.
fn information_source_for(
    system: System,
    discovery_terms: Option<DiscoveryTermSource>,
    discovery_rank: DiscoveryRankOrder,
) -> String {
    if system != System::Kaseifu {
        return system.information_source().to_string();
    }
    let base = match discovery_terms {
        Some(DiscoveryTermSource::Metadata) => super::systems::KASEIFU_METADATA_INFORMATION_SOURCE,
        Some(DiscoveryTermSource::Body) => super::systems::KASEIFU_BODY_INFORMATION_SOURCE,
        Some(DiscoveryTermSource::BodySanitized) => {
            super::systems::KASEIFU_BODY_SANITIZED_INFORMATION_SOURCE
        }
        Some(DiscoveryTermSource::MetadataSorted) => {
            super::systems::KASEIFU_METADATA_SORTED_INFORMATION_SOURCE
        }
        Some(DiscoveryTermSource::MetadataWordFilter) => {
            super::systems::KASEIFU_METADATA_WORD_FILTER_INFORMATION_SOURCE
        }
        None => system.information_source(),
    };
    match discovery_rank {
        DiscoveryRankOrder::ScoreMtimePath => base.to_string(),
        DiscoveryRankOrder::SameParentFirst => {
            format!(
                "{base}; {}",
                super::systems::KASEIFU_SAME_PARENT_FIRST_ORDER_NOTE
            )
        }
    }
}

fn scattering_of(scatter: &ScatterManifest) -> ScatteringInfo {
    ScatteringInfo {
        strategy: scatter.strategy.clone(),
        seed: scatter.seed,
        directory_count: scatter.directory_count,
        filename_strategy: scatter.filename_strategy.clone(),
        timestamp_strategy: scatter.timestamp_strategy.clone(),
    }
}

fn reproduce(
    request: &RunRequest<'_>,
    body_index: &Option<BodyIndex>,
    chain: &Toolchain,
    search_scope: String,
    started_at: String,
    finished_at: String,
) -> Reproducibility {
    let timeouts = request
        .timeout_counter
        .map(|counter| counter.load(Ordering::Relaxed))
        .unwrap_or(0);
    let bm25_indexed = match body_index {
        Some(BodyIndex::Bm25(index)) => index.indexed_docs(),
        _ => 0,
    };
    let tfidf_indexed = match body_index {
        Some(BodyIndex::TfIdf(index)) => index.indexed_docs(),
        _ => 0,
    };
    Reproducibility {
        kaseifu_commit: chain.kaseifu_commit.clone(),
        kaseifu_commit_dirty: chain.kaseifu_commit_dirty,
        rust_version: chain.rust_version.clone(),
        dataset: request.manifest.dataset.clone(),
        corpus: corpus_info(request.scatter),
        manifest: ManifestRef {
            path: request.manifest_path.to_string_lossy().to_string(),
            sha256: request.manifest.manifest_sha256.clone(),
        },
        macos: macos_version(),
        spotlight: spotlight_record(request.gate),
        settings: Settings {
            seed: request.seed,
            timeout_ms: request.timeout_ms,
            max_spotlight_hits: crate::discovery::MAX_SPOTLIGHT_HITS,
            search_scope,
            image_metadata_spotlight: true,
            image_metadata_exif_fallback: true,
            candidate_k: request.candidate_k,
            gate_required: request.system.requires_spotlight_gate(),
            index_name: request.system.index_name().to_string(),
            bm25: Bm25Settings {
                k1: request.bm25.k1,
                b: request.bm25.b,
                indexed_docs: bm25_indexed,
            },
            tfidf: TfIdfSettings {
                indexed_docs: tfidf_indexed,
                max_docs: request.bm25_max_docs,
                tokenizer: "ascii-alphanumeric-lowercase".to_string(),
            },
        },
        information_source: information_source_of(request),
        started_at,
        finished_at,
        timeouts,
    }
}

fn corpus_info(scatter: &ScatterManifest) -> CorpusInfo {
    CorpusInfo {
        files: scatter.files.len(),
        bytes: scatter.total_bytes,
        tree_sha256: scatter.tree_sha256.clone(),
        missing_documents: scatter.missing_doc_ids.len(),
    }
}

fn spotlight_record(gate: &IndexReport) -> SpotlightRecord {
    SpotlightRecord {
        ready: gate.ready,
        checked_at: gate.checked_at.clone(),
        indexing_enabled: gate.indexing_enabled,
        mdutil_volume_root: gate.mdutil_volume_root.clone(),
        mdutil_data_volume: gate.mdutil_data_volume.clone(),
        samples_total: gate.samples.len(),
        samples_found_by_name: gate
            .samples
            .iter()
            .filter(|probe| probe.found_by_name)
            .count(),
        samples_found_by_content: gate
            .samples
            .iter()
            .filter(|probe| probe.found_by_content == Some(true))
            .count(),
        timeout_ms: gate.timeout_ms,
    }
}

/// A run output path that never overwrites an earlier run.
///
/// `<system>-<tag>.<ext>` is used when free; otherwise `-2`, `-3`, ... is
/// appended (the JSON and CSV of one run share a tag, and either one may
/// collide with an earlier run's pair).
pub fn unique_output_path(dir: &Path, system: &str, tag: &str, extension: &str) -> PathBuf {
    let base = format!("{system}-{tag}");
    let mut candidate = dir.join(format!("{base}.{extension}"));
    let mut sequence = 2;
    while candidate.exists() && sequence < 10000 {
        candidate = dir.join(format!("{base}-{sequence}.{extension}"));
        sequence += 1;
    }
    candidate
}

/// One input's candidate ids in the sidecar file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateInput {
    pub source_doc_id: String,
    pub candidates: Vec<String>,
}

/// The per-input candidate sidecar payload (aggregates stay in the run JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidatePayload {
    pub system: String,
    pub candidate_k: usize,
    pub inputs: Vec<CandidateInput>,
}

pub fn candidate_payload(report: &RunReport, rows: &[InputResult]) -> CandidatePayload {
    CandidatePayload {
        system: report.system.clone(),
        candidate_k: report.reproducibility.settings.candidate_k,
        inputs: rows
            .iter()
            .map(|row| CandidateInput {
                source_doc_id: row.source_doc_id.clone(),
                candidates: row.candidates.clone(),
            })
            .collect(),
    }
}

/// Write the per-input candidate sidecar under `runs/`.
pub fn write_candidates(
    workspace: &Workspace,
    report: &RunReport,
    rows: &[InputResult],
) -> Result<PathBuf> {
    let tag = timestamp_tag();
    let path = unique_output_path(
        &workspace.runs_dir(),
        &format!("candidates-{}", report.system),
        &tag,
        "json",
    );
    super::write_json(&path, &candidate_payload(report, rows))?;
    Ok(path)
}

/// Approved Jev pilot price (TypeSafe `$0.042 per 1M input tokens`, output
/// tokens free). Nothing is capped to it: the projected byte upper bound and
/// the tokens the API reports are both turned into a cost for the report.
pub const JEV_PRICE_PER_MTOK_USD: f64 = 0.042;

/// File name of the private preflight manifest inside the payload directory.
pub const JEV_PAYLOAD_MANIFEST_FILE: &str = "payloads-manifest.json";

/// One offline file-choice payload, with its size accounting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevPayloadRecord {
    pub source_doc_id: String,
    /// Private file holding these exact bytes. Derived from a hash of the doc
    /// id, never from the id itself, so an id containing `/` or `:` cannot
    /// escape the payload directory.
    #[serde(default)]
    pub payload_file: String,
    pub candidate_count: usize,
    /// Whether this payload carries the target document body.
    #[serde(default)]
    pub body_included: bool,
    pub bytes: usize,
    pub sha256: String,
}

/// The private preflight manifest: the reviewed request bytes for one plan.
///
/// It is the only input the live run accepts (`--jev-preflight`), and it
/// records everything needed to prove the live bytes are the reviewed bytes:
/// the model alias, the payload mode, the D2D manifest hash, the candidate
/// sidecar hash, and one size/sha256 record per payload file. It stays in the
/// `0700` payload directory as a `0600` file because it names source doc ids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevDryRunManifest {
    pub system: String,
    /// Model alias the payloads were serialized with.
    #[serde(default)]
    pub model: String,
    /// Whether the payloads carry the target document body (`--jev-include-body`).
    #[serde(default)]
    pub include_body: bool,
    /// sha256 of the D2D manifest the payloads were built from.
    #[serde(default)]
    pub d2d_manifest_sha256: String,
    /// sha256 of the Spotlight candidate sidecar file.
    #[serde(default)]
    pub candidates_sha256: String,
    pub requests: usize,
    pub total_bytes: usize,
    /// Conservative token upper bound (one token per byte).
    pub token_upper_bound: u64,
    pub estimated_spend_usd: f64,
    pub payloads: Vec<JevPayloadRecord>,
}

/// Aggregate view of a preflight, safe to print (`--format json`): no source
/// doc ids, no paths, no payload text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JevPreflightSummary {
    pub system: String,
    pub model: String,
    pub include_body: bool,
    pub requests: usize,
    pub total_bytes: usize,
    pub token_upper_bound: u64,
    pub estimated_spend_usd: f64,
    pub d2d_manifest_sha256: String,
    pub candidates_sha256: String,
    /// Requests that carried no `<TEXT>` body. Meaningful only in body mode;
    /// zero in metadata-only mode, where every request is body-less by design.
    pub bodies_missing: usize,
}

impl JevDryRunManifest {
    /// The aggregate, path-free projection printed to stdout.
    pub fn summary(&self) -> JevPreflightSummary {
        JevPreflightSummary {
            system: self.system.clone(),
            model: self.model.clone(),
            include_body: self.include_body,
            requests: self.requests,
            total_bytes: self.total_bytes,
            token_upper_bound: self.token_upper_bound,
            estimated_spend_usd: self.estimated_spend_usd,
            d2d_manifest_sha256: self.d2d_manifest_sha256.clone(),
            candidates_sha256: self.candidates_sha256.clone(),
            bodies_missing: if self.include_body {
                self.payloads
                    .iter()
                    .filter(|record| !record.body_included)
                    .count()
            } else {
                0
            },
        }
    }
}

/// Private payload file name for one source doc id (truncated sha256 hex).
fn payload_file_name(source_doc_id: &str) -> String {
    let digest = super::sha256_bytes(source_doc_id.as_bytes());
    format!("payload-{}.json", &digest[..32])
}

/// Why a Jev plan has no eligible input (issue #33).
///
/// "Eligible" is the rule [`jev_live_inputs`] applies: the manifest input has a
/// corpus file *and* a non-empty canonical candidate set. An input whose
/// document has no `<TEXT>` body stays eligible in body mode — it travels
/// metadata-only — so a missing body is reported, never a reason to refuse.
///
/// Counts only, so the refusal prints like the other Jev diagnostics without
/// naming a document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JevNothingEligible {
    /// Manifest entries examined.
    pub manifest_inputs: usize,
    /// Entries with no file in the corpus.
    pub without_source: usize,
    /// Entries with no usable candidate set: absent from the sidecar, or empty
    /// once the source and the unknown ids are dropped.
    pub without_candidates: usize,
}

impl JevNothingEligible {
    /// The reason in the operator's words.
    pub fn reason(&self) -> &'static str {
        if self.manifest_inputs == 0 {
            "the D2D manifest has no inputs"
        } else if self.without_candidates == 0 {
            "no manifest input has a file in the corpus"
        } else {
            "no input has a candidate set"
        }
    }
}

impl std::fmt::Display for JevNothingEligible {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "nothing to evaluate: {} (0 of {} manifest input(s) eligible: {} without a candidate set, {} without a corpus file)",
            self.reason(),
            self.manifest_inputs,
            self.without_candidates,
            self.without_source
        )
    }
}

impl std::error::Error for JevNothingEligible {}

/// Every eligible live input for one plan, with the counts that explain the
/// ones that are not (issue #33).
struct EligibleInputs {
    inputs: Vec<JevLiveInput>,
    manifest_inputs: usize,
    without_source: usize,
    without_candidates: usize,
}

impl EligibleInputs {
    /// The refusal for a plan with no eligible input, or `None` when at least
    /// one input survived.
    fn refusal(&self) -> Option<JevNothingEligible> {
        if !self.inputs.is_empty() {
            return None;
        }
        Some(JevNothingEligible {
            manifest_inputs: self.manifest_inputs,
            without_source: self.without_source,
            without_candidates: self.without_candidates,
        })
    }
}

/// Build ordered live inputs in manifest order: every manifest input present
/// in the corpus with a non-empty candidate set. Every attempt counts: the
/// pilot policy makes exactly one HTTP attempt per input with no retries, so
/// attempts always equal inputs. Nothing is capped or dropped: the returned
/// list is exactly the eligible manifest set. A repeated source doc id is a
/// manifest defect and refuses the plan.
///
/// `candidates` maps source doc ids to Spotlight-ordered candidate doc ids;
/// inputs without a set get no input, mirroring the live zero-candidate rule.
/// `model` is the alias the live call will send; the payload bytes are the
/// shared wire serialization built with it. With `include_body`, the target
/// document's `<TEXT>` body is attached to its context; a document without one
/// stays metadata-only rather than failing the run.
pub fn jev_live_inputs(
    scatter: &ScatterManifest,
    manifest: &D2dManifest,
    candidates: &BTreeMap<String, Vec<String>>,
    include_body: bool,
    model: &str,
) -> Result<Vec<JevLiveInput>> {
    Ok(eligible_inputs(scatter, manifest, candidates, include_body, model)?.inputs)
}

/// [`jev_live_inputs`] with the counts that explain the inputs it dropped, so
/// the dry run and the live preflight can refuse a plan that has nothing to
/// send instead of writing a 0-request preflight (issue #33).
fn eligible_inputs(
    scatter: &ScatterManifest,
    manifest: &D2dManifest,
    candidates: &BTreeMap<String, Vec<String>>,
    include_body: bool,
    model: &str,
) -> Result<EligibleInputs> {
    use super::systems::{JEV_FILE_TYPE, corpus_document_body};
    use crate::classifier::jev::{FILE_CHOICE_MAX_CANDIDATES, file_choice_request_bytes};

    let corpus = Corpus::from_manifest(scatter);
    let mut inputs: Vec<JevLiveInput> = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut without_source = 0usize;
    let mut without_candidates = 0usize;
    for entry in &manifest.entries {
        // A repeated id describes the same document twice: that is a manifest
        // defect, not a second input, so the plan is refused rather than
        // silently deduplicated or duplicated.
        if !seen.insert(entry.source_doc_id.as_str()) {
            anyhow::bail!(
                "the D2D manifest repeats a source doc id; refusing to build Jev payloads"
            );
        }
        let Some(source) = corpus.doc_id_of(&entry.source_doc_id) else {
            without_source += 1;
            continue;
        };
        let Some(offered) = candidates.get(&entry.source_doc_id) else {
            without_candidates += 1;
            continue;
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
        // The one canonical candidate list (issues #32, #44): manifest order,
        // source excluded, unknown ids dropped, duplicates removed, capped. The
        // rerank uses the same function, so `C01..` means the same document on
        // both sides. The counts the builder returns are recorded by the run
        // itself (`diagnostics.candidate_normalization`), not here, because a
        // dry run has no run report to carry them.
        let offered_ids = canonical_candidates(
            &corpus,
            &entry.source_doc_id,
            offered,
            FILE_CHOICE_MAX_CANDIDATES,
        );
        if offered_ids.is_empty() {
            without_candidates += 1;
            continue;
        }
        let basenames = super::systems::canonical_basenames(&corpus, &offered_ids);
        let body = if include_body {
            corpus_document_body(&source.path)?
        } else {
            None
        };
        let context = DecisionContext::from_file_choice(
            target_name,
            extension,
            Some(JEV_FILE_TYPE.to_string()),
            &basenames,
        )
        .with_target_body(body);
        let bytes = file_choice_request_bytes(&context, model);
        inputs.push(JevLiveInput {
            source_doc_id: entry.source_doc_id.clone(),
            context,
            payload_sha256: super::sha256_bytes(&bytes),
            payload: bytes,
        });
    }
    Ok(EligibleInputs {
        inputs,
        manifest_inputs: manifest.entries.len(),
        without_source,
        without_candidates,
    })
}

/// Build the offline file-choice payloads for every manifest input that has
/// a candidate set, into a fresh private directory. No network call is made.
///
/// Each file receives the exact shared preflight byte buffer the live call
/// would send, built with the same model alias and payload mode, so the
/// manifest hash/size describe the wire bytes. The directory is created
/// exclusively (`0700`) with a unique name and every file is created
/// exclusively as `0600`: with `include_body` they contain corpus text, and a
/// same-second rerun must never truncate a reviewed payload.
///
/// The manifest records the model alias, the payload mode, the D2D manifest
/// hash and the candidate-sidecar hash, so `load_jev_preflight` can refuse a
/// live run that does not match what was reviewed. Returns the payload dir and
/// the manifest it wrote.
///
/// A plan with no eligible input is refused with [`JevNothingEligible`] before
/// the private directory exists (issue #33): a refused dry run writes no
/// artifact, so it cannot leave a 0-request preflight behind for a live run to
/// accept and report as a scored run.
pub fn jev_dry_run_payloads(
    workspace: &Workspace,
    scatter: &ScatterManifest,
    manifest: &D2dManifest,
    candidates: &BTreeMap<String, Vec<String>>,
    candidates_sha256: &str,
    include_body: bool,
    model: &str,
) -> Result<(PathBuf, JevDryRunManifest)> {
    let eligible = eligible_inputs(scatter, manifest, candidates, include_body, model)?;
    if let Some(refusal) = eligible.refusal() {
        return Err(anyhow::Error::new(refusal));
    }
    let inputs = eligible.inputs;
    let dir = create_unique_private_dir(
        &workspace.runs_dir(),
        &format!("jev-payloads-{}", timestamp_tag()),
    )?;
    let mut records: Vec<JevPayloadRecord> = Vec::new();
    let mut files: BTreeSet<String> = BTreeSet::new();
    let mut total_bytes: usize = 0;
    for input in &inputs {
        let file = payload_file_name(&input.source_doc_id);
        if !files.insert(file.clone()) {
            anyhow::bail!(
                "two Jev payloads map to the same private file name; refusing to overwrite"
            );
        }
        // `create_private_file` refuses to truncate an existing payload, and the
        // mode is set after creation so a permissive umask cannot widen it.
        super::create_private_file(&dir.join(&file), &input.payload)?;
        total_bytes += input.payload.len();
        records.push(JevPayloadRecord {
            source_doc_id: input.source_doc_id.clone(),
            payload_file: file,
            candidate_count: input.context.candidates().len(),
            body_included: input.body_included(),
            bytes: input.payload.len(),
            sha256: input.payload_sha256.clone(),
        });
    }
    records.sort_by(|a, b| a.source_doc_id.cmp(&b.source_doc_id));
    let token_upper_bound = total_bytes as u64;
    let manifest_value = JevDryRunManifest {
        system: System::Jev.as_str().to_string(),
        model: model.to_string(),
        include_body,
        d2d_manifest_sha256: super::sha256_json(manifest)?,
        candidates_sha256: candidates_sha256.to_string(),
        requests: records.len(),
        total_bytes,
        token_upper_bound,
        estimated_spend_usd: token_upper_bound as f64 * JEV_PRICE_PER_MTOK_USD / 1_000_000.0,
        payloads: records,
    };
    let text = serde_json::to_string_pretty(&manifest_value)
        .context("cannot serialize the Jev dry-run manifest")?;
    super::create_private_file(&dir.join(JEV_PAYLOAD_MANIFEST_FILE), text.as_bytes())?;
    Ok((dir, manifest_value))
}

/// Read the private preflight manifest, naming the file when it cannot be read.
fn read_jev_preflight(preflight_path: &Path) -> Result<JevDryRunManifest> {
    super::read_json(preflight_path).with_context(|| {
        format!(
            "cannot read the Jev preflight manifest {}",
            preflight_path.display()
        )
    })
}

/// Load and verify the private preflight for a live run.
///
/// Every check must pass before any request is made: the preflight must have
/// been built with the same model alias and payload mode, from the same D2D
/// manifest and the same candidate sidecar; every payload file must exist with
/// its recorded size and sha256 and must equal what the current serializer
/// builds for that input. The returned inputs carry the reviewed bytes, and the
/// live runner sends exactly those bytes, so nothing is silently rebuilt.
///
/// The live path calls this **before** it resolves any credential, with the
/// credential-free alias the dry run used ([`crate::classifier::jev::resolve_jev_model`])
/// (issue #35), and re-checks only the identity with the resolved alias through
/// [`verify_jev_preflight_identity`] once the key is available.
pub fn load_jev_preflight(
    preflight_path: &Path,
    scatter: &ScatterManifest,
    manifest: &D2dManifest,
    candidates: &BTreeMap<String, Vec<String>>,
    candidates_sha256: &str,
    include_body: bool,
    model: &str,
) -> Result<Vec<JevLiveInput>> {
    let preflight = read_jev_preflight(preflight_path)?;
    verify_preflight_identity(
        &preflight,
        include_body,
        model,
        &super::sha256_json(manifest)?,
        candidates_sha256,
    )?;

    let eligible = eligible_inputs(scatter, manifest, candidates, include_body, model)?;
    // Issue #33: a plan with no eligible input is refused here, before the
    // credential gates and before any call. A preflight that covers no request
    // can no longer be satisfied by an equally empty plan (0 == 0).
    if let Some(refusal) = eligible.refusal() {
        return Err(anyhow::Error::new(refusal));
    }
    let manifest_inputs = eligible.manifest_inputs;
    let mut inputs = eligible.inputs;
    let by_id = verify_preflight_coverage(&preflight, inputs.len(), manifest_inputs)?;
    let dir = preflight_path.parent().unwrap_or_else(|| Path::new("."));
    for input in &mut inputs {
        // Coverage was checked above, so a missing record is a bug, not input.
        let Some(record) = by_id.get(input.source_doc_id.as_str()) else {
            anyhow::bail!(
                "refusing live jev: the preflight does not cover every eligible input; rerun --jev-dry-run"
            );
        };
        apply_reviewed_payload(input, record, dir)?;
    }
    Ok(inputs)
}

/// Re-check the reviewed preflight's identity against the model alias the live
/// call actually sends (issue #35).
///
/// [`load_jev_preflight`] already verified everything — including this — with
/// the credential-free alias, before any credential was resolved. The alias the
/// call sends is only known once the key is resolved, so this second check
/// keeps the post-resolution guarantee exact. It reads the manifest again but
/// none of the payload files: when the two aliases differ the model line here
/// refuses the run, so the phase-1 payload hashes (built with the alias that is
/// now known to be the reviewed one) still describe the bytes on the wire.
pub fn verify_jev_preflight_identity(
    preflight_path: &Path,
    manifest: &D2dManifest,
    candidates_sha256: &str,
    include_body: bool,
    model: &str,
) -> Result<()> {
    let preflight = read_jev_preflight(preflight_path)?;
    verify_preflight_identity(
        &preflight,
        include_body,
        model,
        &super::sha256_json(manifest)?,
        candidates_sha256,
    )
}

/// Refuse a preflight built for another system, model, payload mode, D2D
/// manifest or candidate sidecar.
fn verify_preflight_identity(
    preflight: &JevDryRunManifest,
    include_body: bool,
    model: &str,
    manifest_sha256: &str,
    candidates_sha256: &str,
) -> Result<()> {
    if preflight.system != System::Jev.as_str() {
        anyhow::bail!(
            "refusing live jev: the preflight was built for system '{}', not jev",
            preflight.system
        );
    }
    if preflight.model != model {
        anyhow::bail!(
            "refusing live jev: model mismatch (preflight '{}' vs resolved '{model}'); rerun --jev-dry-run",
            preflight.model
        );
    }
    if preflight.include_body != include_body {
        anyhow::bail!(
            "refusing live jev: payload mode mismatch (preflight include_body={}, run include_body={include_body}); rerun --jev-dry-run with the same flag",
            preflight.include_body
        );
    }
    if preflight.d2d_manifest_sha256 != manifest_sha256 {
        anyhow::bail!(
            "refusing live jev: the D2D manifest changed since the preflight (preflight {}, current {manifest_sha256}); rerun --jev-dry-run",
            preflight.d2d_manifest_sha256
        );
    }
    if preflight.candidates_sha256 != candidates_sha256 {
        anyhow::bail!(
            "refusing live jev: the candidate sidecar changed since the preflight (preflight {}, current {candidates_sha256}); rerun --jev-dry-run",
            preflight.candidates_sha256
        );
    }
    Ok(())
}

/// Refuse a preflight whose payload records do not describe exactly the
/// current request set, and index the records by source doc id.
///
/// `manifest_inputs` is how many inputs the D2D manifest has, so a preflight
/// that covers nothing is refused even when the plan currently has nothing
/// eligible either: zero requests is not coverage of a non-empty manifest
/// (issue #33).
fn verify_preflight_coverage(
    preflight: &JevDryRunManifest,
    expected_requests: usize,
    manifest_inputs: usize,
) -> Result<BTreeMap<&str, &JevPayloadRecord>> {
    if preflight.requests == 0 && manifest_inputs > 0 {
        anyhow::bail!(
            "refusing live jev: the preflight covers no request(s) while the D2D manifest has {manifest_inputs} input(s); a zero-request preflight is not a reviewed plan. Rerun --jev-dry-run once the candidate sidecar covers the inputs"
        );
    }
    let recorded_bytes: usize = preflight.payloads.iter().map(|record| record.bytes).sum();
    if preflight.total_bytes != recorded_bytes {
        anyhow::bail!(
            "refusing live jev: the preflight byte total does not match its payload records; rerun --jev-dry-run"
        );
    }
    if preflight.requests != expected_requests || preflight.payloads.len() != expected_requests {
        anyhow::bail!(
            "refusing live jev: the preflight covers {} request(s) but the current plan has {}; rerun --jev-dry-run",
            preflight.payloads.len(),
            expected_requests
        );
    }
    let mut by_id: BTreeMap<&str, &JevPayloadRecord> = BTreeMap::new();
    for record in &preflight.payloads {
        if by_id
            .insert(record.source_doc_id.as_str(), record)
            .is_some()
        {
            anyhow::bail!("refusing live jev: the preflight repeats a source doc id");
        }
    }
    Ok(by_id)
}

/// Read one reviewed payload and require it to match its record and the
/// current serializer byte for byte, so the live run sends nothing new.
fn apply_reviewed_payload(
    input: &mut JevLiveInput,
    record: &JevPayloadRecord,
    dir: &Path,
) -> Result<()> {
    if record.payload_file != payload_file_name(&record.source_doc_id) {
        anyhow::bail!(
            "refusing live jev: a preflight payload does not use its private file name; rerun --jev-dry-run"
        );
    }
    let path = dir.join(&record.payload_file);
    let bytes = std::fs::read(&path)
        .with_context(|| format!("cannot read the preflight payload {}", record.payload_file))?;
    let sha256 = super::sha256_bytes(&bytes);
    if bytes.len() != record.bytes || sha256 != record.sha256 {
        anyhow::bail!(
            "refusing live jev: preflight payload {} does not match its recorded size/sha256; rerun --jev-dry-run",
            record.payload_file
        );
    }
    if bytes != input.payload {
        anyhow::bail!(
            "refusing live jev: preflight payload {} differs from the current request serialization; rerun --jev-dry-run",
            record.payload_file
        );
    }
    input.payload = bytes;
    input.payload_sha256 = sha256;
    Ok(())
}

/// Create a fresh private directory named `<base>` or `<base>-2`, `-3`, ...
///
/// An existing path is never reused (a same-second rerun must not truncate a
/// reviewed payload), and an existing payload directory is tightened to `0700`
/// on the way past so an earlier loose directory cannot stay readable.
fn create_unique_private_dir(root: &Path, base: &str) -> Result<PathBuf> {
    // `ensure_private_dir` (not `create_dir_all`): the dry run reaches here
    // before any report is written, so this is the only place that can make the
    // run root owner-only on that path (issue #36).
    super::ensure_private_dir(root)?;
    for sequence in 1..=1000 {
        let name = if sequence == 1 {
            base.to_string()
        } else {
            format!("{base}-{sequence}")
        };
        let path = root.join(name);
        match create_exclusive_private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // Never reuse it; if it is a directory from an earlier or
                // racing run, at least make sure it is owner-only.
                if path.is_dir() {
                    tighten_private_dir(&path);
                }
            }
            Err(error) => {
                return Err(error).with_context(|| format!("cannot create {}", path.display()));
            }
        }
    }
    anyhow::bail!(
        "cannot create a unique Jev payload directory under {}",
        root.display()
    )
}

/// Create one directory exclusively (fails when it already exists).
#[cfg(unix)]
fn create_exclusive_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    std::fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_exclusive_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}

/// Best-effort `0700` on an existing payload directory.
#[cfg(unix)]
fn tighten_private_dir(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn tighten_private_dir(_path: &Path) {}

/// A live run that stopped before the manifest was exhausted (issue #30).
///
/// Returned as the error of [`evaluate_jev_live`], so a stopped run is still a
/// failure: the caller keeps its non-zero exit without any extra bookkeeping.
/// The completed rows and the aggregate usage travel with it, so they can be
/// written through the same [`write_outputs`] / [`write_candidates`] the
/// completed path uses instead of being dropped on the floor.
///
/// Nothing here is per-document text: `message` is fixed wording built from the
/// stop reason and the answer's validation kind, and `Debug` prints only
/// aggregate counts.
pub struct JevLiveStopped {
    /// What completed before the stop: the rows, and a report whose
    /// `diagnostics.jev_live.stop_reason` names the reason.
    pub outcome: RunOutcome,
    /// Operator-facing wording for the stop (never response text).
    pub message: String,
}

impl std::fmt::Display for JevLiveStopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for JevLiveStopped {}

impl std::fmt::Debug for JevLiveStopped {
    /// Redacted like [`JevLiveInput`]: rows name documents, and an error's Debug
    /// can reach a log or a panic message.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JevLiveStopped")
            .field("message", &self.message)
            .field(
                "stop_reason",
                &self
                    .outcome
                    .report
                    .diagnostics
                    .jev_live
                    .as_ref()
                    .and_then(|stats| stats.stop_reason),
            )
            .field("evaluated_rows", &self.outcome.rows.len())
            .finish_non_exhaustive()
    }
}

/// What one live run accumulated, so an abort can be turned into a partial
/// outcome without repeating the report assembly (issue #30).
struct LiveAccumulation {
    rows: Vec<InputResult>,
    truths: Vec<BTreeSet<String>>,
    stats: JevLiveStats,
    /// Issue #32: what the canonical builder had to drop from the sidecar, kept
    /// next to the rows so a stopped run records it too.
    normalization: CandidateNormalization,
    skipped_missing_input: usize,
    started_at: String,
}

impl LiveAccumulation {
    /// This run as a report, with the actual spend and the payload mode
    /// recorded. Used by both the completed and the stopped path, so the two
    /// artifacts describe a run the same way.
    fn into_outcome(
        self,
        request: &RunRequest<'_>,
        corpus: &Corpus,
        include_body: bool,
    ) -> RunOutcome {
        let LiveAccumulation {
            rows,
            truths,
            mut stats,
            normalization,
            skipped_missing_input,
            started_at,
        } = self;
        let recall = recall_at_k(&rows, &truths, request.candidate_k);
        stats.reported_spend_usd =
            stats.input_tokens_reported as f64 * JEV_PRICE_PER_MTOK_USD / 1_000_000.0;
        let mut report = build_report(
            request,
            corpus,
            &None,
            rows.clone(),
            ScoreSummary {
                recall,
                shortlist: None,
            },
            RunCounts {
                skipped_missing_input,
                inputs_with_empty_terms: 0,
                term_counts: Vec::new(),
                term_sources: BTreeMap::new(),
                body_index: None,
            },
            Timestamps {
                started_at,
                finished_at: now_rfc3339(),
            },
        );
        // The recorded information source must match what actually travelled.
        report.reproducibility.information_source =
            super::systems::jev_information_source(include_body).to_string();
        report.diagnostics.jev_live = Some(stats);
        report.diagnostics.candidate_normalization = Some(normalization);
        RunOutcome { report, rows }
    }

    /// Stop here: record the reason and carry the completed part out as the
    /// error payload, so the caller persists it and still exits non-zero
    /// (issue #30). The message keeps the aggregate counts, so a caller that
    /// only logs the error still sees how far the run got.
    fn stop(
        mut self,
        request: &RunRequest<'_>,
        corpus: &Corpus,
        include_body: bool,
        reason: JevStopReason,
        message: String,
    ) -> anyhow::Error {
        self.stats.stop_reason = Some(reason);
        let message = format!(
            "{message}: {} request(s), {} transport failure(s), {} invalid answer(s) recorded",
            self.stats.requests, self.stats.transport_failures, self.stats.invalid_responses
        );
        anyhow::Error::new(JevLiveStopped {
            outcome: self.into_outcome(request, corpus, include_body),
            message,
        })
    }
}

/// Validate one file-choice answer against the offered positional ids before
/// ranking. An unoffered choice or probability key is a contract violation,
/// never a silent remap, and only its kind is returned: the value the model
/// sent is untrusted and may echo a document name (issue #31).
fn validate_file_choice_answer(
    positional_count: usize,
    answer: &FileChoiceAnswer,
) -> std::result::Result<(), JevInvalidResponseKind> {
    let positional: Vec<String> = (1..=positional_count)
        .map(|index| format!("C{index:02}"))
        .collect();
    if let Some(choice) = answer.choice.as_deref()
        && choice != "NONE"
        && !positional.contains(&choice.to_string())
    {
        return Err(JevInvalidResponseKind::UnofferedChoice);
    }
    for key in answer.probabilities.keys() {
        if key != "NONE" && !positional.contains(key) {
            return Err(JevInvalidResponseKind::UnofferedProbabilityKey);
        }
    }
    Ok(())
}

/// What one live answer produced. A contract violation is its own outcome:
/// neither a ranked prediction nor a transport failure (issue #31).
enum LiveAnswer {
    /// The ranked prediction and whether the model chose NONE.
    Ranked(Prediction, bool),
    /// The answer parsed but violated the file-choice contract.
    Invalid(JevInvalidResponseKind),
}

/// Rank one live answer: validate the choice and probability keys, then
/// rank the fixed offered set by probability. An invalid answer keeps its
/// validation kind instead of degrading silently (issue #31).
fn rank_live_answer(
    corpus: &Corpus,
    source_doc_id: &str,
    candidate_k: usize,
    offered: &[String],
    candidate_count: usize,
    answer: &FileChoiceAnswer,
) -> LiveAnswer {
    let degraded = || Prediction {
        doc_id: None,
        candidates: Vec::new(),
        candidate_count,
        terms: candidate_count,
        term_source: None,
    };
    let none = answer
        .choice
        .as_deref()
        .is_none_or(|choice| choice == "NONE");
    if let Err(kind) = validate_file_choice_answer(candidate_count, answer) {
        return LiveAnswer::Invalid(kind);
    }
    let rerank = JevRerank {
        choice: answer.choice.clone(),
        probabilities: answer.probabilities.clone(),
        input_tokens: answer.input_tokens,
    };
    match predict_jev_rerank(corpus, source_doc_id, candidate_k, offered, &|_| {
        Ok(rerank.clone())
    }) {
        Ok(prediction) => LiveAnswer::Ranked(prediction, none),
        Err(_) => LiveAnswer::Ranked(degraded(), false),
    }
}

/// The stop reason and diagnostic wording for an error that ends the run.
/// Transport failures are the only kind that is counted and tolerated.
fn fatal_jev_stop(error: &JevError) -> Option<(JevStopReason, String)> {
    let (reason, kind) = match error {
        JevError::TransportError(_) => return None,
        JevError::Authentication(_) => (JevStopReason::Authentication, "authentication error"),
        JevError::ApiError(_) => (JevStopReason::Api, "API request error"),
        JevError::ServerError(_) => (JevStopReason::Server, "server error"),
        JevError::InvalidResponse(_) => (JevStopReason::InvalidResponse, "invalid-response error"),
        JevError::Configuration(_) => (JevStopReason::Configuration, "configuration error"),
    };
    Some((
        reason,
        format!("stopping live jev after fatal {kind} (one attempt made)"),
    ))
}

fn rank_live_jev_answer(
    answer: FileChoiceAnswer,
    corpus: &Corpus,
    request: &RunRequest<'_>,
    input: &JevLiveInput,
    offered: &[String],
) -> LiveAnswer {
    let candidate_count = input.context.candidates().len();
    rank_live_answer(
        corpus,
        &input.source_doc_id,
        request.candidate_k,
        offered,
        candidate_count,
        &answer,
    )
}

/// Evaluate `System::Jev` over the frozen manifest with a live rerank
/// closure: exactly one HTTP attempt per eligible input (no retries),
/// serially, in manifest order. Authentication, API, server, configuration,
/// and invalid-response errors stop the run immediately; transport failures
/// are recorded as no-result rows, with three consecutive transport failures
/// stopping the run.
///
/// An answer that arrives but violates the file-choice contract (a choice or
/// probability key outside the offered ids) is an invalid response, not a
/// transport failure: only its kind is recorded, it never touches the
/// transport streak, and the run stops on the first one (issue #31). That
/// follows the documented invalid-response contract, and continuing would
/// spend the remaining requests on a payload/contract mismatch the answer
/// itself proves.
///
/// Request count, payload bytes, reported tokens and the projected/actual
/// cost are recorded, and nothing is capped.
///
/// The candidate sidecar's normalization is recorded as well:
/// `diagnostics.candidate_normalization` holds the aggregate counts the canonical
/// builder needed (repeats, unknown ids, the input document itself), so a run
/// says whether its sidecar was clean without naming a document (issue #32). The
/// counts come from the builder itself and are recomputed from the sealed inputs
/// — the preflight pins the same sidecar and manifest hash — so they describe the
/// list the reviewed payload carries.
///
/// A run that stops is an error, and the error is a [`JevLiveStopped`] carrying
/// the rows and the aggregate usage completed before the stop, so the caller
/// persists a partial run instead of losing it (issue #30). A stopped run never
/// looks like a completed one: `diagnostics.jev_live.stop_reason` is set, and a
/// stop before any row completed leaves `results.evaluated` at zero.
///
/// `include_body` records the payload mode in the report's information
/// source; the bytes themselves are `inputs`.
///
/// `inputs` must be the inputs returned by [`load_jev_preflight`]: they carry
/// the reviewed preflight bytes, so the live call sends exactly what was
/// dry-run and reviewed. `decide` receives that input and performs the blocking
/// HTTP call; it is invoked exactly once per eligible input. No request is made
/// for inputs without a candidate set, and such an input is not an evaluated
/// row either: it is counted in [`JevLiveStats::inputs_without_candidates`] and
/// skipped, so `evaluated` never counts a request that was not sent (issue
/// #33). A plan where nothing is eligible is refused here and by
/// [`load_jev_preflight`] before any call.
pub fn evaluate_jev_live(
    request: &RunRequest<'_>,
    candidates: &BTreeMap<String, Vec<String>>,
    inputs: &[JevLiveInput],
    include_body: bool,
    decide: &dyn Fn(&JevLiveInput) -> Result<FileChoiceAnswer, JevError>,
) -> Result<RunOutcome> {
    if request.system != System::Jev {
        anyhow::bail!("evaluate_jev_live needs System::Jev");
    }
    if !request.gate.ready {
        anyhow::bail!(
            "refusing live jev: the Spotlight index is not ready ({} reason(s)); run check-index first",
            request.gate.reasons.len()
        );
    }
    let by_source: BTreeMap<&str, &JevLiveInput> = inputs
        .iter()
        .map(|input| (input.source_doc_id.as_str(), input))
        .collect();
    let started_at = now_rfc3339();
    let corpus = Corpus::from_manifest(request.scatter);
    let mut stats = JevLiveStats {
        inputs_without_body: if include_body {
            inputs.iter().filter(|input| !input.body_included()).count()
        } else {
            0
        },
        token_upper_bound: inputs.iter().map(|input| input.payload.len() as u64).sum(),
        ..JevLiveStats::default()
    };
    stats.estimated_spend_usd =
        stats.token_upper_bound as f64 * JEV_PRICE_PER_MTOK_USD / 1_000_000.0;

    // Everything a stop has to carry out: the completed rows, the aggregate
    // usage, and the two counters the report records (issue #30).
    let mut run = LiveAccumulation {
        rows: Vec::new(),
        truths: Vec::new(),
        stats,
        normalization: CandidateNormalization::default(),
        skipped_missing_input: 0,
        started_at,
    };
    let mut consecutive_failures = 0usize;
    for entry in &request.manifest.entries {
        let Some(path) = corpus
            .doc_id_of(&entry.source_doc_id)
            .map(|doc| doc.path.clone())
        else {
            run.skipped_missing_input += 1;
            continue;
        };
        ensure_inside(corpus.root(), &path)?;
        // Issues #32/#44: the one canonical candidate list, with the counts that
        // say what normalizing the sidecar dropped. The counts cover every input
        // the payload builder examined — an input whose list normalized to
        // nothing explains itself through them even though it is skipped below —
        // and the rerank resolves `C01..` against this same list.
        let selection = super::systems::select_canonical_candidates(
            &corpus,
            &entry.source_doc_id,
            candidates
                .get(&entry.source_doc_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]),
            FILE_CHOICE_MAX_CANDIDATES,
        );
        run.normalization.record(&selection);
        // Issue #33: an input with no candidate set is not an evaluated row.
        // Nothing is sent for it, so it cannot be a miss either: it is counted
        // and skipped, and the inputs that are eligible carry the run.
        let Some(input) = by_source.get(entry.source_doc_id.as_str()) else {
            run.stats.inputs_without_candidates += 1;
            continue;
        };
        let truth = ground_truth_set(request.qrels, entry)?;
        let started = Instant::now();
        let offered = selection.doc_ids;
        let candidate_count = input.context.candidates().len();
        // A transport failure is counted (three consecutive stop the run). An
        // answer that arrives but violates the contract is its own
        // classification and stops the run at once (issue #31). A valid model
        // NONE is a decision.
        let answer = decide(input);
        run.stats.requests += 1;
        let (prediction, model_none) = match answer {
            Ok(answer) => {
                run.stats.input_tokens_reported += answer.input_tokens.unwrap_or(0);
                match rank_live_jev_answer(answer, &corpus, request, input, &offered) {
                    LiveAnswer::Ranked(prediction, model_none) => {
                        consecutive_failures = 0;
                        (prediction, model_none)
                    }
                    LiveAnswer::Invalid(kind) => {
                        run.stats.invalid_responses += 1;
                        return Err(run.stop(
                            request,
                            &corpus,
                            include_body,
                            JevStopReason::InvalidResponse,
                            format!(
                                "stopping live jev after an invalid-response answer ({}): one attempt made, no retry",
                                kind.describe()
                            ),
                        ));
                    }
                }
            }
            Err(error) => {
                if let Some((reason, message)) = fatal_jev_stop(&error) {
                    return Err(run.stop(request, &corpus, include_body, reason, message));
                }
                run.stats.transport_failures += 1;
                consecutive_failures += 1;
                (
                    Prediction {
                        doc_id: None,
                        candidates: Vec::new(),
                        candidate_count,
                        terms: candidate_count,
                        term_source: None,
                    },
                    false,
                )
            }
        };
        if model_none {
            run.stats.none_count += 1;
        }
        if consecutive_failures >= 3 {
            return Err(run.stop(
                request,
                &corpus,
                include_body,
                JevStopReason::TransportFailures,
                "stopping live jev after 3 consecutive transport failures".to_string(),
            ));
        }
        let hit = prediction_is_hit(&prediction, &truth);
        run.rows.push(InputResult {
            source_doc_id: entry.source_doc_id.clone(),
            predicted_doc_id: prediction.doc_id.clone().unwrap_or_default(),
            hit,
            latency_ms: started.elapsed().as_millis() as u64,
            candidate_count: prediction.candidate_count,
            candidates: prediction.candidates,
        });
        run.truths.push(truth);
    }

    if run.rows.is_empty() {
        anyhow::bail!(
            "nothing to evaluate: no manifest input produced an evaluated row ({} without a corpus file, {} without a candidate set). Scatter the corpus first and check the Spotlight candidate sidecar.",
            run.skipped_missing_input,
            run.stats.inputs_without_candidates
        );
    }
    Ok(run.into_outcome(request, &corpus, include_body))
}

/// Write the run JSON and the per-input CSV. Returns both paths.
pub fn write_outputs(
    workspace: &Workspace,
    report: &RunReport,
    rows: &[InputResult],
) -> Result<(PathBuf, PathBuf)> {
    let tag = timestamp_tag();
    let json_path = unique_output_path(&workspace.runs_dir(), &report.system, &tag, "json");
    let csv_path = unique_output_path(&workspace.runs_dir(), &report.system, &tag, "csv");
    super::write_json(&json_path, report)?;
    super::write_private_file(&csv_path, csv_text(rows).as_bytes())?;
    Ok((json_path, csv_path))
}

/// CSV with exactly the five columns of the request, in that order.
pub fn csv_text(rows: &[InputResult]) -> String {
    let mut out = String::from("source_doc_id,predicted_doc_id,hit,latency_ms,candidate_count\n");
    for row in rows {
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            row.source_doc_id,
            row.predicted_doc_id,
            if row.hit { 1 } else { 0 },
            row.latency_ms,
            row.candidate_count
        ));
    }
    out
}

/// Collected runs, one per system (the newest file wins).
pub fn collect_runs(dir: &Path) -> Result<Vec<RunReport>> {
    let mut newest: std::collections::BTreeMap<String, (String, RunReport)> =
        std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("cannot read run directory {}", dir.display()))?
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Ok(report) = super::read_json::<RunReport>(&path) else {
            continue;
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        match newest.get(&report.system) {
            Some((existing, _)) if existing >= &name => {}
            _ => {
                newest.insert(report.system.clone(), (name, report));
            }
        }
    }
    Ok(newest.into_values().map(|(_, report)| report).collect())
}

/// ASCII comparison table (no colour, no box drawing beyond `+--` and `|`).
pub fn comparison_table(runs: &[RunReport]) -> String {
    let mut out = String::new();
    out.push_str("+-----------+--------+----------+----------------+---------+------------+\n");
    out.push_str("| system    |  hit@1 | coverage | no result rate | mean ms | candidates |\n");
    out.push_str("+-----------+--------+----------+----------------+---------+------------+\n");
    for report in runs {
        out.push_str(&format!(
            "| {:<9} | {:>6.3} | {:>8.3} | {:>14.3} | {:>7.1} | {:>10.1} |\n",
            report.system,
            report.results.hit_at_1,
            report.results.coverage,
            report.auxiliary.no_result_rate,
            report.auxiliary.latency_ms.mean,
            report.auxiliary.candidate_count.mean
        ));
    }
    out.push_str("+-----------+--------+----------+----------------+---------+------------+\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #40: a `JevLiveInput` must not print the per-document id, a
    /// candidate basename or the body, even though it holds all three.
    #[test]
    fn a_live_input_debug_carries_no_document_identity_or_body() {
        let context = DecisionContext::from_file_choice(
            "FT911-1234.txt".to_string(),
            Some("txt".to_string()),
            Some("document".to_string()),
            &["FT911-9999.txt".to_string(), "FT911-8888.txt".to_string()],
        )
        .with_target_body(Some("the body text that must never be printed".to_string()));
        let input = JevLiveInput {
            source_doc_id: "FT911-1234".to_string(),
            context,
            // A distinctive marker: a leaked payload would otherwise be
            // invisible (`{}` looks like any struct braces).
            payload: b"PAYLOAD-MARKER-MUST-NOT-PRINT".to_vec(),
            payload_sha256: "abc123".to_string(),
        };

        let shown = format!("{input:?}");
        for leaked in [
            "FT911-1234",
            "FT911-9999",
            "FT911-8888",
            "the body text that must never be printed",
            "PAYLOAD-MARKER-MUST-NOT-PRINT",
        ] {
            assert!(!shown.contains(leaked), "{leaked:?} leaked: {shown}");
        }
        assert!(shown.contains("payload_bytes"), "{shown}");
        assert!(shown.contains("body_included"), "{shown}");
        assert!(shown.contains("candidate_count"), "{shown}");
        assert!(shown.contains("redacted"), "{shown}");
    }

    /// Issue #30: a report written before the run status existed still parses,
    /// and reads back as a completed run — which is what it was, because a
    /// stopped run wrote no report at all before this change.
    #[test]
    fn a_report_written_before_the_stop_reason_still_parses() {
        // The pre-#30/#31 shape: one `failed` count and no status field.
        let old = r#"{
            "requests": 32,
            "failed": 1,
            "none_count": 4,
            "inputs_without_body": 0,
            "input_tokens_reported": 96600,
            "token_upper_bound": 128000,
            "estimated_spend_usd": 0.005376,
            "reported_spend_usd": 0.0040572
        }"#;
        let stats: JevLiveStats = serde_json::from_str(old).expect("an old report parses");
        assert_eq!(
            stats.transport_failures, 1,
            "the old `failed` count still reads"
        );
        assert_eq!(stats.invalid_responses, 0);
        assert_eq!(stats.stop_reason, None);
        assert!(
            !stats.is_stopped(),
            "a report with no status field was a completed run"
        );

        // A completed run adds no key, so an older reader sees the same shape…
        let completed = serde_json::to_value(&stats).expect("serialize");
        assert!(
            completed.get("stop_reason").is_none(),
            "a completed run carries no stop reason: {completed}"
        );
        // …and a stopped one records the same kebab-case label it prints.
        let mut stopped = stats.clone();
        stopped.stop_reason = Some(JevStopReason::TransportFailures);
        let stopped = serde_json::to_value(&stopped).expect("serialize");
        assert_eq!(stopped["stop_reason"], "transport-failures");
        assert_eq!(
            stopped["stop_reason"],
            JevStopReason::TransportFailures.as_str()
        );
    }

    fn row(id: &str, predicted: &str, hit: bool, latency: u64, candidates: usize) -> InputResult {
        InputResult {
            source_doc_id: id.to_string(),
            predicted_doc_id: predicted.to_string(),
            hit,
            latency_ms: latency,
            candidate_count: candidates,
            candidates: Vec::new(),
        }
    }

    #[test]
    fn hit_at_1_uses_the_evaluated_denominator() {
        let rows = vec![
            row("A", "B", true, 10, 3),
            row("B", "F", false, 20, 2),
            row("C", "A", true, 30, 1),
        ];
        let results = run_results(&rows);
        assert_eq!(results.evaluated, 3);
        assert_eq!(results.hits, 2);
        assert!((results.hit_at_1 - 2.0 / 3.0).abs() < 1e-12);
        assert!((results.coverage - 1.0).abs() < 1e-12);
    }

    #[test]
    fn no_result_counts_as_a_miss_and_stays_in_the_denominator() {
        let rows = vec![row("A", "", false, 5, 0), row("B", "C", true, 5, 4)];
        let results = run_results(&rows);
        assert_eq!(results.evaluated, 2, "the empty result is not dropped");
        assert_eq!(results.hits, 1);
        assert!((results.hit_at_1 - 0.5).abs() < 1e-12);
        assert!((results.coverage - 0.5).abs() < 1e-12);
        let auxiliary = auxiliary_of(&rows);
        assert!((auxiliary.no_result_rate - 0.5).abs() < 1e-12);
        assert_eq!(auxiliary.candidate_count.mean, 2.0);
    }

    #[test]
    fn empty_run_is_zero_instead_of_nan() {
        let results = run_results(&[]);
        assert_eq!(results.evaluated, 0);
        assert_eq!(results.hit_at_1, 0.0);
        assert!(results.hit_at_1.is_finite());
        let distribution = distribution(&[]);
        assert_eq!(distribution.max, 0.0);
        assert!(distribution.mean.is_finite());
    }

    #[test]
    fn hit_at_1_does_not_depend_on_candidate_truncation() {
        let truth = BTreeSet::from(["T".to_string()]);
        let prediction = Prediction {
            doc_id: Some("T".to_string()),
            candidates: Vec::new(),
            candidate_count: 10,
            terms: 1,
            term_source: None,
        };
        assert!(prediction_is_hit(&prediction, &truth));
        assert!(!prediction_is_hit(&Prediction::default(), &truth));
    }

    #[test]
    fn recall_at_k_uses_the_first_ranked_candidates() {
        let rows = vec![
            candidate_row("A", &["X", "Y", "TRUTH"], true, 3),
            candidate_row("B", &["NOPE", "ALSO-NOPE"], false, 2),
        ];
        let truths = vec![
            std::collections::BTreeSet::from(["TRUTH".to_string()]),
            std::collections::BTreeSet::from(["OTHER".to_string()]),
        ];
        let recall = recall_at_k(&rows, &truths, 10);
        assert_eq!(recall.get("1"), Some(&0.0));
        assert_eq!(recall.get("5"), Some(&0.5));
        assert_eq!(recall.get("10"), Some(&0.5));
        assert!(!recall.contains_key("20"));
        let results = run_results_with_recall(&rows, recall.clone());
        assert_eq!(results.recall_at_k, recall);
        assert_eq!(results.hits, 1);
        assert_eq!(results.hit_at_1, 0.5);
    }

    #[test]
    fn recall_at_one_equals_hit_at_one_for_single_candidate_rows() {
        let rows = vec![
            candidate_row("A", &["TRUTH"], true, 1),
            candidate_row("B", &["NOPE"], false, 1),
            candidate_row("C", &[], false, 0),
        ];
        let truths = vec![
            std::collections::BTreeSet::from(["TRUTH".to_string()]),
            std::collections::BTreeSet::from(["TRUTH".to_string()]),
            std::collections::BTreeSet::from(["TRUTH".to_string()]),
        ];
        let recall = recall_at_k(&rows, &truths, 1);
        let results = run_results_with_recall(&rows, recall.clone());
        assert_eq!(recall.len(), 1);
        assert_eq!(results.hit_at_1, recall["1"]);
        assert_eq!(results.recall_at_k["1"], 1.0 / 3.0);
    }

    #[test]
    fn shortlist_stats_separate_conditional_hit_from_the_ceiling() {
        let rows = vec![
            candidate_row("A", &["TRUTH", "X"], true, 2),
            candidate_row("B", &[], false, 0),
            candidate_row("C", &["X"], false, 1),
        ];
        let sizes = vec![2, 0, 1];
        let has_truth = vec![true, false, true];
        let source = ShortlistSource {
            candidates: BTreeMap::from([
                ("A".to_string(), vec!["TRUTH".to_string(), "X".to_string()]),
                ("C".to_string(), vec!["X".to_string()]),
            ]),
            sha256: "abc".to_string(),
        };
        let stats = shortlist_stats(&rows, &sizes, &has_truth, &source);
        assert_eq!(stats.sidecar_inputs, 2);
        assert_eq!(stats.inputs_with_shortlist, 2);
        assert_eq!(stats.inputs_with_shortlist_truth, 2);
        assert!((stats.hit_at_1_given_shortlist - 0.5).abs() < 1e-12);
        assert!((stats.shortlist_ceiling - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(stats.sidecar_sha256, "abc");
    }

    #[test]
    fn candidate_payload_is_deterministic_and_contains_no_aggregates() {
        let report = sample_report("tfidf", 0.5);
        let rows = vec![
            candidate_row("A", &["B", "C"], true, 2),
            candidate_row("B", &[], false, 0),
        ];
        let first = candidate_payload(&report, &rows);
        let second = candidate_payload(&report, &rows);
        assert_eq!(first, second);
        assert_eq!(first.system, "tfidf");
        assert_eq!(first.candidate_k, 100);
        assert_eq!(first.inputs[0].candidates, vec!["B", "C"]);
        let json_a = serde_json::to_string(&first).unwrap();
        let json_b = serde_json::to_string(&second).unwrap();
        assert_eq!(json_a, json_b);
        assert!(!json_a.contains("hit_at_1"));
        assert!(!json_a.contains("ground_truth"));
    }

    fn candidate_row(
        id: &str,
        candidates: &[&str],
        hit: bool,
        candidate_count: usize,
    ) -> InputResult {
        InputResult {
            source_doc_id: id.to_string(),
            predicted_doc_id: candidates.first().copied().unwrap_or_default().to_string(),
            hit,
            latency_ms: 1,
            candidate_count,
            candidates: candidates.iter().map(|id| (*id).to_string()).collect(),
        }
    }

    #[test]
    fn distribution_reports_mean_median_p95_and_max() {
        let values: Vec<f64> = (1..=100).map(|value| value as f64).collect();
        let stats = distribution(&values);
        assert!((stats.mean - 50.5).abs() < 1e-9);
        assert_eq!(stats.median, 51.0);
        assert_eq!(stats.p95, 95.0);
        assert_eq!(stats.max, 100.0);
    }

    #[test]
    fn csv_has_the_five_requested_columns() {
        let text = csv_text(&[
            row("DOC001", "DOC042", true, 120, 15),
            row("DOC002", "", false, 98, 0),
        ]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "source_doc_id,predicted_doc_id,hit,latency_ms,candidate_count"
        );
        assert_eq!(lines[1], "DOC001,DOC042,1,120,15");
        assert_eq!(lines[2], "DOC002,,0,98,0");
    }

    #[test]
    fn comparison_table_is_ascii_and_lists_every_system() {
        let runs = vec![
            sample_report("kaseifu", 0.5),
            sample_report("bm25", 0.25),
            sample_report("spotlight", 0.1),
        ];
        let table = comparison_table(&runs);
        assert!(table.is_ascii());
        assert!(table.contains("kaseifu"));
        assert!(table.contains("bm25"));
        assert!(table.contains("spotlight"));
        assert_eq!(
            table.lines().count(),
            7,
            "three borders, a header and three rows"
        );
        let widths: Vec<usize> = table.lines().map(|line| line.chars().count()).collect();
        assert!(
            widths.windows(2).all(|pair| pair[0] == pair[1]),
            "every table row shares one width: {widths:?}"
        );
    }

    #[test]
    fn output_paths_do_not_overwrite_an_earlier_run() {
        let dir = std::env::temp_dir().join(format!("kaseifu-bench-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_output_path(&dir, "kaseifu", "tag", "json");
        assert_eq!(first.file_name().unwrap(), "kaseifu-tag.json");
        std::fs::write(&first, "{}").unwrap();
        let second = unique_output_path(&dir, "kaseifu", "tag", "json");
        assert_eq!(second.file_name().unwrap(), "kaseifu-tag-2.json");
        // The CSV of the same run keeps its own extension, unaffected.
        let csv = unique_output_path(&dir, "kaseifu", "tag", "csv");
        assert_eq!(csv.file_name().unwrap(), "kaseifu-tag.csv");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn sample_report(system: &str, hit_at_1: f64) -> RunReport {
        RunReport {
            benchmark: BENCHMARK_ID.to_string(),
            metric: "hit@1".to_string(),
            system: system.to_string(),
            results: RunResults {
                evaluated: 4,
                hits: 2,
                hit_at_1,
                coverage: 0.75,
                recall_at_k: BTreeMap::new(),
                shortlist: None,
            },
            auxiliary: Auxiliary {
                no_result_rate: 0.25,
                latency_ms: distribution(&[10.0, 20.0]),
                candidate_count: distribution(&[1.0, 2.0]),
            },
            scattering: ScatteringInfo {
                strategy: "uniform".to_string(),
                seed: 42,
                directory_count: 100,
                filename_strategy: "deterministic-opaque".to_string(),
                timestamp_strategy: "fixed".to_string(),
            },
            diagnostics: Diagnostics {
                inputs: 4,
                inputs_with_empty_terms: 0,
                inputs_with_zero_candidates: 1,
                skipped_missing_input: 0,
                jev_live: None,
                discovery_terms: None,
                candidate_normalization: None,
                body_index: None,
            },
            reproducibility: Reproducibility {
                kaseifu_commit: "test".to_string(),
                kaseifu_commit_dirty: false,
                rust_version: "rustc test".to_string(),
                dataset: DatasetInfo {
                    name: "test".to_string(),
                    version: "test".to_string(),
                    source_url: "test".to_string(),
                    sha256: "test".to_string(),
                    bytes: 0,
                    topics_total: 0,
                    topics_missing: Vec::new(),
                    qrels_lines: 0,
                    positive_judgments: 0,
                    rel_histogram: std::collections::BTreeMap::new(),
                    judged_docs: 0,
                    positive_docs: 0,
                },
                corpus: CorpusInfo {
                    files: 4,
                    bytes: 4,
                    tree_sha256: "test".to_string(),
                    missing_documents: 0,
                },
                manifest: ManifestRef {
                    path: "manifests/d2d.json".to_string(),
                    sha256: "test".to_string(),
                },
                macos: MacOsVersion {
                    product_version: "test".to_string(),
                    build_version: "test".to_string(),
                    arch: "test".to_string(),
                },
                spotlight: SpotlightRecord {
                    ready: true,
                    checked_at: "test".to_string(),
                    indexing_enabled: Some(true),
                    mdutil_volume_root: "Indexing enabled.".to_string(),
                    mdutil_data_volume: "Indexing enabled.".to_string(),
                    samples_total: 1,
                    samples_found_by_name: 1,
                    samples_found_by_content: 1,
                    timeout_ms: 30000,
                },
                settings: Settings {
                    seed: 42,
                    timeout_ms: 30000,
                    max_spotlight_hits: 10000,
                    search_scope: "/tmp/scope".to_string(),
                    image_metadata_spotlight: true,
                    image_metadata_exif_fallback: true,
                    candidate_k: 100,
                    gate_required: false,
                    index_name: "test".to_string(),
                    bm25: Bm25Settings {
                        k1: 1.2,
                        b: 0.75,
                        indexed_docs: 0,
                    },
                    tfidf: TfIdfSettings::default(),
                },
                information_source: "test".to_string(),
                started_at: "test".to_string(),
                finished_at: "test".to_string(),
                timeouts: 0,
            },
            constraints: CONSTRAINT_LINES
                .iter()
                .map(|line| (*line).to_string())
                .collect(),
        }
    }

    /// Issue #34: the document `print_run` writes to stdout in JSON mode is one
    /// parseable JSON document. The Jev-live and body-only paths both render
    /// through this function, so one parse covers both.
    #[test]
    fn the_json_run_report_is_one_parseable_document() {
        let report = sample_report("spotlight", 0.5);
        let document = super::super::cli::run_report_json(&report).expect("the report serializes");
        let parsed: serde_json::Value =
            serde_json::from_str(&document).expect("stdout is one json document");
        assert_eq!(parsed["system"], "spotlight");
        assert_eq!(parsed["results"]["evaluated"], 4);
        assert_eq!(parsed["results"]["hit_at_1"], 0.5);
        assert_eq!(
            document.trim_end().lines().last(),
            Some("}"),
            "no diagnostic line is appended to the document"
        );
    }

    /// Issue #51: the sanitized variant records its own constraint line and its
    /// own information source, and every variant keeps the report shape (the
    /// same five constraint lines, the same fields).
    ///
    /// The product default changed on the owner's instruction (2026-12-02): the
    /// no-flag run now reads the target's body, so the generic last line describes
    /// that, and a metadata-only run says so in its own line.
    #[test]
    fn the_sanitized_body_variant_records_its_own_source_and_constraint() {
        let fixed: Vec<String> = CONSTRAINT_LINES
            .iter()
            .map(|line| line.to_string())
            .collect();
        let sanitized = constraints_for(Some(DiscoveryTermSource::BodySanitized));
        assert_eq!(sanitized.len(), 5);
        assert_eq!(
            sanitized[4],
            super::super::systems::KASEIFU_BODY_SANITIZED_CONSTRAINT
        );
        assert!(sanitized[4].contains("sanitized document body"));
        assert_eq!(
            constraints_for(Some(DiscoveryTermSource::Body)),
            {
                let mut lines = fixed.clone();
                lines[4] = super::super::systems::KASEIFU_BODY_CONSTRAINT.to_string();
                lines
            },
            "the first body rule keeps the line it had"
        );
        assert_eq!(
            constraints_for(None),
            fixed,
            "the no-flag run is the product path and the generic line describes it"
        );
        assert!(
            fixed[4].contains("body"),
            "the generic line names the body rule"
        );
        assert_eq!(
            constraints_for(Some(DiscoveryTermSource::Metadata)),
            {
                let mut lines = fixed.clone();
                lines[4] = super::super::systems::KASEIFU_METADATA_ONLY_CONSTRAINT.to_string();
                lines
            },
            "a metadata-only run says it does not read the body"
        );

        let source = information_source_for(
            System::Kaseifu,
            Some(DiscoveryTermSource::BodySanitized),
            DiscoveryRankOrder::ScoreMtimePath,
        );
        assert_eq!(
            source,
            super::super::systems::KASEIFU_BODY_SANITIZED_INFORMATION_SOURCE
        );
        assert!(source.contains("sanitized"));
        assert_eq!(
            information_source_for(
                System::Kaseifu,
                Some(DiscoveryTermSource::Body),
                DiscoveryRankOrder::ScoreMtimePath,
            ),
            super::super::systems::KASEIFU_BODY_INFORMATION_SOURCE
        );
        assert_eq!(
            information_source_for(System::Kaseifu, None, DiscoveryRankOrder::ScoreMtimePath),
            System::Kaseifu.information_source(),
            "the product path records the product text"
        );
        assert!(
            System::Kaseifu
                .information_source()
                .contains("target document's own body"),
            "the product text states the body-first rule"
        );
        assert_eq!(
            information_source_for(
                System::Bm25,
                Some(DiscoveryTermSource::BodySanitized),
                DiscoveryRankOrder::SameParentFirst,
            ),
            System::Bm25.information_source(),
            "a term source only ever describes the kaseifu system"
        );
    }

    /// Issue #47 V2 and V3: the two metadata rules name themselves in the report,
    /// and they say they use no body terms - the product path reads the body
    /// first since the owner's 2026-12-02 decision, these runs do not.
    #[test]
    fn the_metadata_variants_record_their_own_information_source() {
        let fixed: Vec<String> = CONSTRAINT_LINES
            .iter()
            .map(|line| line.to_string())
            .collect();
        for source in [
            DiscoveryTermSource::MetadataSorted,
            DiscoveryTermSource::MetadataWordFilter,
        ] {
            assert_eq!(
                constraints_for(Some(source)),
                {
                    let mut lines = fixed.clone();
                    lines[4] = super::super::systems::KASEIFU_METADATA_ONLY_CONSTRAINT.to_string();
                    lines
                },
                "{}: five lines, and the last names the metadata-only rule",
                source.as_str()
            );
            let recorded = information_source_for(
                System::Kaseifu,
                Some(source),
                DiscoveryRankOrder::ScoreMtimePath,
            );
            assert_ne!(
                recorded,
                System::Kaseifu.information_source(),
                "{}: the report says which rule ran",
                source.as_str()
            );
            assert!(
                recorded.contains("file name and metadata terms"),
                "{}: the term source is the metadata one: {recorded}",
                source.as_str()
            );
            assert!(
                recorded.contains("no body terms") || recorded.contains("no document body terms"),
                "{}: the report says the body was not read: {recorded}",
                source.as_str()
            );
        }
        assert_eq!(
            information_source_for(
                System::Kaseifu,
                Some(DiscoveryTermSource::MetadataSorted),
                DiscoveryRankOrder::ScoreMtimePath,
            ),
            super::super::systems::KASEIFU_METADATA_SORTED_INFORMATION_SOURCE
        );
        assert_eq!(
            information_source_for(
                System::Kaseifu,
                Some(DiscoveryTermSource::MetadataWordFilter),
                DiscoveryRankOrder::ScoreMtimePath,
            ),
            super::super::systems::KASEIFU_METADATA_WORD_FILTER_INFORMATION_SOURCE
        );
        assert_eq!(
            information_source_for(
                System::Kaseifu,
                Some(DiscoveryTermSource::Metadata),
                DiscoveryRankOrder::ScoreMtimePath,
            ),
            super::super::systems::KASEIFU_METADATA_INFORMATION_SOURCE,
            "the explicit metadata rule is the pre-2026-12-02 product default and names itself"
        );
    }

    /// Issue #47 V4: the order variant is recorded next to the term source, so
    /// the two can be read together, and it leaves the product text alone when
    /// it is not selected.
    #[test]
    fn the_order_variant_is_recorded_next_to_the_term_source() {
        let product = System::Kaseifu.information_source();
        assert_eq!(
            information_source_for(System::Kaseifu, None, DiscoveryRankOrder::ScoreMtimePath),
            product,
            "the default order adds nothing to the report"
        );
        let variant =
            information_source_for(System::Kaseifu, None, DiscoveryRankOrder::SameParentFirst);
        assert!(
            variant.starts_with(product),
            "the variant describes the order on top of the product source: {variant}"
        );
        assert_eq!(
            variant,
            format!(
                "{product}; {}",
                super::super::systems::KASEIFU_SAME_PARENT_FIRST_ORDER_NOTE
            )
        );
        // It composes with a term-source variant instead of replacing it.
        let body = information_source_for(
            System::Kaseifu,
            Some(DiscoveryTermSource::Body),
            DiscoveryRankOrder::SameParentFirst,
        );
        assert!(
            body.starts_with(super::super::systems::KASEIFU_BODY_INFORMATION_SOURCE)
                && body.contains(super::super::systems::KASEIFU_SAME_PARENT_FIRST_ORDER_NOTE),
            "{body}"
        );
        assert_eq!(
            constraints_for(None).len(),
            5,
            "the order variant needs no extra constraint line"
        );
    }

    #[test]
    fn the_body_index_block_is_recorded_for_a_body_scorer_only() {
        // Issue #44: index build time and index size belong to the run that
        // built the index. A run of another system keeps the field absent, so
        // its report is the report it always was.
        let mut report = sample_report("bm25", 0.44);
        assert!(report.diagnostics.body_index.is_none());
        report.diagnostics.body_index = Some(BodyIndexStats {
            system: "bm25".to_string(),
            build_ms: 357_100,
            indexed_docs: 528_155,
            terms: 2_500_000,
            postings: 40_000_000,
            index_bytes: 1_200_000_000,
        });
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"body_index\""), "{json}");
        let parsed: RunReport = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, report, "the block survives a JSON round trip");

        // A report written before the field existed still parses, and a run
        // that builds no index does not grow the field at all.
        let absent = sample_report("spotlight", 0.16);
        let json = serde_json::to_string(&absent).unwrap();
        assert!(!json.contains("body_index"), "{json}");
        let parsed: RunReport = serde_json::from_str(&json).unwrap();
        assert!(
            parsed.diagnostics.body_index.is_none(),
            "a report without the block parses, so the field is additive"
        );
    }

    /// Issue #44: the block names a pinned rule, or, on the product path, what
    /// the inputs actually used. A run whose body fallback split the inputs is
    /// named as both instead of as the body rule alone.
    #[test]
    fn the_discovery_term_source_names_the_rule_or_what_ran() {
        assert_eq!(
            discovery_terms_source(None, &BTreeMap::from([("body", 100)])),
            "body"
        );
        assert_eq!(
            discovery_terms_source(None, &BTreeMap::from([("name-and-metadata", 100)])),
            "name-and-metadata"
        );
        assert_eq!(
            discovery_terms_source(
                None,
                &BTreeMap::from([("body", 97), ("name-and-metadata", 3)])
            ),
            "body+name-and-metadata",
            "a fallback is visible in the source name"
        );
        for pinned in [
            DiscoveryTermSource::Metadata,
            DiscoveryTermSource::MetadataSorted,
            DiscoveryTermSource::MetadataWordFilter,
            DiscoveryTermSource::Body,
            DiscoveryTermSource::BodySanitized,
        ] {
            assert_eq!(
                discovery_terms_source(Some(pinned), &BTreeMap::new()),
                pinned.as_str(),
                "a pinned run names the rule it pinned"
            );
        }
    }

    #[test]
    fn constraints_are_recorded_in_every_report() {
        let report = sample_report("kaseifu", 0.0);
        assert_eq!(report.constraints.len(), 5);
        assert!(report.constraints[0].contains("not an exhaustive ground truth"));
        assert!(report.constraints[3].contains("different information source"));
        let json = serde_json::to_string(&report).unwrap();
        let parsed: RunReport = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, report, "the report survives a JSON round trip");
        assert!(json.contains("\"results\":{\"evaluated\"") || json.contains("\"evaluated\""));
    }

    #[test]
    fn run_against_an_unready_index_is_refused() {
        let workspace = Workspace::from_root(PathBuf::from("/tmp/kaseifu-bench-refuse"));
        let qrels = Qrels::parse("301 0 A 1\n301 0 B 1\n").unwrap();
        let dataset = DatasetInfo {
            name: "t".to_string(),
            version: "t".to_string(),
            source_url: "t".to_string(),
            sha256: "t".to_string(),
            bytes: 0,
            topics_total: 1,
            topics_missing: Vec::new(),
            qrels_lines: 2,
            positive_judgments: 2,
            rel_histogram: std::collections::BTreeMap::new(),
            judged_docs: 2,
            positive_docs: 2,
        };
        let manifest = super::super::qrels::build_manifest(&qrels, dataset, 42, 0).unwrap();
        let scatter = ScatterManifest {
            benchmark: "t".to_string(),
            algorithm: "t".to_string(),
            strategy: "flat".to_string(),
            seed: 42,
            directory_count: 1,
            filename_strategy: "t".to_string(),
            timestamp_strategy: "fixed".to_string(),
            fixed_mtime_unix: 0,
            birthtime_settable: false,
            birthtime_note: String::new(),
            birthtime_observed_unix: None,
            root: "/tmp/kaseifu-bench-refuse/scattered".to_string(),
            selector: "t".to_string(),
            files: Vec::new(),
            missing_doc_ids: Vec::new(),
            total_bytes: 0,
            tree_sha256: "t".to_string(),
            manifest_sha256: "t".to_string(),
        };
        let gate = IndexReport {
            ready: false,
            reasons: vec!["not indexed".to_string()],
            root: "/tmp".to_string(),
            corpus_present: false,
            documents: 0,
            samples: Vec::new(),
            exclusions: Default::default(),
            mdutil_volume_root: String::new(),
            mdutil_data_volume: String::new(),
            indexing_enabled: None,
            macos: MacOsVersion {
                product_version: String::new(),
                build_version: String::new(),
                arch: String::new(),
            },
            checked_at: String::new(),
            timeout_ms: 10,
        };
        let request = RunRequest {
            workspace: &workspace,
            manifest: &manifest,
            manifest_path: PathBuf::from("/tmp/kaseifu-bench-refuse/manifests/d2d.json"),
            scatter: &scatter,
            qrels: &qrels,
            gate: &gate,
            system: System::Kaseifu,
            seed: 42,
            bm25: Bm25Params::default(),
            bm25_max_docs: 0,
            candidate_k: 100,
            timeout_ms: 10,
            discovery_terms: None,
            discovery_rank: DiscoveryRankOrder::ScoreMtimePath,
            timeout_counter: None,
        };
        let error = evaluate(&request, |_, _| Ok(Vec::new()))
            .unwrap_err()
            .to_string();
        assert!(error.contains("not ready"), "{error}");
    }

    /// Issue #33: a preflight that covers no request is not coverage of a
    /// non-empty manifest, even when the plan currently has nothing eligible
    /// either. It used to pass because `0 == 0`.
    #[test]
    fn a_zero_request_preflight_does_not_cover_a_non_empty_manifest() {
        let preflight = JevDryRunManifest {
            system: System::Jev.as_str().to_string(),
            model: "jev-latest".to_string(),
            include_body: true,
            d2d_manifest_sha256: "0".repeat(64),
            candidates_sha256: "0".repeat(64),
            requests: 0,
            total_bytes: 0,
            token_upper_bound: 0,
            estimated_spend_usd: 0.0,
            payloads: Vec::new(),
        };
        let error = verify_preflight_coverage(&preflight, 0, 32)
            .expect_err("zero requests is not coverage of a 32-input manifest");
        assert!(
            error.to_string().contains("covers no request(s)"),
            "{error}"
        );
        // An empty manifest has nothing to cover, so the count check is what
        // answers there; the refusal for a plan with no eligible input is
        // `JevNothingEligible`, not a coverage claim.
        assert!(verify_preflight_coverage(&preflight, 0, 0).is_ok());
    }

    /// Issue #33: the refusal names the reason and stays aggregate — counts
    /// only, never a document id.
    #[test]
    fn the_nothing_eligible_refusal_names_the_reason_in_aggregate_terms() {
        let no_candidates = JevNothingEligible {
            manifest_inputs: 4,
            without_source: 0,
            without_candidates: 4,
        };
        let text = no_candidates.to_string();
        assert!(text.contains("no input has a candidate set"), "{text}");
        assert!(text.contains("0 of 4 manifest input(s) eligible"), "{text}");

        let no_source = JevNothingEligible {
            manifest_inputs: 2,
            without_source: 2,
            without_candidates: 0,
        };
        assert_eq!(
            no_source.reason(),
            "no manifest input has a file in the corpus"
        );

        let empty = JevNothingEligible::default();
        assert_eq!(empty.reason(), "the D2D manifest has no inputs");
    }
}
