//! v128 stopped live Jev runs (issue #30).
//!
//! `kaseifu-bench run --system jev --jev-live` used to drop everything it had
//! completed when it stopped: `evaluate_jev_live` bailed on a fatal
//! authentication/API/server/configuration/invalid-response error and on three
//! consecutive transport failures, and `jev_live_command` wrote the run JSON, the
//! CSV and the candidate sidecar only after a `Ok` outcome. A stopped run
//! therefore left no record of how many requests it sent or what they cost.
//!
//! These tests drive the real binary against a local std-only HTTP stub on
//! 127.0.0.1 (no network, no real key) and pin what a stopped run leaves behind:
//! the same three artifacts at the same private paths, carrying exactly the rows
//! completed so far plus the aggregate usage, a recorded stop reason, an
//! aggregate summary on stderr and a non-zero exit. A stop with no completed row
//! must not read like a success, and `--format json` must keep stdout down to the
//! one report document (issue #34).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kaseifu::benchmark::qrels::{D2dManifest, DatasetInfo, Qrels, build_manifest, load_manifest};
use kaseifu::benchmark::run::{
    CandidateInput, CandidatePayload, JEV_PAYLOAD_MANIFEST_FILE, JEV_PRICE_PER_MTOK_USD,
    JevStopReason, RunReport, jev_dry_run_payloads,
};
use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, ScatterManifest, scatter};
use kaseifu::benchmark::{Workspace, read_json, sha256_bytes, sha256_file, write_json};
use kaseifu::classifier::jev::DEFAULT_JEV_MODEL;

/// Obvious dummy value: it must never reach stdout, stderr or an artifact.
const DUMMY_KEY: &str = "v128-dummy-key-not-a-secret";

/// Four eligible inputs: every manifest entry gets a candidate set, so every
/// entry is a reviewed request and the first stop is reached after a known
/// number of attempts.
const QRELS_TEXT: &str =
    "301 0 DOC-1 1\n301 0 DOC-2 2\n302 0 DOC-3 1\n302 0 DOC-4 2\n303 0 DOC-3 1\n";

const DOCS: [&str; 4] = ["DOC-1", "DOC-2", "DOC-3", "DOC-4"];

/// Input tokens the accepting reply reports. A distinctive number so a report
/// field carrying it can only have come from the stub's `usage`.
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
        .join(format!("v128-jev-stopped-{name}-{}", std::process::id()));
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
    let sidecar = workspace.runs_dir().join("candidates-spotlight-v128.json");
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

