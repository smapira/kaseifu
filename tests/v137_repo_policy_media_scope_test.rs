//! v132 media files are not inputs to `match_text_contains` (issue #42).
//!
//! #42 decided that no media format (image, PDF, audio, video, office document,
//! archive) is supported by the opt-in content field. This file pins the part of
//! that decision the code can prove today:
//!
//! - a media candidate is a non-match, never a silent path-only match of the
//!   rule that opted in: a policy whose only rule sets the field decides nothing
//!   for a media file, and the file falls to the classifier as before #41,
//! - a rule that does not opt in performs no media extraction at all: the
//!   `RuleText` seam records zero calls,
//! - a refused extraction is distinguishable from "the text was there and did
//!   not contain the substring" (`TextRefusal` versus an `Ok` text), and both
//!   stay non-matches,
//! - a report for a media candidate shows the path rule and never the media
//!   bytes or the needle.
//!
//! The decision record, including per-format reopening conditions, is
//! `documents/plans/dev/20261201d-repo-policy-media-scope.md`.
//!
//! Fixtures are deterministic synthetic bytes built here (a real signature plus
//! the needle), sandboxed under `target/`; nothing is committed, no user media is
//! used, and no test needs a network.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};

use kaseifu::repo_policy::{self, RuleText, TextRefusal};

// ---------------------------------------------------------------------------
// Sandbox
// ---------------------------------------------------------------------------

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("v137-policy-media-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox root");
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn dir(&self, relative: &str) -> PathBuf {
        let path = self.path(relative);
        std::fs::create_dir_all(&path).expect("sandbox directory");
        path
    }

    /// A file with its parents, containing `body`.
    fn file_with(&self, relative: &str, body: &[u8]) -> PathBuf {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("sandbox directory");
        }
        std::fs::write(&path, body).expect("sandbox file");
        path
    }

    fn policy(&self, directory: &str, text: &str) -> PathBuf {
        let dir = self.dir(directory);
        let path = dir.join(repo_policy::POLICY_FILE_NAME);
        std::fs::write(&path, text).expect("policy file");
        path
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// One command in an isolated HOME with no key available.
fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
    command
        .current_dir(cwd)
        .env("HOME", home)
        .env("KASEIFU_KEY_SOURCE", "env")
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env_remove("JEV_API_KEY")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_API_BASE_URL")
        .env_remove("JEV_MODEL")
        .env_remove("KASEIFU_DEBUG")
        .env_remove("KASEIFU_COMPLETION_DIR")
        .stdin(Stdio::null())
        .args(args);
    command.output().expect("kaseifu runs")
}

/// The needle every synthetic fixture carries, so "it did not match" can only
/// be a format decision.
const NEEDLE: &[u8] = b"commissioned for thch-vape";

