//! Synthetic Jev file-choice tests: adapter contract, rerank mapping, the
//! offline payload dry-run, the live-run policy, and the run-level wiring.
//! No real corpus, Spotlight index, or Jev API is touched: live transport is
//! a stubbed decide closure.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kaseifu::benchmark::gate::IndexReport;
use kaseifu::benchmark::qrels::{D2dManifest, DatasetInfo, Qrels, build_manifest};
use kaseifu::benchmark::run::{
    JEV_PAYLOAD_MANIFEST_FILE, JevDryRunManifest, JevHooks, JevLiveInput, RunRequest, evaluate,
    evaluate_jev_live, evaluate_with_jev_hooks, jev_dry_run_payloads, jev_live_inputs,
    load_jev_preflight,
};
use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, ScatterManifest, scatter};
use kaseifu::benchmark::systems::{
    Bm25Params, Corpus, JevRerank, System, jev_information_source, predict_jev_rerank,
};
use kaseifu::benchmark::{Workspace, sha256_bytes};
use kaseifu::classifier::jev::{FileChoiceAnswer, JevError};
use kaseifu::models::decision::DecisionContext;

struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "v016-jev-{}-{}-{:?}",
            std::process::id(),
            name,
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch root");
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write_trec_doc(path: &Path, docno: &str, body: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let text = format!("<DOC>\n<DOCNO>{docno}</DOCNO>\n<TEXT>\n{body}\n</TEXT>\n</DOC>\n");
    std::fs::write(path, text).unwrap();
}

fn fixture_qrels_text() -> &'static str {
    "301 0 DOC-1 1\n301 0 DOC-2 2\n302 0 DOC-3 1\n302 0 DOC-4 2\n303 0 DOC-3 1\n"
}

fn fixture_qrels() -> Qrels {
    Qrels::parse(fixture_qrels_text()).expect("fixture qrels")
}

fn dataset_for(text: &str, qrels: &Qrels) -> DatasetInfo {
    DatasetInfo {
        name: "fixture qrels".to_string(),
        version: "fixture".to_string(),
        source_url: "fixture".to_string(),
        sha256: sha256_bytes(text.as_bytes()),
        bytes: text.len() as u64,
        topics_total: qrels.summary.topics_total,
        topics_missing: qrels.summary.topics_missing.clone(),
        qrels_lines: qrels.summary.qrels_lines,
        positive_judgments: qrels.summary.positive_judgments,
        rel_histogram: qrels.summary.rel_histogram.clone(),
        judged_docs: qrels.summary.judged_docs,
        positive_docs: qrels.summary.positive_docs,
    }
}

fn ready_gate(root: &Path) -> IndexReport {
    IndexReport {
        ready: true,
        reasons: Vec::new(),
        root: root.to_string_lossy().to_string(),
        corpus_present: true,
        documents: 4,
        samples: Vec::new(),
        exclusions: Default::default(),
        mdutil_volume_root: "Indexing enabled.".to_string(),
        mdutil_data_volume: "Indexing enabled.".to_string(),
        indexing_enabled: Some(true),
        macos: kaseifu::benchmark::macos_version(),
        checked_at: "fixture".to_string(),
        timeout_ms: 1000,
    }
}

struct Fixture {
    _scratch: Scratch,
    workspace: Workspace,
    manifest: D2dManifest,
    manifest_path: PathBuf,
    scatter: ScatterManifest,
    qrels: Qrels,
    gate: IndexReport,
}

fn fixture(name: &str) -> Fixture {
    let scratch = Scratch::new(name);
    let workspace = Workspace::from_root(scratch.path("workspace"));
    workspace.ensure_layout().unwrap();
    let source = scratch.path("datasets/imported");
    write_trec_doc(&source.join("DOC-1.txt"), "DOC-1", "alpha banana");
    write_trec_doc(&source.join("DOC-2.txt"), "DOC-2", "alpha cherry");
    write_trec_doc(&source.join("DOC-3.txt"), "DOC-3", "delta echo");
    write_trec_doc(&source.join("DOC-4.txt"), "DOC-4", "foxtrot golf");
    let qrels = fixture_qrels();
    let known = qrels.positive_doc_ids();
    let scatter = scatter(&workspace, &source, STRATEGY_UNIFORM, 42, 3, &known).expect("scatter");
    kaseifu::benchmark::write_json(&workspace.scatter_manifest_path(), &scatter).unwrap();
    let dataset = dataset_for(fixture_qrels_text(), &qrels);
    let manifest = build_manifest(&qrels, dataset, 42, 0).expect("manifest");
    let manifest_path = workspace.manifests_dir().join("d2d-seed42-all.json");
    kaseifu::benchmark::write_json(&manifest_path, &manifest).unwrap();
    let gate = ready_gate(&workspace.scattered_dir());
    Fixture {
        _scratch: scratch,
        workspace,
        manifest,
        manifest_path,
        scatter,
        qrels,
        gate,
    }
}

fn request<'a>(fx: &'a Fixture, manifest: &'a D2dManifest, candidate_k: usize) -> RunRequest<'a> {
    RunRequest {
        workspace: &fx.workspace,
        manifest,
        manifest_path: fx.manifest_path.clone(),
        scatter: &fx.scatter,
        qrels: &fx.qrels,
        gate: &fx.gate,
        system: System::Jev,
        seed: 42,
        bm25: Bm25Params::default(),
        bm25_max_docs: 0,
        candidate_k,
        discovery_terms: None,
        timeout_ms: 1000,
        timeout_counter: None,
    }
}

fn corpus_of(fx: &Fixture) -> Corpus {
    Corpus::from_manifest(&fx.scatter)
}

fn top_rerank<'a>(
    choice: &'a str,
    probs: &'a [(&'a str, f64)],
) -> impl Fn(&DecisionContext) -> anyhow::Result<JevRerank> + 'a {
    let choice = choice.to_string();
    let probs: BTreeMap<String, f64> = probs
        .iter()
        .map(|(id, value)| ((*id).to_string(), *value))
        .collect();
    move |_| {
        Ok(JevRerank {
            choice: Some(choice.clone()),
            probabilities: probs.clone(),
            input_tokens: Some(966),
        })
    }
}

