//! `kaseifu-bench` command line (research / evaluation interface).
//!
//! This is a separate binary on purpose: the request describes a research
//! interface, and keeping it out of the product CLI leaves `kaseifu --help`,
//! the zsh completion and the README contract untouched.
//!
//! Output is plain ASCII, never coloured, and identical whether or not stdout
//! is a terminal: the reports are the product of this tool.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};

use super::gate::{IndexReport, check_index, check_index_layout_only};
use super::qrels::{
    D2dManifest, DatasetInfo, Qrels, build_manifest, load_manifest, newest_manifest,
};
use super::run::{
    RunOutcome, RunRequest, ShortlistSource, collect_runs, comparison_table, evaluate,
    evaluate_with_shortlist, jev_dry_run_payloads, write_candidates, write_outputs,
};
use super::scatter::{
    FILENAME_DOCNO, FILENAME_OPAQUE, STRATEGY_FLAT, STRATEGY_UNIFORM, ScatterManifest, cleanup,
    scatter_with_filename, verify_scatter,
};
use super::search::ScopedSearch;
use super::systems::{Bm25Params, DiscoveryRankOrder, DiscoveryTermSource, System};
use super::{
    BENCHMARK_ID, DEFAULT_CANDIDATE_K, DEFAULT_INDEX_SAMPLES, DEFAULT_MAX_INPUTS, DEFAULT_SEED,
    DEFAULT_TIMEOUT_MS, Workspace,
};
use crate::discovery::ShapeCoefficients;

/// Output format of the command itself (the run JSON/CSV files are always
/// written; this only controls what the terminal shows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Json,
}

fn parse_candidate_k(value: &str) -> Result<usize, String> {
    let parsed: usize = value
        .parse()
        .map_err(|_| format!("candidate K is not a non-negative integer: {value}"))?;
    if parsed == 0 {
        Err("candidate K must be at least 1".to_string())
    } else {
        Ok(parsed)
    }
}

/// The three path-shape coefficients, spelled as their constants are.
const SHAPE_COEFFICIENT_NAMES: [&str; 3] = ["depth-per-level", "worktree", "known-dir"];

/// `--shape-coefficients depth-per-level=<number>,worktree=<number>,known-dir=<number>`
/// (issue #23).
///
/// All three are required: a calibration changes one coefficient at a time
/// against the shipped values of the others, so a partial set would silently
/// mean "the shipped value" for the missing one and the arm would be mislabelled.
fn parse_shape_coefficients(value: &str) -> Result<ShapeCoefficients, String> {
    let mut given: [Option<f64>; 3] = [None; 3];
    for part in value.split(',') {
        let (name, raw) = part
            .split_once('=')
            .ok_or_else(|| format!("shape coefficient is not name=value: {part}"))?;
        let name = name.trim();
        let slot = SHAPE_COEFFICIENT_NAMES
            .iter()
            .position(|known| *known == name)
            .ok_or_else(|| {
                format!(
                    "unknown shape coefficient: {name} (expected {})",
                    SHAPE_COEFFICIENT_NAMES.join(", ")
                )
            })?;
        if given[slot].is_some() {
            return Err(format!("shape coefficient given twice: {name}"));
        }
        given[slot] = Some(shape_coefficient_value(name, raw.trim())?);
    }
    let missing: Vec<&str> = SHAPE_COEFFICIENT_NAMES
        .iter()
        .enumerate()
        .filter(|(slot, _)| given[*slot].is_none())
        .map(|(_, name)| *name)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "shape coefficients must give all three names; missing {}",
            missing.join(", ")
        ));
    }
    match given {
        [Some(depth_per_level), Some(worktree), Some(known_dir)] => Ok(ShapeCoefficients {
            depth_per_level,
            worktree,
            known_dir,
        }),
        // Unreachable: every name is checked above, so all three slots are filled.
        _ => Err("shape coefficients are incomplete".to_string()),
    }
}

/// One coefficient: a finite number between 0 and 1.
///
/// Directory scores are clamped to `0..=1`, so a coefficient outside that range
/// is no longer a penalty or a bonus; `NaN` and the infinities are refused
/// because they would make every comparison in the ranking arbitrary.
fn shape_coefficient_value(name: &str, raw: &str) -> Result<f64, String> {
    let value: f64 = raw
        .parse()
        .map_err(|_| format!("{name} is not a number: {raw}"))?;
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!("{name} must be between 0 and 1: {raw}"));
    }
    Ok(value)
}

#[derive(Debug, Parser)]
#[command(
    name = "kaseifu-bench",
    version,
    about = "kaseifu TREC benchmark (research interface, not part of the product workflow)",
    long_about = "Evaluates related-document selection (Hit@1) on a document-to-document\n\
ground truth derived from the official TREC Robust04 qrels.\n\
The corpus is only read: this tool never moves, deletes, renames or rewrites\n\
a corpus document, and it never searches outside the benchmark workspace."
)]
pub struct Cli {
    /// Benchmark workspace root.
    #[arg(long, global = true, value_name = "DIR")]
    pub workspace: Option<PathBuf>,

    /// Output format for this command.
    #[arg(long, global = true, value_enum, default_value_t = Format::Text)]
    pub format: Format,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check that the dataset files exist and parse.
    Validate {
        /// Override the qrels path.
        #[arg(long, value_name = "FILE")]
        qrels: Option<PathBuf>,
    },

    /// Derive the D2D ground truth and write a frozen manifest.
    Prepare {
        /// Number of evaluated inputs (0 = every eligible input).
        #[arg(long, default_value_t = DEFAULT_MAX_INPUTS)]
        max_inputs: usize,

        #[arg(long, default_value_t = DEFAULT_SEED)]
        seed: u64,

        /// Override the qrels path.
        #[arg(long, value_name = "FILE")]
        qrels: Option<PathBuf>,
    },

    /// Ask Spotlight whether the scattered corpus is fully indexed.
    CheckIndex {
        /// Number of corpus documents probed.
        #[arg(long, default_value_t = DEFAULT_INDEX_SAMPLES)]
        samples: usize,

        #[arg(long, default_value_t = DEFAULT_TIMEOUT_MS)]
        timeout_ms: u64,
    },

    /// Copy the corpus into the workspace as scattered documents.
    Scatter {
        /// Directory holding one file per document (default: <workspace>/corpus).
        #[arg(long, value_name = "DIR")]
        source: Option<PathBuf>,

        /// flat (one directory) or uniform (seeded random directories).
        #[arg(long, default_value = STRATEGY_UNIFORM)]
        strategy: String,

        #[arg(long, default_value_t = DEFAULT_SEED)]
        seed: u64,

        /// Directory count for --strategy uniform.
        #[arg(long, default_value_t = 100)]
        directories: usize,

        /// File name strategy: docno (original document id) or opaque
        /// (seeded deterministic name). The extension is fixed to .txt.
        #[arg(long, default_value = FILENAME_OPAQUE)]
        filename: String,
    },

    /// Re-check the scattered corpus against its manifest.
    VerifyScatter,

    /// Remove the files this benchmark created (dry run by default).
    Cleanup {
        #[arg(long)]
        execute: bool,

        /// Confirm the deletion (required together with --execute).
        #[arg(long, requires = "execute")]
        yes: bool,
    },

    /// Evaluate one system over the frozen manifest. kaseifu, spotlight and
    /// jev require a ready Spotlight index; bm25, tfidf and random do not.
    /// jev additionally needs --jev-candidates (a real Spotlight
    /// candidates-spotlight sidecar) and one of --jev-dry-run (offline
    /// payloads, no API call) or --jev-live (explicit opt-in live pilot, which
    /// also requires --jev-preflight).
    Run {
        /// kaseifu, bm25, tfidf, spotlight, random or jev.
        #[arg(long, default_value = "kaseifu")]
        system: String,

        #[arg(long, default_value_t = DEFAULT_SEED)]
        seed: u64,

        /// Per-mdfind timeout in milliseconds.
        #[arg(long, default_value_t = DEFAULT_TIMEOUT_MS)]
        timeout_ms: u64,

        /// BM25/TF-IDF index size guard (0 = index every corpus document).
        #[arg(long, default_value_t = 0)]
        bm25_max_docs: usize,

        /// Maximum ranked candidate ids kept per input; recall@K uses
        /// thresholds at or below this value. Must be at least 1.
        #[arg(
            long,
            default_value_t = DEFAULT_CANDIDATE_K,
            value_parser = parse_candidate_k
        )]
        candidate_k: usize,

        /// Override the qrels path.
        #[arg(long, value_name = "FILE")]
        qrels: Option<PathBuf>,

        /// Score only a frozen Spotlight candidate list. Valid only with
        /// --system bm25 or --system tfidf; takes a
        /// candidates-spotlight-*.json sidecar. The source document, duplicate
        /// ids and ids outside the corpus are removed by the same canonical
        /// builder the Jev rerank uses, so the result is a permutation of the
        /// same top-20 Jev sees.
        #[arg(long, value_name = "FILE")]
        shortlist: Option<PathBuf>,

        /// Kaseifu Discovery term source for this benchmark run. Omit to run
        /// the product path: the target document's own body terms when the body
        /// yields any (plain text or Markdown, UTF-8, at most 1 MiB), else its
        /// file name and metadata terms. `metadata` uses the file name and
        /// metadata only (the product default before the owner made the #51 body
        /// rule the standard), `body` the unsanitized body terms only (issue
        /// #47), `body-sanitized` the #51 body rule only (markup removed, NFKC +
        /// lowercase, runs cut at script boundaries with Hiragana-only runs
        /// dropped, English stopwords dropped, at most 3 terms when the body has
        /// Han or Katakana), and `metadata-sorted` / `metadata-word-filter` the
        /// metadata terms with one rule changed (issue #47 V2 / V3). Nothing
        /// falls back when a body rule is named. Rejected for every other
        /// system.
        #[arg(long, value_name = "SOURCE")]
        discovery_terms: Option<String>,

        /// Document order for Kaseifu Discovery's candidates in this benchmark
        /// run: `score-mtime-path` (the order this harness already uses: score,
        /// then age, then path) or `same-parent-first` (benchmark-only variant
        /// of issue #47 V4: candidates in the input's own directory first, then
        /// that same order; the candidate set is unchanged). Omit to keep the
        /// default path byte-identical; rejected for every other system.
        #[arg(long, value_name = "ORDER")]
        discovery_rank: Option<String>,

        /// Spotlight candidate sidecar for --system jev (a
        /// candidates-<system>-<tag>.json sidecar mapping source doc ids to
        /// candidate doc ids in rank order).
        #[arg(long, value_name = "FILE")]
        jev_candidates: Option<PathBuf>,

        /// Build the Jev file-choice payloads offline and stop (no API call).
        /// Writes a private runs/jev-payloads-<tag>[-N]/ directory (the suffix
        /// keeps same-second runs apart) with a size/hash manifest.
        /// Not with `--jev-live`: one run is either a dry run or a live pilot.
        #[arg(long, default_value_t = false, conflicts_with = "jev_live")]
        jev_dry_run: bool,

        /// Explicit opt-in for the live Jev pilot (exactly one attempt per
        /// eligible input, no retries, stop on the first
        /// API/auth/server/invalid-response error or after 3 consecutive
        /// transport failures).
        /// Requires a ready Spotlight index, a real Spotlight candidate
        /// sidecar, `--jev-preflight`, `--jev-include-body` and
        /// `KASEIFU_KEY_SOURCE=env` with the key in the environment or the
        /// checkout `.env` (the Keychain is not used). The run verifies the
        /// preflight (model, payload mode, D2D manifest, candidate sidecar,
        /// every payload hash) before it resolves any credential, and sends
        /// exactly the reviewed bytes. Credentials are never printed; only
        /// payload hashes and aggregate usage are logged.
        #[arg(long, default_value_t = false)]
        jev_live: bool,

        /// Private preflight manifest from `--jev-dry-run` (the
        /// `payloads-manifest.json` it printed). Required by `--jev-live`:
        /// the live run refuses unless the preflight matches the current
        /// model, payload mode, D2D manifest, candidate sidecar, and payload
        /// bytes. Refused with `--jev-dry-run`, which has no preflight to
        /// check yet.
        #[arg(
            long,
            value_name = "FILE",
            requires = "jev_live",
            conflicts_with = "jev_dry_run"
        )]
        jev_preflight: Option<PathBuf>,

        /// Include the target document's `<TEXT>` body in each Jev
        /// file-choice request. Off by default: requests carry target
        /// filename/extension/type and candidate basenames only. Required by
        /// `--jev-live`, which only sends the reviewed body-inclusive mode.
        /// Only the target body is added; candidate bodies, full paths, qrels
        /// and topic text never travel.
        #[arg(long, default_value_t = false)]
        jev_include_body: bool,
    },

    /// Measure the path-shape coefficients on a generated fixture (issue #23).
    ///
    /// Writes the fixture under --fixture, ranks every labelled input with the
    /// given coefficients, and prints the aggregates one calibration round
    /// compares. No TREC data and no real home layout is read or written.
    Calibrate {
        /// Private directory for the generated fixture. Absolute, outside a git
        /// working tree and outside the folders discovery never offers; it is
        /// created when missing and its generated files are rewritten.
        #[arg(long, value_name = "DIR")]
        fixture: PathBuf,

        /// All three path-shape coefficients, explicitly:
        /// depth-per-level=<number>,worktree=<number>,known-dir=<number>, each
        /// between 0 and 1. Omit to keep the shipped constants.
        #[arg(
            long,
            value_name = "KEY=VALUE,...",
            value_parser = parse_shape_coefficients
        )]
        shape_coefficients: Option<ShapeCoefficients>,

        /// Per-mdfind timeout in milliseconds.
        #[arg(long, default_value_t = DEFAULT_TIMEOUT_MS)]
        timeout_ms: u64,
    },

    /// Measure the Phase 9 numbers (FFI, inference, session reuse, folder
    /// sampling, video, memory) on this machine.
    Perf {
        /// Repetitions of every measured call.
        #[arg(long, default_value_t = 3)]
        generations: usize,

        /// Reuse one inference session per instruction set (the product
        /// creates one session per generation).
        #[arg(long)]
        reuse_session: bool,

        /// Also generate for two different documents through one reused
        /// session and report whether the first one bleeds into the second.
        #[arg(long)]
        bleed: bool,

        /// Entries in the synthetic folder used for the sampling measurement.
        #[arg(long, default_value_t = 260)]
        folder_entries: usize,

        /// Synthetic documents planned with one real generation each (0 = off).
        #[arg(long, default_value_t = 0)]
        batch_plan: usize,

        /// A PNG or JPEG to time Apple Vision on.
        #[arg(long, value_name = "FILE")]
        image: Option<PathBuf>,

        /// A video to time AVFoundation and Vision on (any duration).
        #[arg(long, value_name = "FILE")]
        video: Option<PathBuf>,
    },

    /// Compare the newest run of every system.
    Compare,
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(&cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(1)
        }
    }
}

