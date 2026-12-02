//! v130 a *completed* benchmark run keeps stdout to one JSON document (issue #34).
//!
//! `--format json` promises that stdout is exactly one JSON document, so
//! `kaseifu-bench run ... --format json | jq` has to work on a successful run and
//! not only on the paths that stop before printing anything. `tests/v126_*` pins
//! the refusals and `tests/v128_*` the stop after a completed row; this file pins
//! the three completed paths the issue names:
//!
//! * a body-only system that never calls Jev (`--system random`: no index, no
//!   credential, no network);
//! * `--system jev --jev-dry-run`, whose one document is the preflight summary;
//! * `--system jev --jev-live` against a local std-only HTTP stub on 127.0.0.1.
//!
//! Every JSON case asserts that the whole of stdout parses as exactly one JSON
//! value — no leading log line, no blank line, nothing after the document — and
//! that the run's diagnostics (gate / auth / model / payload / preflight / each
//! call / the aggregate) are on stderr. The last test pins the other half of the
//! promise: the same completed run without `--format json` still prints its human
//! lines on stdout.
//!
//! Nothing asserted here is per-document: the documents are aggregate-only by
//! design, so a failure message never carries a document id, a body, a candidate
//! name or a credential.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kaseifu::benchmark::qrels::{D2dManifest, DatasetInfo, Qrels, build_manifest, load_manifest};
use kaseifu::benchmark::run::{
    CandidateInput, CandidatePayload, JEV_PAYLOAD_MANIFEST_FILE, jev_dry_run_payloads,
};
use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, ScatterManifest, scatter};
use kaseifu::benchmark::{Workspace, sha256_bytes, sha256_file, write_json};
use kaseifu::classifier::jev::DEFAULT_JEV_MODEL;

/// Obvious dummy value: it must never reach stdout, stderr or an artifact.
const DUMMY_KEY: &str = "v133-dummy-key-not-a-secret";

const QRELS_TEXT: &str =
    "301 0 DOC-1 1\n301 0 DOC-2 2\n302 0 DOC-3 1\n302 0 DOC-4 2\n303 0 DOC-3 1\n";

const DOCS: [&str; 4] = ["DOC-1", "DOC-2", "DOC-3", "DOC-4"];

/// Input tokens the accepting reply reports, so the aggregate in the document
/// can only have come from the stub's `usage`.
const REPORTED_TOKENS: u64 = 966;

// ---------------------------------------------------------------------------
// Fixture: a real benchmark workspace, built with the same library the CLI uses
// ---------------------------------------------------------------------------

struct Fixture {
    root: PathBuf,
    workspace: Workspace,
    sidecar: PathBuf,
    preflight: PathBuf,
}

impl Fixture {
    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// A `PATH` with the Spotlight stubs first, then the real tools.
    fn stub_path(&self) -> String {
        let inherited = std::env::var("PATH").unwrap_or_default();
        format!("{}:{inherited}", self.root.join("stub-bin").display())
    }

