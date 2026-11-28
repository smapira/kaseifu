//! v0.16.0 scatter filename strategy tests.
//!
//! Every fixture is a synthetic corpus under Cargo's per-target temporary
//! directory. No real TREC text, no real archive, no Spotlight and no network
//! are used.

use std::path::{Path, PathBuf};
use std::process::Command;

use kaseifu::benchmark::Workspace;
use kaseifu::benchmark::scatter::{
    FILENAME_DOCNO, FILENAME_OPAQUE, FILENAME_STRATEGY, FILENAME_STRATEGY_DOCNO, STRATEGY_FLAT,
    STRATEGY_UNIFORM, ScatterManifest, scatter, scatter_with_filename, verify_scatter,
};

/// Isolated scratch directory per test, removed on drop.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "v016-{}-{}-{:?}",
            std::process::id(),
            name,
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch root");
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A TREC-like document whose <DOCNO> tag carries the document id.
fn write_trec_doc(path: &Path, docno: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let text =
        format!("<DOC>\n<DOCNO>{docno}</DOCNO>\n<TEXT>\n{docno} synthetic body\n</TEXT>\n</DOC>\n");
    std::fs::write(path, text).unwrap();
}

fn build_source(scratch: &Scratch) -> PathBuf {
    let source = scratch.path("source");
    for (file, docno) in [
        ("FT-1.txt", "FT-1"),
        ("FT-2.txt", "FT-2"),
        ("FR94-1.txt", "FR94-1"),
        ("FBIS3-1.txt", "FBIS3-1"),
        ("LA-1.txt", "LA-1"),
    ] {
        write_trec_doc(&source.join(file), docno);
    }
    source
}

fn scatter_into(
    scratch: &Scratch,
    workspace_name: &str,
    source: &Path,
    strategy: &str,
    seed: u64,
    directories: usize,
    filename: &str,
) -> ScatterManifest {
    let workspace = Workspace::from_root(scratch.path(workspace_name));
    scatter_with_filename(
        &workspace,
        source,
        strategy,
        seed,
        directories,
        filename,
        &[],
    )
    .expect("scatter runs")
}

fn directory_of(relative_path: &str) -> String {
    Path::new(relative_path)
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn file_stem(relative_path: &str) -> &str {
    Path::new(relative_path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .expect("utf-8 file stem")
}

fn find_file<'a>(manifest: &'a ScatterManifest, doc_id: &str) -> &'a str {
    &manifest
        .files
        .iter()
        .find(|file| file.doc_id == doc_id)
        .unwrap_or_else(|| panic!("missing {doc_id}"))
        .relative_path
}

// ---------------------------------------------------------------------------
// Defaults and docno names
// ---------------------------------------------------------------------------

#[test]
fn v016_default_scatter_stays_opaque() {
    let scratch = Scratch::new("default");
    let source = build_source(&scratch);
    let workspace = Workspace::from_root(scratch.path("ws"));
    let manifest = scatter(&workspace, &source, STRATEGY_FLAT, 42, 4, &[]).expect("scatter runs");

    assert_eq!(manifest.filename_strategy, FILENAME_STRATEGY);
    assert_eq!(manifest.strategy, STRATEGY_FLAT);
    for file in &manifest.files {
        assert!(file.relative_path.ends_with(".txt"));
        assert_ne!(file_stem(&file.relative_path), file.doc_id);
    }
    let report = verify_scatter(&manifest).expect("verify runs");
    assert!(report.ok(), "{report:?}");
    assert!(report.filename_mismatch.is_empty());
}

#[test]
fn v016_docno_names_equal_document_ids_in_flat_and_uniform() {
    let scratch = Scratch::new("docno-names");
    let source = build_source(&scratch);

    for (index, strategy) in [STRATEGY_FLAT, STRATEGY_UNIFORM].iter().enumerate() {
        let manifest = scatter_into(
            &scratch,
            &format!("ws-docno-{index}"),
            &source,
            strategy,
            42,
            4,
            FILENAME_DOCNO,
        );
        assert_eq!(manifest.filename_strategy, FILENAME_STRATEGY_DOCNO);
        for file in &manifest.files {
            assert!(file.relative_path.ends_with(".txt"));
            assert_eq!(file_stem(&file.relative_path), file.doc_id);
        }
        let report = verify_scatter(&manifest).expect("verify runs");
        assert!(report.ok(), "{report:?}");
        assert!(report.filename_mismatch.is_empty());
    }
}