fn workspace_of(cli: &Cli) -> Result<Workspace> {
    Ok(match &cli.workspace {
        Some(root) => Workspace::from_root(crate::benchmark::normalize_path(root)),
        None => Workspace::from_default_root()?,
    })
}

fn qrels_path_of(workspace: &Workspace, override_path: Option<&PathBuf>) -> PathBuf {
    override_path
        .cloned()
        .unwrap_or_else(|| workspace.qrels_path())
}

fn dispatch(cli: &Cli) -> Result<ExitCode> {
    let workspace = workspace_of(cli)?;
    match &cli.command {
        Command::Validate { qrels } => validate(cli, &workspace, qrels.as_ref()),
        Command::Prepare {
            max_inputs,
            seed,
            qrels,
        } => prepare(cli, &workspace, qrels.as_ref(), *seed, *max_inputs),
        Command::CheckIndex {
            samples,
            timeout_ms,
        } => check_index_command(cli, &workspace, *samples, *timeout_ms),
        Command::Scatter {
            source,
            strategy,
            seed,
            directories,
            filename,
        } => scatter_command(
            cli,
            &workspace,
            source.as_ref(),
            strategy,
            *seed,
            *directories,
            filename,
        ),
        Command::VerifyScatter => verify_scatter_command(cli, &workspace),
        Command::Cleanup { execute, yes } => cleanup_command(cli, &workspace, *execute, *yes),
        Command::Run {
            system,
            seed,
            timeout_ms,
            bm25_max_docs,
            candidate_k,
            qrels,
            shortlist,
            discovery_terms,
            discovery_rank,
            jev_candidates,
            jev_dry_run,
            jev_live,
            jev_preflight,
            jev_include_body,
        } => run_command(
            cli,
            &workspace,
            RunOptions {
                system: System::parse(system)?,
                seed: *seed,
                timeout_ms: *timeout_ms,
                bm25_max_docs: *bm25_max_docs,
                candidate_k: *candidate_k,
                qrels: qrels.clone(),
                shortlist: shortlist.clone(),
                discovery_terms: discovery_terms
                    .as_deref()
                    .map(DiscoveryTermSource::parse)
                    .transpose()?,
                discovery_rank: discovery_rank
                    .as_deref()
                    .map(DiscoveryRankOrder::parse)
                    .transpose()?,
                jev_candidates: jev_candidates.clone(),
                jev_dry_run: *jev_dry_run,
                jev_live: *jev_live,
                jev_preflight: jev_preflight.clone(),
                jev_include_body: *jev_include_body,
            },
        ),
        Command::Compare => compare_command(cli, &workspace),
        Command::Calibrate {
            fixture,
            shape_coefficients,
            timeout_ms,
        } => calibrate_command(
            cli,
            fixture,
            shape_coefficients.unwrap_or_default(),
            *timeout_ms,
        ),
        Command::Perf {
            generations,
            reuse_session,
            bleed,
            folder_entries,
            image,
            video,
            batch_plan,
        } => perf_command(
            cli,
            super::perf::PerfRequest {
                generations: *generations,
                reuse_session: *reuse_session,
                bleed: *bleed,
                folder_entries: *folder_entries,
                image: image.clone(),
                video: video.clone(),
                batch_plan: *batch_plan,
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
        ),
    }
}

/// `perf`: measure and print (this command never writes to the workspace).
fn perf_command(cli: &Cli, request: super::perf::PerfRequest) -> Result<ExitCode> {
    let report = super::perf::run(&request)?;
    match cli.format {
        Format::Json => emit_json(&report)?,
        Format::Text => super::perf::print_text(&report),
    }
    Ok(ExitCode::SUCCESS)
}

fn emit_json<T: serde::Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
struct ValidationReport {
    benchmark: String,
    workspace: String,
    qrels: QrelsReport,
    corpus: CorpusReport,
}

#[derive(serde::Serialize)]
struct QrelsReport {
    path: String,
    present: bool,
    bytes: u64,
    sha256: String,
    lines: u64,
    topics_total: u64,
    topics_missing: Vec<u32>,
    positive_judgments: u64,
    positive_docs: u64,
    judged_docs: u64,
    rel_histogram: std::collections::BTreeMap<String, u64>,
}

#[derive(serde::Serialize)]
struct CorpusReport {
    path: String,
    present: bool,
    documents: usize,
    root_excluded_by_discovery_rules: bool,
    note: String,
}

fn validate(cli: &Cli, workspace: &Workspace, override_path: Option<&PathBuf>) -> Result<ExitCode> {
    let qrels_path = qrels_path_of(workspace, override_path);
    if !qrels_path.is_file() {
        println!("FAIL qrels: not found: {}", qrels_path.display());
        println!(
            "note: download it from {} and place it in {}",
            super::qrels::QRELS_URL,
            workspace.datasets_dir().display()
        );
        println!("note: this tool never fabricates data; the run stops here");
        return Ok(ExitCode::from(1));
    }
    let qrels = Qrels::load(&qrels_path)?;
    let dataset = DatasetInfo::from_file(&qrels_path, &qrels)?;
    let corpus_path = workspace.corpus_dir();
    let documents = count_documents(&corpus_path);
    let root_excluded =
        crate::discovery::is_excluded_destination(corpus_path.to_string_lossy().as_ref());

    let report = ValidationReport {
        benchmark: BENCHMARK_ID.to_string(),
        workspace: workspace.root().to_string_lossy().to_string(),
        qrels: QrelsReport {
            path: qrels_path.to_string_lossy().to_string(),
            present: true,
            bytes: dataset.bytes,
            sha256: dataset.sha256.clone(),
            lines: qrels.summary.qrels_lines,
            topics_total: qrels.summary.topics_total,
            topics_missing: qrels.summary.topics_missing.clone(),
            positive_judgments: qrels.summary.positive_judgments,
            positive_docs: qrels.summary.positive_docs,
            judged_docs: qrels.summary.judged_docs,
            rel_histogram: qrels.summary.rel_histogram.clone(),
        },
        corpus: CorpusReport {
            path: corpus_path.to_string_lossy().to_string(),
            present: documents > 0,
            documents,
            root_excluded_by_discovery_rules: root_excluded,
            note: if documents == 0 {
                "no documents found; qrels-only work (prepare) can continue".to_string()
            } else {
                "corpus present; scatter it before running an evaluation".to_string()
            },
        },
    };

    if cli.format == Format::Json {
        emit_json(&report)?;
    } else {
        println!("kaseifu-bench validate");
        println!("benchmark: {}", report.benchmark);
        println!("workspace: {}", report.workspace);
        println!(
            "PASS qrels: {} ({} B, sha256 {})",
            qrels_path.display(),
            report.qrels.bytes,
            report.qrels.sha256
        );
        println!(
            "     lines {} / topics {} / missing {:?} / positive judgments {} / positive docs {} / judged docs {}",
            report.qrels.lines,
            report.qrels.topics_total,
            report.qrels.topics_missing,
            report.qrels.positive_judgments,
            report.qrels.positive_docs,
            report.qrels.judged_docs
        );
        println!("     relevance grades: {:?}", report.qrels.rel_histogram);
        if report.corpus.present {
            println!(
                "PASS corpus: {} ({} document(s))",
                report.corpus.path, report.corpus.documents
            );
        } else {
            println!(
                "SKIP corpus: not present at {} (qrels-only work can continue)",
                report.corpus.path
            );
        }
    }

    if root_excluded {
        println!(
            "FAIL corpus root: dropped by discovery exclusion rules (src/discovery/destinations.rs:112): {}",
            corpus_path.display()
        );
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::SUCCESS)
}

fn count_documents(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file() && !entry.file_name().to_string_lossy().starts_with('.')
        })
        .count()
}

// ---------------------------------------------------------------------------
// prepare
// ---------------------------------------------------------------------------

fn prepare(
    cli: &Cli,
    workspace: &Workspace,
    override_path: Option<&PathBuf>,
    seed: u64,
    max_inputs: usize,
) -> Result<ExitCode> {
    let qrels_path = qrels_path_of(workspace, override_path);
    if !qrels_path.is_file() {
        println!("FAIL qrels: not found: {}", qrels_path.display());
        return Ok(ExitCode::from(1));
    }
    workspace.ensure_layout()?;
    let qrels = Qrels::load(&qrels_path)?;
    let dataset = DatasetInfo::from_file(&qrels_path, &qrels)?;
    let manifest = build_manifest(&qrels, dataset, seed, max_inputs)?;
    let file_name = if max_inputs == 0 {
        format!("d2d-seed{seed}-all.json")
    } else {
        format!("d2d-seed{seed}-{max_inputs}.json")
    };
    let path = workspace.manifests_dir().join(file_name);
    super::write_json(&path, &manifest)?;

    if cli.format == Format::Json {
        emit_json(&manifest)?;
    } else {
        println!("kaseifu-bench prepare");
        println!(
            "inputs: {} selected / {} eligible (seed {}, algorithm {})",
            manifest.sampling.selected,
            manifest.sampling.eligible_inputs,
            manifest.sampling.seed,
            manifest.sampling.algorithm
        );
        println!(
            "excluded inputs without ground truth: {}",
            manifest.excluded_no_ground_truth
        );
        println!("manifest: {}", path.display());
        println!("manifest sha256: {}", manifest.manifest_sha256);
        println!(
            "derivation: {} (positive only, self excluded, negative judgments unused)",
            manifest.derivation.rule
        );
    }
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------
// check-index
// ---------------------------------------------------------------------------

fn check_index_command(
    cli: &Cli,
    workspace: &Workspace,
    samples: usize,
    timeout_ms: u64,
) -> Result<ExitCode> {
    let report = load_gate(workspace, samples, timeout_ms)?;
    if cli.format == Format::Json {
        emit_json(&report)?;
    } else {
        println!("kaseifu-bench check-index");
        println!("corpus root: {}", report.root);
        println!(
            "documents: {} (corpus present: {})",
            report.documents, report.corpus_present
        );
        println!(
            "macOS: {} (build {}) {}",
            report.macos.product_version, report.macos.build_version, report.macos.arch
        );
        println!(
            "spotlight indexing: {:?} / mdutil volume root: {} / data volume: {}",
            report.indexing_enabled, report.mdutil_volume_root, report.mdutil_data_volume
        );
        for probe in &report.samples {
            println!(
                "probe {}: by name {} / by content {:?}",
                probe.relative_path, probe.found_by_name, probe.found_by_content
            );
        }
        println!(
            "directories checked for exclusion: {} (excluded {})",
            report.exclusions.checked_directories,
            report.exclusions.excluded_directories.len()
        );
        println!("checked at: {}", report.checked_at);
        if report.ready {
            println!("PASS index: ready (an evaluation may start)");
        } else {
            for reason in &report.reasons {
                println!("FAIL index: {reason}");
            }
            println!("note: results measured against an incomplete index are not results");
        }
    }
    if report.ready {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(1))
    }
}

