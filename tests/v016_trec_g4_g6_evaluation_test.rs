//! Synthetic G4/G6 evaluation tests: candidate recall and the non-Jev
//! retrieval systems. No real corpus or Spotlight index is touched.

use std::path::{Path, PathBuf};

use kaseifu::benchmark::gate::IndexReport;
use kaseifu::benchmark::qrels::{D2dManifest, DatasetInfo, Qrels, build_manifest};
use kaseifu::benchmark::run::{
    RunOutcome, RunRequest, candidate_payload, evaluate, write_candidates,
};
use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, ScatterManifest, scatter};
use kaseifu::benchmark::systems::{Bm25Params, DiscoveryRankOrder, SPOTLIGHT_SEARCH_HITS, System};
use kaseifu::benchmark::{Workspace, is_inside};

struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "v016-g4g6-{}-{}-{:?}",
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
    let text = format!(
        "<DOC>\n<DOCNO>{docno}</DOCNO>\n<HEADLINE>headline</HEADLINE>\n<TEXT>\n{body}\n</TEXT>\n</DOC>\n"
    );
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
        sha256: kaseifu::benchmark::sha256_bytes(text.as_bytes()),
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
    write_trec_doc(
        &source.join("DOC-1.txt"),
        "DOC-1",
        "alpha banana cherry shared topic",
    );
    write_trec_doc(
        &source.join("DOC-2.txt"),
        "DOC-2",
        "alpha banana related body",
    );
    write_trec_doc(
        &source.join("DOC-3.txt"),
        "DOC-3",
        "delta echo foxtrot other topic",
    );
    write_trec_doc(
        &source.join("DOC-4.txt"),
        "DOC-4",
        "golf hotel india unrelated body",
    );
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

fn request<'a>(
    fx: &'a Fixture,
    manifest: &'a D2dManifest,
    system: System,
    candidate_k: usize,
) -> RunRequest<'a> {
    request_with_gate(fx, manifest, &fx.gate, system, candidate_k)
}

fn request_with_gate<'a>(
    fx: &'a Fixture,
    manifest: &'a D2dManifest,
    gate: &'a IndexReport,
    system: System,
    candidate_k: usize,
) -> RunRequest<'a> {
    RunRequest {
        workspace: &fx.workspace,
        manifest,
        manifest_path: fx.manifest_path.clone(),
        scatter: &fx.scatter,
        qrels: &fx.qrels,
        gate,
        system,
        seed: 42,
        bm25: Bm25Params::default(),
        bm25_max_docs: 0,
        candidate_k,
        discovery_terms: None,
        discovery_rank: DiscoveryRankOrder::ScoreMtimePath,
        timeout_ms: 1000,
        timeout_counter: None,
    }
}

fn all_paths(fx: &Fixture) -> Vec<String> {
    fx.scatter
        .paths()
        .into_iter()
        .map(|(_, path)| path.to_string_lossy().to_string())
        .collect()
}

fn path_of(fx: &Fixture, doc_id: &str) -> String {
    fx.scatter
        .path_of(doc_id)
        .expect("doc path")
        .to_string_lossy()
        .to_string()
}

fn row_for<'a>(outcome: &'a RunOutcome, doc_id: &str) -> &'a kaseifu::benchmark::run::InputResult {
    outcome
        .rows
        .iter()
        .find(|row| row.source_doc_id == doc_id)
        .expect("input row")
}

#[test]
fn g4_spotlight_recall_uses_the_ranked_candidates() {
    let fx = fixture("recall");
    let mut manifest = fx.manifest.clone();
    manifest
        .entries
        .retain(|entry| entry.source_doc_id == "DOC-1");
    let paths = vec![
        path_of(&fx, "DOC-3"),
        path_of(&fx, "DOC-4"),
        path_of(&fx, "DOC-2"),
    ];
    let request = request(&fx, &manifest, System::Spotlight, 10);
    let outcome = evaluate(&request, move |_query, _limit| Ok(paths.clone())).expect("evaluate");
    let row = row_for(&outcome, "DOC-1");
    assert_eq!(row.candidates, vec!["DOC-3", "DOC-4", "DOC-2"]);
    assert_eq!(row.candidate_count, 3);
    assert_eq!(outcome.report.results.recall_at_k.get("1"), Some(&0.0));
    assert_eq!(outcome.report.results.recall_at_k.get("5"), Some(&1.0));
    assert_eq!(outcome.report.results.recall_at_k.get("10"), Some(&1.0));
    assert_eq!(outcome.report.results.hit_at_1, 0.0);
    assert_eq!(
        outcome.report.results.hit_at_1,
        outcome.report.results.recall_at_k["1"]
    );
    assert!(!outcome.report.results.recall_at_k.contains_key("20"));
    let json = serde_json::to_value(&outcome.report).unwrap();
    assert_eq!(json["results"]["recall_at_k"]["1"], 0.0);
    assert_eq!(json["results"]["recall_at_k"]["5"], 1.0);
    assert_eq!(json["reproducibility"]["settings"]["candidate_k"], 10);
}