/// `--jev-live` with the reviewed sidecar and preflight.
fn live_args(fixture: &Fixture) -> Vec<String> {
    vec![
        "run".to_string(),
        "--system".to_string(),
        "jev".to_string(),
        "--jev-candidates".to_string(),
        fixture.sidecar.to_string_lossy().to_string(),
        "--jev-live".to_string(),
        "--jev-preflight".to_string(),
        fixture.preflight.to_string_lossy().to_string(),
        "--jev-include-body".to_string(),
    ]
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

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

// ---------------------------------------------------------------------------
// Local HTTP stub (no network)
// ---------------------------------------------------------------------------

/// One scripted answer from the stub.
#[derive(Clone)]
enum Reply {
    /// A valid file-choice answer offering `C01` and reporting `tokens` input
    /// tokens; `choice` is what the model "chose".
    Choice { choice: String, tokens: Option<u64> },
    /// An HTTP error status with a tiny JSON body.
    Status(u16),
}

impl Reply {
    fn accepting(choice: &str, tokens: Option<u64>) -> Self {
        Self::Choice {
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
                let response = match &reply {
                    Reply::Choice { choice, tokens } => {
                        let mut body = serde_json::json!({
                            "model": DEFAULT_JEV_MODEL,
                            "answers": {
                                "candidate_file": {
                                    "type": "choice",
                                    "choice": choice,
                                    "probabilities": {"C01": 0.9, "NONE": 0.1},
                                }
                            },
                        });
                        if let Some(tokens) = tokens {
                            body["usage"] =
                                serde_json::json!({"input_tokens": tokens, "output_tokens": 0});
                        }
                        http_response(200, &body.to_string())
                    }
                    Reply::Status(status) => http_response(*status, "{\"error\":\"stub\"}"),
                };
                let _ = stream.write_all(response.as_bytes());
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

// ---------------------------------------------------------------------------
// Artifacts of a run
// ---------------------------------------------------------------------------

fn files_with(dir: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(suffix))
        })
        .collect();
    found.sort();
    found
}

/// The single run JSON one run wrote (`jev-<tag>.json`, not the sidecar).
fn only_run_report(workspace: &Workspace) -> (PathBuf, RunReport) {
    let found = files_with(&workspace.runs_dir(), "jev-", ".json");
    assert_eq!(
        found.len(),
        1,
        "one run report per run, found {found:?} in {}",
        workspace.runs_dir().display()
    );
    let report = read_json(&found[0]).expect("the run report parses");
    (found[0].clone(), report)
}

fn only_csv(workspace: &Workspace) -> (PathBuf, String) {
    let found = files_with(&workspace.runs_dir(), "jev-", ".csv");
    assert_eq!(found.len(), 1, "one CSV per run, found {found:?}");
    let text = std::fs::read_to_string(&found[0]).expect("read the CSV");
    (found[0].clone(), text)
}

fn only_candidates(workspace: &Workspace) -> (PathBuf, CandidatePayload) {
    let found = files_with(&workspace.runs_dir(), "candidates-jev-", ".json");
    assert_eq!(found.len(), 1, "one candidate sidecar per run: {found:?}");
    let payload = read_json(&found[0]).expect("the candidate sidecar parses");
    (found[0].clone(), payload)
}

/// TREC-derived artifacts stay owner-only (`0600`, issue #36).
fn assert_owner_only(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)
        .expect("artifact metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "{} is not 0600", path.display());
}

// ---------------------------------------------------------------------------
// 1. A stop after a completed row keeps that row and the usage
// ---------------------------------------------------------------------------

#[test]
fn v128_stopped_run_saves_the_completed_rows_and_the_reported_usage() {
    let fx = fixture("partial");
    // First request answers and ranks; the second is a 5xx, which stops the run.
    let stub = Stub::start(vec![
        Reply::accepting("C01", Some(REPORTED_TOKENS)),
        Reply::Status(500),
    ]);
    let output = run(&fx, &live_args(&fx), &live_env(&stub.url));
    let answered = stub.join();
    let stdout = stdout_of(&output);
    let stderr = stderr_of(&output);

    assert_eq!(answered, 2, "one attempt per input, no retry after the 5xx");
    assert!(!output.status.success(), "a stopped run fails: {stderr}");
    assert_eq!(output.status.code(), Some(1), "{stderr}");

    // The three artifacts exist at the paths a completed run uses.
    let (json_path, report) = only_run_report(&fx.workspace);
    let (csv_path, csv) = only_csv(&fx.workspace);
    let (sidecar_path, sidecar) = only_candidates(&fx.workspace);
    assert_owner_only(&json_path);
    assert_owner_only(&csv_path);
    assert_owner_only(&sidecar_path);

    // The completed row, and only it, is persisted.
    assert_eq!(report.results.evaluated, 1, "exactly the completed row");
    let csv_lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        csv_lines.len(),
        2,
        "header plus the one completed row: {csv_lines:?}"
    );
    assert_eq!(
        csv_lines[0], "source_doc_id,predicted_doc_id,hit,latency_ms,candidate_count",
        "the CSV keeps its five columns"
    );
    assert_eq!(
        csv_lines[1].split(',').count(),
        5,
        "the saved row is complete"
    );
    assert_eq!(sidecar.inputs.len(), 1, "the sidecar covers the same row");
    assert_eq!(sidecar.system, "jev");

    // The stop is recorded, with its reason, and the usage is the stub's.
    let stats = report
        .diagnostics
        .jev_live
        .as_ref()
        .expect("live stats are recorded");
    assert_eq!(stats.stop_reason, Some(JevStopReason::Server));
    assert!(stats.is_stopped());
    assert_eq!(stats.requests, 2, "the failing attempt is counted");
    assert_eq!(stats.input_tokens_reported, REPORTED_TOKENS);
    assert!(
        (stats.reported_spend_usd - REPORTED_TOKENS as f64 * JEV_PRICE_PER_MTOK_USD / 1_000_000.0)
            .abs()
            < 1e-12,
        "reported spend follows the tokens the API reported: {}",
        stats.reported_spend_usd
    );
    assert!(stats.token_upper_bound > 0, "the preflight bound survives");

    // The operator summary is on stderr: the reason, where the results are, and
    // the partial aggregate.
    assert!(stderr.contains("FAIL jev:"), "{stderr}");
    assert!(stderr.contains("fatal server error"), "{stderr}");
    assert!(stderr.contains("stop reason 'server'"), "{stderr}");
    assert!(stderr.contains("1 row(s) were saved"), "{stderr}");
    assert!(stderr.contains("2 of 4 reviewed request(s)"), "{stderr}");
    assert!(stderr.contains("jev live: 2 requests"), "{stderr}");
    assert!(
        stderr.contains(&format!("reported tokens {REPORTED_TOKENS}")),
        "{stderr}"
    );
    assert!(
        !stderr.contains(DUMMY_KEY),
        "the key never prints: {stderr}"
    );
    // Nothing per-document leaves the private files.
    for text in [&stdout, &stderr] {
        assert!(!text.contains("DOC-"), "a document id leaked: {text}");
    }
}

