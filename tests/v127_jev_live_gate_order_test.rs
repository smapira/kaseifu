//! v127 live Jev gate order (issue #35).
//!
//! `kaseifu-bench run --system jev --jev-live` used to resolve credentials
//! (Keychain included) before it verified the reviewed preflight, accepted a
//! metadata-only payload mode, and accepted a key that `auto` had taken from the
//! Keychain. These tests drive the real binary through the real Spotlight gate —
//! with `mdfind`/`mdutil` stubbed on `PATH` so no index is required — and pin
//! four things:
//!
//! * a preflight mismatch fails with the preflight error and prints no `auth:`
//!   line and no credential origin, which proves credentials were never
//!   resolved;
//! * a key source other than `KASEIFU_KEY_SOURCE=env` is refused, and no key
//!   material is printed;
//! * `--jev-live` without `--jev-include-body` is refused;
//! * the happy path still reaches the reviewed bytes, against a local HTTP stub
//!   on 127.0.0.1 (no network, no real key).
//!
//! Every child runs in a sandbox under `target/test-sandboxes` with an isolated
//! `HOME`, so no developer configuration, Keychain entry or corpus is read.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kaseifu::benchmark::qrels::{D2dManifest, DatasetInfo, Qrels, build_manifest, load_manifest};
use kaseifu::benchmark::run::{
    CandidateInput, CandidatePayload, JEV_PAYLOAD_MANIFEST_FILE, JevDryRunManifest,
    jev_dry_run_payloads,
};
use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, ScatterManifest, scatter};
use kaseifu::benchmark::{Workspace, read_json, sha256_bytes, sha256_file, write_json};
use kaseifu::classifier::jev::DEFAULT_JEV_MODEL;

/// Obvious dummy value: it must never reach stdout, stderr or an artifact.
const DUMMY_KEY: &str = "v127-dummy-key-not-a-secret";

const QRELS_TEXT: &str =
    "301 0 DOC-1 1\n301 0 DOC-2 2\n302 0 DOC-3 1\n302 0 DOC-4 2\n303 0 DOC-3 1\n";

// ---------------------------------------------------------------------------
// Fixture: a real benchmark workspace, built with the same library the CLI uses
// ---------------------------------------------------------------------------

struct Fixture {
    root: PathBuf,
    workspace: Workspace,
    sidecar: PathBuf,
    preflight: PathBuf,
    dry: JevDryRunManifest,
}

impl Fixture {
    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn preflight_dir(&self) -> &Path {
        self.preflight.parent().expect("preflight has a parent")
    }