    fn root_text(&self) -> String {
        self.root.to_string_lossy().to_string()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write_trec_doc(path: &Path, docno: &str, body: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("document directory");
    }
    let text = format!("<DOC>\n<DOCNO>{docno}</DOCNO>\n<TEXT>\n{body}\n</TEXT>\n</DOC>\n");
    std::fs::write(path, text).expect("write document");
}

fn dataset_for(qrels: &Qrels) -> DatasetInfo {
    DatasetInfo {
        name: "fixture qrels".to_string(),
        version: "fixture".to_string(),
        source_url: "fixture".to_string(),
        sha256: sha256_bytes(QRELS_TEXT.as_bytes()),
        bytes: QRELS_TEXT.len() as u64,
        topics_total: qrels.summary.topics_total,
        topics_missing: qrels.summary.topics_missing.clone(),
        qrels_lines: qrels.summary.qrels_lines,
        positive_judgments: qrels.summary.positive_judgments,
        rel_histogram: qrels.summary.rel_histogram.clone(),
        judged_docs: qrels.summary.judged_docs,
        positive_docs: qrels.summary.positive_docs,
    }
}

/// An executable Spotlight stub: `mdfind` answers the two probe shapes
/// `check_index` sends, `mdutil` reports an enabled volume.
fn write_spotlight_stubs(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::create_dir_all(dir).expect("stub directory");
    let mdfind = "#!/bin/sh\n\
root=\"\"\n\
query=\"\"\n\
while [ $# -gt 0 ]; do\n\
  case \"$1\" in\n\
    -onlyin) root=\"$2\"; shift 2 ;;\n\
    *) query=\"$1\"; shift ;;\n\
  esac\n\
done\n\
name=$(printf '%s\\n' \"$query\" | sed -n 's/.*kMDItemFSName == \"\\([^\"]*\\)\".*/\\1/p')\n\
if [ -n \"$root\" ] && [ -n \"$name\" ]; then\n\
  find \"$root\" -type f -name \"$name\"\n\
fi\n\
exit 0\n";
    let mdutil = "#!/bin/sh\necho 'Indexing enabled.'\nexit 0\n";
    for (name, body) in [("mdfind", mdfind), ("mdutil", mdutil)] {
        let path = dir.join(name);
        std::fs::write(&path, body).expect("write stub");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("stub is executable");
    }
}

/// Every source document offers the other three, so all four manifest entries
/// are reviewed requests and all four are eligible for a call.
fn candidates_of() -> (BTreeMap<String, Vec<String>>, CandidatePayload) {
    let mut candidates = BTreeMap::new();
    let mut inputs = Vec::new();
    for source in DOCS {
        let offered: Vec<String> = DOCS
            .iter()
            .filter(|doc| **doc != source)
            .map(|doc| (*doc).to_string())
            .collect();
        candidates.insert(source.to_string(), offered.clone());
        inputs.push(CandidateInput {
            source_doc_id: source.to_string(),
            candidates: offered,
        });
    }
    let payload = CandidatePayload {
        system: "spotlight".to_string(),
        candidate_k: 20,
        inputs,
    };
    (candidates, payload)
}

fn fixture(name: &str) -> Fixture {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v133-json-success-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).expect("sandbox");
    write_spotlight_stubs(&root.join("stub-bin"));

    let workspace = Workspace::from_root(root.join("workspace"));
    workspace.ensure_layout().expect("workspace layout");

    let source = root.join("datasets/imported");
    write_trec_doc(&source.join("DOC-1.txt"), "DOC-1", "alpha banana");
    write_trec_doc(&source.join("DOC-2.txt"), "DOC-2", "alpha cherry");
    write_trec_doc(&source.join("DOC-3.txt"), "DOC-3", "delta echo");
    write_trec_doc(&source.join("DOC-4.txt"), "DOC-4", "foxtrot golf");

    let qrels = Qrels::parse(QRELS_TEXT).expect("fixture qrels");
    std::fs::write(workspace.qrels_path(), QRELS_TEXT).expect("write qrels");
    let known = qrels.positive_doc_ids();
    let scatter: ScatterManifest =
        scatter(&workspace, &source, STRATEGY_UNIFORM, 42, 3, &known).expect("scatter the corpus");
    write_json(&workspace.scatter_manifest_path(), &scatter).expect("scatter manifest");

    let built: D2dManifest =
        build_manifest(&qrels, dataset_for(&qrels), 42, 0).expect("build the D2D manifest");
    assert_eq!(
        built.entries.len(),
        DOCS.len(),
        "the fixture must produce one D2D input per document"
    );
    let manifest_path = workspace.manifests_dir().join("d2d-seed42-all.json");
    write_json(&manifest_path, &built).expect("write the D2D manifest");

    // The CLI re-reads the manifest from disk, so the preflight is built from
    // the deserialized value: its recorded hash has to describe the file.
    let manifest = load_manifest(&manifest_path).expect("reload the D2D manifest");