// ---------------------------------------------------------------------------
// 2. A stop before any completed row must not read like a success
// ---------------------------------------------------------------------------

#[test]
fn v128_stopped_run_with_no_completed_row_records_zero_and_claims_no_success() {
    let fx = fixture("zero");
    // The very first request is refused: no row can complete.
    let stub = Stub::start(vec![Reply::Status(401)]);
    let output = run(&fx, &live_args(&fx), &live_env(&stub.url));
    let answered = stub.join();
    let stdout = stdout_of(&output);
    let stderr = stderr_of(&output);

    assert_eq!(answered, 1, "the refusal stops the run at once");
    assert!(!output.status.success(), "a stopped run fails: {stderr}");
    assert_eq!(output.status.code(), Some(1), "{stderr}");

    let (_, report) = only_run_report(&fx.workspace);
    let (_, csv) = only_csv(&fx.workspace);
    let (_, sidecar) = only_candidates(&fx.workspace);

    assert_eq!(report.results.evaluated, 0, "nothing was evaluated");
    assert_eq!(report.results.hits, 0);
    assert_eq!(report.results.hit_at_1, 0.0);
    assert!(
        report.results.recall_at_k.is_empty(),
        "no recall for a run that evaluated nothing: {:?}",
        report.results.recall_at_k
    );
    assert_eq!(
        csv.lines().count(),
        1,
        "the CSV is the header only: {csv:?}"
    );
    assert!(sidecar.inputs.is_empty(), "the sidecar has no input");

    let stats = report
        .diagnostics
        .jev_live
        .as_ref()
        .expect("live stats are recorded");
    assert_eq!(stats.stop_reason, Some(JevStopReason::Authentication));
    assert_eq!(stats.requests, 1, "the refused attempt is counted");
    assert_eq!(stats.input_tokens_reported, 0);

    // The text report cannot be mistaken for a success of one row.
    assert!(stdout.contains("evaluated 0"), "{stdout}");
    assert!(!stdout.contains("evaluated 1"), "{stdout}");
    assert!(stderr.contains("stop reason 'authentication'"), "{stderr}");
    assert!(stderr.contains("0 row(s) were saved"), "{stderr}");
    assert!(stderr.contains("the exit code stays non-zero"), "{stderr}");
}

// ---------------------------------------------------------------------------
// 3. Every stop kind is recorded as its own value
// ---------------------------------------------------------------------------

#[test]
fn v128_each_stop_kind_is_recorded_as_its_own_value() {
    let cases = [
        ("authentication", Reply::Status(401), "authentication"),
        ("api", Reply::Status(400), "api"),
        ("server", Reply::Status(500), "server"),
        // An answer that arrived but named an id outside the offered set.
        ("invalid", Reply::accepting("C99", None), "invalid-response"),
    ];
    for (name, reply, label) in cases {
        let fx = fixture(&format!("kind-{name}"));
        let stub = Stub::start(vec![reply]);
        let output = run(&fx, &live_args(&fx), &live_env(&stub.url));
        stub.join();
        let stderr = stderr_of(&output);

        assert!(!output.status.success(), "{label}: {stderr}");
        let (_, report) = only_run_report(&fx.workspace);
        let stats = report
            .diagnostics
            .jev_live
            .as_ref()
            .unwrap_or_else(|| panic!("{label}: live stats are recorded"));
        assert_eq!(
            stats.stop_reason.map(|reason| reason.as_str()),
            Some(label),
            "{label}: the reason is its own value"
        );
        assert_eq!(stats.requests, 1, "{label}: one attempt only");
        assert_eq!(
            report.results.evaluated, 0,
            "{label}: nothing completed before the stop"
        );
        assert!(
            stderr.contains(&format!("stop reason '{label}'")),
            "{label}: {stderr}"
        );
        assert!(stderr.contains("jev live: 1 requests"), "{label}: {stderr}");
    }
}