#[test]
fn jev_system_metadata_is_declared() {
    assert_eq!(System::parse("jev").unwrap(), System::Jev);
    assert_eq!(System::parse("JEV").unwrap(), System::Jev);
    assert_eq!(System::Jev.as_str(), "jev");
    assert_eq!(System::Jev.index_name(), "jev-file-choice-rerank");
    assert!(System::Jev.requires_spotlight_gate());
    assert!(
        System::Jev.information_source().contains("no body text"),
        "the default Jev source must say no body text is sent"
    );
    assert!(
        jev_information_source(true).contains("target document <TEXT> body"),
        "the opt-in source must say the target body travels"
    );
    assert!(
        jev_information_source(true).contains("candidate bodies")
            && !System::Jev
                .information_source()
                .contains("target document <TEXT> body"),
        "the two payload modes are described differently"
    );
}

#[test]
fn jev_file_choice_context_carries_only_filenames() {
    let context = DecisionContext::from_file_choice(
        "DOC-1.txt".to_string(),
        Some("txt".to_string()),
        Some("text/plain".to_string()),
        &["DOC-2.txt".to_string(), "DOC-3.txt".to_string()],
    );
    assert_eq!(context.target().filename, "DOC-1.txt");
    assert!(context.semantic_signals().is_empty());
    let ids: Vec<&str> = context
        .candidates()
        .iter()
        .map(|candidate| candidate.id.as_str())
        .collect();
    assert_eq!(ids, vec!["C01", "C02"]);
    for candidate in context.candidates() {
        assert_eq!(candidate.evidence_count, 0);
        assert!(candidate.reasons.is_empty());
        assert!(!candidate.path.contains('/'));
    }
}

#[test]
fn jev_rerank_orders_by_probability_with_spotlight_tiebreak() {
    let fx = fixture("prob-order");
    let corpus = corpus_of(&fx);
    let offered = vec![
        "DOC-2".to_string(),
        "DOC-3".to_string(),
        "DOC-4".to_string(),
    ];
    let rerank = top_rerank("C02", &[("C01", 0.2), ("C02", 0.5), ("C03", 0.5)]);
    let prediction = predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &rerank).expect("rerank");
    assert_eq!(prediction.candidate_count, 3);
    assert_eq!(prediction.candidates, vec!["DOC-3", "DOC-4", "DOC-2"]);
    assert_eq!(prediction.doc_id.as_deref(), Some("DOC-3"));
}

#[test]
fn jev_none_is_a_no_result_with_full_candidate_count() {
    let fx = fixture("none");
    let corpus = corpus_of(&fx);
    let offered = vec!["DOC-2".to_string(), "DOC-3".to_string()];
    let rerank = top_rerank("NONE", &[("C01", 0.1), ("NONE", 0.9)]);
    let prediction = predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &rerank).expect("rerank");
    assert_eq!(prediction.doc_id, None);
    assert!(prediction.candidates.is_empty());
    assert_eq!(prediction.candidate_count, 2);
}

#[test]
fn jev_unknown_choice_and_probability_keys_are_errors() {
    let fx = fixture("unknown");
    let corpus = corpus_of(&fx);
    let offered = vec!["DOC-2".to_string()];
    let bad_choice = top_rerank("C09", &[("C09", 1.0)]);
    assert!(predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &bad_choice).is_err());
    let bad_key = top_rerank("C01", &[("C07", 1.0)]);
    assert!(predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &bad_key).is_err());
}

#[test]
fn jev_empty_offered_and_missing_source_are_empty() {
    let fx = fixture("empty");
    let corpus = corpus_of(&fx);
    let rerank = top_rerank("C01", &[("C01", 1.0)]);
    let empty = predict_jev_rerank(&corpus, "DOC-1", 10, &[], &rerank).expect("empty");
    assert_eq!(empty, Default::default());
    let missing = predict_jev_rerank(&corpus, "DOC-9", 10, &["DOC-2".to_string()], &rerank)
        .expect("missing source");
    assert_eq!(
        missing,
        Default::default(),
        "no target filename exists without a corpus source"
    );
}

#[test]
fn jev_truncates_to_k_and_caps_at_twenty() {
    let fx = fixture("truncate");
    let corpus = corpus_of(&fx);
    let offered = vec![
        "DOC-2".to_string(),
        "DOC-3".to_string(),
        "DOC-4".to_string(),
    ];
    let rerank = top_rerank("C01", &[("C01", 0.6), ("C02", 0.3), ("C03", 0.1)]);
    let limited = predict_jev_rerank(&corpus, "DOC-1", 2, &offered, &rerank).expect("limited");
    assert_eq!(limited.candidates, vec!["DOC-2", "DOC-3"]);
    assert_eq!(limited.candidate_count, 3);
    let wide = predict_jev_rerank(&corpus, "DOC-1", 100, &offered, &rerank).expect("wide");
    assert_eq!(wide.candidates.len(), 3, "K>20 is identity over at most 20");
    assert_eq!(wide.candidate_count, 3);
}

#[test]
fn jev_excludes_the_input_and_skips_unknown_docs() {
    let fx = fixture("exclude");
    let corpus = corpus_of(&fx);
    let offered = vec![
        "DOC-1".to_string(),
        "DOC-2".to_string(),
        "DOC-9".to_string(),
        "DOC-2".to_string(),
    ];
    let rerank = top_rerank("C01", &[("C01", 1.0)]);
    let prediction = predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &rerank).expect("rerank");
    assert_eq!(prediction.candidates, vec!["DOC-2"]);
    assert_eq!(prediction.candidate_count, 1);
}

#[test]
fn jev_evaluate_computes_recall_offline() {
    let fx = fixture("evaluate");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let mut candidates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    candidates.insert(
        "DOC-1".to_string(),
        vec!["DOC-2".to_string(), "DOC-3".to_string()],
    );
    let rerank = top_rerank("C01", &[("C01", 0.8), ("C02", 0.2)]);
    let hooks = JevHooks {
        candidates: &candidates,
        rerank: &rerank,
    };
    let outcome =
        evaluate_with_jev_hooks(&request, |_, _| Ok(Vec::new()), Some(&hooks)).expect("evaluate");
    assert_eq!(outcome.report.results.evaluated, 1);
    assert_eq!(outcome.rows[0].candidates, vec!["DOC-2", "DOC-3"]);
    assert_eq!(outcome.rows[0].candidate_count, 2);
}