    let (candidates, sidecar_payload) = candidates_of();
    let sidecar = workspace.runs_dir().join("candidates-spotlight-v130.json");
    write_json(&sidecar, &sidecar_payload).expect("write the candidate sidecar");
    let candidates_sha256 = sha256_file(&sidecar).expect("hash the sidecar");

    let (dir, dry) = jev_dry_run_payloads(
        &workspace,
        &scatter,
        &manifest,
        &candidates,
        &candidates_sha256,
        true,
        DEFAULT_JEV_MODEL,
    )
    .expect("dry run");
    assert_eq!(
        dry.requests,
        DOCS.len(),
        "every manifest input is a reviewed request"
    );

    Fixture {
        root,
        workspace,
        sidecar,
        preflight: dir.join(JEV_PAYLOAD_MANIFEST_FILE),
    }
}

// ---------------------------------------------------------------------------
// Child process
// ---------------------------------------------------------------------------

fn base_command(fixture: &Fixture) -> ProcessCommand {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu-bench"));
    command
        .current_dir(fixture.workspace.root())
        .env("HOME", fixture.home())
        .env("PATH", fixture.stub_path())
        .env_remove("KASEIFU_KEY_SOURCE")
        .env_remove("JEV_API_KEY")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_API_BASE_URL")
        .env_remove("JEV_MODEL")
        .env_remove("KASEIFU_DEBUG")
        .arg("--workspace")
        .arg(fixture.workspace.root());
    command
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

/// `--jev-dry-run` over the fixture's candidate sidecar.
fn dry_run_args(fixture: &Fixture) -> Vec<String> {
    let sidecar = fixture.sidecar.to_string_lossy().to_string();
    args(&[
        "run",
        "--system",
        "jev",
        "--jev-candidates",
        &sidecar,
        "--jev-dry-run",
        "--jev-include-body",
    ])
}

/// `--jev-live` with the reviewed sidecar and preflight.
fn live_args(fixture: &Fixture) -> Vec<String> {
    let sidecar = fixture.sidecar.to_string_lossy().to_string();
    let preflight = fixture.preflight.to_string_lossy().to_string();
    args(&[
        "run",
        "--system",
        "jev",
        "--jev-candidates",
        &sidecar,
        "--jev-live",
        "--jev-preflight",
        &preflight,
        "--jev-include-body",
    ])
}

/// The environment a live run needs (issue #35) pointing at `url`.
fn live_env(url: &str) -> Vec<(&str, &str)> {
    vec![
        ("KASEIFU_KEY_SOURCE", "env"),
        ("JEV_API_KEY", DUMMY_KEY),
        ("JEV_API_URL", url),
    ]
}

fn run_with_deadline(mut command: ProcessCommand, timeout: Duration) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kaseifu-bench spawns");
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let output = child.wait_with_output().expect("collect output");
                panic!(
                    "kaseifu-bench exceeded {timeout:?}: {}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    child.wait_with_output().expect("collect output")
}

fn run(fixture: &Fixture, args: &[String], env: &[(&str, &str)]) -> Output {
    let mut command = base_command(fixture);
    command.args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    run_with_deadline(command, Duration::from_secs(60))
}

/// stdout, read strictly: a JSON document has to be valid UTF-8 as well.
fn stdout_text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone())
        .unwrap_or_else(|error| panic!("stdout is not UTF-8: {error}"))
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

// ---------------------------------------------------------------------------
// The promise under test: stdout is exactly one JSON document
// ---------------------------------------------------------------------------

/// Every diagnostic the run path prints, by the prefix its line starts with. A
/// pretty-printed JSON object's lines start with `{`, `}`, `[`, `]` or a quoted
/// key, so a stdout line starting with one of these is a log line on the wrong
/// stream.
const DIAGNOSTIC_PREFIXES: [&str; 18] = [
    "kaseifu-bench run",
    "gate:",
    "manifest:",
    "auth:",
    "model:",
    "payload:",
    "payloads:",
    "preflight:",
    "dir:",
    "body:",
    "jev live",
    "evaluated ",
    "recall ",
    "latency ms:",
    "candidates:",
    "scattering:",
    "info source:",
    "constraints:",
];