/// Read the scattering manifest if it exists, then probe the index.
fn load_gate(workspace: &Workspace, samples: usize, timeout_ms: u64) -> Result<IndexReport> {
    match load_scatter_manifest(workspace)? {
        Some(manifest) => check_index(workspace, &manifest, samples, timeout_ms),
        None => check_index_layout_only(workspace, timeout_ms),
    }
}

fn load_scatter_manifest(workspace: &Workspace) -> Result<Option<ScatterManifest>> {
    let path = workspace.scatter_manifest_path();
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(super::read_json(&path)?))
}

// ---------------------------------------------------------------------------
// scatter / verify-scatter / cleanup
// ---------------------------------------------------------------------------

fn scatter_command(
    cli: &Cli,
    workspace: &Workspace,
    source: Option<&PathBuf>,
    strategy: &str,
    seed: u64,
    directories: usize,
    filename: &str,
) -> Result<ExitCode> {
    if filename != FILENAME_OPAQUE && filename != FILENAME_DOCNO {
        println!("FAIL filename: {filename} (expected {FILENAME_DOCNO} or {FILENAME_OPAQUE})");
        return Ok(ExitCode::from(1));
    }
    let source = source.cloned().unwrap_or_else(|| workspace.corpus_dir());
    if !source.is_dir() {
        println!(
            "FAIL corpus: not present at {} (place the TREC documents there first)",
            source.display()
        );
        return Ok(ExitCode::from(1));
    }
    if strategy != STRATEGY_FLAT && strategy != STRATEGY_UNIFORM {
        println!("FAIL strategy: {strategy} (expected {STRATEGY_FLAT} or {STRATEGY_UNIFORM})");
        return Ok(ExitCode::from(1));
    }
    workspace.ensure_layout()?;
    let known: Vec<String> = qrels_candidate(workspace)
        .map(|path| Qrels::load(&path).map(|qrels| qrels.positive_doc_ids()))
        .transpose()?
        .unwrap_or_default();
    let manifest = scatter_with_filename(
        workspace,
        &source,
        strategy,
        seed,
        directories,
        filename,
        &known,
    )?;
    let path = workspace.scatter_manifest_path();
    super::write_json(&path, &manifest)?;

    if cli.format == Format::Json {
        emit_json(&manifest)?;
    } else {
        println!("kaseifu-bench scatter");
        println!("source: {}", source.display());
        println!("scattered to: {}", manifest.root);
        println!(
            "strategy {} / seed {} / directories {} / files {} / bytes {}",
            manifest.strategy,
            manifest.seed,
            manifest.directory_count,
            manifest.files.len(),
            manifest.total_bytes
        );
        println!(
            "filename {} / timestamp {} (fixed mtime {})",
            manifest.filename_strategy, manifest.timestamp_strategy, manifest.fixed_mtime_unix
        );
        println!("birthtime settable: {}", manifest.birthtime_settable);
        println!("manifest: {}", path.display());
        println!("manifest sha256: {}", manifest.manifest_sha256);
        println!("tree sha256: {}", manifest.tree_sha256);
    }
    Ok(ExitCode::SUCCESS)
}

fn qrels_candidate(workspace: &Workspace) -> Option<PathBuf> {
    let path = workspace.qrels_path();
    path.is_file().then_some(path)
}

fn verify_scatter_command(cli: &Cli, workspace: &Workspace) -> Result<ExitCode> {
    let Some(manifest) = load_scatter_manifest(workspace)? else {
        println!(
            "FAIL scatter manifest: not found at {}",
            workspace.scatter_manifest_path().display()
        );
        return Ok(ExitCode::from(1));
    };
    let report = verify_scatter(&manifest)?;
    if cli.format == Format::Json {
        emit_json(&report)?;
    } else {
        println!("kaseifu-bench verify-scatter");
        println!(
            "checked {} file(s): missing {} / size {} / digest {} / mtime {} / filename {} / extra {}",
            report.checked,
            report.missing.len(),
            report.size_mismatch.len(),
            report.digest_mismatch.len(),
            report.mtime_mismatch.len(),
            report.filename_mismatch.len(),
            report.extra_files.len()
        );
        for path in report
            .missing
            .iter()
            .chain(&report.size_mismatch)
            .chain(&report.digest_mismatch)
            .chain(&report.mtime_mismatch)
            .chain(&report.filename_mismatch)
            .chain(&report.extra_files)
            .take(5)
        {
            println!("  {path}");
        }
        if report.ok() {
            println!("PASS scatter: every file matches the manifest");
        } else {
            println!("FAIL scatter: the scattered corpus drifted from the manifest");
        }
    }
    if report.ok() {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(1))
    }
}

fn cleanup_command(cli: &Cli, workspace: &Workspace, execute: bool, yes: bool) -> Result<ExitCode> {
    let Some(manifest) = load_scatter_manifest(workspace)? else {
        println!(
            "FAIL scatter manifest: not found at {}",
            workspace.scatter_manifest_path().display()
        );
        return Ok(ExitCode::from(1));
    };
    if execute && !yes {
        println!("FAIL cleanup: --execute needs --yes (nothing was deleted)");
        return Ok(ExitCode::from(1));
    }
    let report = cleanup(&manifest, execute)?;
    if cli.format == Format::Json {
        emit_json(&report)?;
    } else {
        println!("kaseifu-bench cleanup");
        println!(
            "targets {} / removed files {} / removed bytes {}",
            report.targets, report.removed_files, report.removed_bytes
        );
        if execute {
            println!("PASS cleanup: only files listed in the manifest were removed");
        } else {
            println!("dry run: nothing was deleted (add --execute --yes to delete)");
        }
        println!("note: the raw corpus is never touched by cleanup");
    }
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------
// calibrate
// ---------------------------------------------------------------------------

/// `calibrate`: generate the path-shape fixture, rank it with one coefficient
/// set and print the aggregates (issue #23).
///
/// The fixture is regenerated on every run, so every arm of one round reads the
/// same tree, and the search is scoped to the fixture root and every hit is
/// re-checked against it, so a calibration never sees the rest of the index.
fn calibrate_command(
    cli: &Cli,
    root: &Path,
    coefficients: ShapeCoefficients,
    timeout_ms: u64,
) -> Result<ExitCode> {
    let diag = Diag::for_format(cli.format);
    if let Err(error) = super::calibration::validate_fixture_root(root) {
        diag.fail(format!("FAIL fixture: {error}"));
        return Ok(ExitCode::from(1));
    }
    let fixture = super::calibration::generate(root)?;
    let scope = fixture.root().to_path_buf();
    let search = ScopedSearch::new(scope.clone(), timeout_ms);
    let report =
        super::calibration::measure(&fixture, &fixture.shape(coefficients), |query, limit| {
            let hits = search.search(query, limit)?;
            Ok(hits
                .into_iter()
                .filter(|hit| super::is_inside(&scope, Path::new(hit)))
                .collect())
        })?;
    if cli.format == Format::Json {
        emit_json(&report)?;
    } else {
        print_calibration(&report);
    }
    if report.no_candidate_rate >= 1.0 {
        diag.fail("FAIL calibrate: no input produced a candidate");
        diag.fail(format!(
            "note: let Spotlight index {} and run the same command again",
            report.fixture
        ));
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::SUCCESS)
}

fn print_calibration(report: &super::calibration::CalibrationReport) {
    println!("kaseifu-bench calibrate");
    println!("fixture: {}", report.fixture);
    println!(
        "files: {} / labelled inputs: {} / correct folder: {}",
        report.files, report.inputs, report.correct_dir
    );
    println!(
        "coefficients: depth-per-level {} / worktree {} / known-dir {}",
        report.depth_per_level, report.worktree, report.known_dir
    );
    println!(
        "nDCG@5: {:.4} / top-1: {:.4} / in top-5: {:.4}",
        report.ndcg_at_5, report.top1_accuracy, report.in_top5_accuracy
    );
    println!(
        "no candidate: {:.4} / truncated inputs: {}",
        report.no_candidate_rate, report.truncated_inputs
    );
}

// ---------------------------------------------------------------------------
// run / compare
// ---------------------------------------------------------------------------

struct RunOptions {
    system: System,
    seed: u64,
    timeout_ms: u64,
    bm25_max_docs: usize,
    candidate_k: usize,
    qrels: Option<PathBuf>,
    shortlist: Option<PathBuf>,
    discovery_terms: Option<DiscoveryTermSource>,
    discovery_rank: Option<DiscoveryRankOrder>,
    jev_candidates: Option<PathBuf>,
    jev_dry_run: bool,
    jev_live: bool,
    jev_preflight: Option<PathBuf>,
    jev_include_body: bool,
}

/// `--shortlist` is a body-scoring option only: it needs the BM25/TF-IDF
/// index, and it must not be confused with the Jev candidate input.
fn validate_shortlist(system: System, has_shortlist: bool, has_jev_candidates: bool) -> Result<()> {
    if !has_shortlist {
        return Ok(());
    }
    if !matches!(system, System::Bm25 | System::TfIdf) {
        anyhow::bail!(
            "--shortlist is only valid with --system bm25 or --system tfidf, not {}",
            system.as_str()
        );
    }
    if has_jev_candidates {
        anyhow::bail!("--shortlist and --jev-candidates cannot be combined");
    }
    Ok(())
}

/// `--discovery-terms` changes only Kaseifu Discovery's term source, so it is a
/// usage error for every other system instead of being silently ignored.
fn validate_discovery_terms(system: System, source: Option<DiscoveryTermSource>) -> Result<()> {
    if source.is_some() && system != System::Kaseifu {
        anyhow::bail!(
            "--discovery-terms is only valid with --system kaseifu, not {}",
            system.as_str()
        );
    }
    Ok(())
}

/// `--discovery-rank` changes only Kaseifu Discovery's document order, so it is
/// a usage error for every other system for the same reason.
fn validate_discovery_rank(system: System, order: Option<DiscoveryRankOrder>) -> Result<()> {
    if order.is_some() && system != System::Kaseifu {
        anyhow::bail!(
            "--discovery-rank is only valid with --system kaseifu, not {}",
            system.as_str()
        );
    }
    Ok(())
}

/// Load a Spotlight candidate sidecar as a frozen shortlist, with the same
/// sidecar-system check the Jev path applies.
fn load_shortlist(path: &Path) -> Result<ShortlistSource> {
    let payload: super::run::CandidatePayload = super::read_json(path)
        .with_context(|| format!("cannot read shortlist sidecar {}", path.display()))?;
    anyhow::ensure!(
        payload.system == System::Spotlight.as_str(),
        "the shortlist must be a real Spotlight sidecar (candidates-spotlight-<tag>.json), not '{}'",
        payload.system
    );
    let candidates = payload
        .inputs
        .into_iter()
        .map(|input| (input.source_doc_id, input.candidates))
        .collect();
    Ok(ShortlistSource {
        candidates,
        sha256: super::sha256_file(path)?,
    })
}

/// Where one run's diagnostics go.
///
/// `--format json` promises that stdout is exactly one JSON document, so every
/// diagnostic in that mode goes to stderr; text mode keeps its historical
/// stdout so pipes and the existing expectations do not change (issue #34).
/// The document itself is still written to stdout, once, by [`emit_json`] or
/// by the dry-run report.
#[derive(Clone, Copy, Debug)]
struct Diag {
    to_stderr: bool,
}

impl Diag {
    fn for_format(format: Format) -> Self {
        Self {
            to_stderr: format == Format::Json,
        }
    }

    /// One diagnostic line (or block) on the channel this run uses.
    fn say(&self, message: impl std::fmt::Display) {
        if self.to_stderr {
            eprintln!("{message}");
        } else {
            println!("{message}");
        }
    }

    /// A line about a run that did not complete. Always on stderr, both so
    /// `--format json` keeps stdout as exactly one JSON document (issue #34) and
    /// so a stop is never mixed into the results a text-format caller reads
    /// (issue #30).
    fn fail(&self, message: impl std::fmt::Display) {
        eprintln!("{message}");
    }
}

fn run_command(cli: &Cli, workspace: &Workspace, options: RunOptions) -> Result<ExitCode> {
    let diag = Diag::for_format(cli.format);
    if let Some(code) = validate_run_options(&options, diag) {
        return Ok(code);
    }
    let shortlist_source = match load_shortlist_for_run(&options, diag) {
        Ok(source) => source,
        Err(code) => return Ok(code),
    };
    let (manifest_path, manifest) = load_manifest_for_run(workspace, cli.format)?;
    let Some(scatter_manifest) = load_scatter_manifest(workspace)? else {
        diag.say(format!(
            "FAIL corpus: no scattering manifest at {} (run scatter first; this needs the TREC corpus)",
            workspace.scatter_manifest_path().display()
        ));
        return Ok(ExitCode::from(1));
    };
    let qrels_path = qrels_path_of(workspace, options.qrels.as_ref());
    let qrels = Qrels::load(&qrels_path)
        .with_context(|| format!("cannot read qrels: {}", qrels_path.display()))?;
    let Some(gate) = prepare_gate(workspace, &scatter_manifest, &options, diag)? else {
        return Ok(ExitCode::from(1));
    };

    let search = ScopedSearch::new(scatter_manifest.root.clone(), options.timeout_ms);
    let request = RunRequest {
        workspace,
        manifest: &manifest,
        manifest_path: manifest_path.clone(),
        scatter: &scatter_manifest,
        qrels: &qrels,
        gate: &gate,
        system: options.system,
        seed: options.seed,
        bm25: Bm25Params::default(),
        bm25_max_docs: options.bm25_max_docs,
        candidate_k: options.candidate_k,
        timeout_ms: options.timeout_ms,
        discovery_terms: options.discovery_terms,
        discovery_rank: options
            .discovery_rank
            .unwrap_or(DiscoveryRankOrder::ScoreMtimePath),
        timeout_counter: Some(search.timeout_counter()),
    };
    if options.system == System::Jev {
        return jev_command(cli, &request, &options, diag);
    }
    let outcome = run_evaluation(&request, &search, shortlist_source.as_ref())?;
    let (json_path, csv_path) = write_outputs(workspace, &outcome.report, &outcome.rows)?;
    let candidates_path = write_candidates(workspace, &outcome.report, &outcome.rows)?;
    print_run(cli, &outcome, &json_path, &csv_path, &candidates_path, diag);
    Ok(ExitCode::SUCCESS)
}

/// The usage errors that stop a run before anything is read.
///
/// Issue #37: a `--jev-*` flag given to another system is a usage error, not a
/// flag that is silently ignored. clap cannot condition on the value of
/// `--system`, so that check runs first.
fn validate_run_options(options: &RunOptions, diag: Diag) -> Option<ExitCode> {
    if let Err(message) = reject_jev_flags_for_other_systems(options) {
        eprintln!("error: {message}");
        return Some(ExitCode::from(2));
    }
    if let Err(error) = validate_discovery_terms(options.system, options.discovery_terms) {
        diag.say(format!("FAIL discovery-terms: {error}"));
        return Some(ExitCode::from(1));
    }
    if let Err(error) = validate_discovery_rank(options.system, options.discovery_rank) {
        diag.say(format!("FAIL discovery-rank: {error}"));
        return Some(ExitCode::from(1));
    }
    if let Err(error) = validate_shortlist(
        options.system,
        options.shortlist.is_some(),
        options.jev_candidates.is_some(),
    ) {
        diag.say(format!("FAIL shortlist: {error}"));
        return Some(ExitCode::from(1));
    }
    None
}

/// Reads the `--shortlist` sidecar, if the run has one.
fn load_shortlist_for_run(
    options: &RunOptions,
    diag: Diag,
) -> std::result::Result<Option<ShortlistSource>, ExitCode> {
    let Some(path) = options.shortlist.as_ref() else {
        return Ok(None);
    };
    match load_shortlist(path) {
        Ok(source) => Ok(Some(source)),
        Err(error) => {
            diag.say(format!("FAIL shortlist: {error:#}"));
            Err(ExitCode::from(1))
        }
    }
}

/// Checks the Spotlight index and returns the gate the run records.
///
/// `None` means the run stops: a gate that was required did not pass, and the
/// reasons have already been written to the run's channel. A body-only system
/// never requires the gate, so its report says plainly that the index was not
/// checked instead of implying that it passed.
fn prepare_gate(
    workspace: &Workspace,
    scatter_manifest: &ScatterManifest,
    options: &RunOptions,
    diag: Diag,
) -> Result<Option<IndexReport>> {
    let requires_gate = options.system.requires_spotlight_gate();
    let sample_count = if requires_gate {
        DEFAULT_INDEX_SAMPLES
    } else {
        0
    };
    let mut gate = check_index(
        workspace,
        scatter_manifest,
        sample_count,
        options.timeout_ms,
    )?;
    if !requires_gate {
        gate.ready = false;
        gate.reasons
            .push("Spotlight index was not checked for this body-only system".to_string());
        diag.say(format!(
            "gate: Spotlight is not required for {} (body-only system)",
            options.system.as_str()
        ));
        return Ok(Some(gate));
    }
    if !gate.ready {
        diag.say(format!(
            "FAIL index: refusing to evaluate ({} reason(s))",
            gate.reasons.len()
        ));
        for reason in &gate.reasons {
            diag.say(format!("  {reason}"));
        }
        diag.say("note: results measured against an incomplete index are not results");
        return Ok(None);
    }
    Ok(Some(gate))
}

/// Runs the chosen system, with or without a candidate sidecar.
fn run_evaluation(
    request: &RunRequest<'_>,
    search: &ScopedSearch,
    shortlist: Option<&ShortlistSource>,
) -> Result<RunOutcome> {
    match shortlist {
        Some(shortlist) => evaluate_with_shortlist(
            request,
            |query, limit| search.search(query, limit),
            shortlist,
        ),
        None => evaluate(request, |query, limit| search.search(query, limit)),
    }
}

/// `--jev-*` only means something for `--system jev` (issue #37).
///
/// Every flag is named in the message so a stale shell history is easy to
/// correct. The conflicting pairs (`--jev-dry-run` with `--jev-live`, a
/// preflight without `--jev-live`) are rejected by clap itself and never reach
/// here.
fn reject_jev_flags_for_other_systems(options: &RunOptions) -> std::result::Result<(), String> {
    if options.system == System::Jev {
        return Ok(());
    }
    let mut given: Vec<&str> = Vec::new();
    if options.jev_candidates.is_some() {
        given.push("--jev-candidates");
    }
    if options.jev_dry_run {
        given.push("--jev-dry-run");
    }
    if options.jev_live {
        given.push("--jev-live");
    }
    if options.jev_preflight.is_some() {
        given.push("--jev-preflight");
    }
    if options.jev_include_body {
        given.push("--jev-include-body");
    }
    if given.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} cannot be combined with --system {} (the Jev flags need --system jev)",
        given.join(", "),
        options.system.as_str()
    ))
}

