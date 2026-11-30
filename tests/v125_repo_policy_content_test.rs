//! v125 repository policy opt-in content matching (issue #41).
//!
//! A rule may set `match_text_contains` to use the candidate file's own text as
//! one more AND condition. The contract these tests pin:
//!
//! - a rule without the field never reads the file (the strong proof is the
//!   panicking reader in `src/repo_policy/mod.rs`; here a file that cannot be
//!   opened has to keep matching its path-only rule),
//! - the field only ever *adds* a condition: `match_glob` and `match_contains`
//!   still have to hold,
//! - an unsupported format, an oversized file, or an unreadable one is a
//!   non-match, never a path-only match, so the next rule decides,
//! - the report keeps the shape it had before the field existed: the rule
//!   label, its pattern, the destination and the author's reason, with no body
//!   text and no new keys.
//!
//! Sandboxes live under `target/` (the destination rules exclude `/var`), and
//! the real home directory is never read.

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};

use kaseifu::operations::organize::OrganizeOutcome;
use kaseifu::operations::organize::{self, OrganizeReport};
use kaseifu::repo_policy;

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
            .join(format!("v125-policy-content-{tag}-{}", std::process::id()));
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

    /// A non-empty note (the default body keeps empty files out of the way).
    fn file(&self, relative: &str) -> PathBuf {
        self.file_with(relative, b"note body")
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

/// A path-only rule first, then a rule that needs the body. The order matters:
/// whenever the content rule is refused, the second rule is what decides.
const PATH_THEN_TEXT: &str = r#"
[[rule]]
name = "needs-the-text"
match_glob = "content/**"
match_text_contains = "commissioned for thch-vape"
destination = "sites/by-text/"
reason = "the body names the site"

[[rule]]
name = "path-only-fallback"
match_glob = "content/**"
destination = "sites/by-path/"
reason = "path only"
"#;

const PATH_ONLY: &str = r#"
[[rule]]
name = "path-only"
match_glob = "content/**"
destination = "sites/by-path/"
reason = "path only"
"#;

/// Acceptance: a rule without the field keeps today's behaviour and reads
/// nothing. The candidate cannot be opened, so any read would turn the hit
/// into a non-match.
#[cfg(unix)]
#[test]
fn v125_a_path_only_rule_decides_a_file_it_could_not_read() {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = Sandbox::new("no-read");
    sandbox.policy("repo", PATH_ONLY);
    sandbox.dir("repo/sites/by-path");
    let file = sandbox.file("repo/content/brief.md");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    if std::fs::read(&file).is_ok() {
        // A privileged user can read a 000 file, so the signal would be lost.
        return;
    }

    let hit = repo_policy::evaluate(&file, Some(&sandbox.root))
        .expect("evaluation succeeds")
        .expect("a path-only rule never needs the body");
    assert_eq!(hit.rule, "path-only");
    assert_eq!(hit.destination, sandbox.path("repo/sites/by-path"));
    assert!(hit.reason.is_some(), "the author reason is the explanation");
}

/// Acceptance: a rule that opts in decides from the text it names.
#[test]
fn v125_the_content_rule_decides_when_the_body_names_the_site() {
    let sandbox = Sandbox::new("match");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-text");
    let file = sandbox.file_with(
        "repo/content/brief.md",
        b"# Hearing\nThis work is commissioned for thch-vape.\n",
    );

    let hit = repo_policy::evaluate(&file, Some(&sandbox.root))
        .expect("evaluation succeeds")
        .expect("the text satisfies the first rule");
    assert_eq!(hit.rule, "needs-the-text");
    assert_eq!(hit.destination, sandbox.path("repo/sites/by-text"));
}

/// Acceptance: content changes the decision - the same path with a body that
/// does not satisfy the rule falls through to the next one.
#[test]
fn v125_a_body_without_the_phrase_falls_through_to_the_next_rule() {
    let sandbox = Sandbox::new("no-match");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-path");
    let file = sandbox.file_with("repo/content/brief.md", b"commissioned for someone else");

    let hit = repo_policy::evaluate(&file, Some(&sandbox.root))
        .expect("evaluation succeeds")
        .expect("the second rule decides");
    assert_eq!(
        hit.rule, "path-only-fallback",
        "the content rule must not match on its path alone"
    );
    assert_eq!(hit.destination, sandbox.path("repo/sites/by-path"));
}

/// Acceptance: "UTF-8 text only". A `.md` that is not valid UTF-8 is not
/// evidence, so the content rule must not match bytes that merely spell the
/// needle and the path-only rule decides instead.
#[test]
fn v125_a_file_that_is_not_utf8_is_never_content_matched() {
    let sandbox = Sandbox::new("not-utf8");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-path");
    let mut bytes = vec![0xffu8, 0xfe];
    bytes.extend_from_slice(b" commissioned for thch-vape ");
    bytes.push(0x80);
    let file = sandbox.file_with("repo/content/binary.md", &bytes);

    let hit = repo_policy::evaluate(&file, Some(&sandbox.root))
        .expect("evaluation succeeds")
        .expect("the path-only rule decides");
    assert_eq!(hit.rule, "path-only-fallback");
}

/// A format outside plain text and Markdown (here a PDF with a text layer) is
/// not extracted, so the content rule is refused rather than matched by path.
#[test]
fn v125_a_pdf_is_never_content_matched() {
    let sandbox = Sandbox::new("pdf");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-path");
    let file = sandbox.file_with(
        "repo/content/brief.pdf",
        b"%PDF-1.7\ncommissioned for thch-vape\n",
    );

    let hit = repo_policy::evaluate(&file, Some(&sandbox.root))
        .expect("evaluation succeeds")
        .expect("the path-only rule decides");
    assert_eq!(hit.rule, "path-only-fallback");
}

/// A file above the cap is refused from metadata, so it cannot decide the
/// content rule either.
#[test]
fn v125_an_oversized_file_is_never_content_matched() {
    let sandbox = Sandbox::new("oversized");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-path");
    let mut body = vec![b'a'; (repo_policy::MATCH_TEXT_MAX_BYTES + 1) as usize];
    body.extend_from_slice(b"commissioned for thch-vape");
    let file = sandbox.file_with("repo/content/big.md", &body);

    let hit = repo_policy::evaluate(&file, Some(&sandbox.root))
        .expect("evaluation succeeds")
        .expect("the path-only rule decides");
    assert_eq!(hit.rule, "path-only-fallback");
}

/// The report keeps its pre-#41 shape: a content-driven hit shows the rule, its
/// pattern, the destination and the author reason, and never the body.
#[test]
fn v125_a_content_hit_reports_the_rule_and_not_the_body() {
    let sandbox = Sandbox::new("json");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-text");
    let file = sandbox.file_with(
        "repo/content/brief.md",
        b"# Hearing\nThis work is commissioned for thch-vape.\n",
    );
    let home = sandbox.dir("home");
    let cwd = sandbox.dir("repo");
    let file_arg = file.to_string_lossy().into_owned();

    let json_run = run_cli(&home, &cwd, &["organize", &file_arg, "--format", "json"]);
    let stderr = String::from_utf8_lossy(&json_run.stderr).into_owned();
    assert!(json_run.status.success(), "got:\n{stderr}");
    let document: serde_json::Value =
        serde_json::from_slice(&json_run.stdout).expect("one JSON document");
    assert_eq!(document["rule"]["name"], "needs-the-text");
    assert_eq!(document["rule"]["reason"], "the body names the site");
    assert_eq!(document["outcome"]["type"], "would_move");
    let keys: Vec<&str> = document["rule"]
        .as_object()
        .expect("rule object")
        .keys()
        .map(String::as_str)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        vec!["destination", "match_glob", "name", "reason"],
        "no new diagnostics were added"
    );

    let text_run = run_cli(&home, &cwd, &["organize", &file_arg]);
    let stdout = String::from_utf8_lossy(&text_run.stdout).into_owned();
    assert!(text_run.status.success(), "got:\n{stdout}");
    assert!(stdout.contains("needs-the-text"), "got:\n{stdout}");
    assert!(
        stdout.contains("the body names the site"),
        "the author reason explains the hit:\n{stdout}"
    );
    assert!(
        !stdout.contains("commissioned for thch-vape"),
        "the body never reaches the output:\n{stdout}"
    );
    assert!(!stdout.contains("note body"), "got:\n{stdout}");
    assert!(file.exists(), "the default is a dry run");
}