/// The whole of stdout is one JSON document and nothing else: it starts with the
/// document, holds no blank line, parses as one value, and carries nothing after
/// it. Returns that value.
fn assert_single_document(stdout: &str) -> serde_json::Value {
    assert!(
        stdout.starts_with('{'),
        "stdout does not start with the document:\n{stdout}"
    );
    assert!(
        !stdout.lines().any(str::is_empty),
        "stdout carries a blank line:\n{stdout}"
    );
    let mut stream = serde_json::Deserializer::from_str(stdout).into_iter::<serde_json::Value>();
    let document = stream
        .next()
        .unwrap_or_else(|| panic!("stdout carries no JSON document:\n{stdout}"))
        .unwrap_or_else(|error| panic!("stdout is not JSON ({error}):\n{stdout}"));
    let second = stream.next();
    assert!(
        second.is_none(),
        "stdout carries a second JSON value:\n{stdout}"
    );
    let end = stream.byte_offset();
    assert!(
        stdout[end..].trim().is_empty(),
        "stdout carries trailing noise after the document:\n{stdout}"
    );
    document
}

/// No diagnostic line reached stdout.
fn assert_no_diagnostic_lines(stdout: &str) {
    for line in stdout.lines() {
        let trimmed = line.trim_start();
        for prefix in DIAGNOSTIC_PREFIXES {
            assert!(
                !trimmed.starts_with(prefix),
                "the diagnostic line '{trimmed}' reached stdout:\n{stdout}"
            );
        }
    }
}

/// The single run report one run wrote (`<system>-<tag>.json`, not a sidecar).
fn only_run_report(fixture: &Fixture, system: &str) -> PathBuf {
    let prefix = format!("{system}-");
    let mut found: Vec<PathBuf> = std::fs::read_dir(fixture.workspace.runs_dir())
        .unwrap_or_else(|error| panic!("cannot read the runs directory: {error}"))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
                .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".json"))
        })
        .collect();
    found.sort();
    assert_eq!(found.len(), 1, "one run report per run, found {found:?}");
    found.remove(0)
}

/// The document on stdout is the report the run also wrote to disk, so stdout is
/// the run's report and not some other single JSON value.
fn assert_stdout_is_the_written_report(
    fixture: &Fixture,
    system: &str,
    document: &serde_json::Value,
) {
    let path = only_run_report(fixture, system);
    let text = std::fs::read_to_string(&path).expect("read the run report");
    let written: serde_json::Value = serde_json::from_str(&text).expect("the run report parses");
    assert_eq!(&written, document, "stdout is not the report the run wrote");
}

// ---------------------------------------------------------------------------
// 1. A completed body-only run: no index, no credential, no network
// ---------------------------------------------------------------------------