#[test]
fn jev_without_hooks_is_refused() {
    let fx = fixture("no-hooks");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    assert!(evaluate(&request, |_, _| Ok(Vec::new())).is_err());
    assert!(
        evaluate_with_jev_hooks(&request, |_, _| Ok(Vec::new()), None).is_err(),
        "Jev must not silently degrade to another system"
    );
}

#[test]
fn jev_unready_gate_refuses_before_any_rerank() {
    let fx = fixture("gate");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let mut gate = ready_gate(&fx.workspace.scattered_dir());
    gate.ready = false;
    gate.reasons.push("index incomplete".to_string());
    let request = RunRequest {
        gate: &gate,
        ..request(&fx, &manifest, 10)
    };
    let calls = std::cell::Cell::new(0u32);
    let rerank = |_: &DecisionContext| {
        calls.set(calls.get() + 1);
        Ok(JevRerank {
            choice: Some("C01".to_string()),
            probabilities: BTreeMap::new(),
            input_tokens: None,
        })
    };
    let mut candidates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    candidates.insert("DOC-1".to_string(), vec!["DOC-2".to_string()]);
    let hooks = JevHooks {
        candidates: &candidates,
        rerank: &rerank,
    };
    assert!(evaluate_with_jev_hooks(&request, |_, _| Ok(Vec::new()), Some(&hooks)).is_err());
    assert_eq!(calls.get(), 0, "no rerank call on an unready gate");
}

fn live_answer(choice: &str, probs: &[(&str, f64)], tokens: Option<u64>) -> FileChoiceAnswer {
    FileChoiceAnswer {
        choice: Some(choice.to_string()),
        probabilities: probs
            .iter()
            .map(|(id, value)| ((*id).to_string(), *value))
            .collect(),
        input_tokens: tokens,
    }
}

fn live_candidates(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    pairs
        .iter()
        .map(|(source, offered)| {
            (
                (*source).to_string(),
                offered.iter().map(|id| (*id).to_string()).collect(),
            )
        })
        .collect()
}

/// Sidecar digest used by the fixture preflight. The sidecar file is synthetic;
/// the digest only has to stay constant within a test.
fn sidecar_sha() -> String {
    sha256_bytes(b"spotlight-sidecar-fixture")
}

/// Run a dry run exactly as the CLI does and return its private directory and
/// manifest.
fn write_preflight(
    fx: &Fixture,
    manifest: &D2dManifest,
    candidates: &BTreeMap<String, Vec<String>>,
    include_body: bool,
    model: &str,
) -> (PathBuf, JevDryRunManifest) {
    jev_dry_run_payloads(
        &fx.workspace,
        &fx.scatter,
        manifest,
        candidates,
        &sidecar_sha(),
        include_body,
        model,
    )
    .expect("dry run")
}

/// The reviewed inputs the live path is allowed to run: built from a dry run
/// and verified through the preflight manifest, like `--jev-live`.
fn preflight_inputs(
    fx: &Fixture,
    manifest: &D2dManifest,
    candidates: &BTreeMap<String, Vec<String>>,
    include_body: bool,
    model: &str,
) -> Vec<JevLiveInput> {
    let (dir, _) = write_preflight(fx, manifest, candidates, include_body, model);
    load_jev_preflight(
        &dir.join(JEV_PAYLOAD_MANIFEST_FILE),
        &fx.scatter,
        manifest,
        candidates,
        &sidecar_sha(),
        include_body,
        model,
    )
    .expect("preflight loads")
}

#[test]
fn jev_body_payload_stays_metadata_only_without_a_text_section() {
    let fx = fixture("body-missing");
    let corpus = corpus_of(&fx);
    let doc = corpus.doc_id_of("DOC-1").expect("DOC-1");
    std::fs::write(
        &doc.path,
        "<DOC>\n<DOCNO>DOC-1</DOCNO>\n<HEADLINE>headline only</HEADLINE>\n</DOC>\n",
    )
    .expect("rewrite the scattered document");
    let candidates = live_candidates(&[("DOC-1", &["DOC-2"])]);
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let inputs = preflight_inputs(&fx, &manifest, &candidates, true, "jev-latest");
    let input = inputs
        .iter()
        .find(|input| input.source_doc_id == "DOC-1")
        .expect("DOC-1 input");
    assert!(
        !input.body_included(),
        "a document without <TEXT> stays metadata-only instead of failing"
    );
    let value: serde_json::Value = serde_json::from_slice(&input.payload).expect("payload JSON");
    assert!(value["state"]["target"].get("body").is_none());
    let text = String::from_utf8(input.payload.clone()).expect("utf8 payload");
    assert!(
        !text.contains("headline only"),
        "no other section is a body"
    );

    let request = request(&fx, &manifest, 10);
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, true, &|_| {
        Ok(live_answer("C01", &[("C01", 1.0)], None))
    })
    .expect("live run");
    assert_eq!(
        outcome
            .report
            .diagnostics
            .jev_live
            .expect("stats")
            .inputs_without_body,
        1,
        "the count makes a body-less request visible in the report"
    );
    assert!(
        outcome
            .report
            .reproducibility
            .information_source
            .contains("target document <TEXT> body")
    );
}

#[test]
fn jev_live_ranks_and_records_aggregate_stats() {
    let fx = fixture("live-ok");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let candidates = live_candidates(&[("DOC-1", &["DOC-2", "DOC-3"])]);
    let inputs = preflight_inputs(&fx, &manifest, &candidates, false, "jev-latest");
    let calls = std::cell::Cell::new(0u32);
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Ok(live_answer("C01", &[("C01", 0.8), ("C02", 0.2)], Some(966)))
    })
    .expect("live run");
    assert_eq!(calls.get(), 1, "serial: one call per input");
    assert_eq!(outcome.rows[0].candidates, vec!["DOC-2", "DOC-3"]);
    assert_eq!(outcome.rows[0].candidate_count, 2);
    let stats = outcome
        .report
        .diagnostics
        .jev_live
        .expect("live stats recorded");
    assert_eq!(stats.requests, 1);
    assert_eq!(stats.failed, 0);
    assert_eq!(stats.none_count, 0);
    assert_eq!(stats.input_tokens_reported, 966);
    assert!(stats.token_upper_bound > 0);
}