/// `run --system jev`: offline payload preflight (`--jev-dry-run`) or the
/// live pilot (`--jev-live`).
///
/// The live path hard-refuses unless the Spotlight gate passed (checked by
/// the caller), a real Spotlight candidate sidecar is given, a reviewed
/// `--jev-preflight` manifest is given, the payload mode is body-inclusive
/// (`--jev-include-body`, issue #35), and an API key resolves from the
/// environment. `--jev-include-body` adds the target document body to every
/// payload; without it the request is metadata-only, which the live path does
/// not accept, so a metadata-only preview can never be mistaken for an approved
/// live run. Nothing is capped, and only payload hashes and aggregate usage are
/// logged, never credentials, bodies, or per-document choices.
fn jev_command(
    cli: &Cli,
    request: &RunRequest<'_>,
    options: &RunOptions,
    diag: Diag,
) -> Result<ExitCode> {
    let workspace = request.workspace;
    let scatter_manifest = request.scatter;
    let manifest = request.manifest;
    let Some(sidecar_path) = options.jev_candidates.as_ref() else {
        diag.say("FAIL jev: --jev-candidates <candidates-sidecar.json> is required");
        diag.say(
            "note: use the Spotlight candidate sidecar (runs/candidates-spotlight-<tag>.json)",
        );
        return Ok(ExitCode::from(1));
    };
    let payload: super::run::CandidatePayload = super::read_json(sidecar_path)
        .with_context(|| format!("cannot read candidates sidecar {}", sidecar_path.display()))?;
    if payload.system != System::Spotlight.as_str() {
        diag.say(format!(
            "FAIL jev: --jev-candidates must be a real Spotlight sidecar (runs/candidates-spotlight-<tag>.json), not '{}'",
            payload.system
        ));
        diag.say("note: BM25/TF-IDF outputs are not an approved candidate source");
        return Ok(ExitCode::from(1));
    }
    let candidates: std::collections::BTreeMap<String, Vec<String>> = payload
        .inputs
        .into_iter()
        .map(|input| (input.source_doc_id, input.candidates))
        .collect();
    // The reviewed plan is tied to these exact sidecar bytes, so hash the file
    // once and use the same value for the preflight and the live check.
    let candidates_sha256 = super::sha256_file(sidecar_path)?;
    if options.jev_dry_run {
        return jev_dry_run_command(
            cli,
            workspace,
            scatter_manifest,
            manifest,
            &candidates,
            &candidates_sha256,
            options.jev_include_body,
        );
    }
    if !options.jev_live {
        diag.say("FAIL jev: live Jev calls need explicit opt-in --jev-live");
        diag.say("note: rerun with --jev-dry-run for offline payloads (no API call)");
        return Ok(ExitCode::from(1));
    }
    let Some(preflight_path) = options.jev_preflight.as_ref() else {
        diag.say(
            "FAIL jev: live Jev calls need the reviewed preflight (--jev-preflight <payloads-manifest.json>); no call was made"
        );
        diag.say("note: build and review it with --jev-dry-run first");
        return Ok(ExitCode::from(1));
    };
    // Issue #35: a live run only sends the reviewed body-inclusive payload mode.
    // A metadata-only run is refused here, before the preflight is read, so the
    // refusal names the missing flag rather than only the payload-mode
    // mismatch it would otherwise surface as.
    if !options.jev_include_body {
        diag.say(
            "FAIL jev: live Jev calls need the body payload mode (--jev-include-body); no call was made",
        );
        diag.say(
            "note: rerun --jev-dry-run --jev-include-body, review that preflight, then pass it with --jev-live",
        );
        return Ok(ExitCode::from(1));
    }
    jev_live_command(
        cli,
        request,
        &candidates,
        &candidates_sha256,
        options.jev_include_body,
        preflight_path,
        diag,
    )
}

fn jev_dry_run_command(
    cli: &Cli,
    workspace: &Workspace,
    scatter_manifest: &ScatterManifest,
    manifest: &D2dManifest,
    candidates: &std::collections::BTreeMap<String, Vec<String>>,
    candidates_sha256: &str,
    include_body: bool,
) -> Result<ExitCode> {
    // Credential-free model resolution only (env → checkout `.env` → user
    // TOML → default); the key and the Keychain are never consulted, so the
    // dry-run stays offline. The live path must match this alias.
    let model = crate::classifier::jev::resolve_jev_model();
    let prepared = jev_dry_run_payloads(
        workspace,
        scatter_manifest,
        manifest,
        candidates,
        candidates_sha256,
        include_body,
        &model,
    );
    let diag = Diag::for_format(cli.format);
    // Issue #33: a plan with no eligible input is refused instead of writing a
    // 0-request preflight and exiting 0.
    let (dir, dry) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return refuse_nothing_eligible(diag, error),
    };
    println!("{}", jev_dry_run_report(cli.format, &dry, &dir));
    Ok(ExitCode::SUCCESS)
}

/// A Jev plan with no eligible input is refused before a preflight is written
/// or a call is made (issue #33).
///
/// The refusal names the reason in the same `FAIL jev:` / `note:` style as the
/// other Jev gates, exits non-zero, and leaves no artifact. Any other error is
/// passed through to the ordinary error path.
fn refuse_nothing_eligible(diag: Diag, error: anyhow::Error) -> Result<ExitCode> {
    let refusal = error.downcast::<super::run::JevNothingEligible>()?;
    diag.say(format!(
        "FAIL jev: {refusal}; this run wrote no artifact and sent no request"
    ));
    diag.say(
        "note: check that the Spotlight candidate sidecar covers the D2D manifest inputs (in body mode also that each document carries a <TEXT> body), then rerun --jev-dry-run",
    );
    Ok(ExitCode::from(1))
}

