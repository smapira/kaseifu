//! v145: `kaseifu upload` — files and folders to Amazon S3, local copy kept
//! (issue #68).
//!
//! Every test here runs the real binary against a stand-in S3: a local TCP
//! server that answers `PUT` and records the request. Credentials are dummy
//! values, so no AWS account is touched; the region and the endpoint come from
//! the command line.
//!
//! The stand-in decodes `aws-chunked`, because the SDK signs the payload of a
//! plain-HTTP request chunk by chunk (and appends its CRC32 trailer). That
//! framing is the SDK's business, so the test asserts the bytes the file holds,
//! not the bytes on the wire.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---------------------------------------------------------------------------
// The stand-in S3
// ---------------------------------------------------------------------------

/// One request the stand-in received.
#[derive(Debug, Clone)]
struct Request {
    method: String,
    /// Path as sent, without the query string (`/bkt/pre/a.png`).
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The file bytes, with the SDK's chunk framing removed when present.
    fn payload(&self) -> Vec<u8> {
        let chunked = self
            .header("content-encoding")
            .map(|value| value.to_ascii_lowercase().contains("aws-chunked"))
            .unwrap_or(false);
        if !chunked {
            return self.body.clone();
        }
        let mut out = Vec::new();
        let mut cursor = 0;
        while cursor + 1 < self.body.len() {
            let Some(offset) = self.body[cursor..]
                .windows(2)
                .position(|window| window == b"\r\n")
            else {
                break;
            };
            let line_end = cursor + offset;
            let line = String::from_utf8_lossy(&self.body[cursor..line_end]).to_string();
            let size = line
                .split(';')
                .next()
                .and_then(|hex| usize::from_str_radix(hex.trim(), 16).ok())
                .unwrap_or(0);
            cursor = line_end + 2;
            if size == 0 {
                break;
            }
            let end = (cursor + size).min(self.body.len());
            out.extend_from_slice(&self.body[cursor..end]);
            cursor = end + 2;
        }
        out
    }
}

#[derive(Default)]
struct State {
    requests: Vec<Request>,
    /// Keys (path suffixes) that already exist: a conditional PUT on one of
    /// them answers 412.
    existing: Vec<String>,
}

/// A stand-in S3 that answers `PUT` and records what it was asked.
struct MockS3 {
    port: u16,
    state: Arc<Mutex<State>>,
}

impl MockS3 {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local port");
        let port = listener.local_addr().expect("address").port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || answer(stream, shared));
            }
        });
        Self { port, state }
    }

    fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Make a key already exist, so a conditional PUT on it answers 412.
    fn mark_existing(&self, key: &str) {
        self.state
            .lock()
            .expect("state")
            .existing
            .push(key.to_string());
    }

    fn requests(&self) -> Vec<Request> {
        self.state.lock().expect("state").requests.clone()
    }
}