/// A content hit plans the move on the production path, exactly like a path
/// rule: dry run reports `WouldMove` and nothing is touched.
#[tokio::test]
async fn v125_a_content_hit_plans_the_move_without_moving() {
    use kaseifu::classifier::mock_jev::MockJevIntegration;
    use kaseifu::context::image_metadata::MetadataOptions;
    use kaseifu::policy::decision::Thresholds;
    use kaseifu::storage::history::OperationHistory;

    let sandbox = Sandbox::new("plan");
    sandbox.policy("repo", PATH_THEN_TEXT);
    sandbox.dir("repo/sites/by-text");
    let file = sandbox.file_with(
        "repo/content/brief.md",
        b"# Hearing\nThis work is commissioned for thch-vape.\n",
    );
    let history = OperationHistory::open_in_memory().expect("journal");
    // A Jev that fails if anything calls it: the rule path must never ask.
    let jev = MockJevIntegration::configured_error("the classifier must not be consulted");

    let report: OrganizeReport = organize::organize_file_with_full(
        &file,
        &jev,
        &history,
        false,
        Thresholds::default(),
        &MetadataOptions::default(),
    )
    .await
    .expect("organize runs");

    assert_eq!(
        report.outcome,
        OrganizeOutcome::WouldMove {
            destination: sandbox.path("repo/sites/by-text/brief.md")
        }
    );
    assert!(file.exists(), "a dry run moves nothing");
    assert!(
        history
            .last_successful_move()
            .expect("history reads")
            .is_none(),
        "a dry run journals nothing"
    );
}