#[test]
fn jev_live_makes_exactly_one_attempt_per_input() {
    // Pilot policy: no retries, so HTTP attempts always equal requests.
    let fx = fixture("live-attempts");
    let request = request(&fx, &fx.manifest, 10);
    let candidates = live_candidates(&[
        ("DOC-1", &["DOC-2"]),
        ("DOC-2", &["DOC-1"]),
        ("DOC-3", &["DOC-4"]),
        ("DOC-4", &["DOC-3"]),
    ]);
    let inputs = preflight_inputs(&fx, &fx.manifest, &candidates, false, "jev-latest");
    let calls = std::cell::Cell::new(0u32);
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Ok(live_answer("C01", &[("C01", 1.0)], None))
    })
    .expect("live run");
    assert_eq!(calls.get(), 4, "one attempt per eligible input, no retries");
    let stats = outcome.report.diagnostics.jev_live.expect("stats");
    assert_eq!(stats.requests, 4);
    assert_eq!(stats.failed, 0);
}

#[test]
fn jev_live_records_a_failed_transport_as_a_degraded_row() {
    let fx = fixture("live-failed-call");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let candidates = live_candidates(&[("DOC-1", &["DOC-2", "DOC-3"])]);
    let inputs = preflight_inputs(&fx, &manifest, &candidates, false, "jev-latest");
    let calls = std::cell::Cell::new(0u32);
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Err(JevError::TransportError("boom".to_string()))
    })
    .expect("live run records the degraded row");
    assert_eq!(calls.get(), 1, "a failed call is never retried");
    assert!(outcome.rows[0].predicted_doc_id.is_empty());
    assert_eq!(
        outcome.rows[0].candidate_count, 2,
        "full offered count is kept"
    );
    let stats = outcome.report.diagnostics.jev_live.expect("stats");
    assert_eq!(stats.failed, 1);
}

#[test]
fn jev_live_stops_on_the_first_api_failure() {
    let fx = fixture("live-stop-api");
    let request = request(&fx, &fx.manifest, 10);
    let candidates = live_candidates(&[
        ("DOC-1", &["DOC-2"]),
        ("DOC-2", &["DOC-1"]),
        ("DOC-3", &["DOC-4"]),
        ("DOC-4", &["DOC-3"]),
    ]);
    let inputs = preflight_inputs(&fx, &fx.manifest, &candidates, false, "jev-latest");
    let calls = std::cell::Cell::new(0u32);
    let error = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Err(JevError::ServerError("down".to_string()))
    })
    .expect_err("5xx errors stop the live pilot immediately");
    assert!(error.to_string().contains("fatal server error"));
    assert_eq!(calls.get(), 1, "do not spend more requests after a 5xx");
}

#[test]
fn jev_live_stops_after_three_consecutive_transport_failures() {
    let fx = fixture("live-stop-transport");
    let request = request(&fx, &fx.manifest, 10);
    let candidates = live_candidates(&[
        ("DOC-1", &["DOC-2"]),
        ("DOC-2", &["DOC-1"]),
        ("DOC-3", &["DOC-4"]),
        ("DOC-4", &["DOC-3"]),
    ]);
    let inputs = preflight_inputs(&fx, &fx.manifest, &candidates, false, "jev-latest");
    let calls = std::cell::Cell::new(0u32);
    let error = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Err(JevError::TransportError("offline".to_string()))
    })
    .expect_err("three consecutive transport failures stop the run");
    assert!(
        error
            .to_string()
            .contains("3 consecutive transport failures")
    );
    assert_eq!(calls.get(), 3, "one attempt per input, no retries");
}

#[test]
fn jev_live_counts_model_none_as_a_decision_not_a_failure() {
    let fx = fixture("live-none");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let candidates = live_candidates(&[("DOC-1", &["DOC-2"])]);
    let inputs = preflight_inputs(&fx, &manifest, &candidates, false, "jev-latest");
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        Ok(live_answer("NONE", &[("NONE", 1.0)], Some(100)))
    })
    .expect("live run");
    assert!(outcome.rows[0].predicted_doc_id.is_empty());
    let stats = outcome.report.diagnostics.jev_live.expect("stats");
    assert_eq!(stats.none_count, 1);
    assert_eq!(stats.failed, 0);
    assert_eq!(outcome.report.results.coverage, 0.0);
}

#[test]
fn jev_live_skips_inputs_without_a_candidate_set() {
    let fx = fixture("live-skip");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let empty = BTreeMap::new();
    let inputs = preflight_inputs(&fx, &manifest, &empty, false, "jev-latest");
    assert!(
        inputs.is_empty(),
        "no candidate set means no preflight input"
    );
    let calls = std::cell::Cell::new(0u32);
    let outcome = evaluate_jev_live(&request, &empty, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Ok(live_answer("C01", &[("C01", 1.0)], None))
    })
    .expect("live run");
    assert_eq!(calls.get(), 0, "no candidate set means no request");
    assert_eq!(outcome.rows[0].candidate_count, 0);
}

#[test]
fn jev_live_refuses_wrong_system_or_unready_gate() {
    let fx = fixture("live-refusals");
    let mut candidates = BTreeMap::new();
    for entry in &fx.manifest.entries {
        candidates.insert(entry.source_doc_id.clone(), vec!["DOC-1".to_string()]);
    }
    let no_inputs: Vec<JevLiveInput> = Vec::new();
    let decide = &|_: &JevLiveInput| Ok(live_answer("C01", &[("C01", 1.0)], None));
    let mut other = request(&fx, &fx.manifest, 10);
    other.system = System::Bm25;
    assert!(evaluate_jev_live(&other, &candidates, &no_inputs, false, decide).is_err());
    let mut gate = ready_gate(&fx.workspace.scattered_dir());
    gate.ready = false;
    gate.reasons.push("index incomplete".to_string());
    let base = request(&fx, &fx.manifest, 10);
    let gated = RunRequest {
        gate: &gate,
        ..base
    };
    let calls = std::cell::Cell::new(0u32);
    assert!(
        evaluate_jev_live(&gated, &candidates, &no_inputs, false, &|_| {
            calls.set(calls.get() + 1);
            Ok(live_answer("C01", &[("C01", 1.0)], None))
        })
        .is_err()
    );
    assert_eq!(calls.get(), 0, "unready gate refuses before any call");
}