// ---------------------------------------------------------------------------
// A/C and B/D differ only by name
// ---------------------------------------------------------------------------

#[test]
fn v016_filename_strategy_changes_only_the_name() {
    let scratch = Scratch::new("placement");
    let source = build_source(&scratch);
    let seed = 42;
    let directories = 4;

    let a = scatter_into(
        &scratch,
        "cond-a",
        &source,
        STRATEGY_FLAT,
        seed,
        1,
        FILENAME_DOCNO,
    );
    let b = scatter_into(
        &scratch,
        "cond-b",
        &source,
        STRATEGY_UNIFORM,
        seed,
        directories,
        FILENAME_DOCNO,
    );
    let c = scatter_into(
        &scratch,
        "cond-c",
        &source,
        STRATEGY_FLAT,
        seed,
        1,
        FILENAME_OPAQUE,
    );
    let d = scatter_into(
        &scratch,
        "cond-d",
        &source,
        STRATEGY_UNIFORM,
        seed,
        directories,
        FILENAME_OPAQUE,
    );

    assert_eq!(a.filename_strategy, FILENAME_STRATEGY_DOCNO);
    assert_eq!(c.filename_strategy, FILENAME_STRATEGY);
    assert_eq!(b.filename_strategy, FILENAME_STRATEGY_DOCNO);
    assert_eq!(d.filename_strategy, FILENAME_STRATEGY);
    assert_eq!(a.directory_count, 1);
    assert_eq!(b.directory_count, directories);
    assert_eq!(a.total_bytes, c.total_bytes);
    assert_eq!(b.total_bytes, d.total_bytes);
    assert_ne!(a.tree_sha256, c.tree_sha256, "the opaque names differ");
    assert_ne!(b.tree_sha256, d.tree_sha256, "the opaque names differ");
    assert!(
        b.files
            .iter()
            .any(|file| !directory_of(&file.relative_path).is_empty()),
        "uniform placement must use a directory"
    );

    for file in &a.files {
        let a_path = find_file(&a, &file.doc_id);
        let b_path = find_file(&b, &file.doc_id);
        let c_path = find_file(&c, &file.doc_id);
        let d_path = find_file(&d, &file.doc_id);
        assert_eq!(
            directory_of(a_path),
            directory_of(c_path),
            "A and C share placement"
        );
        assert_eq!(
            directory_of(b_path),
            directory_of(d_path),
            "B and D share placement"
        );
        assert_ne!(a_path, c_path, "A and C must not share names");
        assert_ne!(b_path, d_path, "B and D must not share names");

        let c_file = c
            .files
            .iter()
            .find(|item| item.doc_id == file.doc_id)
            .unwrap();
        let b_file = b
            .files
            .iter()
            .find(|item| item.doc_id == file.doc_id)
            .unwrap();
        let d_file = d
            .files
            .iter()
            .find(|item| item.doc_id == file.doc_id)
            .unwrap();
        assert_eq!(
            file.sha256, c_file.sha256,
            "content is copied byte for byte"
        );
        assert_eq!(file.bytes, c_file.bytes);
        assert_eq!(
            b_file.sha256, d_file.sha256,
            "content is copied byte for byte"
        );
        assert_eq!(b_file.bytes, d_file.bytes);
    }
}

