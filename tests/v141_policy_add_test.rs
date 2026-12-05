//! Issue #60 (option B): `kaseifu policy add` writes `.kaseifu.toml`.
//!
//! The command appends one rule and never reformats: the bytes already in the
//! file stay a prefix, every value is written quoted (the caller never types a
//! TOML string), the whole file is parsed again before the run succeeds, and a
//! refusal leaves the file exactly as it was. `policy list` reports what
//! `organize` actually loads.

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static RUN_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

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
                "v141-policy-add-{tag}-{}-{unique}",
                std::process::id()
            ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("sandbox home");
        std::fs::create_dir_all(root.join("repo/inbox")).expect("sandbox repository");
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn policy_path(&self) -> PathBuf {
        self.repo().join(".kaseifu.toml")
    }

    fn run(&self, args: &[&str]) -> Output {
        ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"))
            .current_dir(self.repo())
            .env("HOME", self.home())
            .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
            .env_remove("JEV_API_KEY")
            .env_remove("KASEIFU_KEY_SOURCE")
            .stdin(Stdio::null())
            .args(args)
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
// add
// ---------------------------------------------------------------------------

#[test]
fn v141_a_preview_writes_nothing() {
    let sandbox = Sandbox::new("preview");
    let output = sandbox.run(&[
        "policy",
        "add",
        "--glob",
        "*.md",
        "--destination",
        "inbox/",
        "--name",
        "notes",
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(text.contains("status: preview"), "{text}");
    assert!(text.contains("match_glob = \"*.md\""), "{text}");
    assert!(!sandbox.policy_path().exists(), "a preview writes nothing");
}

#[test]
fn v141_write_creates_a_policy_that_organize_uses() {
    let sandbox = Sandbox::new("write");
    std::fs::write(sandbox.repo().join("note.md"), b"# note\n").expect("file");

    let output = sandbox.run(&[
        "policy",
        "add",
        "--glob",
        "*.md",
        "--destination",
        "inbox/",
        "--name",
        "notes",
        "--reason",
        "loose notes belong in the inbox",
        "--write",
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(
        stdout_of(&output).contains("status: added"),
        "{}",
        stdout_of(&output)
    );
    let written = std::fs::read_to_string(sandbox.policy_path()).expect("policy");
    assert_eq!(
        written,
        "[[rule]]\nname = \"notes\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\n\
         reason = \"loose notes belong in the inbox\"\n",
        "the block is written with quoted values"
    );

    // The file the command wrote is the one `organize` reads: no API key.
    let organized = sandbox.run(&[
        "organize",
        &sandbox.repo().join("note.md").to_string_lossy(),
    ]);
    assert!(organized.status.success(), "{}", stderr_of(&organized));
    let text = stdout_of(&organized);
    assert!(text.contains("Rule         notes"), "{text}");
    assert!(text.contains("Would move"), "{text}");
    assert!(text.contains("./inbox/note.md"), "{text}");
}

#[test]
fn v141_an_existing_file_keeps_every_byte_it_had() {
    let sandbox = Sandbox::new("append");
    let before = "# hand written, keep the comment\n[[rule]]\nname = \"images\"\n\
                  match_glob = \"*.png\"\ndestination = \"inbox/\"   # and this one\n";
    std::fs::write(sandbox.policy_path(), before).expect("policy");

    let output = sandbox.run(&[
        "policy",
        "add",
        "--glob",
        "*.md",
        "--destination",
        "inbox/",
        "--name",
        "notes",
        "--write",
    ]);
    assert!(output.status.success(), "{}", stderr_of(&output));

    let after = std::fs::read(sandbox.policy_path()).expect("policy");
    assert!(
        after.starts_with(before.as_bytes()),
        "the earlier bytes stay a prefix:\n{}",
        String::from_utf8_lossy(&after)
    );
    let text = String::from_utf8(after).expect("utf-8");
    assert!(
        text.contains("# hand written, keep the comment") && text.contains("# and this one"),
        "comments survive:\n{text}"
    );
    assert_eq!(text.matches("[[rule]]").count(), 2, "{text}");
    assert!(
        text.ends_with(
            "[[rule]]\nname = \"notes\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\n"
        ),
        "the new rule is the last block:\n{text}"
    );

    // `list` reports both rules in file order.
    let listed = sandbox.run(&["policy", "list"]);
    assert!(listed.status.success(), "{}", stderr_of(&listed));
    let text = stdout_of(&listed);
    assert!(text.contains("rules: 2"), "{text}");
    assert!(text.contains("#1 images"), "{text}");
    assert!(text.contains("#2 notes"), "{text}");
}

#[test]
fn v141_a_duplicate_name_is_refused_and_changes_nothing() {
    let sandbox = Sandbox::new("duplicate");
    let before = "[[rule]]\nname = \"notes\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\n";
    std::fs::write(sandbox.policy_path(), before).expect("policy");

    let output = sandbox.run(&[
        "policy",
        "add",
        "--glob",
        "*.txt",
        "--destination",
        "inbox/",
        "--name",
        "notes",
        "--write",
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_of(&output));
    assert!(
        stderr_of(&output).contains("duplicate rule name `notes`"),
        "{}",
        stderr_of(&output)
    );
    assert_eq!(
        std::fs::read_to_string(sandbox.policy_path()).expect("policy"),
        before
    );
}

#[test]
fn v141_an_unparseable_file_is_refused_before_any_write() {
    let sandbox = Sandbox::new("broken");
    let before = "[[rule]]\nname = broken\n";
    std::fs::write(sandbox.policy_path(), before).expect("policy");

    let output = sandbox.run(&[
        "policy",
        "add",
        "--glob",
        "*.md",
        "--destination",
        "inbox/",
        "--write",
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_of(&output));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("invalid string"), "{stderr}");
    assert!(
        stderr.contains("hint: TOML strings need quotes"),
        "the #60 hint still applies:\n{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(sandbox.policy_path()).expect("policy"),
        before
    );
}

#[test]
fn v141_a_destination_outside_the_root_is_refused() {
    let sandbox = Sandbox::new("outside");
    let output = sandbox.run(&[
        "policy",
        "add",
        "--glob",
        "*.md",
        "--destination",
        "../elsewhere",
        "--write",
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_of(&output));
    assert!(
        stderr_of(&output).contains("must stay inside the repository root"),
        "{}",
        stderr_of(&output)
    );
    assert!(!sandbox.policy_path().exists());
}

#[test]
fn v141_a_pattern_that_cannot_parse_is_refused() {
    let sandbox = Sandbox::new("glob");
    for pattern in ["{site", ""] {
        let output = sandbox.run(&[
            "policy",
            "add",
            "--glob",
            pattern,
            "--destination",
            "inbox/",
            "--write",
        ]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{pattern:?}: {}",
            stderr_of(&output)
        );
    }
    assert!(!sandbox.policy_path().exists());
}

// ---------------------------------------------------------------------------
// list and JSON
// ---------------------------------------------------------------------------

#[test]
fn v141_json_is_one_parseable_document_for_both_verbs() {
    let sandbox = Sandbox::new("json");
    let added = sandbox.run(&[
        "--format",
        "json",
        "policy",
        "add",
        "--glob",
        "*.md",
        "--destination",
        "inbox/",
        "--name",
        "notes",
        "--write",
    ]);
    assert!(added.status.success(), "{}", stderr_of(&added));
    let value: serde_json::Value =
        serde_json::from_str(&stdout_of(&added)).expect("policy add emits one JSON document");
    assert_eq!(value["policy"]["action"], "add");
    assert_eq!(value["policy"]["status"], "added");
    assert_eq!(value["policy"]["rule"], 1);
    assert!(
        value["policy"]["block"]
            .as_str()
            .is_some_and(|block| block.contains("match_glob = \"*.md\"")),
        "{value}"
    );

    let listed = sandbox.run(&["--format", "json", "policy", "list"]);
    assert!(listed.status.success(), "{}", stderr_of(&listed));
    let value: serde_json::Value =
        serde_json::from_str(&stdout_of(&listed)).expect("policy list emits one JSON document");
    let rules = value["policy"]["rules"].as_array().expect("rules");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["name"], "notes");
    assert_eq!(rules[0]["match_glob"], "*.md");
    assert_eq!(rules[0]["destination"], "inbox/");
}

#[test]
fn v141_list_on_a_missing_file_is_an_error() {
    let sandbox = Sandbox::new("list-missing");
    let output = sandbox.run(&["policy", "list"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr_of(&output));
    assert!(
        stderr_of(&output).contains(".kaseifu.toml"),
        "{}",
        stderr_of(&output)
    );
}
