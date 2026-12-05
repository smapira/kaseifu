//! Issue #60: an unquoted TOML string in `.kaseifu.toml` gets one hint line.
//!
//! The parser already names the line, the column and the token; the hint adds
//! the rule of the language that was broken. Everything else about the failure
//! stays as it was (message, position, exit code), and a policy that fails for
//! another reason gets no hint at all.

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static RUN_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The hint the binary is expected to add.
const HINT: &str =
    "hint: TOML strings need quotes: name = \"notes-to-inbox\" or name = 'notes-to-inbox'";

/// One synthetic repository with its own HOME, removed when the test ends.
struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let unique = RUN_SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "v140-policy-hint-{tag}-{}-{unique}",
                std::process::id()
            ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("sandbox home");
        std::fs::create_dir_all(root.join("repo/inbox")).expect("sandbox repository");
        std::fs::write(root.join("repo/note.md"), b"# note\n").expect("sandbox file");
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn policy(&self, text: &str) {
        std::fs::write(self.repo().join(".kaseifu.toml"), text).expect("policy file");
    }

    /// Run the binary against the sandbox file, by absolute path.
    fn organize(&self) -> Output {
        ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"))
            .current_dir(self.repo())
            .env("HOME", self.home())
            .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
            .env_remove("JEV_API_KEY")
            .env_remove("KASEIFU_KEY_SOURCE")
            .stdin(Stdio::null())
            .arg("organize")
            .arg(self.repo().join("note.md"))
            .output()
            .expect("kaseifu runs")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

// ---------------------------------------------------------------------------
// The hint
// ---------------------------------------------------------------------------

#[test]
fn v140_an_unquoted_string_gets_one_hint_line() {
    let sandbox = Sandbox::new("unquoted");
    sandbox.policy(
        "[[rule]]\nname = notes-to-inbox\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\n",
    );

    let output = sandbox.organize();
    let stderr = stderr_of(&output);

    assert_eq!(output.status.code(), Some(1), "got:\n{stderr}");
    assert!(
        stdout_of(&output).is_empty(),
        "a failure prints nothing on stdout"
    );
    // The message the parser produced is unchanged.
    assert!(
        stderr.contains("Error: repository policy")
            && stderr.contains("parse repository policy TOML")
            && stderr.contains("TOML parse error at line 2, column 8")
            && stderr.contains("invalid string"),
        "got:\n{stderr}"
    );
    // And the hint is the last line, so a reader reaches it after the position.
    let last = stderr.lines().rfind(|line| !line.trim().is_empty());
    assert_eq!(last, Some(HINT), "got:\n{stderr}");
    assert_eq!(
        stderr.matches(HINT).count(),
        1,
        "the hint appears once:\n{stderr}"
    );
    assert!(stderr.is_ascii(), "got:\n{stderr}");
}

// ---------------------------------------------------------------------------
// Nothing else moves
// ---------------------------------------------------------------------------

#[test]
fn v140_a_quoted_policy_is_unchanged() {
    let sandbox = Sandbox::new("quoted");
    sandbox.policy(
        "[[rule]]\nname = \"notes-to-inbox\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\n",
    );

    let output = sandbox.organize();
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(stderr_of(&output).is_empty(), "{}", stderr_of(&output));
    assert!(
        stdout_of(&output).contains("Would move"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn v140_a_literal_string_policy_is_unchanged() {
    let sandbox = Sandbox::new("literal");
    sandbox
        .policy("[[rule]]\nname = 'notes-to-inbox'\nmatch_glob = '*.md'\ndestination = 'inbox/'\n");

    let output = sandbox.organize();
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(stderr_of(&output).is_empty(), "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(text.contains("notes-to-inbox"), "{text}");
    assert!(text.contains("./inbox/note.md"), "{text}");
}

#[test]
fn v140_another_parse_failure_gets_no_hint() {
    let sandbox = Sandbox::new("unknown-field");
    sandbox.policy(
        "[[rule]]\nname = \"notes-to-inbox\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\nbogus = 1\n",
    );

    let output = sandbox.organize();
    let stderr = stderr_of(&output);
    assert_eq!(output.status.code(), Some(1), "got:\n{stderr}");
    assert!(
        !stderr.contains(HINT),
        "no hint for another failure:\n{stderr}"
    );
    assert!(
        stderr.contains("Error: repository policy"),
        "the message still names the file:\n{stderr}"
    );
}
