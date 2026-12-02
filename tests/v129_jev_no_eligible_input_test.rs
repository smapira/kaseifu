//! v129 a Jev plan with no eligible input is refused (issue #33).
//!
//! `kaseifu-bench run --system jev --jev-dry-run` used to write a 0-request
//! preflight and exit 0 when no input had a candidate set, and the live path
//! then accepted that preflight (`0 == 0`), sent nothing and still recorded a
//! row per manifest input with `hit = false` — a success report reading
//! "evaluated > 0, Hit@1 0.0". These tests drive the real binary through the
//! real Spotlight gate, with `mdfind`/`mdutil` stubbed on `PATH` so no index is
//! required, and pin:
//!
//! * a dry run with no eligible input is refused, exits non-zero and writes no
//!   preflight manifest;
//! * a live run with no eligible input is refused before any credential is
//!   read and before any call, exits non-zero and writes no success artifact;
//! * a live run with some eligible and some candidate-less inputs completes,
//!   counts only the eligible inputs as evaluated rows, and reports the skipped
//!   ones.
//!
//! No network: the only server is a local stub on 127.0.0.1, and the refusal
//! test proves nothing connected at all.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::time::{Duration, Instant};

use kaseifu::benchmark::qrels::{D2dManifest, DatasetInfo, Qrels, build_manifest, load_manifest};
use kaseifu::benchmark::run::{
    CandidateInput, CandidatePayload, JEV_PAYLOAD_MANIFEST_FILE, JevDryRunManifest, RunReport,
    jev_dry_run_payloads,
};
use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, ScatterManifest, scatter};
use kaseifu::benchmark::{
    Workspace, read_json, sha256_bytes, sha256_file, sha256_json, write_json,
};
use kaseifu::classifier::jev::DEFAULT_JEV_MODEL;

/// Obvious dummy value: it must never reach stdout, stderr or an artifact.
const DUMMY_KEY: &str = "v129-dummy-key-not-a-secret";

const QRELS_TEXT: &str =
    "301 0 DOC-1 1\n301 0 DOC-2 2\n302 0 DOC-3 1\n302 0 DOC-4 2\n303 0 DOC-3 1\n";

const DOCS: [&str; 4] = ["DOC-1", "DOC-2", "DOC-3", "DOC-4"];

// ---------------------------------------------------------------------------
// Fixture: a real benchmark workspace, built with the same library the CLI uses
// ---------------------------------------------------------------------------

struct Fixture {
    root: PathBuf,
    workspace: Workspace,
    manifest: D2dManifest,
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