#[test]
fn jev_live_aggregates_requests_and_tokens_without_caps() {
    // The owner withdrew the request/token caps: a large manifest and large
    // reported usage are both recorded and the run continues.
    let fx = fixture("live-uncapped");
    let request = request(&fx, &fx.manifest, 10);
    let candidates = live_candidates(&[
        ("DOC-1", &["DOC-2"]),
        ("DOC-2", &["DOC-1"]),
        ("DOC-3", &["DOC-4"]),
        ("DOC-4", &["DOC-3"]),
    ]);
    let inputs = preflight_inputs(&fx, &fx.manifest, &candidates, false, "jev-latest");
    let calls = std::cell::Cell::new(0u32);
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        calls.set(calls.get() + 1);
        Ok(live_answer("C01", &[("C01", 1.0)], Some(600_000)))
    })
    .expect("large reported usage is reported, not treated as a stop condition");
    assert_eq!(calls.get(), 4, "every eligible input is attempted once");
    let stats = outcome.report.diagnostics.jev_live.expect("stats");
    assert_eq!(stats.requests, 4);
    assert_eq!(stats.input_tokens_reported, 2_400_000);
    assert!(stats.token_upper_bound > 0);
    assert!(
        stats.estimated_spend_usd > 0.0 && stats.reported_spend_usd > stats.estimated_spend_usd,
        "projected byte-bound cost and reported-token cost are both recorded"
    );
    assert_eq!(
        stats.reported_spend_usd,
        2_400_000.0_f64 * kaseifu::benchmark::run::JEV_PRICE_PER_MTOK_USD / 1_000_000.0
    );
}

#[test]
fn jev_live_sends_exactly_the_reviewed_bytes() {
    let fx = fixture("live-preflight-bytes");
    let model = "jev-1.14.0";
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let candidates = live_candidates(&[("DOC-1", &["DOC-2", "DOC-3"])]);
    let (dir, dry) = write_preflight(&fx, &manifest, &candidates, true, model);
    let inputs = load_jev_preflight(
        &dir.join(JEV_PAYLOAD_MANIFEST_FILE),
        &fx.scatter,
        &manifest,
        &candidates,
        &sidecar_sha(),
        true,
        model,
    )
    .expect("preflight loads");
    let record = dry
        .payloads
        .iter()
        .find(|record| record.source_doc_id == "DOC-1")
        .expect("record");
    let reviewed = std::fs::read(dir.join(&record.payload_file)).expect("reviewed payload");
    assert_eq!(sha256_bytes(&reviewed), record.sha256);
    assert_eq!(inputs[0].payload, reviewed);
    assert_eq!(inputs[0].payload_sha256, record.sha256);

    let seen = std::cell::RefCell::new(Vec::new());
    evaluate_jev_live(&request, &candidates, &inputs, true, &|input| {
        seen.borrow_mut().push(input.payload.clone());
        Ok(live_answer("C01", &[("C01", 1.0)], None))
    })
    .expect("live run");
    assert_eq!(
        *seen.borrow(),
        vec![reviewed],
        "the live call receives exactly the reviewed preflight bytes"
    );
}

#[test]
fn jev_live_preflight_mismatches_are_refused() {
    let fx = fixture("preflight-mismatch");
    let model = "jev-1.14.0";
    let candidates = live_candidates(&[("DOC-1", &["DOC-2"])]);
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let (dir, dry) = write_preflight(&fx, &manifest, &candidates, true, model);
    let preflight_path = dir.join(JEV_PAYLOAD_MANIFEST_FILE);
    let load =
        |path: &Path, manifest: &D2dManifest, sidecar: &str, include_body: bool, model: &str| {
            load_jev_preflight(
                path,
                &fx.scatter,
                manifest,
                &candidates,
                sidecar,
                include_body,
                model,
            )
        };

    let error = load(
        &preflight_path,
        &manifest,
        &sidecar_sha(),
        true,
        "other-model",
    )
    .expect_err("a different model must be refused");
    assert!(error.to_string().contains("model mismatch"), "{error}");
    let error = load(&preflight_path, &manifest, &sidecar_sha(), false, model)
        .expect_err("a different payload mode must be refused");
    assert!(
        error.to_string().contains("payload mode mismatch"),
        "{error}"
    );
    let mut other_manifest = manifest.clone();
    other_manifest.entries.clear();
    let error = load(
        &preflight_path,
        &other_manifest,
        &sidecar_sha(),
        true,
        model,
    )
    .expect_err("a different D2D manifest must be refused");
    assert!(
        error.to_string().contains("D2D manifest changed"),
        "{error}"
    );
    let error = load(
        &preflight_path,
        &manifest,
        &sha256_bytes(b"another-sidecar"),
        true,
        model,
    )
    .expect_err("a different sidecar must be refused");
    assert!(
        error.to_string().contains("candidate sidecar changed"),
        "{error}"
    );

    // A tampered payload file no longer matches its recorded size/sha256.
    let record = dry
        .payloads
        .iter()
        .find(|record| record.source_doc_id == "DOC-1")
        .expect("record");
    let payload_path = dir.join(&record.payload_file);
    let original = std::fs::read(&payload_path).expect("payload");
    std::fs::write(&payload_path, b"{}").expect("tamper");
    let error = load(&preflight_path, &manifest, &sidecar_sha(), true, model)
        .expect_err("tampered bytes must be refused");
    assert!(
        error.to_string().contains("does not match its recorded"),
        "{error}"
    );

    // A payload that matches a forged record but not the current serializer is
    // refused as well: the run never sends a request the code would not build.
    let forged_bytes = b"{\"forged\":true}".to_vec();
    let mut forged = dry.clone();
    for record in &mut forged.payloads {
        record.bytes = forged_bytes.len();
        record.sha256 = sha256_bytes(&forged_bytes);
    }
    forged.total_bytes = forged.payloads.iter().map(|record| record.bytes).sum();
    std::fs::write(&payload_path, &forged_bytes).expect("forge payload");
    let forged_path = dir.join("forged-manifest.json");
    kaseifu::benchmark::write_json(&forged_path, &forged).expect("forged manifest");
    let error = load(&forged_path, &manifest, &sidecar_sha(), true, model)
        .expect_err("a payload that differs from the serializer must be refused");
    assert!(
        error
            .to_string()
            .contains("differs from the current request serialization"),
        "{error}"
    );

    // A record whose file name is not the hashed private name cannot read
    // outside the payload directory.
    std::fs::write(&payload_path, &original).expect("restore payload");
    let mut traversal = dry.clone();
    for record in &mut traversal.payloads {
        record.payload_file = "../payloads-manifest.json".to_string();
    }
    let traversal_path = dir.join("traversal-manifest.json");
    kaseifu::benchmark::write_json(&traversal_path, &traversal).expect("traversal manifest");
    let error = load(&traversal_path, &manifest, &sidecar_sha(), true, model)
        .expect_err("a path-like payload file name must be refused");
    assert!(error.to_string().contains("private file name"), "{error}");

    // A missing payload file is refused before any request.
    std::fs::remove_file(&payload_path).expect("remove payload");
    let error = load(&preflight_path, &manifest, &sidecar_sha(), true, model)
        .expect_err("a missing payload file must be refused");
    assert!(error.to_string().contains("cannot read"), "{error}");
}