#[test]
fn g4_candidate_k_is_truncated_and_the_sidecar_is_deterministic() {
    let fx = fixture("sidecar");
    let paths = all_paths(&fx);
    let request = request(&fx, &fx.manifest, System::Kaseifu, 2);
    let first = evaluate(&request, |_query, _limit| Ok(paths.clone())).expect("evaluate");
    let second = evaluate(&request, |_query, _limit| Ok(paths.clone())).expect("evaluate");
    assert_eq!(first.rows.len(), 4);
    for row in &first.rows {
        assert!(row.candidates.len() <= 2);
        assert_eq!(row.candidate_count, 3);
        assert!(!row.candidates.iter().any(|id| id == &row.source_doc_id));
    }
    assert_eq!(
        first
            .rows
            .iter()
            .map(|row| &row.candidates)
            .collect::<Vec<_>>(),
        second
            .rows
            .iter()
            .map(|row| &row.candidates)
            .collect::<Vec<_>>()
    );
    assert!(first.report.results.recall_at_k.contains_key("1"));
    assert!(!first.report.results.recall_at_k.contains_key("5"));
    assert_eq!(first.report.reproducibility.settings.candidate_k, 2);
    assert_eq!(
        first.report.results.hit_at_1,
        first.report.results.recall_at_k["1"]
    );

    let sidecar_a = write_candidates(&fx.workspace, &first.report, &first.rows).unwrap();
    let sidecar_b = write_candidates(&fx.workspace, &second.report, &second.rows).unwrap();
    let sidecar_name = sidecar_a.file_name().unwrap().to_string_lossy().to_string();
    assert!(sidecar_name.starts_with("candidates-kaseifu-"));
    assert!(sidecar_name.ends_with(".json"));
    let bytes_a = std::fs::read(&sidecar_a).unwrap();
    let bytes_b = std::fs::read(&sidecar_b).unwrap();
    assert_eq!(bytes_a, bytes_b, "same rows produce the same sidecar");
    let parsed: serde_json::Value = serde_json::from_slice(&bytes_a).unwrap();
    assert_eq!(parsed["candidate_k"], 2);
    assert_eq!(parsed["inputs"].as_array().unwrap().len(), 4);
    assert!(parsed.get("hit_at_1").is_none());
    assert!(is_inside(&fx.workspace.runs_dir(), &sidecar_a));
    let payload_a = candidate_payload(&first.report, &first.rows);
    let payload_b = candidate_payload(&second.report, &second.rows);
    assert_eq!(payload_a, payload_b);
}

#[test]
fn g6_bm25_and_tfidf_rank_body_matches() {
    let fx = fixture("bodies");
    for system in [System::Bm25, System::TfIdf] {
        let request = request(&fx, &fx.manifest, system, 1);
        let outcome = evaluate(&request, |_query, _limit| {
            panic!("body systems must not call Spotlight")
        })
        .expect("evaluate");
        let row = row_for(&outcome, "DOC-1");
        assert_eq!(row.predicted_doc_id, "DOC-2", "{system:?}");
        assert_eq!(row.candidates, vec!["DOC-2"]);
        assert!(row.candidate_count >= 1);
        assert_eq!(
            outcome.report.results.hit_at_1,
            outcome.report.results.recall_at_k["1"]
        );
        assert_eq!(
            outcome.report.reproducibility.settings.index_name,
            match system {
                System::Bm25 => "bm25-inverted-index",
                System::TfIdf => "tfidf-cosine",
                _ => unreachable!(),
            }
        );
        if system == System::TfIdf {
            assert_eq!(
                outcome.report.reproducibility.settings.tfidf.indexed_docs,
                4
            );
            assert_eq!(outcome.report.reproducibility.settings.tfidf.max_docs, 0);
        }
    }
}