/// The complete stdout of one dry run.
///
/// JSON mode is aggregate-only and path-free: per-input ids, private paths and
/// payload text stay in the `0600` artifacts. Text mode is the operator view
/// and names the private preflight to pass to `--jev-live`.
fn jev_dry_run_report(format: Format, dry: &super::run::JevDryRunManifest, dir: &Path) -> String {
    if format == Format::Json {
        return serde_json::to_string_pretty(&dry.summary())
            .expect("the preflight summary serializes");
    }
    let mut out = String::new();
    out.push_str("kaseifu-bench run --system jev --jev-dry-run\n");
    out.push_str(&format!(
        "model: {} (preflight and live payloads use this alias)\n",
        dry.model
    ));
    out.push_str(&format!(
        "payloads: {} requests / {} bytes / token upper bound {} / estimated spend ${:.5}\n",
        dry.requests, dry.total_bytes, dry.token_upper_bound, dry.estimated_spend_usd
    ));
    out.push_str(&format!("payload: {}\n", payload_mode(dry.include_body)));
    if dry.include_body {
        out.push_str(&format!(
            "body: {} request(s) carried no <TEXT> body\n",
            dry.summary().bodies_missing
        ));
    }
    out.push_str(&format!(
        "preflight: {}\n",
        dir.join(super::run::JEV_PAYLOAD_MANIFEST_FILE).display()
    ));
    out.push_str(&format!("dir: {}\n", dir.display()));
    out
}

/// One line describing what a payload carries (printed, never the text).
fn payload_mode(include_body: bool) -> &'static str {
    if include_body {
        "body-inclusive (target <TEXT> body, candidate filenames)"
    } else {
        "metadata-only (target metadata, candidate filenames)"
    }
}

/// The API-key origins a live benchmark run accepts (issue #35).
///
/// Only the process environment and the checkout-local `.env` are accepted, so a
/// Keychain entry can never be sent. `Missing` is not a source at all: the live
/// path reports it with its own "no API key is configured" message instead of
/// mislabelling it as a forbidden source.
fn live_key_origin_allowed(origin: &crate::config::ApiKeyOrigin) -> bool {
    use crate::config::ApiKeyOrigin;
    matches!(
        origin,
        ApiKeyOrigin::Environment | ApiKeyOrigin::Dotenv | ApiKeyOrigin::Missing
    )
}