#[test]
fn jev_explicit_choice_is_top_1_despite_probabilities() {
    // The Choice API names the selection the answer: a non-NONE choice is
    // the top-1 prediction even when the probability mass disagrees or is
    // empty. The rest follow probability descending with Spotlight tiebreak.
    let fx = fixture("choice-first");
    let corpus = corpus_of(&fx);
    let offered = vec!["DOC-2".to_string(), "DOC-3".to_string()];
    let against_probs = top_rerank("C02", &[("C01", 0.9), ("C02", 0.1)]);
    let prediction =
        predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &against_probs).expect("rerank");
    assert_eq!(prediction.doc_id.as_deref(), Some("DOC-3"));
    assert_eq!(prediction.candidates, vec!["DOC-3", "DOC-2"]);
    let empty_probs = top_rerank("C02", &[]);
    let prediction =
        predict_jev_rerank(&corpus, "DOC-1", 10, &offered, &empty_probs).expect("rerank");
    assert_eq!(prediction.doc_id.as_deref(), Some("DOC-3"));
    assert_eq!(
        prediction.candidates,
        vec!["DOC-3", "DOC-2"],
        "empty probabilities fall back to Spotlight order behind the choice"
    );
}

#[test]
fn jev_hit_at_1_equals_recall_at_1_for_choice_first_ranking() {
    let fx = fixture("choice-recall");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let request = request(&fx, &manifest, 10);
    let candidates = live_candidates(&[("DOC-1", &["DOC-2", "DOC-3"])]);
    let inputs = preflight_inputs(&fx, &manifest, &candidates, false, "jev-latest");
    let outcome = evaluate_jev_live(&request, &candidates, &inputs, false, &|_| {
        Ok(live_answer("C02", &[("C01", 0.9), ("C02", 0.1)], None))
    })
    .expect("live run");
    assert_eq!(outcome.rows[0].predicted_doc_id, "DOC-3");
    assert_eq!(outcome.rows[0].candidates[0], "DOC-3");
    assert_eq!(
        outcome.report.results.hit_at_1, outcome.report.results.recall_at_k["1"],
        "doc_id is always the first candidate, so hit@1 equals recall@1"
    );
}

#[test]
fn jev_dry_run_bytes_equal_the_wire_bytes() {
    use kaseifu::classifier::jev::RealJevIntegration;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    let fx = fixture("wire-parity");
    let model = "jev-1.14.0";
    let candidates = live_candidates(&[("DOC-1", &["DOC-2", "DOC-3"])]);
    let (dir, dry) = write_preflight(&fx, &fx.manifest, &candidates, true, model);
    assert!(dry.include_body, "the manifest records the payload mode");
    let inputs = load_jev_preflight(
        &dir.join(JEV_PAYLOAD_MANIFEST_FILE),
        &fx.scatter,
        &fx.manifest,
        &candidates,
        &sidecar_sha(),
        true,
        model,
    )
    .expect("preflight loads");
    let input = inputs
        .iter()
        .find(|input| input.source_doc_id == "DOC-1")
        .expect("DOC-1 input");
    assert!(input.body_included(), "the opt-in body is attached");
    let record = dry
        .payloads
        .iter()
        .find(|record| record.source_doc_id == "DOC-1")
        .expect("record");
    assert!(!record.payload_file.contains("DOC-1"), "hashed file name");
    assert!(record.body_included);
    let file_bytes = std::fs::read(dir.join(&record.payload_file)).expect("payload file");
    assert_eq!(
        file_bytes, input.payload,
        "the dry-run file is the shared preflight buffer"
    );
    let payload_text = String::from_utf8(file_bytes.clone()).expect("payload is JSON text");
    let payload_value: serde_json::Value = serde_json::from_slice(&file_bytes).expect("JSON");
    assert_eq!(
        payload_value["state"]["target"]["body"],
        serde_json::json!("alpha banana"),
        "the target <TEXT> body is the only body on the wire"
    );
    for candidate_body in ["alpha cherry", "delta echo"] {
        assert!(
            !payload_text.contains(candidate_body),
            "candidate bodies never travel: {candidate_body}"
        );
    }
    assert!(
        !payload_text.contains(fx.workspace.scattered_dir().to_string_lossy().as_ref()),
        "no full corpus paths, even with the body"
    );

    let reply = r#"{"model":"MODEL","answers":{"candidate_file":{"type":"choice","choice":"C01","probabilities":{"C01":0.8,"C02":0.2}}}}"#;
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
    let address = listener.local_addr().expect("mock address");
    let captured: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let logged = Arc::clone(&captured);
    let handle = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let mut data = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            if let Some(header_end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&data[..header_end]).to_string();
                let length: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        if name.eq_ignore_ascii_case("content-length") {
                            value.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                let body_start = header_end + 4;
                while data.len() < body_start + length {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => data.extend_from_slice(&buffer[..n]),
                    }
                }
                *logged.lock().expect("request log") =
                    data[body_start..body_start + length].to_vec();
                break;
            }
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => data.extend_from_slice(&buffer[..n]),
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        );
        let _ = stream.write_all(response.as_bytes());
    });
    let adapter = RealJevIntegration::new(format!("http://{address}"), None).with_model(model);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    // This is the call the live runner makes: the reviewed bytes, verbatim.
    let answer = runtime
        .block_on(adapter.decide_file_choice_payload(&input.payload))
        .expect("answer");
    handle.join().expect("server finished");
    assert_eq!(answer.choice.as_deref(), Some("C01"));
    let wire = captured.lock().expect("request log").clone();
    assert_eq!(
        wire, input.payload,
        "the wire body is the reviewed preflight payload"
    );
    assert_eq!(
        kaseifu::benchmark::sha256_bytes(&wire),
        record.sha256,
        "the manifest record hashes the actual wire bytes"
    );
    assert_eq!(
        wire, file_bytes,
        "dry-run file, preflight bytes, and wire body agree"
    );
}

