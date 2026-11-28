//! v0.16.0 issue #29: a run that scans a standard folder itself files the files
//! that sit directly in it.
//!
//! The already-filed test used to ask about the kind root (`~/Downloads`), so
//! every file directly under it counted as already in the destination. On a real
//! `~/Downloads` that left four zips unmoved even though `~/Downloads/zip`
//! existed, and the same shape made `cluster ~/Documents` and `cluster
//! ~/Pictures` no-ops. The test now asks about the folder the file would land in
//! (`R/<extension>`, or `R` itself when nothing types it).
//!
//! Sandboxes live under `target/` and set `HOME` to a fixture, never the real home
//! directory: `is_excluded_destination` refuses `/var`, and a test must not look at
//! the developer's own `~/Downloads`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v124-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kaseifu"))
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("KASEIFU_KEY_SOURCE", "env")
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env("NO_COLOR", "1")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_ENDPOINT")
        .env_remove("JEV_API_KEY")
        .env_remove("KASEIFU_DEBUG")
        .output()
        .expect("run kaseifu")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn json_of(output: &Output) -> serde_json::Value {
    serde_json::from_str(&stdout_of(output)).expect("one json document")
}

/// A home with the folders the fixture needs, and a `Downloads` the test scans.
fn home_with_downloads(root: &Path) -> (PathBuf, PathBuf) {
    let home = root.join("home");
    let downloads = home.join("Downloads");
    std::fs::create_dir_all(&downloads).expect("Downloads");
    (home, downloads)
}

fn already_in_destination(json: &serde_json::Value) -> Vec<String> {
    json["cluster"]["already_in_destination"]
        .as_array()
        .expect("already_in_destination")
        .iter()
        .map(|path| path.as_str().expect("path").to_string())
        .collect()
}

fn zip_group(json: &serde_json::Value) -> &serde_json::Value {
    json["cluster"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .find(|group| group["extension"].as_str() == Some("zip"))
        .expect("a zip group")
}

/// Acceptance 1: a zip directly in `~/Downloads` moves into the existing
/// `~/Downloads/zip`.
#[test]
fn v124_a_zip_directly_in_downloads_is_filed_into_the_zip_folder() {
    let root = sandbox("downloads");
    let (home, downloads) = home_with_downloads(&root);
    std::fs::create_dir_all(downloads.join("zip")).expect("Downloads/zip");
    std::fs::write(downloads.join("bulk_wPwpGO.zip"), b"x").expect("zip");

    let dry = run(
        &home,
        &["cluster", &downloads.to_string_lossy(), "--format", "json"],
    );
    assert!(dry.status.success(), "stderr: {}", stderr_of(&dry));
    let json = json_of(&dry);
    assert_eq!(json["cluster"]["destination_mode"], "default_dirs");
    assert!(
        already_in_destination(&json).is_empty(),
        "a file at the kind root is not yet in its type folder: {json}"
    );
    assert_eq!(
        zip_group(&json)["directory"].as_str(),
        Some(downloads.join("zip").to_string_lossy().as_ref()),
        "{json}"
    );
    assert_eq!(zip_group(&json)["file_count"], 1);

    let executed = run(
        &home,
        &["cluster", &downloads.to_string_lossy(), "--execute"],
    );
    assert!(
        executed.status.success(),
        "stderr: {}",
        stderr_of(&executed)
    );
    assert!(
        downloads.join("zip/bulk_wPwpGO.zip").is_file(),
        "the zip moved into the type folder"
    );
    assert!(!downloads.join("bulk_wPwpGO.zip").exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// Acceptance 2: a zip already inside `~/Downloads/zip` stays there.
#[test]
fn v124_a_zip_already_in_the_type_folder_is_left_alone() {
    let root = sandbox("placed");
    let (home, downloads) = home_with_downloads(&root);
    std::fs::create_dir_all(downloads.join("zip")).expect("Downloads/zip");
    std::fs::write(downloads.join("zip/old.zip"), b"x").expect("zip");
    std::fs::write(downloads.join("bulk_wPwpGO.zip"), b"x").expect("zip");

    let output = run(
        &home,
        &[
            "cluster",
            &downloads.to_string_lossy(),
            "--recursive",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);
    assert_eq!(
        already_in_destination(&json),
        vec![downloads.join("zip/old.zip").to_string_lossy().to_string()],
        "the zip inside the type folder is already filed: {json}"
    );
    assert_eq!(zip_group(&json)["file_count"], 1, "{json}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Acceptance 3: `~/Documents` itself files a markdown note into `~/Documents/md`
/// when that folder exists.
#[test]
fn v124_a_note_directly_in_documents_is_filed_into_the_md_folder() {
    let root = sandbox("documents");
    let home = root.join("home");
    let documents = home.join("Documents");
    std::fs::create_dir_all(documents.join("md")).expect("Documents/md");
    std::fs::write(documents.join("cannabis-note-1.md"), b"x").expect("note");
    std::fs::write(documents.join("cannabis-note-2.md"), b"x").expect("note");

    let output = run(
        &home,
        &["cluster", &documents.to_string_lossy(), "--format", "json"],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);
    assert!(already_in_destination(&json).is_empty(), "{json}");
    let md = json["cluster"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .find(|group| group["extension"].as_str() == Some("md"))
        .expect("a md group");
    assert_eq!(md["file_count"], 2);
    assert_eq!(
        md["directory"].as_str(),
        Some(documents.join("md").to_string_lossy().as_ref())
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Without the type folder the file has nowhere to go but the kind root it is
/// already in, so it stays put - the pre-#29 answer for that case still holds.
#[test]
fn v124_without_the_type_folder_a_file_at_the_kind_root_stays_put() {
    let root = sandbox("no-type-folder");
    let (home, downloads) = home_with_downloads(&root);
    std::fs::write(downloads.join("folder.zip"), b"x").expect("zip");

    let output = run(
        &home,
        &["cluster", &downloads.to_string_lossy(), "--format", "json"],
    );
    let json = json_of(&output);
    assert_eq!(
        already_in_destination(&json),
        vec![downloads.join("folder.zip").to_string_lossy().to_string()],
        "{json}"
    );
    assert!(
        json["cluster"]["groups"]
            .as_array()
            .expect("groups")
            .is_empty(),
        "nothing is planned: {json}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// `--create-dir` builds `~/Downloads/zip` and takes the same route: the file at
/// the kind root is not treated as already filed.
#[test]
fn v124_create_dir_starts_from_the_downloads_kind_root() {
    let root = sandbox("create-dir");
    let (home, downloads) = home_with_downloads(&root);
    std::fs::write(downloads.join("bulk_wPwpGO.zip"), b"x").expect("zip");
    std::fs::write(downloads.join("bulk_wPwpGO2.zip"), b"x").expect("zip");

    let dry = run(
        &home,
        &[
            "cluster",
            &downloads.to_string_lossy(),
            "--create-dir",
            "--format",
            "json",
        ],
    );
    assert!(dry.status.success(), "stderr: {}", stderr_of(&dry));
    let json = json_of(&dry);
    assert!(already_in_destination(&json).is_empty(), "{json}");
    assert_eq!(zip_group(&json)["file_count"], 2);
    assert_eq!(
        zip_group(&json)["directory"].as_str(),
        Some(downloads.join("zip").to_string_lossy().as_ref())
    );
    let _ = std::fs::remove_dir_all(&root);
}