#[test]
fn g6_spotlight_preserves_search_order_and_uses_body_terms() {
    let fx = fixture("spotlight-order");
    let paths = vec![
        path_of(&fx, "DOC-3"),
        path_of(&fx, "DOC-1"),
        path_of(&fx, "DOC-2"),
    ];
    let queries = std::cell::RefCell::new(Vec::<String>::new());
    let request = request(&fx, &fx.manifest, System::Spotlight, 5);
    let outcome = evaluate(&request, |query, limit| {
        queries.borrow_mut().push(query.to_string());
        assert_eq!(limit, SPOTLIGHT_SEARCH_HITS);
        Ok(paths.clone())
    })
    .expect("evaluate");
    let row = row_for(&outcome, "DOC-1");
    assert_eq!(row.candidates, vec!["DOC-3", "DOC-2"]);
    assert!(!row.candidates.iter().any(|id| id == "DOC-1"));
    let queries = queries.borrow();
    assert!(!queries.is_empty());
    assert!(queries[0].contains("alpha"));
    assert!(queries[0].contains("banana"));
}

#[test]
fn g4_empty_candidates_keep_the_denominator_and_random_has_one_candidate() {
    let fx = fixture("empty-random");
    let empty_request = request(&fx, &fx.manifest, System::Kaseifu, 10);
    let empty = evaluate(&empty_request, |_query, _limit| Ok(Vec::new())).expect("evaluate");
    assert_eq!(empty.report.results.evaluated, 4);
    assert_eq!(empty.report.results.hit_at_1, 0.0);
    assert_eq!(empty.report.results.coverage, 0.0);
    assert!(empty.rows.iter().all(|row| row.candidates.is_empty()));
    assert!(
        empty
            .report
            .results
            .recall_at_k
            .values()
            .all(|value| *value == 0.0)
    );

    let calls = std::cell::Cell::new(0u32);
    let random_request = request(&fx, &fx.manifest, System::Random, 10);
    let random = evaluate(&random_request, |_query, _limit| {
        calls.set(calls.get() + 1);
        Ok(Vec::new())
    })
    .expect("evaluate");
    assert_eq!(calls.get(), 0, "Random must not call Spotlight");
    assert!(random.rows.iter().all(|row| row.candidates.len() == 1));
    assert!(random.rows.iter().all(|row| row.candidate_count == 1));
    let hit = random.report.results.hit_at_1;
    assert!(
        random
            .report
            .results
            .recall_at_k
            .values()
            .all(|value| *value == hit)
    );
    assert_eq!(random.report.results.recall_at_k["1"], hit);
}

#[test]
fn g4_candidate_k_zero_is_rejected() {
    let fx = fixture("candidate-zero");
    let request = request(&fx, &fx.manifest, System::Random, 0);
    let error = evaluate(&request, |_query, _limit| Ok(Vec::new()))
        .unwrap_err()
        .to_string();
    assert!(error.contains("candidate-k must be at least 1"), "{error}");
}

#[test]
fn g4_candidate_k_one_keeps_hit_and_recall_aligned() {
    let fx = fixture("candidate-one");
    let request = request(&fx, &fx.manifest, System::Random, 1);
    let outcome = evaluate(&request, |_query, _limit| Ok(Vec::new())).expect("evaluate");
    assert!(outcome.rows.iter().all(|row| row.candidates.len() == 1));
    assert_eq!(
        outcome.report.results.hit_at_1,
        outcome.report.results.recall_at_k["1"]
    );
}

#[test]
fn g6_body_only_systems_do_not_need_a_ready_gate() {
    let fx = fixture("body-gate");
    let mut gate = fx.gate.clone();
    gate.ready = false;
    gate.reasons = vec!["indexing stalled (fixture)".to_string()];
    for system in [System::Random, System::Bm25, System::TfIdf] {
        let request = request_with_gate(&fx, &fx.manifest, &gate, system, 5);
        let outcome = evaluate(&request, |_query, _limit| {
            panic!("body-only system must not call Spotlight")
        })
        .expect("body-only evaluation must run without a ready gate");
        assert!(!outcome.report.reproducibility.spotlight.ready);
        assert!(!outcome.report.reproducibility.settings.gate_required);
    }
}

#[test]
fn g6_spotlight_systems_still_require_a_ready_gate() {
    let fx = fixture("spotlight-gate");
    let mut gate = fx.gate.clone();
    gate.ready = false;
    gate.reasons = vec!["indexing stalled (fixture)".to_string()];
    for system in [System::Kaseifu, System::Spotlight] {
        let searches = std::cell::Cell::new(0u32);
        let request = request_with_gate(&fx, &fx.manifest, &gate, system, 5);
        let error = evaluate(&request, |_query, _limit| {
            searches.set(searches.get() + 1);
            Ok(Vec::new())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("not ready"), "{system:?}: {error}");
        assert_eq!(searches.get(), 0, "{system:?} searched before the gate");
    }
}