/// One media file per family the decision names, each with a signature a decoder
/// would recognise and the needle inside it.
const MEDIA: [(&str, &[u8]); 5] = [
    ("photo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"),
    ("brief.pdf", b"%PDF-1.7\n1 0 obj <</Type/Page>>\nBT ("),
    ("clip.mp4", b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom"),
    ("call.mp3", b"ID3\x04\0\0\0\0\0\0"),
    ("notes.docx", b"PK\x03\x04\x14\0\x06\0"),
];

/// Only the opted-in rule: if media were silently treated as a path match, this
/// policy would move every media file under `content/`.
const TEXT_ONLY: &str = r#"
[[rule]]
name = "needs-the-text"
match_glob = "content/**"
match_text_contains = "commissioned for thch-vape"
destination = "sites/by-text/"
reason = "the body names the site"
"#;

/// A path-only rule first, then nothing else: the media file has to be decided
/// by the rule that never asked for text.
const PATH_ONLY: &str = r#"
[[rule]]
name = "path-only"
match_glob = "content/**"
destination = "sites/by-path/"
reason = "path only"
"#;

/// Acceptance: "No media format is silently assumed supported" and "a failed
/// extraction is never reported as a content match". With the opted-in rule as
/// the only rule, a media candidate decides nothing at all: no rule hit, no
/// path-only fallback of that rule, and the file goes where it went before #41.
#[test]
fn v137_a_media_candidate_is_never_a_silent_path_only_match() {
    let sandbox = Sandbox::new("no-fallback");
    sandbox.policy("repo", TEXT_ONLY);
    let home = sandbox.dir("home");

    for (name, signature) in MEDIA {
        let mut bytes = signature.to_vec();
        bytes.extend_from_slice(NEEDLE);
        let file = sandbox.file_with(&format!("repo/content/{name}"), &bytes);
        let hit = repo_policy::evaluate(&file, Some(&home)).expect("evaluation succeeds");
        assert!(
            hit.is_none(),
            "{name} must not be decided by a rule that asked for its text: {hit:?}"
        );
    }
}

/// Acceptance: "Path-only rules never trigger media extraction". The recording
/// reader is the proof: zero calls for a media candidate, and the path rule
/// decides exactly as it does today.
#[test]
fn v137_a_path_only_rule_performs_no_media_read() {
    struct Counting(Cell<usize>);

    impl RuleText for Counting {
        fn read(&self, file: &Path) -> Option<String> {
            self.0.set(self.0.get() + 1);
            panic!(
                "a path-only rule must not read a media file: {}",
                file.display()
            );
        }
    }

    let sandbox = Sandbox::new("no-read");
    sandbox.policy("repo", PATH_ONLY);
    sandbox.dir("repo/sites/by-path");
    let policy = repo_policy::load(&sandbox.path("repo")).expect("policy loads");
    let reader = Counting(Cell::new(0));

    for (name, signature) in MEDIA {
        let mut bytes = signature.to_vec();
        bytes.extend_from_slice(NEEDLE);
        let file = sandbox.file_with(&format!("repo/content/{name}"), &bytes);
        let relative = format!("content/{name}");
        let (rule, _) = policy
            .matching_rule(&file, &relative, &reader)
            .expect("the path rule decides a media file");
        assert_eq!(rule.name.as_deref(), Some("path-only"), "{name}");
    }
    assert_eq!(reader.0.get(), 0, "no media extraction was attempted");
}

/// Acceptance: "a refused extraction is distinguishable from extracted text
/// that did not contain the substring". A PNG carrying the needle is
/// `UnsupportedFormat`; a Markdown file is `Ok` text whose `contains` answers the
/// question. A rule treats both as a non-match, so the distinction never becomes
/// a third outcome in the report.
#[test]
fn v137_a_media_refusal_is_not_the_needle_being_absent() {
    let sandbox = Sandbox::new("distinguish");
    let mut png = MEDIA[0].1.to_vec();
    png.extend_from_slice(NEEDLE);
    let photo = sandbox.file_with("photo.png", &png);
    assert_eq!(
        repo_policy::extract_text(&photo),
        Err(TextRefusal::UnsupportedFormat)
    );

    let absent = sandbox.file_with("absent.md", b"commissioned for someone else");
    let body = repo_policy::extract_text(&absent).expect("UTF-8 text is evidence");
    assert!(!body.contains("commissioned for thch-vape"));

    let hit = sandbox.file_with("hit.md", NEEDLE);
    let body = repo_policy::extract_text(&hit).expect("UTF-8 text is evidence");
    assert!(body.contains("commissioned for thch-vape"));
}

/// Acceptance: "Reports do not leak media content", for the media case that can
/// exist today. The path-only rule decides, so the report names it, and neither
/// the opted-in rule nor the needle appears in the text or the JSON output.
#[test]
fn v137_a_media_candidate_reports_the_path_rule_and_not_the_bytes() {
    let sandbox = Sandbox::new("report");
    sandbox.policy("repo", PATH_ONLY);
    sandbox.dir("repo/sites/by-path");
    let mut bytes = MEDIA[1].1.to_vec();
    bytes.extend_from_slice(NEEDLE);
    let file = sandbox.file_with("repo/content/brief.pdf", &bytes);
    let home = sandbox.dir("home");
    let cwd = sandbox.dir("repo");
    let file_arg = file.to_string_lossy().into_owned();

    let json_run = run_cli(&home, &cwd, &["organize", &file_arg, "--format", "json"]);
    let stderr = String::from_utf8_lossy(&json_run.stderr).into_owned();
    assert!(json_run.status.success(), "got:\n{stderr}");
    let document: serde_json::Value =
        serde_json::from_slice(&json_run.stdout).expect("one JSON document");
    assert_eq!(document["rule"]["name"], "path-only");
    assert_eq!(document["outcome"]["type"], "would_move");
    let raw = String::from_utf8_lossy(&json_run.stdout).into_owned();
    assert!(
        !raw.contains("commissioned for thch-vape"),
        "the media bytes never reach the JSON report:\n{raw}"
    );

    let text_run = run_cli(&home, &cwd, &["organize", &file_arg]);
    let stdout = String::from_utf8_lossy(&text_run.stdout).into_owned();
    assert!(text_run.status.success(), "got:\n{stdout}");
    assert!(stdout.contains("path-only"), "got:\n{stdout}");
    assert!(!stdout.contains("needs-the-text"), "got:\n{stdout}");
    assert!(
        !stdout.contains("commissioned for thch-vape"),
        "the media bytes never reach the text report:\n{stdout}"
    );
    assert!(file.exists(), "the default is a dry run");
}