#[test]
fn jev_dry_run_writes_deterministic_redacted_payloads_without_caps() {
    let fx = fixture("dry-run");
    let mut candidates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    candidates.insert(
        "DOC-1".to_string(),
        vec!["DOC-2".to_string(), "DOC-3".to_string()],
    );
    candidates.insert("DOC-3".to_string(), vec!["DOC-1".to_string()]);
    let (dir, dry) = write_preflight(&fx, &fx.manifest, &candidates, false, "jev-latest");
    assert_eq!(dry.system, "jev");
    assert_eq!(dry.model, "jev-latest");
    assert_eq!(dry.requests, 2);
    assert!(!dry.include_body, "the default dry-run is metadata-only");
    assert_eq!(
        dry.summary().bodies_missing,
        0,
        "metadata-only mode never reports a missing body"
    );
    assert_eq!(dry.candidates_sha256, sidecar_sha());
    assert_eq!(
        dry.d2d_manifest_sha256,
        kaseifu::benchmark::sha256_json(&fx.manifest).expect("manifest digest")
    );
    assert!(
        dry.token_upper_bound > 0,
        "the token upper bound is reported"
    );
    assert!(
        dry.estimated_spend_usd > 0.0,
        "the projected cost is reported"
    );
    for record in &dry.payloads {
        assert!(record.bytes > 0);
        assert!(record.candidate_count >= 1);
        assert!(!record.body_included);
        assert!(
            !record.payload_file.contains('/') && !record.payload_file.contains("DOC-"),
            "payload files use a hash, not the doc id: {}",
            record.payload_file
        );
        let path = dir.join(&record.payload_file);
        let bytes = std::fs::read(&path).expect("payload file");
        assert_eq!(bytes.len(), record.bytes);
        assert_eq!(sha256_bytes(&bytes), record.sha256);
        let text = String::from_utf8(bytes).expect("payload is JSON text");
        assert!(!text.contains("qrels"), "no qrels vocabulary: {path:?}");
        assert!(!text.contains("ground_truth"), "no ground truth: {path:?}");
        assert!(
            !text.contains(fx.workspace.scattered_dir().to_string_lossy().as_ref()),
            "no workspace paths: {path:?}"
        );
    }
    assert_eq!(
        dry.total_bytes,
        dry.payloads
            .iter()
            .map(|record| record.bytes)
            .sum::<usize>()
    );
    let stored: JevDryRunManifest =
        kaseifu::benchmark::read_json(&dir.join(JEV_PAYLOAD_MANIFEST_FILE)).expect("manifest");
    assert_eq!(stored, dry, "the private manifest is what the run returns");

    // Opt-in: only the target document body is added, and the artifacts stay
    // private.
    let (body_dir, body_dry) = write_preflight(&fx, &fx.manifest, &candidates, true, "jev-latest");
    assert!(body_dry.include_body);
    assert!(body_dry.payloads.iter().all(|record| record.body_included));
    assert_eq!(body_dry.summary().bodies_missing, 0);
    let doc1_record = body_dry
        .payloads
        .iter()
        .find(|record| record.source_doc_id == "DOC-1")
        .expect("DOC-1 record");
    let doc1 = std::fs::read_to_string(body_dir.join(&doc1_record.payload_file)).expect("payload");
    assert!(doc1.contains("alpha banana"), "the target body travels");
    assert!(
        !doc1.contains("alpha cherry"),
        "candidate bodies never travel"
    );
    assert!(
        !doc1.contains("delta echo"),
        "candidate bodies never travel"
    );
    assert!(!doc1.contains("qrels") && !doc1.contains("ground_truth"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&body_dir), 0o700, "the payload dir is private");
        assert_eq!(
            mode(&body_dir.join(JEV_PAYLOAD_MANIFEST_FILE)),
            0o600,
            "the preflight manifest is owner-only"
        );
        assert_eq!(
            mode(&body_dir.join(&doc1_record.payload_file)),
            0o600,
            "payload files are owner-only"
        );
    }
}

#[test]
fn jev_dry_run_same_second_invocations_get_distinct_private_dirs() {
    let fx = fixture("same-second");
    let candidates = live_candidates(&[("DOC-1", &["DOC-2"])]);
    let (first_dir, first) = write_preflight(&fx, &fx.manifest, &candidates, true, "jev-latest");
    let (second_dir, second) = write_preflight(&fx, &fx.manifest, &candidates, true, "jev-latest");
    assert_ne!(
        first_dir, second_dir,
        "a second run in the same second gets its own payload dir"
    );
    let record = first
        .payloads
        .iter()
        .find(|record| record.source_doc_id == "DOC-1")
        .expect("DOC-1 record");
    let bytes = std::fs::read(first_dir.join(&record.payload_file)).expect("first payload");
    assert_eq!(
        sha256_bytes(&bytes),
        record.sha256,
        "the first reviewed payload is never truncated or overwritten"
    );
    assert_eq!(first.requests, second.requests);
    for dir in [&first_dir, &second_dir] {
        let stored: JevDryRunManifest =
            kaseifu::benchmark::read_json(&dir.join(JEV_PAYLOAD_MANIFEST_FILE))
                .expect("each run writes its own manifest");
        assert_eq!(stored.requests, 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "each payload dir is private: {dir:?}");
        }
    }
}