#[test]
fn v128_transport_streak_is_recorded_with_its_own_value() {
    let fx = fixture("transport-streak");
    // A closed port: every call is a transport failure, so the third consecutive
    // one stops the run. No stub, and nothing can leave the machine.
    let output = run(
        &fx,
        &live_args(&fx),
        &live_env("http://127.0.0.1:1/v1/systemone"),
    );
    let stderr = stderr_of(&output);

    assert!(!output.status.success(), "{stderr}");
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    let (_, report) = only_run_report(&fx.workspace);
    let stats = report
        .diagnostics
        .jev_live
        .as_ref()
        .expect("live stats are recorded");
    assert_eq!(stats.stop_reason, Some(JevStopReason::TransportFailures));
    assert_eq!(
        stats.stop_reason.map(|reason| reason.as_str()),
        Some("transport-failures")
    );
    assert_eq!(stats.requests, 3, "one attempt per input, no retry");
    assert_eq!(stats.transport_failures, 3);
    assert_eq!(stats.invalid_responses, 0);
    assert_eq!(
        report.results.evaluated, 2,
        "the two tolerated failures keep their degraded rows"
    );
    assert!(
        stderr.contains("stop reason 'transport-failures'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("3 consecutive transport failures"),
        "{stderr}"
    );
}

// ---------------------------------------------------------------------------
// 4. `--format json` stays one document, with the diagnostics on stderr
// ---------------------------------------------------------------------------

#[test]
fn v128_json_format_aborted_run_is_one_document_with_diagnostics_on_stderr() {
    let fx = fixture("json");
    let stub = Stub::start(vec![
        Reply::accepting("C01", Some(REPORTED_TOKENS)),
        Reply::Status(500),
    ]);
    let mut args = live_args(&fx);
    args.push("--format".to_string());
    args.push("json".to_string());
    let output = run(&fx, &args, &live_env(&stub.url));
    stub.join();
    let stdout = stdout_of(&output);
    let stderr = stderr_of(&output);

    assert!(!output.status.success(), "a stopped run fails: {stderr}");
    assert_eq!(output.status.code(), Some(1), "{stderr}");

    // Exactly one JSON document: parsing the whole of stdout succeeds only when
    // nothing else is on it, and it carries the abort status.
    let document: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("stdout is not one JSON document ({error}): {stdout}"));
    assert_eq!(document["benchmark"], "trec-robust04-derived-d2d");
    assert_eq!(document["system"], "jev");
    assert_eq!(document["results"]["evaluated"], 1);
    assert_eq!(
        document["diagnostics"]["jev_live"]["stop_reason"], "server",
        "the document names the stop reason"
    );
    assert_eq!(
        document["diagnostics"]["jev_live"]["input_tokens_reported"],
        REPORTED_TOKENS
    );
    // No diagnostic reached stdout.
    for line in [
        "jev live call",
        "auth:",
        "preflight:",
        "FAIL jev",
        "jev live:",
    ] {
        assert!(!stdout.contains(line), "{line} reached stdout: {stdout}");
    }

    // Every diagnostic is on stderr, including the stop summary.
    assert!(stderr.contains("jev live call 1"), "{stderr}");
    assert!(stderr.contains("stop reason 'server'"), "{stderr}");
    assert!(stderr.contains("jev live: 2 requests"), "{stderr}");
    assert!(
        !stderr.contains(DUMMY_KEY),
        "the key never prints: {stderr}"
    );
    for text in [&stdout, &stderr] {
        assert!(!text.contains("DOC-"), "a document id leaked: {text}");
    }
}
