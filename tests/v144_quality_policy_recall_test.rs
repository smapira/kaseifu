//! Issue #66: the policy recall baseline.
//!
//! A labelled matrix of three rules and ten files from
//! `tests/fixtures/quality-corpus/policy`. The label of every file is the rule that
//! should match it, or `None` when no rule should. The metric is
//! `matched / labelled files`, printed as `policy recall:` so
//! `scripts/quality_baseline.sh` can pick it up, and the test fails when a label
//! stops holding - which is how a change to the reader, the decoder or the rule
//! engine is caught rather than argued about.
//!
//! The matrix is fixed when the fixture is written, before a rule change: read the
//! labels, do not adjust them to make a change pass (the plan document states the
//! same rule for the corpus).
//!
//! Two files are converted at run time so the matrix covers the formats the reader
//! gained: `notes/f.txt` becomes Shift_JIS (issue #65) and `notes/g.txt` becomes a
//! PDF with a text layer (issue #63). Everything is synthetic.

use std::path::{Path, PathBuf};
use std::process::Command;

use kaseifu::repo_policy::{self, LocalRuleText};

/// What each fixture file should match: the rule label, or `None` for no rule.
const EXPECTED: [(&str, Option<&str>); 10] = [
    ("invoices/a.txt", Some("invoice-body")),
    ("invoices/b.txt", None), // the body does not carry the needle
    ("invoices/c.txt", Some("invoice-body")),
    ("invoices/d.txt", None), // a meeting note, but the invoice rule wants another path
    ("notes/e.txt", Some("meeting-body")),
    ("notes/f.txt", Some("meeting-body")), // Shift_JIS at run time
    ("notes/g.pdf", Some("meeting-body")), // a PDF at run time
    ("archive/h.txt", Some("archive-path")),
    ("archive/i.txt", Some("archive-path")), // path-only rule wins over the invoice body
    ("other/j.txt", None),
];

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/quality-corpus/policy")
}

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v144-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

/// Copy the fixture tree, keeping every file as it is.
fn copy_tree(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).expect("fixture directory") {
        let entry = entry.expect("entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            std::fs::create_dir_all(&target).expect("directory");
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("file");
        }
    }
}

/// Whether a stock tool is available.
fn tool_present(tool: &str) -> bool {
    Command::new("which")
        .arg(tool)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// The Shift_JIS bytes of `会議のメモと宿題`, produced with `iconv -f UTF-8 -t
/// SHIFT_JIS`; written here so the test does not depend on iconv.
const MEETING_SJIS: &[u8] = b"\x89\xEF\x8B\x63\x82\xCC\x83\x81\x83\x82\x82\xC6\x8F\x48\x91\xE9";

#[test]
fn v144_policy_recall_matches_the_labelled_matrix() {
    let root = sandbox("policy");
    copy_tree(&fixture_root(), &root);

    // Shift_JIS meeting note (issue #65).
    std::fs::write(root.join("notes/f.txt"), MEETING_SJIS).expect("shift_jis fixture");

    // PDF meeting note (issue #63). Without cupsfilter the file stays text, which
    // the same rule matches, so the matrix still holds either way.
    let pdf_note = root.join("notes/g.pdf");
    let made_pdf = tool_present("cupsfilter")
        && Command::new("cupsfilter")
            .args(["-i", "text/plain", "-m", "application/pdf"])
            .arg(root.join("notes/g.txt"))
            .output()
            .map(|output| {
                std::fs::write(&pdf_note, &output.stdout).is_ok() && !output.stdout.is_empty()
            })
            .unwrap_or(false);
    if made_pdf {
        let _ = std::fs::remove_file(root.join("notes/g.txt"));
    } else {
        eprintln!("note: cupsfilter unavailable, notes/g stays a text file");
    }

    let policy = repo_policy::load(&root).expect("the fixture policy compiles");
    let reader = LocalRuleText::default();
    let mut matched = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for (relative, expected) in EXPECTED {
        let path = root.join(relative);
        if !path.exists() {
            failures.push(format!("{relative}: missing from the fixture"));
            continue;
        }
        let actual = policy
            .matching_rule(&path, relative, &reader)
            .map(|(rule, _)| rule.label());
        if actual.as_deref() == expected {
            matched += 1;
        } else {
            failures.push(format!(
                "{relative}: expected {expected:?}, matched {actual:?}"
            ));
        }
    }
    let total = EXPECTED.len();
    println!("policy recall: {matched} / {total} (files whose matched rule is the labelled one)");
    assert!(
        failures.is_empty(),
        "labelled matrix broken:\n{}",
        failures.join("\n")
    );
    assert_eq!(matched, total);
    let _ = std::fs::remove_dir_all(&root);
}