#[test]
fn jev_payload_file_names_are_hashed_not_raw_doc_ids() {
    let fx = fixture("slash-id");
    let mut scatter = fx.scatter.clone();
    let file = scatter
        .files
        .iter_mut()
        .find(|file| file.doc_id == "DOC-1")
        .expect("DOC-1 file");
    file.doc_id = "A/B:1".to_string();
    let mut manifest = fx.manifest.clone();
    let entry = manifest
        .entries
        .iter_mut()
        .find(|entry| entry.source_doc_id == "DOC-1")
        .expect("DOC-1 entry");
    entry.source_doc_id = "A/B:1".to_string();
    let candidates = live_candidates(&[("A/B:1", &["DOC-2"])]);
    let (dir, dry) = jev_dry_run_payloads(
        &fx.workspace,
        &scatter,
        &manifest,
        &candidates,
        &sidecar_sha(),
        false,
        "jev-latest",
    )
    .expect("dry run");
    let record = dry
        .payloads
        .iter()
        .find(|record| record.source_doc_id == "A/B:1")
        .expect("record");
    assert!(
        !record.payload_file.contains('/') && !record.payload_file.contains(':'),
        "a slash/colon id never reaches the file name: {}",
        record.payload_file
    );
    assert!(
        dir.join(&record.payload_file).is_file(),
        "the payload stays inside the private directory"
    );

    let mut duplicated = manifest.clone();
    duplicated.entries.push(duplicated.entries[0].clone());
    let error = jev_live_inputs(&scatter, &duplicated, &candidates, false, "jev-latest")
        .expect_err("a repeated source doc id is a manifest defect");
    assert!(
        error.to_string().contains("repeats a source doc id"),
        "{error}"
    );
}

#[test]
fn jev_payload_and_rerank_resolve_the_same_documents_from_a_dirty_list() {
    // Issue #32: the payload the model saw and the shortlist its `C01..` choice
    // is resolved against have to be the same list. A dirty candidate list is
    // the case where the two used to diverge: a repeat, a document this corpus
    // does not hold, and the source document itself.
    let fx = fixture("seam-dirty");
    let dirty = vec!["DOC-2", "DOC-2", "DOC-9", "DOC-1", "DOC-3"];
    let candidates = live_candidates(&[("DOC-1", &dirty)]);

    let inputs = jev_live_inputs(&fx.scatter, &fx.manifest, &candidates, false, "jev-latest")
        .expect("inputs");
    let input = inputs
        .iter()
        .find(|input| input.source_doc_id == "DOC-1")
        .expect("DOC-1 input");
    let payload_names: Vec<String> = input
        .context
        .candidates()
        .iter()
        .map(|candidate| candidate.path.clone())
        .collect();
    // Scatter renames files to content hashes, so the payload spells candidates
    // as file names. The assertion is about *which documents* and in what order,
    // so the expectation is expressed through the same corpus lookup.
    let corpus = Corpus::from_manifest(&fx.scatter);
    let name_of = |doc_id: &str| {
        corpus
            .doc_id_of(doc_id)
            .expect("corpus document")
            .path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .to_string()
    };
    assert_eq!(
        payload_names,
        vec![name_of("DOC-2"), name_of("DOC-3")],
        "the repeat keeps one position, the unknown id and the source are dropped"
    );

    let seen = std::cell::RefCell::new(Vec::<Vec<String>>::new());
    let rerank = |context: &DecisionContext| {
        seen.borrow_mut().push(
            context
                .candidates()
                .iter()
                .map(|candidate| candidate.path.clone())
                .collect(),
        );
        Ok(JevRerank {
            choice: Some("C01".to_string()),
            ..Default::default()
        })
    };
    let offered = candidates.get("DOC-1").expect("DOC-1 candidates").clone();
    let prediction = predict_jev_rerank(&corpus, "DOC-1", 20, &offered, &rerank).expect("rerank");

    assert_eq!(
        seen.borrow().as_slice(),
        std::slice::from_ref(&payload_names),
        "the rerank resolves positions against the payload's list"
    );
    assert_eq!(
        prediction.doc_id.as_deref(),
        Some("DOC-2"),
        "C01 is the first document the model was shown"
    );
}

#[test]
fn jev_payload_and_rerank_agree_on_a_clean_list() {
    // The same seam without dirt: the ordinary case must keep the offered order.
    let fx = fixture("seam-clean");
    let candidates = live_candidates(&[("DOC-1", &["DOC-3", "DOC-2"])]);
    let inputs = jev_live_inputs(&fx.scatter, &fx.manifest, &candidates, false, "jev-latest")
        .expect("inputs");
    let input = inputs
        .iter()
        .find(|input| input.source_doc_id == "DOC-1")
        .expect("DOC-1 input");
    let payload_names: Vec<String> = input
        .context
        .candidates()
        .iter()
        .map(|candidate| candidate.path.clone())
        .collect();
    let corpus = Corpus::from_manifest(&fx.scatter);
    let name_of = |doc_id: &str| {
        corpus
            .doc_id_of(doc_id)
            .expect("corpus document")
            .path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .to_string()
    };
    assert_eq!(
        payload_names,
        vec![name_of("DOC-3"), name_of("DOC-2")],
        "Spotlight order is preserved, not re-sorted"
    );

    let rerank = |_context: &DecisionContext| {
        Ok(JevRerank {
            choice: Some("C02".to_string()),
            ..Default::default()
        })
    };
    let offered = candidates.get("DOC-1").expect("DOC-1 candidates").clone();
    let prediction = predict_jev_rerank(&corpus, "DOC-1", 20, &offered, &rerank).expect("rerank");
    assert_eq!(
        prediction.doc_id.as_deref(),
        Some("DOC-2"),
        "C02 is the second document of the payload"
    );
}

#[test]
fn jev_context_and_input_debug_are_redacted() {
    let context = DecisionContext::from_file_choice(
        "target.txt".to_string(),
        Some("txt".to_string()),
        Some("text/plain".to_string()),
        &["cand.txt".to_string()],
    )
    .with_target_body(Some("SECRET-BODY-TEXT".to_string()));
    let debug = format!("{context:?}");
    assert!(!debug.contains("SECRET-BODY-TEXT"), "{debug}");
    assert!(debug.contains("target_body_chars"), "{debug}");

    let fx = fixture("debug-redaction");
    let candidates = live_candidates(&[("DOC-1", &["DOC-2"])]);
    let inputs = preflight_inputs(&fx, &fx.manifest, &candidates, true, "jev-latest");
    let input = inputs
        .iter()
        .find(|input| input.source_doc_id == "DOC-1")
        .expect("DOC-1 input");
    let debug = format!("{input:?}");
    assert!(!debug.contains("alpha banana"), "{debug}");
    assert!(debug.contains("payload_bytes"), "{debug}");
}