#[test]
fn v133_completed_body_only_run_json_is_one_document() {
    let fx = fixture("random");
    let output = run(
        &fx,
        &args(&["run", "--system", "random", "--format", "json"]),
        &[],
    );
    let stdout = stdout_text(&output);
    let stderr = stderr_of(&output);

    assert!(
        output.status.success(),
        "a body-only run completes: {stderr}"
    );
    assert_eq!(output.status.code(), Some(0), "{stderr}");

    let document = assert_single_document(&stdout);
    assert_eq!(document["benchmark"], "trec-robust04-derived-d2d");
    assert_eq!(document["system"], "random");
    assert_eq!(
        document["results"]["evaluated"],
        serde_json::json!(DOCS.len())
    );
    assert_eq!(
        document["reproducibility"]["settings"]["gate_required"],
        serde_json::json!(false),
        "the report still records that no index gate applied"
    );
    assert_stdout_is_the_written_report(&fx, "random", &document);

    // The gate line is the one diagnostic this path prints, and it is on stderr.
    assert_no_diagnostic_lines(&stdout);
    assert!(
        stderr.contains("gate: Spotlight is not required for random (body-only system)"),
        "the gate line went to stderr: {stderr}"
    );
    assert!(
        !stdout.contains("DOC-") && !stderr.contains("DOC-"),
        "no document id is printed:\nstdout: {stdout}\nstderr: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// 2. A completed Jev dry run: one preflight summary document
// ---------------------------------------------------------------------------

#[test]
fn v133_completed_jev_dry_run_json_is_one_document() {
    let fx = fixture("dry-run");
    let mut dry = dry_run_args(&fx);
    dry.extend(args(&["--format", "json"]));
    let output = run(&fx, &dry, &[]);
    let stdout = stdout_text(&output);
    let stderr = stderr_of(&output);

    assert!(output.status.success(), "the dry run completes: {stderr}");
    assert_eq!(output.status.code(), Some(0), "{stderr}");

    let document = assert_single_document(&stdout);
    assert_eq!(document["system"], "jev");
    assert_eq!(document["model"], DEFAULT_JEV_MODEL);
    assert_eq!(document["include_body"], serde_json::json!(true));
    assert_eq!(document["requests"], serde_json::json!(DOCS.len()));
    assert_eq!(
        document["bodies_missing"],
        serde_json::json!(0),
        "every reviewed request carries the target body"
    );
    assert!(
        document["total_bytes"]
            .as_u64()
            .is_some_and(|bytes| bytes > 0),
        "the summary keeps its byte count: {stdout}"
    );

    // The text-mode operator view (the header, the payload lines and the private
    // preflight path) is not part of the document.
    assert_no_diagnostic_lines(&stdout);
    for text in [&stdout, &stderr] {
        assert!(
            !text.contains("payloads-manifest.json"),
            "the private preflight name was printed: {text}"
        );
        assert!(
            !text.contains(&fx.root_text()),
            "a private path was printed: {text}"
        );
        assert!(!text.contains("DOC-"), "a document id was printed: {text}");
    }
    // A completed dry run prints the summary and nothing else: this path has no
    // diagnostic of its own, so stderr stays empty and the document is not
    // duplicated there.
    assert!(
        stderr.trim().is_empty(),
        "a completed dry run prints only the document: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// 3. A completed live Jev run: one report document, diagnostics on stderr
// ---------------------------------------------------------------------------

#[test]
fn v133_completed_jev_live_run_json_is_one_document_with_diagnostics_on_stderr() {
    let fx = fixture("live");
    let stub = Stub::start(vec![
        Reply::accepting("C01", Some(REPORTED_TOKENS));
        DOCS.len()
    ]);
    let mut live = live_args(&fx);
    live.extend(args(&["--format", "json"]));
    let output = run(&fx, &live, &live_env(&stub.url));
    let answered = stub.join();
    let stdout = stdout_text(&output);
    let stderr = stderr_of(&output);

    assert_eq!(
        answered,
        DOCS.len(),
        "one attempt per reviewed request, no retry"
    );
    assert!(
        output.status.success(),
        "the live pilot completes: {stderr}"
    );
    assert_eq!(output.status.code(), Some(0), "{stderr}");

    let document = assert_single_document(&stdout);
    assert_eq!(document["benchmark"], "trec-robust04-derived-d2d");
    assert_eq!(document["system"], "jev");
    assert_eq!(
        document["results"]["evaluated"],
        serde_json::json!(DOCS.len())
    );
    let stats = &document["diagnostics"]["jev_live"];
    assert_eq!(stats["requests"], serde_json::json!(DOCS.len()));
    assert_eq!(stats["transport_failures"], serde_json::json!(0));
    assert_eq!(stats["invalid_responses"], serde_json::json!(0));
    assert_eq!(
        stats["input_tokens_reported"],
        serde_json::json!(DOCS.len() as u64 * REPORTED_TOKENS)
    );
    assert!(
        stats.get("stop_reason").is_none(),
        "a completed run records no stop reason: {stdout}"
    );
    assert_stdout_is_the_written_report(&fx, "jev", &document);

    // Every diagnostic of the live path is on stderr, and none of them is on
    // stdout.
    assert_no_diagnostic_lines(&stdout);
    assert!(
        stderr.contains("auth: API key configured (origin: env)"),
        "the auth line went to stderr: {stderr}"
    );
    assert!(
        stderr.contains(&format!("model: {DEFAULT_JEV_MODEL}")),
        "the model line went to stderr: {stderr}"
    );
    assert!(
        stderr.contains("payload: body-inclusive"),
        "the payload line went to stderr: {stderr}"
    );
    assert!(
        stderr.contains(&format!("preflight: {} reviewed request(s)", DOCS.len())),
        "the preflight line went to stderr: {stderr}"
    );
    for call in 1..=DOCS.len() {
        assert!(
            stderr.contains(&format!("jev live call {call}:")),
            "call {call} is reported on stderr: {stderr}"
        );
    }
    assert!(
        stderr.contains(&format!("jev live: {} requests", DOCS.len())),
        "the aggregate went to stderr: {stderr}"
    );

    for text in [&stdout, &stderr] {
        assert!(!text.contains(DUMMY_KEY), "the key value printed: {text}");
        assert!(!text.contains("DOC-"), "a document id printed: {text}");
    }
}

// ---------------------------------------------------------------------------
// 4. The other half of the promise: text mode keeps its human stdout
// ---------------------------------------------------------------------------

#[test]
fn v133_completed_body_only_run_text_mode_keeps_its_human_stdout() {
    let fx = fixture("random-text");
    let output = run(&fx, &args(&["run", "--system", "random"]), &[]);
    let stdout = stdout_of(&output);
    let stderr = stderr_of(&output);

    assert!(
        output.status.success(),
        "a body-only run completes: {stderr}"
    );
    for line in [
        "kaseifu-bench run --system random",
        "gate: Spotlight is not required for random (body-only system)",
        "evaluated 4 /",
        "recall ",
        "latency ms: mean",
        "candidates: mean",
        "scattering: ",
        "info source: no content",
        "json: ",
        "csv:  ",
        "constraints:",
    ] {
        assert!(
            stdout.contains(line),
            "text mode still prints '{line}':\n{stdout}"
        );
    }
    assert!(
        serde_json::from_str::<serde_json::Value>(&stdout).is_err(),
        "text mode is the operator view, not a JSON document:\n{stdout}"
    );
    assert!(
        !stderr.contains("evaluated 4") && !stderr.contains("constraints:"),
        "text mode keeps the report on stdout: {stderr}"
    );
    assert!(
        !stdout.contains("candidate sidecar:"),
        "a run with no candidate sidecar says nothing about normalization:\n{stdout}"
    );
}

#[test]
fn v133_a_normalized_shortlist_run_reports_counts_and_no_document() {
    // Issue #32: the normalization the canonical builder applies to a candidate
    // sidecar is recorded, not silent. A `--shortlist` run consumes the same
    // builder, so a sidecar with a repeat, an id outside the corpus and the input
    // document itself is reported as aggregate counts in the report and on
    // stdout, and no line names a document, a basename or a body.
    let fx = fixture("normalization-text");
    let mut payload = candidates_of().1;
    payload.inputs = DOCS
        .iter()
        .map(|source| CandidateInput {
            source_doc_id: (*source).to_string(),
            candidates: if *source == "DOC-1" {
                // A repeat, an id the corpus does not hold, and the input itself.
                vec![
                    "DOC-2".to_string(),
                    "DOC-2".to_string(),
                    "DOC-9".to_string(),
                    "DOC-1".to_string(),
                    "DOC-3".to_string(),
                ]
            } else {
                DOCS.iter()
                    .filter(|doc| **doc != *source)
                    .map(|doc| (*doc).to_string())
                    .collect()
            },
        })
        .collect();
    let sidecar = fx
        .workspace
        .runs_dir()
        .join("candidates-spotlight-v133-dirty.json");
    write_json(&sidecar, &payload).expect("dirty sidecar");

    let sidecar_arg = sidecar.to_string_lossy().to_string();
    let output = run(
        &fx,
        &args(&["run", "--system", "bm25", "--shortlist", &sidecar_arg]),
        &[],
    );
    let stdout = stdout_of(&output);
    let stderr = stderr_of(&output);
    assert!(output.status.success(), "the run completes: {stderr}");

    assert!(
        stdout.contains(
            "candidate sidecar: normalized / 1 repeat dropped / 1 unknown id dropped / 1 input document dropped (see diagnostics.candidate_normalization)"
        ),
        "the operator summary says what was dropped:\n{stdout}"
    );
    for leaked in ["DOC-9", "DOC-2", "DOC-3", "alpha banana"] {
        assert!(
            !stdout.contains(leaked),
            "a document name or body reached the summary: \n{stdout}"
        );
    }

    let path = only_run_report(&fx, "bm25");
    let text = std::fs::read_to_string(&path).expect("read the run report");
    let report: serde_json::Value = serde_json::from_str(&text).expect("report JSON parses");
    let recorded = &report["diagnostics"]["candidate_normalization"];
    assert_eq!(recorded["dropped_duplicates"], 1, "{recorded}");
    assert_eq!(recorded["dropped_unknown"], 1, "{recorded}");
    assert_eq!(recorded["dropped_source"], 1, "{recorded}");
    assert_eq!(
        report["results"]["shortlist"]["inputs_with_shortlist"], 4,
        "every input was scored against its normalized list: {report}"
    );
}

// ---------------------------------------------------------------------------
// Local HTTP stub (no network)
// ---------------------------------------------------------------------------

/// One scripted answer from the stub.
#[derive(Clone)]
struct Reply {
    choice: String,
    tokens: Option<u64>,
}

impl Reply {
    /// A valid file-choice answer choosing `choice` and reporting `tokens` input
    /// tokens.
    fn accepting(choice: &str, tokens: Option<u64>) -> Self {
        Self {
            choice: choice.to_string(),
            tokens,
        }
    }
}

struct Stub {
    url: String,
    handle: Option<std::thread::JoinHandle<usize>>,
}

impl Stub {
    /// Answer the incoming POSTs with `replies` in order, one per request.
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind stub server");
        let address = listener.local_addr().expect("stub address");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let served = Arc::new(Mutex::new(0usize));
        let counter = Arc::clone(&served);
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            for reply in replies {
                // Wait for the next connection, or stop when the run went away.
                let stream = loop {
                    if Instant::now() >= deadline {
                        return *counter.lock().expect("request count");
                    }
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => return *counter.lock().expect("request count"),
                    }
                };
                let mut stream = stream;
                // macOS hands the accepted socket the listener's non-blocking
                // flag, which would make the first read fail mid-request.
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = read_http_body(&mut stream);
                let mut body = serde_json::json!({
                    "model": DEFAULT_JEV_MODEL,
                    "answers": {
                        "candidate_file": {
                            "type": "choice",
                            "choice": reply.choice,
                            "probabilities": {"C01": 0.9, "NONE": 0.1},
                        }
                    },
                });
                if let Some(tokens) = reply.tokens {
                    body["usage"] = serde_json::json!({"input_tokens": tokens, "output_tokens": 0});
                }
                let _ = stream.write_all(http_response(200, &body.to_string()).as_bytes());
                *counter.lock().expect("request count") += 1;
            }
            *counter.lock().expect("request count")
        });
        Self {
            url: format!("http://{address}"),
            handle: Some(handle),
        }
    }

    /// The number of requests the stub answered.
    fn join(mut self) -> usize {
        let handle = self.handle.take().expect("stub handle");
        handle.join().expect("stub server finished")
    }
}

fn http_response(status: u16, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} STUB\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn read_http_body(stream: &mut std::net::TcpStream) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        if let Some(header_end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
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
                    Ok(0) => break,
                    Ok(read) => data.extend_from_slice(&buffer[..read]),
                    Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            return Some(data[body_start..body_start + length].to_vec());
        }
        match stream.read(&mut buffer) {
            Ok(0) => return None,
            Ok(read) => data.extend_from_slice(&buffer[..read]),
            Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return None,
        }
    }
}