    /// The exact bytes the reviewer approved for one source document.
    fn reviewed_bytes(&self, source_doc_id: &str) -> Vec<u8> {
        let record = self
            .dry
            .payloads
            .iter()
            .find(|record| record.source_doc_id == source_doc_id)
            .unwrap_or_else(|| panic!("no reviewed payload for {source_doc_id}"));
        std::fs::read(self.preflight_dir().join(&record.payload_file)).expect("reviewed payload")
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

/// One input could be reviewed: DOC-1 offers DOC-2 and DOC-3.
fn candidates_of(source_doc_id: &str) -> (BTreeMap<String, Vec<String>>, CandidatePayload) {
    let offered = vec!["DOC-2".to_string(), "DOC-3".to_string()];
    let mut candidates = BTreeMap::new();
    candidates.insert(source_doc_id.to_string(), offered.clone());
    let payload = CandidatePayload {
        system: "spotlight".to_string(),
        candidate_k: 20,
        inputs: vec![CandidateInput {
            source_doc_id: source_doc_id.to_string(),
            candidates: offered,
        }],
    };
    (candidates, payload)
}

fn fixture(name: &str) -> Fixture {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v127-jev-live-{name}-{}", std::process::id()));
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
    assert!(
        !built.entries.is_empty(),
        "the fixture must produce at least one D2D input"
    );
    let manifest_path = workspace.manifests_dir().join("d2d-seed42-all.json");
    write_json(&manifest_path, &built).expect("write the D2D manifest");

    // The CLI re-reads the manifest from disk, so the preflight is built from
    // the deserialized value: its recorded hash has to describe the file.
    let manifest = load_manifest(&manifest_path).expect("reload the D2D manifest");

    let (candidates, sidecar_payload) = candidates_of("DOC-1");
    let sidecar = workspace.runs_dir().join("candidates-spotlight-v127.json");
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
    assert_eq!(dry.requests, 1, "one eligible input is reviewed");
    assert!(dry.include_body, "the reviewed mode is body-inclusive");

    Fixture {
        root,
        workspace,
        sidecar,
        preflight: dir.join(JEV_PAYLOAD_MANIFEST_FILE),
        dry,
    }
}

// ---------------------------------------------------------------------------
// Child process
// ---------------------------------------------------------------------------

/// Child environment: isolated `HOME`/cwd, no inherited key or model variables,
/// and the Spotlight stubs on `PATH`.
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

/// `--jev-live` with the reviewed sidecar and preflight, body mode optional.
fn live_args(fixture: &Fixture, include_body: bool) -> Vec<String> {
    let mut args = vec![
        "run".to_string(),
        "--system".to_string(),
        "jev".to_string(),
        "--jev-candidates".to_string(),
        fixture.sidecar.to_string_lossy().to_string(),
        "--jev-live".to_string(),
        "--jev-preflight".to_string(),
        fixture.preflight.to_string_lossy().to_string(),
    ];
    if include_body {
        args.push("--jev-include-body".to_string());
    }
    args
}

/// Run to completion within `timeout`; a hang is killed and fails the test, so a
/// regression that reaches the real Keychain or the network cannot freeze the
/// suite.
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
// Local HTTP stub (no network)
// ---------------------------------------------------------------------------

struct Stub {
    url: String,
    bodies: Arc<Mutex<Vec<Vec<u8>>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Stub {
    /// Answer up to `requests` POSTs with a fixed file-choice envelope.
    fn start(requests: usize, choice: &str) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind stub server");
        let address = listener.local_addr().expect("stub address");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let bodies: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let logged = Arc::clone(&bodies);
        let reply = format!(
            "{{\"model\":\"{DEFAULT_JEV_MODEL}\",\"answers\":{{\"candidate_file\":{{\"type\":\"choice\",\"choice\":\"{choice}\",\"probabilities\":{{\"C01\":0.8,\"C02\":0.2}}}}}}}}"
        );
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut served = 0;
            while served < requests && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // macOS hands the accepted socket the listener's
                        // non-blocking flag, which would make the first read
                        // fail as soon as the request is still in flight.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        if let Some(body) = read_http_body(&mut stream) {
                            logged.lock().expect("request log").push(body);
                        }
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
        });
        Self {
            url: format!("http://{address}"),
            bodies,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<Vec<u8>> {
        self.bodies.lock().expect("request log").clone()
    }

    fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("stub server finished");
        }
    }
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
// 1. The reviewed preflight is verified before any credential is resolved
// ---------------------------------------------------------------------------

#[test]
fn v127_preflight_mismatch_fails_before_any_credential_is_resolved() {
    let fx = fixture("preflight-mismatch");
    // Point the reviewed preflight at another candidate sidecar digest: a
    // mismatch of the reviewed plan, not of anything credential-shaped.
    let mut preflight: serde_json::Value = read_json(&fx.preflight).expect("preflight JSON");
    preflight["candidates_sha256"] = serde_json::json!("0".repeat(64));
    write_json(&fx.preflight, &preflight).expect("rewrite the preflight");

    let output = run(
        &fx,
        &live_args(&fx, true),
        &[
            ("KASEIFU_KEY_SOURCE", "env"),
            ("JEV_API_KEY", DUMMY_KEY),
            // Closed port: a regression that gets this far cannot reach the API.
            ("JEV_API_URL", "http://127.0.0.1:1/v1/systemone"),
        ],
    );
    let text = combined(&output);

    assert!(
        !output.status.success(),
        "a mismatched preflight is refused: {text}"
    );
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("the candidate sidecar changed since the preflight"),
        "the refusal is the preflight error: {text}"
    );
    // The proof that credentials were never resolved: the live path prints its
    // `auth:` line (with the key origin) as soon as the key resolves.
    assert!(!text.contains("auth:"), "no credential line: {text}");
    assert!(!text.contains("origin:"), "no credential origin: {text}");
    assert!(!text.contains("API key configured"), "{text}");
    assert!(
        !text.contains("KASEIFU_KEY_SOURCE=env"),
        "the key-source gate was not reached either: {text}"
    );
    assert!(
        !text.contains("jev live call"),
        "no request was made: {text}"
    );
    assert!(
        !text.contains(DUMMY_KEY),
        "the key value never prints: {text}"
    );
}