#[test]
fn v016_repeated_scatter_is_identical_in_a_fresh_workspace() {
    let scratch = Scratch::new("repeat");
    let source = build_source(&scratch);
    let cases = [
        (STRATEGY_FLAT, FILENAME_DOCNO),
        (STRATEGY_UNIFORM, FILENAME_DOCNO),
        (STRATEGY_FLAT, FILENAME_OPAQUE),
        (STRATEGY_UNIFORM, FILENAME_OPAQUE),
    ];
    for (index, (strategy, filename)) in cases.iter().enumerate() {
        let first = scatter_into(
            &scratch,
            &format!("repeat-{index}-a"),
            &source,
            strategy,
            42,
            3,
            filename,
        );
        let second = scatter_into(
            &scratch,
            &format!("repeat-{index}-b"),
            &source,
            strategy,
            42,
            3,
            filename,
        );
        let first_paths: Vec<&str> = first
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect();
        let second_paths: Vec<&str> = second
            .files
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect();
        assert_eq!(first_paths, second_paths, "{strategy}/{filename}");
        assert_eq!(
            first.tree_sha256, second.tree_sha256,
            "{strategy}/{filename}"
        );
        assert_eq!(first.total_bytes, second.total_bytes);
    }
}

// ---------------------------------------------------------------------------
// Unsafe ids and collisions fail before the scattered root exists
// ---------------------------------------------------------------------------

fn source_with_doc(scratch: &Scratch, name: &str, docno: &str) -> PathBuf {
    let source = scratch.path(name);
    std::fs::create_dir_all(&source).unwrap();
    write_trec_doc(&source.join("doc.txt"), docno);
    source
}

#[test]
fn v016_unsafe_docnos_leave_no_scattered_root() {
    let scratch = Scratch::new("unsafe");
    let long_id = "A".repeat(252);
    let cases = [
        "../evil",
        "A/B",
        r"A\B",
        "A:B",
        ".hidden",
        "..",
        "A\u{1}B",
        long_id.as_str(),
    ];
    for (index, docno) in cases.iter().enumerate() {
        let source = source_with_doc(&scratch, &format!("unsafe-source-{index}"), docno);
        let workspace = Workspace::from_root(scratch.path(&format!("unsafe-ws-{index}")));
        let error = scatter_with_filename(
            &workspace,
            &source,
            STRATEGY_FLAT,
            42,
            1,
            FILENAME_DOCNO,
            &[],
        )
        .expect_err("unsafe docno must fail");
        assert!(error.to_string().contains("unsafe docno"), "{error}");
        assert!(
            !workspace.scattered_dir().exists(),
            "no scattered root may exist for {docno:?}"
        );
    }
}

#[test]
fn v016_case_insensitive_collision_fails_before_the_root() {
    let scratch = Scratch::new("collision");
    let source = scratch.path("collision-source");
    std::fs::create_dir_all(&source).unwrap();
    write_trec_doc(&source.join("a.txt"), "ABC-1");
    write_trec_doc(&source.join("b.txt"), "abc-1");
    let workspace = Workspace::from_root(scratch.path("collision-ws"));

    let error = scatter_with_filename(
        &workspace,
        &source,
        STRATEGY_FLAT,
        42,
        1,
        FILENAME_DOCNO,
        &[],
    )
    .expect_err("case collision must fail");
    let message = error.to_string();
    assert!(message.contains("ABC-1"), "{message}");
    assert!(message.contains("abc-1"), "{message}");
    assert!(!workspace.scattered_dir().exists());
}

#[test]
fn v016_unknown_filename_and_strategy_leave_no_root() {
    let scratch = Scratch::new("unknown");
    let source = build_source(&scratch);

    let workspace = Workspace::from_root(scratch.path("unknown-filename-ws"));
    let error = scatter_with_filename(&workspace, &source, STRATEGY_FLAT, 42, 1, "bogus", &[])
        .expect_err("unknown filename strategy must fail");
    assert!(error.to_string().contains("unknown filename strategy"));
    assert!(!workspace.scattered_dir().exists());

    let workspace = Workspace::from_root(scratch.path("unknown-strategy-ws"));
    let error = scatter_with_filename(&workspace, &source, "bogus", 42, 1, FILENAME_OPAQUE, &[])
        .expect_err("unknown scatter strategy must fail");
    assert!(error.to_string().contains("unknown scatter strategy"));
    assert!(!workspace.scattered_dir().exists());
}

// ---------------------------------------------------------------------------
// verify-scatter
// ---------------------------------------------------------------------------