/// The live Jev pilot: exactly one file-choice attempt per eligible input
/// against the fixed Spotlight top-20 sets, serially, with no retries,
/// immediate stop on authentication/API/server/invalid-response errors, and a
/// stop after 3 consecutive transport failures. An answer that arrives but
/// breaks the file-choice contract is an invalid response and stops the run
/// too, with only its validation kind printed (issue #31). Request count,
/// bytes, reported tokens and cost are reported; nothing is capped.
///
/// `preflight` is the reviewed private manifest. The gates run in this order,
/// and the first two never touch a credential (issue #35):
///
/// 1. the preflight is verified — model alias (from the credential-free
///    resolution the dry run used), payload mode, D2D manifest, candidate
///    sidecar, and every payload hash — so a mismatch fails before anything is
///    resolved and no `auth:` line is printed;
/// 2. the key source must be `KASEIFU_KEY_SOURCE=env`; `auto` (which would fall
///    back to the Keychain) and `keychain` are refused without opening the
///    Keychain;
/// 3. the key is resolved, and an origin other than the process environment or
///    the checkout-local `.env` is refused;
/// 4. the preflight identity is re-checked against the resolved alias, which is
///    the alias the call sends.
///
/// Then it sends exactly the reviewed bytes and never rebuilds a request at
/// call time. The key is never printed, stored, or logged; terminal output
/// carries only per-call payload hashes and the aggregate usage/cost report.
fn jev_live_command(
    cli: &Cli,
    request: &RunRequest<'_>,
    candidates: &std::collections::BTreeMap<String, Vec<String>>,
    candidates_sha256: &str,
    include_body: bool,
    preflight_path: &Path,
    diag: Diag,
) -> Result<ExitCode> {
    use crate::auth::keychain::KeychainStore;
    use crate::classifier::jev::{
        FileChoiceAnswer, JevError, RealJevIntegration, resolve_jev_model,
    };
    use crate::config::{
        CliOverrides, KeySourceMode, key_source_setting, loader::load_user, resolve_with_env,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Gate 1 (issue #35): the preflight is reviewed before any credential is
    // read. The dry run builds the payloads with the credential-free alias, so
    // that alias is the one the reviewed bytes carry; a mismatch fails here
    // without an environment/`.env` key lookup, without a Keychain read, and
    // without an `auth:` line.
    let reviewed_model = resolve_jev_model();
    let prepared = super::run::load_jev_preflight(
        preflight_path,
        request.scatter,
        request.manifest,
        candidates,
        candidates_sha256,
        include_body,
        &reviewed_model,
    );
    // Issue #33: a plan with no eligible input is refused here, still before
    // any credential is read and before any call, so a run that could send
    // nothing never reaches the wire or writes a success artifact.
    let inputs = match prepared {
        Ok(inputs) => inputs,
        Err(error) => return refuse_nothing_eligible(diag, error),
    };
    // Gate 2 (issue #35): a live benchmark run takes its key from the
    // environment or the checkout `.env` only. The mode is decided from
    // `KASEIFU_KEY_SOURCE` + `.env` alone, so a mode that may use the Keychain
    // is refused without opening it. No opt-in loosens this.
    let key_source = key_source_setting().context("cannot read KASEIFU_KEY_SOURCE")?;
    if key_source.mode != KeySourceMode::Env {
        diag.say(format!(
            "FAIL jev: live Jev calls need the API key from the environment (KASEIFU_KEY_SOURCE=env), not '{}'; no call was made",
            key_source.label()
        ));
        diag.say(
            "note: set KASEIFU_KEY_SOURCE=env and provide JEV_API_KEY in the environment or the checkout .env; the Keychain is not used for a live benchmark run",
        );
        return Ok(ExitCode::from(1));
    }
    // Gate 3: resolve, then refuse a key that did not come from the environment
    // or `.env`. `env` mode cannot produce a Keychain key, so this is the
    // invariant that keeps one out of a live run even if that ever changes.
    let store = KeychainStore::production();
    let file = load_user().unwrap_or_default();
    let resolved = resolve_with_env(&CliOverrides::default(), &file, &store)
        .context("cannot resolve Jev configuration; run from the checkout holding .env")?;
    if !live_key_origin_allowed(&resolved.api_key_origin) {
        diag.say(format!(
            "FAIL jev: the API key came from {}; a live run accepts the environment or the checkout .env only; no call was made",
            resolved.api_key_origin.label()
        ));
        diag.say("note: set KASEIFU_KEY_SOURCE=env and provide JEV_API_KEY without the Keychain");
        return Ok(ExitCode::from(1));
    }
    let adapter = RealJevIntegration::from_resolved(&resolved.jev);
    if !adapter.has_api_key() {
        diag.say(
            "FAIL jev: no API key is configured (KASEIFU_KEY_SOURCE=env: JEV_API_KEY in the environment or the checkout .env); no call was made"
        );
        return Ok(ExitCode::from(1));
    }
    diag.say(format!(
        "auth: API key configured (origin: {})",
        resolved.api_key_origin.label()
    ));
    // Gate 4: the alias the call sends is the resolved one. Gate 1 verified the
    // preflight against the credential-free alias; this re-runs the identity
    // check against the alias that actually goes on the wire.
    let model = resolved.jev.model.clone();
    super::run::verify_jev_preflight_identity(
        preflight_path,
        request.manifest,
        candidates_sha256,
        include_body,
        &model,
    )?;
    diag.say(format!(
        "model: {model} (the preflight must match this alias)"
    ));
    diag.say(format!("payload: {}", payload_mode(include_body)));
    let total_bytes: usize = inputs.iter().map(|input| input.payload.len()).sum();
    diag.say(format!(
        "preflight: {} reviewed request(s) / {} payload bytes / token upper bound {} / est spend ${:.5}",
        inputs.len(),
        total_bytes,
        total_bytes,
        total_bytes as f64 * super::run::JEV_PRICE_PER_MTOK_USD / 1_000_000.0,
    ));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("build the live-call runtime")?;
    let calls = AtomicUsize::new(0);
    let decide = |input: &super::run::JevLiveInput| -> Result<FileChoiceAnswer, JevError> {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        diag.say(format!(
            "jev live call {call}: payload sha={} sending reviewed bytes (single attempt, no retry)",
            &input.payload_sha256[..input.payload_sha256.len().min(12)]
        ));
        let answer = runtime.block_on(adapter.decide_file_choice_payload(&input.payload));
        match &answer {
            Ok(answer) => diag.say(format!(
                "jev live call {call}: {}",
                if answer
                    .choice
                    .as_deref()
                    .is_none_or(|choice| choice == "NONE")
                {
                    "none"
                } else {
                    "ok"
                }
            )),
            Err(JevError::TransportError(_)) => diag.say(format!(
                "jev live call {call}: transport error (recorded as a failed input)"
            )),
            Err(_) => diag.say(format!(
                "jev live call {call}: fatal API/invalid-response/configuration error (stopping the pilot)"
            )),
        }
        answer
    };
    let outcome =
        super::run::evaluate_jev_live(request, candidates, &inputs, include_body, &decide);
    let outcome = match outcome {
        Ok(outcome) => outcome,
        // Issue #30: a run that stopped still has results. `JevLiveStopped`
        // carries the rows and the aggregate usage completed before the stop; a
        // refusal that made no call (unready gate, nothing to evaluate) keeps
        // the plain error path and writes no artifact.
        Err(error) => return stop_jev_live(cli, request.workspace, inputs.len(), error, diag),
    };
    write_jev_live(cli, request.workspace, &outcome, diag)?;
    if let Some(line) = jev_live_aggregate(&outcome.report) {
        diag.say(line);
    }
    Ok(ExitCode::SUCCESS)
}

/// Write the run JSON, the CSV and the candidate sidecar, then print the report.
///
/// Shared by the completed and the stopped path, so a stopped run lands at the
/// same private paths with the same naming and the same `0600` writer a
/// completed run uses (issue #30).
fn write_jev_live(
    cli: &Cli,
    workspace: &Workspace,
    outcome: &RunOutcome,
    diag: Diag,
) -> Result<()> {
    let (json_path, csv_path) = write_outputs(workspace, &outcome.report, &outcome.rows)?;
    let candidates_path = write_candidates(workspace, &outcome.report, &outcome.rows)?;
    print_run(cli, outcome, &json_path, &csv_path, &candidates_path, diag);
    Ok(())
}

/// The aggregate live-call line. Shared so a stopped run reports its partial
/// usage in exactly the wording a completed run uses (issue #30). The skipped
/// count is part of it so `evaluated` and the number of inputs that had no
/// candidate set are never separated (issue #33).
fn jev_live_aggregate(report: &super::run::RunReport) -> Option<String> {
    let stats = report.diagnostics.jev_live.as_ref()?;
    Some(format!(
        "jev live: {} requests ({} attempts, no retries) / {} transport failures / {} invalid answers / {} none / {} without body / {} skipped (no candidate set) / reported tokens {} / upper bound {} / est spend ${:.5} / reported spend ${:.5}",
        stats.requests,
        stats.requests,
        stats.transport_failures,
        stats.invalid_responses,
        stats.none_count,
        stats.inputs_without_body,
        stats.inputs_without_candidates,
        stats.input_tokens_reported,
        stats.token_upper_bound,
        stats.estimated_spend_usd,
        stats.reported_spend_usd
    ))
}

/// A live run that stopped before the manifest was exhausted (issue #30).
///
/// The artifacts are written first — they are the reason this path exists — then
/// the stop reason and the partial aggregate go to stderr as an operator
/// summary, and the exit code stays non-zero. A stopped run is never reported as
/// a success: the report carries `stop_reason`, and a stop before any request
/// succeeded leaves `evaluated` at zero.
fn stop_jev_live(
    cli: &Cli,
    workspace: &Workspace,
    reviewed: usize,
    error: anyhow::Error,
    diag: Diag,
) -> Result<ExitCode> {
    let stopped = error.downcast::<super::run::JevLiveStopped>()?;
    write_jev_live(cli, workspace, &stopped.outcome, diag)?;
    let report = &stopped.outcome.report;
    let stats = report.diagnostics.jev_live.as_ref();
    let reason = stats
        .and_then(|stats| stats.stop_reason)
        .map(|reason| reason.as_str())
        .unwrap_or("unknown");
    diag.fail(format!("FAIL jev: {}", stopped.message));
    diag.fail(format!(
        "note: stop reason '{reason}' is recorded in the report; {} of {reviewed} reviewed request(s) completed before the stop and {} row(s) were saved; the exit code stays non-zero",
        stats.map(|stats| stats.requests).unwrap_or_default(),
        report.results.evaluated
    ));
    if let Some(line) = jev_live_aggregate(report) {
        diag.fail(line);
    }
    Ok(ExitCode::from(1))
}

fn load_manifest_for_run(workspace: &Workspace, format: Format) -> Result<(PathBuf, D2dManifest)> {
    let path = newest_manifest(&workspace.manifests_dir()).with_context(|| {
        format!(
            "no manifest in {} (run prepare first)",
            workspace.manifests_dir().display()
        )
    })?;
    let manifest = load_manifest(&path)?;
    if format == Format::Text {
        println!("manifest: {}", path.display());
    }
    Ok((path, manifest))
}

/// The run report as the single JSON document `--format json` prints.
///
/// Kept separate from the printing so a test can parse exactly what a caller
/// would receive; every diagnostic on the run path goes to stderr in that mode
/// (issue #34).
pub(super) fn run_report_json(report: &super::run::RunReport) -> Result<String> {
    serde_json::to_string_pretty(report).context("cannot render the run report as JSON")
}

fn print_run(
    cli: &Cli,
    outcome: &RunOutcome,
    json_path: &Path,
    csv_path: &Path,
    candidates_path: &Path,
    diag: Diag,
) {
    if cli.format == Format::Json {
        // The one document on stdout. `run_report_json` is the same string a
        // test parses, so "stdout is exactly one JSON document" is pinned on
        // the report itself rather than only on its absence from the code
        // (issue #34).
        match run_report_json(&outcome.report) {
            Ok(document) => println!("{document}"),
            Err(error) => diag.say(format!("error: cannot render the report as JSON: {error}")),
        }
        return;
    }
    let report = &outcome.report;
    diag.say(format!("kaseifu-bench run --system {}", report.system));
    diag.say(format!(
        "evaluated {} / hits {} / hit@1 {:.4} / coverage {:.4} / no result rate {:.4}",
        report.results.evaluated,
        report.results.hits,
        report.results.hit_at_1,
        report.results.coverage,
        report.auxiliary.no_result_rate
    ));
    let recall: Vec<String> = report
        .results
        .recall_at_k
        .iter()
        .map(|(key, value)| format!("@{key}={value:.4}"))
        .collect();
    diag.say(format!(
        "recall {} / candidate k {}",
        recall.join(" "),
        report.reproducibility.settings.candidate_k
    ));
    diag.say(format!(
        "latency ms: mean {:.1} / median {:.1} / p95 {:.1} / max {:.1}",
        report.auxiliary.latency_ms.mean,
        report.auxiliary.latency_ms.median,
        report.auxiliary.latency_ms.p95,
        report.auxiliary.latency_ms.max
    ));
    diag.say(format!(
        "candidates: mean {:.1} / median {:.1} / max {:.1} (zero-candidate inputs {})",
        report.auxiliary.candidate_count.mean,
        report.auxiliary.candidate_count.median,
        report.auxiliary.candidate_count.max,
        report.diagnostics.inputs_with_zero_candidates
    ));
    if let Some(shortlist) = &report.results.shortlist {
        println!(
            "shortlist: {} sidecar inputs / {} with candidates / hit@1 given shortlist {:.4} / ceiling {:.4}",
            shortlist.sidecar_inputs,
            shortlist.inputs_with_shortlist,
            shortlist.hit_at_1_given_shortlist,
            shortlist.shortlist_ceiling
        );
    }
    if let Some(line) = candidate_sidecar_line(report.diagnostics.candidate_normalization.as_ref())
    {
        diag.say(line);
    }
    if let Some(line) = body_index_line(report.diagnostics.body_index.as_ref()) {
        diag.say(line);
    }
    diag.say(format!(
        "scattering: {} seed {} dirs {} / {} / mtime {}",
        report.scattering.strategy,
        report.scattering.seed,
        report.scattering.directory_count,
        report.scattering.filename_strategy,
        report.scattering.timestamp_strategy
    ));
    diag.say(format!(
        "info source: {}",
        report.reproducibility.information_source
    ));
    diag.say(format!("json: {}", json_path.display()));
    diag.say(format!("csv:  {}", csv_path.display()));
    diag.say(format!("candidates: {}", candidates_path.display()));
    diag.say("constraints:");
    for line in &report.constraints {
        diag.say(format!("  - {line}"));
    }
}

/// The candidate-normalization line, printed only when the sidecar this run
/// consumed actually had to be normalized (issue #32).
///
/// The report always records the counts — zeros included — so a clean sidecar is
/// distinguishable from a run that took none. The operator summary keeps the
/// wording it had for a clean sidecar (no line), so unchanged runs print what
/// they always printed. Counts only: a doc id, a basename or a body would be
/// per-document information and never reaches terminal output.
fn candidate_sidecar_line(
    normalization: Option<&super::run::CandidateNormalization>,
) -> Option<String> {
    let normalization = normalization?;
    if normalization.is_clean() {
        return None;
    }
    Some(format!(
        "candidate sidecar: normalized / {} repeat dropped / {} unknown id dropped / {} input document dropped (see diagnostics.candidate_normalization)",
        normalization.dropped_duplicates,
        normalization.dropped_unknown,
        normalization.dropped_source
    ))
}

/// The body-index line, printed only for a BM25/TF-IDF run (issue #44).
///
/// The build time is a timer around the corpus read and index construction and
/// the size is the payload the built structure holds; query latency is reported
/// on its own line above and is never derived from either figure. Every other
/// system keeps the wording it had (no line).
fn body_index_line(stats: Option<&super::run::BodyIndexStats>) -> Option<String> {
    let stats = stats?;
    Some(format!(
        "index: {} built in {} ms / {} documents / {} terms / {} postings / {} bytes (measurement method: timer around the build; bytes from the structure's own lengths, not allocator capacity)",
        stats.system,
        stats.build_ms,
        stats.indexed_docs,
        stats.terms,
        stats.postings,
        stats.index_bytes
    ))
}

fn compare_command(cli: &Cli, workspace: &Workspace) -> Result<ExitCode> {
    let runs = collect_runs(&workspace.runs_dir())?;
    if runs.is_empty() {
        println!("no runs found in {}", workspace.runs_dir().display());
        return Ok(ExitCode::from(1));
    }
    if cli.format == Format::Json {
        let rows: Vec<serde_json::Value> = runs
            .iter()
            .map(|report| {
                serde_json::json!({
                    "system": report.system,
                    "evaluated": report.results.evaluated,
                    "hits": report.results.hits,
                    "hit_at_1": report.results.hit_at_1,
                    "coverage": report.results.coverage,
                    "recall_at_k": report.results.recall_at_k,
                    "no_result_rate": report.auxiliary.no_result_rate,
                    "latency_ms_mean": report.auxiliary.latency_ms.mean,
                    "candidate_count_mean": report.auxiliary.candidate_count.mean,
                    "information_source": report.reproducibility.information_source,
                })
            })
            .collect();
        emit_json(&rows)?;
        return Ok(ExitCode::SUCCESS);
    }
    print!("{}", comparison_table(&runs));
    println!("runs directory: {}", workspace.runs_dir().display());
    println!(
        "note: this is a derived D2D evaluation; the numbers are not comparable to the official TREC Q2D scores"
    );
    for report in &runs {
        println!(
            "  {}: evaluated {} with information source: {}",
            report.system, report.results.evaluated, report.reproducibility.information_source
        );
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::super::scatter::scatter;
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn help_is_ascii_and_lists_every_subcommand() {
        let mut command = Cli::command();
        let help = command.render_long_help().to_string();
        assert!(help.is_ascii(), "help must stay ASCII: {help}");
        for name in [
            "validate",
            "prepare",
            "check-index",
            "scatter",
            "verify-scatter",
            "cleanup",
            "run",
            "calibrate",
            "compare",
        ] {
            assert!(help.contains(name), "missing subcommand {name}");
        }
    }

    #[test]
    fn workspace_flag_is_global_and_defaults_to_none() {
        let cli = Cli::try_parse_from(["kaseifu-bench", "validate"]).unwrap();
        assert!(cli.workspace.is_none());
        assert_eq!(cli.format, Format::Text);
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "--workspace",
            "/tmp/ws",
            "--format",
            "json",
            "compare",
        ])
        .unwrap();
        assert_eq!(cli.workspace, Some(PathBuf::from("/tmp/ws")));
        assert_eq!(cli.format, Format::Json);
    }

    #[test]
    fn calibrate_defaults_to_the_shipped_coefficients() {
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "calibrate",
            "--fixture",
            "/Volumes/CalibrationFixture",
        ])
        .unwrap();
        match cli.command {
            Command::Calibrate {
                fixture,
                shape_coefficients,
                timeout_ms,
            } => {
                assert_eq!(fixture, PathBuf::from("/Volumes/CalibrationFixture"));
                assert_eq!(
                    shape_coefficients.unwrap_or_default(),
                    ShapeCoefficients::default(),
                    "omitting the option keeps the shipped constants"
                );
                assert_eq!(timeout_ms, DEFAULT_TIMEOUT_MS);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(
            Cli::try_parse_from(["kaseifu-bench", "calibrate"]).is_err(),
            "the fixture directory is required"
        );
    }

    /// Issue #23: one option, all three coefficients, and no silent default for
    /// the ones an arm forgot - a mislabelled arm is worse than a usage error.
    #[test]
    fn the_shape_coefficients_are_all_three_or_nothing() {
        assert_eq!(
            parse_shape_coefficients("depth-per-level=0.030,worktree=0.300,known-dir=0.200")
                .expect("a complete set"),
            ShapeCoefficients {
                depth_per_level: 0.030,
                worktree: 0.300,
                known_dir: 0.200,
            }
        );
        assert_eq!(
            parse_shape_coefficients(" depth-per-level = 0 , worktree = 0 , known-dir = 0 ")
                .expect("spacing is tolerated"),
            ShapeCoefficients {
                depth_per_level: 0.0,
                worktree: 0.0,
                known_dir: 0.0,
            }
        );

        for (value, expected) in [
            ("depth-per-level=0.030", "missing worktree, known-dir"),
            ("depth-per-level=0.030,worktree=0.1", "missing known-dir"),
            (
                "depth=0.030,worktree=0.1,known-dir=0.1",
                "unknown shape coefficient",
            ),
            (
                "depth-per-level=0.030,worktree=0.1,known-dir=0.1,known-dir=0.2",
                "given twice",
            ),
            (
                "depth-per-level=2,worktree=0.1,known-dir=0.1",
                "must be between 0 and 1",
            ),
            (
                "depth-per-level=-0.1,worktree=0.1,known-dir=0.1",
                "must be between 0 and 1",
            ),
            (
                "depth-per-level=nan,worktree=0.1,known-dir=0.1",
                "must be between 0 and 1",
            ),
            (
                "depth-per-level=high,worktree=0.1,known-dir=0.1",
                "is not a number",
            ),
            ("worktree", "is not name=value"),
        ] {
            let error = parse_shape_coefficients(value).expect_err(value);
            assert!(error.contains(expected), "{value}: {error}");
        }

        // The option reaches clap, so a bad value is a usage error rather than
        // a silently shipped constant.
        assert!(
            Cli::try_parse_from([
                "kaseifu-bench",
                "calibrate",
                "--fixture",
                "/Volumes/CalibrationFixture",
                "--shape-coefficients",
                "depth-per-level=0.030,worktree=0.1,known-dir=0.1",
            ])
            .is_ok()
        );
        assert!(
            Cli::try_parse_from([
                "kaseifu-bench",
                "calibrate",
                "--fixture",
                "/Volumes/CalibrationFixture",
                "--shape-coefficients",
                "depth-per-level=0.030",
            ])
            .is_err()
        );
    }

    #[test]
    fn scatter_filename_defaults_to_opaque() {
        let cli = Cli::try_parse_from(["kaseifu-bench", "scatter"]).unwrap();
        match cli.command {
            Command::Scatter { filename, .. } => assert_eq!(filename, FILENAME_OPAQUE),
            other => panic!("unexpected command: {other:?}"),
        }
        let cli = Cli::try_parse_from(["kaseifu-bench", "scatter", "--filename", "docno"]).unwrap();
        match cli.command {
            Command::Scatter { filename, .. } => assert_eq!(filename, FILENAME_DOCNO),
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn run_defaults_match_the_documented_settings() {
        let cli = Cli::try_parse_from(["kaseifu-bench", "run", "--system", "bm25"]).unwrap();
        match cli.command {
            Command::Run {
                system,
                seed,
                timeout_ms,
                bm25_max_docs,
                candidate_k,
                qrels,
                shortlist,
                discovery_terms,
                discovery_rank,
                jev_candidates,
                jev_dry_run,
                jev_live,
                jev_preflight,
                jev_include_body,
            } => {
                assert_eq!(system, "bm25");
                assert_eq!(seed, DEFAULT_SEED);
                assert_eq!(timeout_ms, DEFAULT_TIMEOUT_MS);
                assert_eq!(bm25_max_docs, 0);
                assert_eq!(candidate_k, DEFAULT_CANDIDATE_K);
                assert_eq!(qrels, None);
                assert_eq!(shortlist, None);
                assert_eq!(discovery_terms, None);
                assert_eq!(discovery_rank, None, "the document order is opt-in too");
                assert_eq!(jev_candidates, None);
                assert!(!jev_dry_run);
                assert!(!jev_live);
                assert_eq!(jev_preflight, None);
                assert!(!jev_include_body, "body inclusion is opt-in");
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn run_accepts_shortlist_for_body_systems_only() {
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "tfidf",
            "--shortlist",
            "/tmp/candidates-spotlight-x.json",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                system, shortlist, ..
            } => {
                assert_eq!(system, "tfidf");
                assert_eq!(
                    shortlist,
                    Some(PathBuf::from("/tmp/candidates-spotlight-x.json"))
                );
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(validate_shortlist(System::Bm25, true, false).is_ok());
        assert!(validate_shortlist(System::TfIdf, true, false).is_ok());
        assert!(
            validate_shortlist(System::Spotlight, true, false).is_err(),
            "only the body-scoring systems accept a shortlist"
        );
        assert!(
            validate_shortlist(System::Jev, true, true).is_err(),
            "the shortlist and the Jev candidate input are mutually exclusive"
        );
        assert!(validate_shortlist(System::Spotlight, false, true).is_ok());
    }

    /// Issue #47: the benchmark-only body term source is a Kaseifu option and
    /// nothing else, so a run for another system is refused instead of quietly
    /// ignoring the flag.
    #[test]
    fn discovery_terms_only_belong_to_the_kaseifu_system() {
        assert!(validate_discovery_terms(System::Kaseifu, None).is_ok());
        assert!(validate_discovery_terms(System::Kaseifu, Some(DiscoveryTermSource::Body)).is_ok());
        assert!(
            validate_discovery_terms(System::Kaseifu, Some(DiscoveryTermSource::Metadata)).is_ok()
        );
        let error = validate_discovery_terms(System::Bm25, Some(DiscoveryTermSource::Body))
            .expect_err("bm25 has no Discovery terms");
        assert!(error.to_string().contains("not bm25"), "{error}");
        assert!(
            validate_discovery_terms(System::Spotlight, None).is_ok(),
            "omitting the flag keeps every system valid"
        );

        // Issue #51: the sanitized body variant is a Kaseifu option too, and it
        // does not replace the first body variant.
        assert!(
            validate_discovery_terms(System::Kaseifu, Some(DiscoveryTermSource::BodySanitized))
                .is_ok()
        );
        let error =
            validate_discovery_terms(System::TfIdf, Some(DiscoveryTermSource::BodySanitized))
                .expect_err("tfidf has no Discovery terms");
        assert!(error.to_string().contains("not tfidf"), "{error}");

        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "kaseifu",
            "--discovery-terms",
            "body-sanitized",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                discovery_terms, ..
            } => assert_eq!(discovery_terms.as_deref(), Some("body-sanitized")),
            other => panic!("unexpected command: {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "kaseifu",
            "--discovery-terms",
            "body",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                discovery_terms, ..
            } => assert_eq!(discovery_terms.as_deref(), Some("body")),
            other => panic!("unexpected command: {other:?}"),
        }
    }

    /// Issue #47 V2 / V3: the two metadata rules are Kaseifu term sources like
    /// the others, they leave the default flag value alone, and the order
    /// variant is its own flag with its own value.
    #[test]
    fn the_metadata_variants_and_the_order_variant_are_kaseifu_options() {
        for source in [
            DiscoveryTermSource::MetadataSorted,
            DiscoveryTermSource::MetadataWordFilter,
        ] {
            assert!(
                validate_discovery_terms(System::Kaseifu, Some(source)).is_ok(),
                "{}: a Kaseifu term source",
                source.as_str()
            );
            let error = validate_discovery_terms(System::Bm25, Some(source))
                .expect_err("bm25 has no Discovery terms");
            assert!(error.to_string().contains("not bm25"), "{error}");
        }

        assert!(validate_discovery_rank(System::Kaseifu, None).is_ok());
        assert!(
            validate_discovery_rank(System::Kaseifu, Some(DiscoveryRankOrder::ScoreMtimePath))
                .is_ok(),
            "the explicit product order is a Kaseifu option too"
        );
        assert!(
            validate_discovery_rank(System::Kaseifu, Some(DiscoveryRankOrder::SameParentFirst))
                .is_ok()
        );
        let error =
            validate_discovery_rank(System::Bm25, Some(DiscoveryRankOrder::SameParentFirst))
                .expect_err("bm25 has no Discovery document order");
        assert!(error.to_string().contains("not bm25"), "{error}");
        assert!(
            validate_discovery_rank(System::Spotlight, None).is_ok(),
            "omitting the flag keeps every system valid"
        );

        // The flags parse as written, and neither is required.
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "kaseifu",
            "--discovery-terms",
            "metadata-sorted",
            "--discovery-rank",
            "same-parent-first",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                discovery_terms,
                discovery_rank,
                ..
            } => {
                assert_eq!(discovery_terms.as_deref(), Some("metadata-sorted"));
                assert_eq!(discovery_rank.as_deref(), Some("same-parent-first"));
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let cli = Cli::try_parse_from(["kaseifu-bench", "run", "--system", "kaseifu"]).unwrap();
        match cli.command {
            Command::Run {
                discovery_terms,
                discovery_rank,
                ..
            } => {
                assert_eq!(discovery_terms, None, "the default path names no source");
                assert_eq!(discovery_rank, None, "the default path names no order");
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    /// Issue #32: the operator summary names the normalization only when there
    /// was one, so a clean run prints exactly what it printed before, and the
    /// wording is counts only.
    #[test]
    fn the_candidate_sidecar_line_appears_only_for_a_normalized_sidecar() {
        assert_eq!(
            candidate_sidecar_line(None),
            None,
            "a run that took no sidecar prints no line"
        );
        assert_eq!(
            candidate_sidecar_line(Some(&super::super::run::CandidateNormalization::default())),
            None,
            "a clean sidecar keeps the printed report unchanged"
        );
        let line = candidate_sidecar_line(Some(&super::super::run::CandidateNormalization {
            dropped_duplicates: 2,
            dropped_unknown: 1,
            dropped_source: 3,
        }))
        .expect("a normalized sidecar is reported");
        assert!(
            line.contains("2 repeat")
                && line.contains("1 unknown id")
                && line.contains("3 input document"),
            "{line}"
        );
        assert!(
            line.contains("diagnostics.candidate_normalization"),
            "the line points at the recorded field: {line}"
        );
    }

    /// Issue #44: the body-index line names the build time and the index size
    /// as separate figures from query latency, and every other system keeps the
    /// summary it printed before.
    #[test]
    fn the_body_index_line_appears_only_for_a_body_scorer() {
        assert_eq!(
            body_index_line(None),
            None,
            "a run that builds no body index prints no line"
        );
        let line = body_index_line(Some(&super::super::run::BodyIndexStats {
            system: "bm25".to_string(),
            build_ms: 357_100,
            indexed_docs: 528_155,
            terms: 2_500_000,
            postings: 40_000_000,
            index_bytes: 1_200_000_000,
        }))
        .expect("a body scorer reports its index");
        assert!(
            line.contains("bm25") && line.contains("357100 ms"),
            "{line}"
        );
        assert!(
            line.contains("528155 documents") && line.contains("1200000000 bytes"),
            "{line}"
        );
        assert!(
            line.contains("timer around the build"),
            "the method is named, so the figure is not read as derived: {line}"
        );
    }

    #[test]
    fn run_accepts_new_systems_and_candidate_k() {
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "tfidf",
            "--candidate-k",
            "5",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                system,
                candidate_k,
                ..
            } => {
                assert_eq!(system, "tfidf");
                assert_eq!(candidate_k, 5);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(Cli::try_parse_from(["kaseifu-bench", "run", "--system", "spotlight"]).is_ok());
        assert!(
            Cli::try_parse_from(["kaseifu-bench", "run", "--candidate-k", "0"]).is_err(),
            "candidate K must be at least 1"
        );
    }

    #[test]
    fn run_accepts_jev_with_candidates_and_dry_run() {
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "jev",
            "--jev-candidates",
            "/tmp/candidates-spotlight-x.json",
            "--jev-dry-run",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                system,
                jev_candidates,
                jev_dry_run,
                jev_live,
                ..
            } => {
                assert_eq!(system, "jev");
                assert_eq!(
                    jev_candidates,
                    Some(PathBuf::from("/tmp/candidates-spotlight-x.json"))
                );
                assert!(jev_dry_run);
                assert!(!jev_live);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(Cli::try_parse_from(["kaseifu-bench", "run", "--system", "jev"]).is_ok());
        let cli = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "jev",
            "--jev-candidates",
            "/tmp/candidates-spotlight-x.json",
            "--jev-live",
            "--jev-preflight",
            "/tmp/jev-payloads-x/payloads-manifest.json",
            "--jev-include-body",
        ])
        .unwrap();
        match cli.command {
            Command::Run {
                jev_live,
                jev_preflight,
                jev_include_body,
                ..
            } => {
                assert!(jev_live);
                assert_eq!(
                    jev_preflight,
                    Some(PathBuf::from("/tmp/jev-payloads-x/payloads-manifest.json"))
                );
                assert!(jev_include_body, "the body is an explicit opt-in");
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(
            Cli::try_parse_from([
                "kaseifu-bench",
                "run",
                "--system",
                "jev",
                "--jev-preflight",
                "/tmp/jev-payloads-x/payloads-manifest.json",
            ])
            .is_err(),
            "the preflight only means something for --jev-live"
        );
    }

    /// Issue #35: a live run accepts a key from the process environment or the
    /// checkout `.env` only. The Keychain origin is produced through the
    /// resolver with an injected store, so no real keyring is involved.
    #[test]
    fn a_live_run_refuses_a_keychain_key_origin() {
        use crate::auth::keychain::MemoryStore;
        use crate::config::{
            ApiKeyOrigin, CliOverrides, KeySourceMode, KeySourceSetting, UserConfig, resolve_with,
        };

        let store = MemoryStore::with_secret("keychain-secret-not-a-real-key");
        let file = UserConfig::default();
        let no_environment = |_: &str| None;
        let resolved = resolve_with(
            &CliOverrides::default(),
            &no_environment,
            &file,
            &store,
            KeySourceSetting::explicit(KeySourceMode::Keychain),
        )
        .expect("resolve from the injected store");
        assert_eq!(resolved.api_key_origin, ApiKeyOrigin::Keychain);
        assert!(
            !live_key_origin_allowed(&resolved.api_key_origin),
            "a Keychain key is never sent by a live run"
        );

        for origin in [ApiKeyOrigin::Environment, ApiKeyOrigin::Dotenv] {
            assert!(
                live_key_origin_allowed(&origin),
                "{} is the documented live source",
                origin.label()
            );
        }
        assert!(
            live_key_origin_allowed(&ApiKeyOrigin::Missing),
            "a missing key keeps its own message"
        );
        assert!(!live_key_origin_allowed(&ApiKeyOrigin::Unavailable(
            "denied".to_string()
        )));
    }

    #[test]
    fn jev_dry_run_json_is_aggregate_only() {
        let manifest = super::super::run::JevDryRunManifest {
            system: "jev".to_string(),
            model: "jev-1.14.0".to_string(),
            include_body: true,
            d2d_manifest_sha256: "d2d-digest".to_string(),
            candidates_sha256: "sidecar-digest".to_string(),
            requests: 1,
            total_bytes: 1234,
            token_upper_bound: 1234,
            estimated_spend_usd: 0.000_05,
            payloads: vec![super::super::run::JevPayloadRecord {
                source_doc_id: "DOC-SECRET-1".to_string(),
                payload_file: "payload-abc.json".to_string(),
                candidate_count: 2,
                body_included: true,
                bytes: 1234,
                sha256: "payload-digest".to_string(),
            }],
        };
        let dir = Path::new("/private/secret/jev-payloads-20260101T000000Z");
        let json = jev_dry_run_report(Format::Json, &manifest, dir);
        assert!(
            json.trim_start().starts_with('{'),
            "JSON mode prints JSON and nothing before it: {json}"
        );
        let value: serde_json::Value = serde_json::from_str(&json).expect("stdout is pure JSON");
        assert!(json.contains("jev-1.14.0"));
        assert!(json.contains("d2d-digest"));
        for forbidden in [
            "DOC-SECRET-1",
            "payload-abc",
            "/private/secret",
            "body text",
            "source_doc_id",
        ] {
            assert!(!json.contains(forbidden), "leaked {forbidden}: {json}");
        }
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("summary object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "bodies_missing",
                "candidates_sha256",
                "d2d_manifest_sha256",
                "estimated_spend_usd",
                "include_body",
                "model",
                "requests",
                "system",
                "token_upper_bound",
                "total_bytes",
            ]
        );
        assert_eq!(value["bodies_missing"], serde_json::json!(0));
        // Text mode is the operator view and names the private preflight.
        let text = jev_dry_run_report(Format::Text, &manifest, dir);
        assert!(text.contains("payloads-manifest.json"));
        assert!(text.contains("body: 0 request(s) carried no <TEXT> body"));
        assert!(!text.contains("DOC-SECRET-1"));
        assert!(!text.contains("body text"));
    }

    struct CliFixture {
        root: PathBuf,
        workspace: Workspace,
        manifest: D2dManifest,
        manifest_path: PathBuf,
        scatter: ScatterManifest,
        qrels: Qrels,
        gate: super::super::gate::IndexReport,
    }

    impl Drop for CliFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn jev_cli_full_fixture(name: &str) -> CliFixture {
        let root = std::env::temp_dir().join(format!(
            "v016-jev-cli-{}-{}-{:?}",
            std::process::id(),
            name,
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = Workspace::from_root(root.join("workspace"));
        workspace.ensure_layout().unwrap();
        let source = root.join("datasets/imported");
        for (docno, body) in [("DOC-1", "alpha"), ("DOC-2", "beta")] {
            let path = source.join(format!("{docno}.txt"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                format!("<DOC>\n<DOCNO>{docno}</DOCNO>\n<TEXT>\n{body}\n</TEXT>\n</DOC>\n"),
            )
            .unwrap();
        }
        let text = "301 0 DOC-1 1\n301 0 DOC-2 2\n";
        let qrels = Qrels::parse(text).expect("fixture qrels");
        let known = qrels.positive_doc_ids();
        let scatter = scatter(&workspace, &source, STRATEGY_FLAT, 42, 1, &known).expect("scatter");
        let dataset = DatasetInfo {
            name: "fixture".to_string(),
            version: "fixture".to_string(),
            source_url: "fixture".to_string(),
            sha256: crate::benchmark::sha256_bytes(text.as_bytes()),
            bytes: text.len() as u64,
            topics_total: qrels.summary.topics_total,
            topics_missing: qrels.summary.topics_missing.clone(),
            qrels_lines: qrels.summary.qrels_lines,
            positive_judgments: qrels.summary.positive_judgments,
            rel_histogram: qrels.summary.rel_histogram.clone(),
            judged_docs: qrels.summary.judged_docs,
            positive_docs: qrels.summary.positive_docs,
        };
        let manifest = build_manifest(&qrels, dataset, 42, 0).expect("manifest");
        let manifest_path = workspace.manifests_dir().join("d2d-seed42-all.json");
        super::super::write_json(&manifest_path, &manifest).unwrap();
        let gate = super::super::gate::IndexReport {
            ready: true,
            reasons: Vec::new(),
            root: workspace.scattered_dir().to_string_lossy().to_string(),
            corpus_present: true,
            documents: 2,
            samples: Vec::new(),
            exclusions: Default::default(),
            mdutil_volume_root: "Indexing enabled.".to_string(),
            mdutil_data_volume: "Indexing enabled.".to_string(),
            indexing_enabled: Some(true),
            macos: super::super::macos_version(),
            checked_at: "fixture".to_string(),
            timeout_ms: 1000,
        };
        CliFixture {
            root,
            workspace,
            manifest,
            manifest_path,
            scatter,
            qrels,
            gate,
        }
    }

    fn jev_request(fx: &CliFixture) -> RunRequest<'_> {
        RunRequest {
            workspace: &fx.workspace,
            manifest: &fx.manifest,
            manifest_path: fx.manifest_path.clone(),
            scatter: &fx.scatter,
            qrels: &fx.qrels,
            gate: &fx.gate,
            system: System::Jev,
            seed: DEFAULT_SEED,
            bm25: Bm25Params::default(),
            bm25_max_docs: 0,
            candidate_k: DEFAULT_CANDIDATE_K,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            discovery_terms: None,
            discovery_rank: DiscoveryRankOrder::ScoreMtimePath,
            timeout_counter: None,
        }
    }

    /// Issue #37: the flag combinations that contradict each other are refused
    /// by clap, and the ones clap cannot see are refused before any work.
    #[test]
    fn jev_flag_conflicts_are_usage_errors() {
        let dry_and_live = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "jev",
            "--jev-dry-run",
            "--jev-live",
        ]);
        assert!(
            dry_and_live.is_err(),
            "one run is either a dry run or a live pilot"
        );

        let preflight_with_dry_run = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "jev",
            "--jev-dry-run",
            "--jev-preflight",
            "/tmp/payloads-manifest.json",
        ]);
        assert!(
            preflight_with_dry_run.is_err(),
            "a dry run has no preflight to check yet"
        );

        let preflight_without_live = Cli::try_parse_from([
            "kaseifu-bench",
            "run",
            "--system",
            "jev",
            "--jev-preflight",
            "/tmp/payloads-manifest.json",
        ]);
        assert!(
            preflight_without_live.is_err(),
            "a preflight only belongs to a live run"
        );

        // The documented live shape still parses.
        assert!(
            Cli::try_parse_from([
                "kaseifu-bench",
                "run",
                "--system",
                "jev",
                "--jev-live",
                "--jev-preflight",
                "/tmp/payloads-manifest.json",
                "--jev-include-body",
            ])
            .is_ok()
        );
    }

    /// Issue #37: the Jev flags are meaningless for another system, so they are
    /// a usage error there instead of being silently dropped.
    #[test]
    fn jev_flags_are_refused_outside_the_jev_system() {
        let mut options = RunOptions {
            system: System::Bm25,
            seed: DEFAULT_SEED,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            bm25_max_docs: 0,
            candidate_k: DEFAULT_CANDIDATE_K,
            qrels: None,
            shortlist: None,
            discovery_terms: None,
            discovery_rank: None,
            jev_candidates: None,
            jev_dry_run: false,
            jev_live: false,
            jev_preflight: None,
            jev_include_body: false,
        };
        assert!(
            reject_jev_flags_for_other_systems(&options).is_ok(),
            "a plain bm25 run is fine"
        );

        options.jev_candidates = Some(PathBuf::from("/tmp/candidates.json"));
        let message = reject_jev_flags_for_other_systems(&options)
            .expect_err("a candidate sidecar only belongs to the Jev system");
        assert!(message.contains("--jev-candidates"), "{message}");
        assert!(message.contains("--system bm25"), "{message}");

        // `--jev-live` on its own is caught the same way.
        let options = RunOptions {
            jev_candidates: None,
            jev_live: true,
            ..options
        };
        let message = reject_jev_flags_for_other_systems(&options)
            .expect_err("a live flag without the Jev system is a mistake");
        assert!(message.contains("--jev-live"), "{message}");

        // The Jev system accepts every flag it may carry.
        let mut jev = jev_cli_options(None, true);
        jev.jev_include_body = true;
        assert!(reject_jev_flags_for_other_systems(&jev).is_ok());
    }

    fn jev_cli_options(candidates: Option<PathBuf>, dry_run: bool) -> RunOptions {
        RunOptions {
            system: System::Jev,
            seed: DEFAULT_SEED,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            bm25_max_docs: 0,
            candidate_k: DEFAULT_CANDIDATE_K,
            qrels: None,
            shortlist: None,
            discovery_terms: None,
            discovery_rank: None,
            jev_candidates: candidates,
            jev_dry_run: dry_run,
            jev_live: false,
            jev_preflight: None,
            jev_include_body: false,
        }
    }

    #[test]
    fn jev_dry_run_writes_payloads_and_live_is_refused() {
        let fx = jev_cli_full_fixture("cli-dry-run");
        let cli = Cli {
            workspace: None,
            format: Format::Text,
            command: Command::Compare,
        };
        let candidates_path = fx
            .workspace
            .runs_dir()
            .join("candidates-spotlight-fixture.json");
        super::super::write_json(
            &candidates_path,
            &serde_json::json!({
                "system": "spotlight",
                "candidate_k": 20,
                "inputs": [
                    {"source_doc_id": "DOC-1", "candidates": ["DOC-2"]},
                    {"source_doc_id": "DOC-3", "candidates": []},
                ],
            }),
        )
        .unwrap();
        let options = jev_cli_options(Some(candidates_path), true);
        let request = jev_request(&fx);
        let code = jev_command(&cli, &request, &options, Diag::for_format(cli.format)).unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let runs: Vec<String> = std::fs::read_dir(fx.workspace.runs_dir())
            .unwrap()
            .filter_map(|entry| {
                entry
                    .ok()
                    .map(|entry| entry.file_name().to_string_lossy().to_string())
            })
            .collect();
        assert!(
            runs.iter().any(|name| name.starts_with("jev-payloads-")),
            "dry run writes a payload dir: {runs:?}"
        );
        let payload_dir = || -> PathBuf {
            std::fs::read_dir(fx.workspace.runs_dir())
                .unwrap()
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("jev-payloads-"))
                })
                .max()
                .expect("a payload dir")
        };
        let read_manifest = |dir: &Path| -> super::super::run::JevDryRunManifest {
            super::super::read_json(&dir.join(super::super::run::JEV_PAYLOAD_MANIFEST_FILE))
                .expect("manifest")
        };
        let read_payload = |dir: &Path, doc_id: &str| -> serde_json::Value {
            let manifest = read_manifest(dir);
            let record = manifest
                .payloads
                .iter()
                .find(|record| record.source_doc_id == doc_id)
                .expect("payload record");
            super::super::read_json(&dir.join(&record.payload_file)).expect("payload")
        };
        let dir = payload_dir();
        let dry = read_manifest(&dir);
        assert!(!dry.include_body, "the default payload is metadata-only");
        assert!(
            read_payload(&dir, "DOC-1")["state"]["target"]
                .get("body")
                .is_none(),
            "the default payload carries no body"
        );
        let mut body_options = jev_cli_options(options.jev_candidates.clone(), true);
        body_options.jev_include_body = true;
        let code =
            jev_command(&cli, &request, &body_options, Diag::for_format(cli.format)).unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let dir = payload_dir();
        assert!(
            read_manifest(&dir).include_body,
            "the opt-in payload records its mode"
        );
        assert_eq!(
            read_payload(&dir, "DOC-1")["state"]["target"]["body"],
            serde_json::json!("alpha"),
            "the opt-in payload carries only the target document body"
        );
        let code = jev_command(
            &cli,
            &request,
            &jev_cli_options(options.jev_candidates.clone(), false),
            Diag::for_format(cli.format),
        )
        .unwrap();
        assert_eq!(
            code,
            ExitCode::from(1),
            "live Jev calls need explicit opt-in"
        );
        let mut live_without_preflight = jev_cli_options(options.jev_candidates.clone(), false);
        live_without_preflight.jev_live = true;
        let code = jev_command(
            &cli,
            &request,
            &live_without_preflight,
            Diag::for_format(cli.format),
        )
        .unwrap();
        assert_eq!(
            code,
            ExitCode::from(1),
            "live Jev calls need the reviewed preflight before any config access"
        );
        let code = jev_command(
            &cli,
            &request,
            &jev_cli_options(None, true),
            Diag::for_format(cli.format),
        )
        .unwrap();
        assert_eq!(code, ExitCode::from(1), "candidates sidecar is required");
        let bm25_path = fx.workspace.runs_dir().join("candidates-bm25-fixture.json");
        super::super::write_json(
            &bm25_path,
            &serde_json::json!({
                "system": "bm25",
                "candidate_k": 20,
                "inputs": [{"source_doc_id": "DOC-1", "candidates": ["DOC-2"]}],
            }),
        )
        .unwrap();
        let code = jev_command(
            &cli,
            &request,
            &jev_cli_options(Some(bm25_path), true),
            Diag::for_format(cli.format),
        )
        .unwrap();
        assert_eq!(
            code,
            ExitCode::from(1),
            "only a real Spotlight sidecar is an approved candidate source"
        );
    }

    #[test]
    fn cleanup_requires_yes_only_with_execute() {
        assert!(Cli::try_parse_from(["kaseifu-bench", "cleanup"]).is_ok());
        assert!(Cli::try_parse_from(["kaseifu-bench", "cleanup", "--execute"]).is_ok());
        assert!(
            Cli::try_parse_from(["kaseifu-bench", "cleanup", "--yes"]).is_err(),
            "--yes has no meaning without --execute"
        );
    }
}