fn answer(mut stream: TcpStream, state: Arc<Mutex<State>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut raw = Vec::new();
    let mut buffer = [0u8; 8192];
    while !raw.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => raw.extend_from_slice(&buffer[..read]),
        }
    }
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("header end");
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut body = raw[split + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let start = lines.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    while body.len() < length {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => body.extend_from_slice(&buffer[..read]),
        }
    }
    let method = start.split_whitespace().next().unwrap_or("").to_string();
    let path = start
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .to_string();
    let conditional = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("if-none-match"));
    let request = Request {
        method,
        path,
        headers,
        body,
    };
    let status = {
        let mut guard = state.lock().expect("state");
        let existing = guard
            .existing
            .iter()
            .any(|key| request.path.trim_start_matches('/').contains(key.as_str()));
        guard.requests.push(request);
        if conditional && existing { 412 } else { 200 }
    };
    let response = match status {
        412 => error_response(
            "PreconditionFailed",
            "At least one of the pre-conditions you specified did not hold",
        ),
        _ => "HTTP/1.1 200 OK\r\nETag: \"deadbeef\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .to_string(),
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn error_response(code: &str, message: &str) -> String {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{message}</Message></Error>"
    );
    format!(
        "HTTP/1.1 412 Precondition Failed\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

// ---------------------------------------------------------------------------
// Running the binary
// ---------------------------------------------------------------------------

fn sandbox(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    dir.push(format!("kaseifu-v145-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp directory");
    dir
}

/// The environment every run gets: an isolated HOME, no real credentials, no
/// completion refresh, and no instance-metadata probe.
fn kaseifu_with(home: &Path, args: &[&str], extra: &[(&str, &str)], drop_aws: bool) -> Output {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
    command
        .args(args)
        .env("HOME", home)
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env("AWS_EC2_METADATA_DISABLED", "true")
        .env_remove("KASEIFU_KEY_SOURCE")
        .env_remove("AWS_PROFILE")
        .env_remove("AWS_CONFIG_FILE")
        .env_remove("AWS_DEFAULT_REGION");
    if drop_aws {
        command
            .env_remove("AWS_ACCESS_KEY_ID")
            .env_remove("AWS_SECRET_ACCESS_KEY")
            .env_remove("AWS_SESSION_TOKEN")
            .env_remove("AWS_SHARED_CREDENTIALS_FILE")
            .env_remove("AWS_REGION");
    }
    for (key, value) in extra {
        command.env(key, value);
    }
    command.output().expect("kaseifu runs")
}

/// A run with dummy credentials and a named region: the shape a test needs.
fn kaseifu(home: &Path, args: &[&str], extra: &[(&str, &str)]) -> Output {
    let mut env: Vec<(&str, &str)> = vec![
        ("AWS_ACCESS_KEY_ID", "kaseifu-test"),
        ("AWS_SECRET_ACCESS_KEY", "kaseifu-test-secret"),
        ("AWS_REGION", "us-east-1"),
    ];
    env.extend_from_slice(extra);
    kaseifu_with(home, args, &env, false)
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn json_of(output: &Output) -> serde_json::Value {
    serde_json::from_str(&stdout_of(output)).unwrap_or_else(|error| {
        panic!(
            "the run must print one JSON document ({error}):\nstdout: {}\nstderr: {}",
            stdout_of(output),
            stderr_of(output)
        )
    })
}

/// A folder shaped like the one in the issue: two files, a nested file and a
/// symbolic link.
fn sample_tree(name: &str) -> PathBuf {
    let root = sandbox(name);
    let folder = root.join("2024");
    std::fs::create_dir_all(folder.join("sub")).expect("tree");
    std::fs::write(folder.join("a.png"), b"aaa").expect("a.png");
    std::fs::write(folder.join("sub").join("b.png"), b"bbbb").expect("sub/b.png");
    std::os::unix::fs::symlink(folder.join("a.png"), folder.join("link.png")).expect("symlink");
    folder
}

// ---------------------------------------------------------------------------
// The dry run: no credential, no request
// ---------------------------------------------------------------------------

#[test]
fn the_dry_run_states_the_plan_and_sends_nothing() {
    let home = sandbox("dry-home");
    let folder = sample_tree("dry-tree");
    let mock = MockS3::start();

    // No AWS environment at all: a dry run must not need one.
    let output = kaseifu_with(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            "--to",
            "s3://bkt/backup",
            "--endpoint-url",
            &mock.endpoint(),
            "--format",
            "json",
        ],
        &[],
        true,
    );
    assert!(
        output.status.success(),
        "a dry run needs no credential: {}",
        stderr_of(&output)
    );
    let document = json_of(&output);
    let upload = &document["upload"];
    assert_eq!(upload["bucket"], "bkt");
    assert_eq!(upload["prefix"], "backup");
    assert_eq!(upload["executed"], false);
    assert_eq!(upload["files"], 2);
    assert_eq!(upload["bytes"], 7);
    let keys: Vec<&str> = upload["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["key"].as_str())
        .collect();
    assert_eq!(keys, vec!["backup/2024/a.png", "backup/2024/sub/b.png"]);
    assert!(
        mock.requests().is_empty(),
        "a dry run must not send a request: {:?}",
        mock.requests()
    );

    // The same run as text: one line per file, the mode, and the two facts.
    let text = kaseifu_with(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            "--to",
            "s3://bkt/backup",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[],
        true,
    );
    assert!(text.status.success(), "{}", stderr_of(&text));
    let stdout = stdout_of(&text);
    assert!(
        stdout.contains(&format!(
            "upload: {} -> s3://bkt/backup/2024/a.png (3 bytes, image/png)",
            folder.join("a.png").display()
        )),
        "got:\n{stdout}"
    );
    assert!(
        stdout.contains("dry run (nothing is sent; pass --execute to upload)"),
        "got:\n{stdout}"
    );
    assert!(
        stdout.contains("undo never deletes an uploaded object"),
        "got:\n{stdout}"
    );
    assert!(mock.requests().is_empty(), "still nothing sent");
}

#[test]
fn a_symlink_is_skipped_and_an_empty_folder_is_empty() {
    let home = sandbox("skip-home");
    let root = sandbox("skip-tree");
    let folder = root.join("pictures");
    std::fs::create_dir_all(&folder).expect("tree");
    std::fs::write(folder.join("a.png"), b"aaa").expect("file");
    std::os::unix::fs::symlink("/etc/hosts", folder.join("link.png")).expect("symlink");
    let empty = root.join("nothing");
    std::fs::create_dir_all(&empty).expect("empty");

    let output = kaseifu_with(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            empty.to_str().expect("empty"),
            "--to",
            "s3://bkt",
            "--format",
            "json",
        ],
        &[],
        true,
    );
    assert!(
        output.status.success(),
        "skipped and empty are not failures: {}",
        stderr_of(&output)
    );
    let document = json_of(&output);
    let upload = &document["upload"];
    assert_eq!(upload["failed"], 0);
    assert_eq!(upload["skipped"], 1);
    assert_eq!(upload["empty"], 1);
    let statuses: Vec<&str> = upload["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["status"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(statuses, vec!["planned", "skipped", "empty"]);
    // The link's target is never read, so no key was derived for it.
    assert!(upload["items"][1]["key"].is_null());
}

// ---------------------------------------------------------------------------
// The transfer
// ---------------------------------------------------------------------------

#[test]
fn execute_sends_the_file_with_a_conditional_put() {
    let home = sandbox("send-home");
    let root = sandbox("send-tree");
    let file = root.join("a.png");
    std::fs::write(&file, b"png bytes").expect("file");
    let mock = MockS3::start();

    let output = kaseifu(
        &home,
        &[
            "upload",
            file.to_str().expect("path"),
            "--to",
            "s3://bkt/pre",
            "--execute",
            "--endpoint-url",
            &mock.endpoint(),
            "--format",
            "json",
        ],
        &[],
    );
    assert!(
        output.status.success(),
        "the transfer must succeed: {}",
        stderr_of(&output)
    );
    let document = json_of(&output);
    let item = &document["upload"]["items"][0];
    assert_eq!(item["status"], "uploaded");
    assert_eq!(item["key"], "pre/a.png");
    assert_eq!(item["etag"], "deadbeef");
    assert_eq!(item["bytes"], 9);
    assert_eq!(item["content_type"], "image/png");

    let requests = mock.requests();
    assert_eq!(requests.len(), 1, "one PUT per file: {requests:?}");
    let request = &requests[0];
    assert_eq!(request.method, "PUT");
    assert_eq!(request.path, "/bkt/pre/a.png");
    assert_eq!(request.header("if-none-match"), Some("*"));
    assert_eq!(request.header("content-type"), Some("image/png"));
    assert!(
        request
            .header("authorization")
            .map(|value| value.starts_with("AWS4-HMAC-SHA256"))
            .unwrap_or(false),
        "the SDK signs the request: {:?}",
        request.header("authorization")
    );
    assert_eq!(request.payload(), b"png bytes");
}

#[test]
fn an_existing_object_fails_alone_and_the_others_still_go() {
    let home = sandbox("collision-home");
    let root = sandbox("collision-tree");
    let folder = root.join("tree");
    std::fs::create_dir_all(&folder).expect("tree");
    std::fs::write(folder.join("a.png"), b"aaa").expect("a");
    std::fs::write(folder.join("b.png"), b"bbb").expect("b");
    let mock = MockS3::start();
    mock.mark_existing("a.png");

    let output = kaseifu(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--endpoint-url",
            &mock.endpoint(),
            "--format",
            "json",
        ],
        &[],
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "a failure exits 1: {}",
        stderr_of(&output)
    );
    let document = json_of(&output);
    let items = document["upload"]["items"].as_array().expect("items");
    assert_eq!(items[0]["status"], "failed");
    assert_eq!(items[0]["key"], "tree/a.png");
    assert!(
        items[0]["error"]
            .as_str()
            .unwrap_or("")
            .contains("--overwrite"),
        "the reason names the next step: {}",
        items[0]["error"]
    );
    assert_eq!(
        items[1]["status"], "uploaded",
        "one failure does not stop the others: {document}"
    );
    assert_eq!(mock.requests().len(), 2, "both files were tried");
}

#[test]
fn overwrite_replaces_an_existing_object() {
    let home = sandbox("overwrite-home");
    let root = sandbox("overwrite-tree");
    let file = root.join("a.png");
    std::fs::write(&file, b"new").expect("file");
    let mock = MockS3::start();
    mock.mark_existing("a.png");

    let output = kaseifu(
        &home,
        &[
            "upload",
            file.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--overwrite",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[],
    );
    assert!(
        output.status.success(),
        "--overwrite replaces the object: {}",
        stderr_of(&output)
    );
    let requests = mock.requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].header("if-none-match").is_none(),
        "a replacement is sent unconditionally: {requests:?}"
    );
}

#[test]
fn two_paths_on_one_key_stop_the_run_before_any_transfer() {
    let home = sandbox("duplicate-home");
    let folder = sample_tree("duplicate-tree");
    let mock = MockS3::start();

    let output = kaseifu(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            folder.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("nothing was sent"), "got:\n{stderr}");
    assert!(stderr.contains("same key"), "got:\n{stderr}");
    assert!(
        mock.requests().is_empty(),
        "a duplicate key aborts before the first transfer: {:?}",
        mock.requests()
    );
}

#[test]
fn a_file_over_the_single_put_limit_fails_and_the_rest_is_sent() {
    let home = sandbox("large-home");
    let root = sandbox("large-tree");
    let folder = root.join("tree");
    std::fs::create_dir_all(&folder).expect("tree");
    std::fs::write(folder.join("small.txt"), b"tiny").expect("small");
    // A sparse file: 5 GiB + 1 is reported without allocating the bytes.
    let large = folder.join("large.bin");
    let handle = std::fs::File::create(&large).expect("large");
    handle.set_len(5 * 1024 * 1024 * 1024 + 1).expect("sparse");
    let mock = MockS3::start();

    let output = kaseifu(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--endpoint-url",
            &mock.endpoint(),
            "--format",
            "json",
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "the limit is a failure");
    let document = json_of(&output);
    let items = document["upload"]["items"].as_array().expect("items");
    let failed = items
        .iter()
        .find(|item| item["status"] == "failed")
        .expect("the large file failed");
    let reason = failed["error"].as_str().unwrap_or("");
    assert!(reason.contains("5 GiB"), "got: {reason}");
    assert!(reason.contains("multipart"), "got: {reason}");
    assert!(
        items.iter().any(|item| item["status"] == "uploaded"),
        "the other file was sent: {document}"
    );
    assert_eq!(
        mock.requests().len(),
        1,
        "only the sendable file reached the endpoint"
    );
}

// ---------------------------------------------------------------------------
// What never happens
// ---------------------------------------------------------------------------

#[test]
fn a_scheme_that_is_not_s3_is_not_implemented() {
    let home = sandbox("scheme-home");
    let folder = sample_tree("scheme-tree");
    let mock = MockS3::start();
    let output = kaseifu(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            "--to",
            "gs://bkt/pre",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("not implemented yet"), "got:\n{stderr}");
    assert!(stderr.contains("only s3://"), "got:\n{stderr}");
    assert!(mock.requests().is_empty());
}

#[test]
fn no_credentials_is_one_error_with_one_line_of_guidance() {
    let home = sandbox("nocreds-home");
    let root = sandbox("nocreds-tree");
    let file = root.join("a.png");
    std::fs::write(&file, b"aaa").expect("file");
    let mock = MockS3::start();
    let missing = home.join("no-such-credentials");

    let output = kaseifu_with(
        &home,
        &[
            "upload",
            file.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--region",
            "us-east-1",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[
            (
                "AWS_SHARED_CREDENTIALS_FILE",
                missing.to_str().expect("path"),
            ),
            ("AWS_CONFIG_FILE", missing.to_str().expect("path")),
        ],
        true,
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("credential"),
        "the SDK's reason is shown: {stderr}"
    );
    assert!(
        stderr.contains("AWS_ACCESS_KEY_ID"),
        "one line says what to set: {stderr}"
    );
    assert!(
        !stderr.contains("kaseifu-test-secret"),
        "no secret is printed: {stderr}"
    );
    assert!(
        mock.requests().is_empty(),
        "nothing is sent without credentials"
    );
}

#[test]
fn no_region_is_named_before_anything_is_sent() {
    let home = sandbox("noregion-home");
    let root = sandbox("noregion-tree");
    let file = root.join("a.png");
    std::fs::write(&file, b"aaa").expect("file");
    let mock = MockS3::start();

    let output = kaseifu_with(
        &home,
        &[
            "upload",
            file.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[
            ("AWS_ACCESS_KEY_ID", "kaseifu-test"),
            ("AWS_SECRET_ACCESS_KEY", "kaseifu-test-secret"),
        ],
        true,
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("--region"), "got:\n{stderr}");
    assert!(mock.requests().is_empty());
}

#[test]
fn execute_and_dry_run_are_mutually_exclusive() {
    let home = sandbox("conflict-home");
    let folder = sample_tree("conflict-tree");
    let output = kaseifu(
        &home,
        &[
            "upload",
            folder.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--dry-run",
        ],
        &[],
    );
    assert_eq!(output.status.code(), Some(2), "the parser refuses both");
}

#[test]
fn an_upload_leaves_the_journal_and_undo_alone() {
    let home = sandbox("journal-home");
    let root = sandbox("journal-tree");
    let file = root.join("a.png");
    std::fs::write(&file, b"aaa").expect("file");
    let mock = MockS3::start();

    let upload = kaseifu(
        &home,
        &[
            "upload",
            file.to_str().expect("path"),
            "--to",
            "s3://bkt",
            "--execute",
            "--endpoint-url",
            &mock.endpoint(),
        ],
        &[],
    );
    assert!(upload.status.success(), "{}", stderr_of(&upload));
    assert!(file.exists(), "the local copy stays where it was");

    let undo = kaseifu(&home, &["undo"], &[]);
    assert!(undo.status.success(), "{}", stderr_of(&undo));
    assert!(
        stdout_of(&undo).contains("nothing left to undo"),
        "an upload is not journaled: {}",
        stdout_of(&undo)
    );
}

#[test]
fn the_help_states_the_rules_of_the_command() {
    let home = sandbox("help-home");
    let output = kaseifu_with(&home, &["upload", "--help"], &[], true);
    assert!(output.status.success());
    let help = stdout_of(&output);
    assert!(help.is_ascii(), "help stays ASCII:\n{help}");
    for needle in [
        "Dry run by default",
        "--execute",
        "If-None-Match",
        "--overwrite",
        "5 GiB",
        "undo` does not touch a remote object",
        "AWS default chain",
        "s3://<bucket>[/<prefix>]",
    ] {
        assert!(help.contains(needle), "missing {needle}:\n{help}");
    }

    let top = kaseifu_with(&home, &["--help"], &[], true);
    let top_help = stdout_of(&top);
    assert!(
        top_help.contains("organize, move, cluster, upload"),
        "the --format list names upload:\n{top_help}"
    );
}