    /// A candidate sidecar the CLI accepts: `spotlight`, with one entry per
    /// given source document. An entry with an empty list is the broken
    /// configuration the issue describes; a source left out entirely is a
    /// document the sidecar does not know.
    fn write_sidecar(&self, name: &str, entries: &[(&str, &[&str])]) -> PathBuf {
        let inputs: Vec<CandidateInput> = entries
            .iter()
            .map(|(source, offered)| CandidateInput {
                source_doc_id: (*source).to_string(),
                candidates: offered.iter().map(|doc| (*doc).to_string()).collect(),
            })
            .collect();
        let payload = CandidatePayload {
            system: "spotlight".to_string(),
            candidate_k: 20,
            inputs,
        };
        let path = self.workspace.runs_dir().join(name);
        write_json(&path, &payload).expect("write the candidate sidecar");
        path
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

fn fixture(name: &str) -> Fixture {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v129-jev-no-input-{name}-{}", std::process::id()));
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

    // The CLI re-reads the manifest from disk, so every digest and every
    // preflight in these tests describes the deserialized value.
    let manifest = load_manifest(&manifest_path).expect("reload the D2D manifest");

    Fixture {
        root,
        workspace,
        manifest,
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

/// `--jev-dry-run` over the given candidate sidecar.
fn dry_run_args(sidecar: &Path) -> Vec<String> {
    vec![
        "run".to_string(),
        "--system".to_string(),
        "jev".to_string(),
        "--jev-candidates".to_string(),
        sidecar.to_string_lossy().to_string(),
        "--jev-dry-run".to_string(),
        "--jev-include-body".to_string(),
    ]
}

/// `--jev-live` with the reviewed sidecar and preflight.
fn live_args(sidecar: &Path, preflight: &Path) -> Vec<String> {
    vec![
        "run".to_string(),
        "--system".to_string(),
        "jev".to_string(),
        "--jev-candidates".to_string(),
        sidecar.to_string_lossy().to_string(),
        "--jev-live".to_string(),
        "--jev-preflight".to_string(),
        preflight.to_string_lossy().to_string(),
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

fn combined(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

// ---------------------------------------------------------------------------
// Artifacts of a run
// ---------------------------------------------------------------------------

/// Sorted entry names of one directory, so "nothing was written" is one
/// comparison rather than a list of absences.
fn entry_names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    found.sort();
    found
}

fn files_with(dir: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
    entry_names(dir)
        .into_iter()
        .filter(|name| name.starts_with(prefix) && name.ends_with(suffix))
        .map(|name| dir.join(name))
        .collect()
}

// ---------------------------------------------------------------------------
// Local HTTP stub (no network)
// ---------------------------------------------------------------------------

/// A listener that records whether anything connected, without waiting for a
/// deadline: after the child exits, a non-blocking `accept` either produces a
/// connection or it does not.
struct Probe {
    listener: TcpListener,
    url: String,
}

impl Probe {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind probe listener");
        let address = listener.local_addr().expect("probe address");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        Self {
            listener,
            url: format!("http://{address}"),
        }
    }

    /// Whether a connection arrived (and was never answered).
    fn connected(&mut self) -> bool {
        match self.listener.accept() {
            Ok(_) => true,
            Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(error) => panic!("probe accept failed: {error}"),
        }
    }
}

struct Stub {
    url: String,
    handle: Option<std::thread::JoinHandle<usize>>,
}

impl Stub {
    /// Answer up to `requests` POSTs with a fixed file-choice envelope choosing
    /// `C01`, then report how many were answered.
    fn start(requests: usize) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind stub server");
        let address = listener.local_addr().expect("stub address");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let reply = format!(
            "{{\"model\":\"{DEFAULT_JEV_MODEL}\",\"answers\":{{\"candidate_file\":{{\"type\":\"choice\",\"choice\":\"C01\",\"probabilities\":{{\"C01\":0.9}},\"input_tokens\":100}}}}}}"
        );
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut served = 0;
            while served < requests && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // macOS hands the accepted socket the listener's
                        // non-blocking flag.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = read_http_body(&mut stream);
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                            reply.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        served += 1;
                    }
                    Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            served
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

fn read_http_body(stream: &mut TcpStream) -> Option<Vec<u8>> {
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
// 1. The dry run refuses a plan with no eligible input and writes nothing
// ---------------------------------------------------------------------------

#[test]
fn v129_dry_run_with_no_eligible_input_is_refused_and_writes_no_preflight() {
    let fx = fixture("dry-run-refused");
    // A real Spotlight sidecar shape — one entry per source — where every entry
    // came back with an empty candidate list. That is the broken configuration
    // the issue describes: nothing to review, nothing to send.
    let sidecar = fx.write_sidecar(
        "candidates-spotlight-v129-empty.json",
        &[
            ("DOC-1", &[]),
            ("DOC-2", &[]),
            ("DOC-3", &[]),
            ("DOC-4", &[]),
        ],
    );

    let output = run(&fx, &dry_run_args(&sidecar), &[]);
    let text = combined(&output);

    assert!(!output.status.success(), "the dry run is refused: {text}");
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("FAIL jev: nothing to evaluate: no input has a candidate set"),
        "the refusal names the reason: {text}"
    );
    assert!(text.contains("note:"), "the refusal carries a note: {text}");
    assert!(
        !text.contains("preflight:"),
        "no reviewed plan was reported: {text}"
    );
    assert!(
        files_with(&fx.workspace.runs_dir(), "jev-payloads-", "").is_empty(),
        "no payload directory was created"
    );
    assert_eq!(
        entry_names(&fx.workspace.runs_dir()),
        vec!["candidates-spotlight-v129-empty.json".to_string()],
        "a refused dry run writes no artifact"
    );
}

// ---------------------------------------------------------------------------
// 2. The live preflight refuses the same plan before any call
// ---------------------------------------------------------------------------

/// A 0-request preflight that is otherwise well formed: the reviewed model, the
/// body mode, and the current D2D manifest and sidecar digests. It is what a
/// dry run used to write for a plan with no eligible input.
fn zero_request_preflight(
    fx: &Fixture,
    sidecar: &Path,
    include_body: bool,
) -> (PathBuf, JevDryRunManifest) {
    let dir = fx.workspace.runs_dir().join("v129-zero-request-preflight");
    std::fs::create_dir_all(&dir).expect("preflight directory");
    let preflight = JevDryRunManifest {
        system: "jev".to_string(),
        model: DEFAULT_JEV_MODEL.to_string(),
        include_body,
        d2d_manifest_sha256: sha256_json(&fx.manifest).expect("manifest digest"),
        candidates_sha256: sha256_file(sidecar).expect("sidecar digest"),
        requests: 0,
        total_bytes: 0,
        token_upper_bound: 0,
        estimated_spend_usd: 0.0,
        payloads: Vec::new(),
    };
    let path = dir.join(JEV_PAYLOAD_MANIFEST_FILE);
    write_json(&path, &preflight).expect("write the preflight");
    (path, preflight)
}

#[test]
fn v129_live_with_no_eligible_input_is_refused_before_any_call() {
    let fx = fixture("live-refused");
    let sidecar = fx.write_sidecar(
        "candidates-spotlight-v129-empty.json",
        &[
            ("DOC-1", &[]),
            ("DOC-2", &[]),
            ("DOC-3", &[]),
            ("DOC-4", &[]),
        ],
    );
    let (preflight, _) = zero_request_preflight(&fx, &sidecar, true);
    let mut probe = Probe::start();

    let output = run(
        &fx,
        &live_args(&sidecar, &preflight),
        &live_env(&probe.url.clone()),
    );
    let text = combined(&output);

    assert!(!output.status.success(), "the live run is refused: {text}");
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("FAIL jev: nothing to evaluate: no input has a candidate set"),
        "the refusal names the reason: {text}"
    );
    assert!(
        !text.contains("auth:"),
        "the refusal comes before any credential is read: {text}"
    );
    assert!(!text.contains("jev live call"), "no call was made: {text}");
    assert!(
        !text.contains("jev live:"),
        "no aggregate of sent requests is printed: {text}"
    );
    assert!(
        !text.contains(DUMMY_KEY),
        "the key value never prints: {text}"
    );
    assert!(
        !probe.connected(),
        "the stub received no connection, so nothing was sent"
    );

    // No success artifact: no run JSON, no CSV, no candidate sidecar of the
    // run, and no payload directory beyond the handcrafted preflight.
    assert!(
        files_with(&fx.workspace.runs_dir(), "jev-", ".json").is_empty(),
        "no run report was written"
    );
    assert!(
        files_with(&fx.workspace.runs_dir(), "jev-", ".csv").is_empty(),
        "no per-input CSV was written"
    );
    assert!(
        files_with(&fx.workspace.runs_dir(), "candidates-jev-", ".json").is_empty(),
        "no run candidate sidecar was written"
    );
}

// ---------------------------------------------------------------------------
// 3. A plan with some eligible inputs still runs, and counts only those
// ---------------------------------------------------------------------------

#[test]
fn v129_live_counts_only_the_inputs_with_a_candidate_set() {
    let fx = fixture("live-partial");
    // Only DOC-1 gets a candidate list; the other three manifest inputs have
    // none, so they are skipped rather than recorded as misses.
    let sidecar = fx.write_sidecar(
        "candidates-spotlight-v129-partial.json",
        &[("DOC-1", &["DOC-2"])],
    );
    let candidates: BTreeMap<String, Vec<String>> =
        BTreeMap::from([("DOC-1".to_string(), vec!["DOC-2".to_string()])]);
    let candidates_sha256 = sha256_file(&sidecar).expect("sidecar digest");
    let scatter = read_json(&fx.workspace.scatter_manifest_path()).expect("scatter manifest");
    let (dir, dry) = jev_dry_run_payloads(
        &fx.workspace,
        &scatter,
        &fx.manifest,
        &candidates,
        &candidates_sha256,
        true,
        DEFAULT_JEV_MODEL,
    )
    .expect("dry run");
    assert_eq!(dry.requests, 1, "one eligible input is reviewed");
    let preflight = dir.join(JEV_PAYLOAD_MANIFEST_FILE);

    let stub = Stub::start(1);
    let output = run(&fx, &live_args(&sidecar, &preflight), &live_env(&stub.url));
    let answered = stub.join();
    let text = combined(&output);

    assert!(output.status.success(), "the run completes: {text}");
    assert_eq!(
        answered, 1,
        "exactly one request for the one eligible input"
    );
    assert!(text.contains("preflight: 1 reviewed request(s)"), "{text}");
    assert!(
        text.contains("jev live: 1 requests"),
        "only the eligible input is sent: {text}"
    );
    assert!(
        text.contains("3 skipped (no candidate set)"),
        "the skipped inputs are reported: {text}"
    );
    assert!(
        !text.contains(DUMMY_KEY),
        "the key value never prints: {text}"
    );

    let reports = files_with(&fx.workspace.runs_dir(), "jev-", ".json");
    assert_eq!(reports.len(), 1, "one run report: {reports:?}");
    let report: RunReport = read_json(&reports[0]).expect("the run report parses");
    assert_eq!(
        report.results.evaluated, 1,
        "the candidate-less inputs are not evaluated rows"
    );
    assert_eq!(report.diagnostics.inputs, 1);
    let stats = report.diagnostics.jev_live.expect("live stats");
    assert_eq!(stats.requests, 1);
    assert_eq!(stats.inputs_without_candidates, 3);

    // The per-input CSV holds the one row that was actually evaluated.
    let csv = files_with(&fx.workspace.runs_dir(), "jev-", ".csv");
    assert_eq!(csv.len(), 1, "one CSV: {csv:?}");
    let rows: Vec<String> = std::fs::read_to_string(&csv[0])
        .expect("read the CSV")
        .lines()
        .skip(1)
        .map(|line| line.to_string())
        .collect();
    assert_eq!(rows.len(), 1, "one evaluated row: {rows:?}");
}