// ---------------------------------------------------------------------------
// 2. A key source that may use the Keychain is refused
// ---------------------------------------------------------------------------

#[test]
fn v127_live_refuses_a_key_source_that_is_not_env() {
    let fx = fixture("key-source");
    // `auto` is the release default and would fall back to the Keychain; the
    // run has to refuse the mode itself, before any Keychain read. The key is
    // present in the environment so no Keychain fallback could happen anyway —
    // the refusal is about the mode, and a closed port keeps a regression off
    // the network.
    let output = run(
        &fx,
        &live_args(&fx, true),
        &[
            ("KASEIFU_KEY_SOURCE", "auto"),
            ("JEV_API_KEY", DUMMY_KEY),
            ("JEV_API_URL", "http://127.0.0.1:1/v1/systemone"),
        ],
    );
    let text = combined(&output);

    assert!(
        !output.status.success(),
        "a non-env key source is refused: {text}"
    );
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("KASEIFU_KEY_SOURCE=env"),
        "the refusal names the required source: {text}"
    );
    assert!(text.contains("not 'auto'"), "{text}");
    assert!(!text.contains("auth:"), "no credential line: {text}");
    assert!(
        !text.contains(DUMMY_KEY),
        "the key value never prints: {text}"
    );
    assert!(
        !text.contains("preflight:"),
        "the refusal happens before the calls: {text}"
    );
}

// ---------------------------------------------------------------------------
// 3. The live path requires the reviewed body payload mode
// ---------------------------------------------------------------------------

#[test]
fn v127_live_requires_the_body_payload_mode() {
    let fx = fixture("body-required");
    // The reviewed preflight here is body-inclusive, so the flag gate has to
    // fire on its own message rather than only as a payload-mode mismatch.
    let output = run(
        &fx,
        &live_args(&fx, false),
        &[
            ("KASEIFU_KEY_SOURCE", "env"),
            ("JEV_API_KEY", DUMMY_KEY),
            ("JEV_API_URL", "http://127.0.0.1:1/v1/systemone"),
        ],
    );
    let text = combined(&output);

    assert!(
        !output.status.success(),
        "a metadata-only live run is refused: {text}"
    );
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("live Jev calls need the body payload mode (--jev-include-body)"),
        "the refusal names the missing flag: {text}"
    );
    assert!(!text.contains("auth:"), "no credential line: {text}");
    assert!(
        !text.contains(DUMMY_KEY),
        "the key value never prints: {text}"
    );
}

// ---------------------------------------------------------------------------
// 4. The happy path still sends exactly the reviewed bytes
// ---------------------------------------------------------------------------

#[test]
fn v127_live_with_env_key_and_body_sends_the_reviewed_bytes() {
    let fx = fixture("happy-path");
    let mut stub = Stub::start(1, "C01");
    let output = run(
        &fx,
        &live_args(&fx, true),
        &[
            ("KASEIFU_KEY_SOURCE", "env"),
            ("JEV_API_KEY", DUMMY_KEY),
            ("JEV_API_URL", &stub.url),
        ],
    );
    stub.join();
    let text = combined(&output);

    assert!(output.status.success(), "the live pilot runs: {text}");
    assert!(
        text.contains("auth: API key configured (origin: env)"),
        "the key comes from the environment: {text}"
    );
    assert!(text.contains("payload: body-inclusive"), "{text}");
    assert!(
        text.contains("preflight: 1 reviewed request(s)"),
        "the reviewed request set is reported: {text}"
    );
    assert!(text.contains("jev live call 1: ok"), "{text}");
    assert!(text.contains("jev live: 1 requests"), "{text}");
    assert!(
        !text.contains(DUMMY_KEY),
        "the key value never prints: {text}"
    );

    let requests = stub.requests();
    assert_eq!(requests.len(), 1, "exactly one attempt, no retry");
    assert_eq!(
        requests[0],
        fx.reviewed_bytes("DOC-1"),
        "the wire body is the reviewed payload byte for byte"
    );
}