#[test]
fn v016_verify_scatter_checks_the_filename_strategy() {
    let scratch = Scratch::new("verify");
    let source = build_source(&scratch);
    let docno = scatter_into(
        &scratch,
        "verify-docno",
        &source,
        STRATEGY_FLAT,
        42,
        1,
        FILENAME_DOCNO,
    );
    let opaque = scatter_into(
        &scratch,
        "verify-opaque",
        &source,
        STRATEGY_UNIFORM,
        42,
        3,
        FILENAME_OPAQUE,
    );

    assert!(verify_scatter(&docno).unwrap().ok());
    assert!(verify_scatter(&opaque).unwrap().ok());

    let mut mutated = opaque.clone();
    mutated.filename_strategy = FILENAME_STRATEGY_DOCNO.to_string();
    let report = verify_scatter(&mutated).expect("verify runs");
    assert_eq!(report.filename_mismatch.len(), mutated.files.len());
    assert!(!report.ok());

    let mut alias = docno.clone();
    alias.filename_strategy = FILENAME_OPAQUE.to_string();
    assert!(verify_scatter(&alias).unwrap().ok());

    let mut opaque_alias = docno.clone();
    opaque_alias.filename_strategy = FILENAME_STRATEGY.to_string();
    assert!(verify_scatter(&opaque_alias).unwrap().ok());

    let mut unknown = opaque.clone();
    unknown.filename_strategy = "bogus".to_string();
    assert!(verify_scatter(&unknown).is_err());
}

// ---------------------------------------------------------------------------
// CLI help and validation
// ---------------------------------------------------------------------------

#[test]
fn v016_cli_documents_filename_and_rejects_bogus() {
    let scratch = Scratch::new("cli");
    let workspace = scratch.path("help-ws");
    let binary = env!("CARGO_BIN_EXE_kaseifu-bench");

    let help = Command::new(binary)
        .arg("--workspace")
        .arg(&workspace)
        .args(["scatter", "--help"])
        .output()
        .expect("kaseifu-bench runs");
    assert!(
        help.status.success(),
        "{}",
        String::from_utf8_lossy(&help.stderr)
    );
    let help_text = String::from_utf8_lossy(&help.stdout);
    for needle in ["--filename", "docno", "opaque", "[default: opaque]"] {
        assert!(
            help_text.contains(needle),
            "missing {needle} in {help_text}"
        );
    }
    assert!(!workspace.exists(), "--help must not create the workspace");

    let bogus = Command::new(binary)
        .arg("--workspace")
        .arg(&workspace)
        .args(["scatter", "--filename", "bogus"])
        .output()
        .expect("kaseifu-bench runs");
    assert_eq!(bogus.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&bogus.stdout);
    assert!(stdout.contains("FAIL filename: bogus"), "{stdout}");
    assert!(stdout.contains("expected docno or opaque"), "{stdout}");
    assert!(
        !workspace.exists(),
        "validation must happen before ensure_layout"
    );
}

#[test]
fn v016_cli_scatter_docno_end_to_end() {
    let scratch = Scratch::new("cli-e2e");
    let source = build_source(&scratch);
    let workspace = scratch.path("e2e-ws");
    let binary = env!("CARGO_BIN_EXE_kaseifu-bench");

    let run = Command::new(binary)
        .arg("--workspace")
        .arg(&workspace)
        .args(["scatter", "--source"])
        .arg(&source)
        .args(["--strategy", "flat", "--filename", "docno"])
        .output()
        .expect("kaseifu-bench runs");
    assert!(
        run.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    let manifest_path = workspace
        .join("workspace")
        .join("manifests")
        .join("scattering.json");
    let manifest: ScatterManifest =
        kaseifu::benchmark::read_json(&manifest_path).expect("manifest is readable");
    assert_eq!(manifest.filename_strategy, FILENAME_STRATEGY_DOCNO);
    for file in &manifest.files {
        assert!(file.relative_path.ends_with(".txt"));
        assert_eq!(file_stem(&file.relative_path), file.doc_id);
    }

    let verify = Command::new(binary)
        .arg("--workspace")
        .arg(&workspace)
        .arg("verify-scatter")
        .output()
        .expect("kaseifu-bench runs");
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stdout)
    );
    let verify_text = String::from_utf8_lossy(&verify.stdout);
    assert!(verify_text.contains("filename 0"), "{verify_text}");
}
