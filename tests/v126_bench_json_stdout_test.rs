//! v126 benchmark stdout discipline (issue #34).
//!
//! `--format json` promises that stdout is exactly one JSON document, so no
//! diagnostic may reach it: `kaseifu-bench run ... --format json | jq` has to
//! work. The run-path diagnostics now go through one channel that chooses the
//! stream from the format, and these tests pin the observable half of that in a
//! real process: stdout stays empty when a run stops before producing its
//! document, while the same message is visible on stderr.
//!
//! A fruitful run (with a D2D manifest, scatter tree and qrels) is covered by
//! the in-process CLI tests that build the fixture; this file covers what a
//! process-level test can reach without one.

use std::path::Path;
use std::process::{Command as ProcessCommand, Output};

/// Run the benchmark binary with an isolated workspace that holds nothing.
fn run(workspace: &Path, args: &[&str]) -> Output {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu-bench"));
    command
        .current_dir(workspace)
        .env_remove("KASEIFU_DEBUG")
        .args(["--workspace", &workspace.to_string_lossy()])
        .args(args);
    command.output().expect("kaseifu-bench runs")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn empty_workspace(tag: &str) -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v126-json-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

/// Acceptance: stdout is not polluted when a run stops early. In JSON mode the
/// message belongs to stderr and stdout stays empty, so a caller that pipes
/// stdout into a JSON parser never sees half a document plus prose.
#[test]
fn v126_run_json_keeps_stdout_clean_when_the_run_stops_early() {
    let workspace = empty_workspace("stop");

    let json = run(&workspace, &["run", "--system", "bm25", "--format", "json"]);
    assert!(!json.status.success(), "a run without inputs must fail");
    assert!(
        stdout_of(&json).is_empty(),
        "stdout must stay empty in json mode, got:\n{}",
        stdout_of(&json)
    );
    assert!(
        !stderr_of(&json).is_empty(),
        "the failure has to be reported somewhere"
    );

    let _ = std::fs::remove_dir_all(&workspace);
}

/// The text mode keeps reporting the same facts, so the change is confined to
/// the JSON format and existing usage does not break.
#[test]
fn v126_run_text_still_reports_what_happened() {
    let workspace = empty_workspace("text");

    let text = run(&workspace, &["run", "--system", "bm25"]);
    assert!(!text.status.success(), "a run without inputs must fail");
    assert!(
        stderr_of(&text).contains("no manifest"),
        "text mode still says what happened:\nstderr: {}",
        stderr_of(&text)
    );

    let _ = std::fs::remove_dir_all(&workspace);
}

/// A Jev dry run in JSON mode without a candidate sidecar is refused by the
/// diagnostic channel, not on stdout.
#[test]
fn v126_a_refused_jev_run_writes_nothing_to_stdout_in_json_mode() {
    let workspace = empty_workspace("jev");

    let output = run(
        &workspace,
        &[
            "run",
            "--system",
            "jev",
            "--jev-dry-run",
            "--format",
            "json",
        ],
    );
    assert!(!output.status.success(), "dry run without a sidecar fails");
    assert!(
        stdout_of(&output).is_empty(),
        "no prose on stdout in json mode:\n{}",
        stdout_of(&output)
    );

    let _ = std::fs::remove_dir_all(&workspace);
}
