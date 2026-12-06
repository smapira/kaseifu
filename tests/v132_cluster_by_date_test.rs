//! v0.16.0 issue #50: `kaseifu cluster --by-date`.
//!
//! The mode is opt-in and files by date instead of by name and type: every
//! member goes into `<base>/YYYY-MM-DD` - one folder per day, one level below
//! the base (issue #61) - the date being the file's own
//! modification time (its creation time when that is unusable) as a local
//! calendar day. Without the flag, `cluster` is unchanged, which the first test
//! here pins together with the existing v122/v123/v124 suites.
//!
//! The fixtures set the timestamp with `File::set_modified`, so every expected
//! folder is a fixed string: no test reads the clock to build an expectation
//! (the only exception is the midnight case, which cannot be built in a zone
//! whose DST starts at midnight and says so where it skips).
//!
//! Sandboxes live under `target/`, never under the system temp directory:
//! `is_excluded_destination` refuses anything under `/var`. The journal lives in
//! the sandbox `HOME`, so no test touches the developer's own history.

use chrono::{Local, LocalResult, NaiveDate, NaiveTime, TimeZone};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::SystemTime;

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v132-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn home_of(root: &Path) -> PathBuf {
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("home");
    home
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

/// One local wall-clock time as the instant a filesystem stores.
///
/// `None` only when the zone skips that wall clock (a DST gap).
fn local_instant(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<SystemTime> {
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
    match Local.from_local_datetime(&date.and_time(time)) {
        LocalResult::Single(local) => Some(SystemTime::from(local)),
        LocalResult::Ambiguous(earliest, _) => Some(SystemTime::from(earliest)),
        LocalResult::None => None,
    }
}

/// The instant of a local wall-clock time this test insists the zone has.
fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> SystemTime {
    local_instant(year, month, day, hour, minute).expect("the zone has this wall clock")
}

/// Write one member with a fixed modification time.
fn write_at(path: &Path, bytes: &[u8], when: SystemTime) {
    std::fs::write(path, bytes).expect("write");
    File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(when)
        .expect("set mtime");
}

/// A flat folder of three days and two kinds, all timestamps fixed.
fn fixture(root: &Path) -> PathBuf {
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    write_at(
        &dir.join("first-photo.png"),
        b"png-1",
        at(2026, 11, 9, 9, 15),
    );
    write_at(
        &dir.join("second-photo.png"),
        b"png-2",
        at(2026, 11, 9, 21, 45),
    );
    write_at(&dir.join("note.md"), b"note", at(2026, 11, 10, 12, 0));
    dir
}

/// The names of the entries directly in `dir`, sorted.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    names.sort();
    names
}

fn journal_file(home: &Path) -> PathBuf {
    home.join("Library/Application Support/kaseifu/journal.sqlite")
}

/// Every `destination` of every assignment, in report order.
fn destinations(json: &serde_json::Value) -> Vec<String> {
    json["cluster"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .flat_map(|group| {
            group["assignments"]
                .as_array()
                .expect("assignments")
                .iter()
                .map(|assignment| {
                    assignment["destination"]
                        .as_str()
                        .expect("destination")
                        .to_string()
                })
        })
        .collect()
}

#[test]
fn v132_without_the_flag_the_run_is_unchanged_and_makes_no_date_folder() {
    let root = sandbox("default");
    let home = home_of(&root);
    // The standard folders a default run files into already exist.
    std::fs::create_dir_all(home.join("Pictures")).expect("Pictures");
    std::fs::create_dir_all(home.join("Documents")).expect("Documents");
    let dir = fixture(&root);
    let before = entries(&dir);

    let output = run(
        &home,
        &["cluster", &dir.to_string_lossy(), "--format", "json"],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);

    // The keys this command had before #50, with their old meanings.
    for key in [
        "directory",
        "destination_mode",
        "destination_base",
        "creates_directory",
        "executed",
        "groups",
        "ungrouped",
        "already_in_destination",
        "directories_left_alone",
        "skipped",
        "naming",
        "batch_id",
    ] {
        assert!(json["cluster"].get(key).is_some(), "missing {key}");
    }
    assert_eq!(json["cluster"]["by_date"], false);
    assert_eq!(json["cluster"]["creates_directory"], false);
    assert_eq!(json["cluster"]["executed"], false);
    assert!(
        json["cluster"]["undated"]
            .as_array()
            .expect("undated")
            .is_empty()
    );
    // No group is a date bucket, and no folder was made.
    for group in json["cluster"]["groups"].as_array().expect("groups") {
        assert!(group["date"].is_null(), "{group}");
    }
    assert_eq!(entries(&dir), before, "a default run changes nothing");
    assert!(
        !journal_file(&home).exists(),
        "a preview must not write the journal"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_the_help_says_what_the_mode_does_and_that_the_default_is_unchanged() {
    let root = sandbox("help");
    let home = home_of(&root);

    let output = run(&home, &["cluster", "--help"]);
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let help = stdout_of(&output);

    assert!(help.contains("--by-date"), "{help}");
    assert!(
        help.contains("opt-in"),
        "the help has to say the mode is opt-in: {help}"
    );
    assert!(
        help.contains("clustering is") && help.contains("unchanged"),
        "the help has to say the default is unchanged: {help}"
    );
    assert!(
        help.contains("YYYY-MM-DD") && help.contains("undated"),
        "the help has to say the folder shape and the fallback: {help}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_a_preview_plans_the_folders_and_creates_and_journals_nothing() {
    let root = sandbox("preview");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    let before = entries(&dir);

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let text = stdout_of(&output);

    // Each date folder as an absolute path, and each file's move.
    assert!(
        text.contains(&format!(
            "2026-11-09 -> {}",
            archive.join("2026-11-09").display()
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "create directory: {}",
            archive.join("2026-11-09").display()
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "first-photo.png -> {}",
            archive.join("2026-11-09/first-photo.png").display()
        )),
        "{text}"
    );
    assert!(text.contains("naming: date"), "{text}");
    assert!(text.contains("mode: dry-run"), "{text}");

    // Nothing was created, nothing moved, nothing journaled.
    assert!(!archive.exists(), "a preview created {}", archive.display());
    assert_eq!(entries(&dir), before, "a preview moved something");
    assert!(
        !journal_file(&home).exists(),
        "a preview must not write the journal"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_two_previews_of_the_same_fixture_agree_exactly() {
    let root = sandbox("deterministic");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    let args = [
        "cluster",
        &dir.to_string_lossy(),
        "--by-date",
        "--to",
        &archive.to_string_lossy(),
        "--format",
        "json",
    ];

    let first = run(&home, &args);
    let second = run(&home, &args);

    assert!(first.status.success(), "stderr: {}", stderr_of(&first));
    // Byte-identical plans: the two files of 2026-11-09 share one bucket and
    // keep their order, and no folder name depends on time or randomness.
    assert_eq!(stdout_of(&first), stdout_of(&second));
    let json = json_of(&first);
    let labels: Vec<String> = json["cluster"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|group| group["date"].as_str().expect("date").to_string())
        .collect();
    assert_eq!(labels, vec!["2026-11-09", "2026-11-10"]);
    let first_group = &json["cluster"]["groups"][0];
    assert_eq!(first_group["file_count"], 2, "{first_group}");
    assert_eq!(
        first_group["directory"].as_str().expect("directory"),
        archive.join("2026-11-09").to_string_lossy()
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_an_existing_date_folder_is_reused_at_the_same_path() {
    let root = sandbox("reuse");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    let existing = archive.join("2026-11-09");
    std::fs::create_dir_all(&existing).expect("existing date folder");
    std::fs::write(existing.join("already-here.txt"), b"keep").expect("keep");

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);

    // The same deterministic path - no `2026-11-09 (2)` sibling - and the
    // folder is not announced as something to create.
    let group = json["cluster"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .find(|group| group["date"] == "2026-11-09")
        .expect("the 2026-11-09 bucket");
    assert_eq!(
        group["directory"].as_str().expect("directory"),
        existing.to_string_lossy()
    );
    let create: Vec<String> = group["create_directories"]
        .as_array()
        .expect("create_directories")
        .iter()
        .map(|path| path.as_str().expect("path").to_string())
        .collect();
    assert!(
        !create.iter().any(|path| path.ends_with("2026-11-09")),
        "an existing date folder is reused: {create:?}"
    );
    assert_eq!(
        entries(&archive),
        vec!["2026-11-09"],
        "no sibling was planned"
    );
    assert!(existing.join("already-here.txt").is_file());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_a_day_is_one_folder_one_level_below_the_base() {
    let root = sandbox("one-level");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    let path = dir.to_string_lossy().to_string();
    let to = archive.to_string_lossy().to_string();
    let args = [
        "cluster",
        path.as_str(),
        "--by-date",
        "--to",
        to.as_str(),
        "--format",
        "json",
    ];

    let mut execute = args.to_vec();
    execute.push("--execute");
    let output = run(&home, &execute);
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));

    // Issue #61: one folder per day, directly below the base - not a
    // `2026/11/09` subtree that turns one day into three levels.
    assert_eq!(entries(&archive), vec!["2026-11-09", "2026-11-10"]);
    assert!(archive.join("2026-11-09/first-photo.png").is_file());
    assert!(archive.join("2026-11-09/second-photo.png").is_file());
    assert!(archive.join("2026-11-10/note.md").is_file());

    // The label, the folder and the planned destination are the same string on
    // one level.
    let json = json_of(&output);
    let groups = json["cluster"]["groups"].as_array().expect("groups");
    assert_eq!(groups.len(), 2, "{json}");
    for group in groups {
        let label = group["date"].as_str().expect("date");
        let directory = PathBuf::from(group["directory"].as_str().expect("directory"));
        assert_eq!(directory, archive.join(label), "{group}");
        assert_eq!(
            directory.parent(),
            Some(archive.as_path()),
            "a date folder is one level below the base: {group}"
        );
    }

    // Running again over the same files reuses the same folders: no second
    // folder for a day is created (no `2026-11-09 (2)`), and a taken name is
    // refused rather than overwritten.
    write_at(
        &dir.join("first-photo.png"),
        b"png-1",
        at(2026, 11, 9, 9, 15),
    );
    write_at(
        &dir.join("second-photo.png"),
        b"png-2",
        at(2026, 11, 9, 21, 45),
    );
    write_at(&dir.join("note.md"), b"note", at(2026, 11, 10, 12, 0));
    let again = run(&home, &args);
    assert!(again.status.success(), "stderr: {}", stderr_of(&again));
    let json = json_of(&again);
    for group in json["cluster"]["groups"].as_array().expect("groups") {
        assert_eq!(
            group["create_directories"]
                .as_array()
                .expect("create_directories")
                .len(),
            0,
            "a second run would create a folder: {group}"
        );
        assert_eq!(
            PathBuf::from(group["directory"].as_str().expect("directory")),
            archive.join(group["date"].as_str().expect("date")),
            "{group}"
        );
    }
    assert_eq!(
        entries(&archive),
        vec!["2026-11-09", "2026-11-10"],
        "a second run made a folder"
    );
    assert_eq!(
        std::fs::read(archive.join("2026-11-09/first-photo.png")).expect("read"),
        b"png-1",
        "a preview overwrote the filed file"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_a_file_already_in_its_date_folder_is_not_moved() {
    let root = sandbox("already-in-date-folder");
    let home = home_of(&root);
    let archive = root.join("archive");
    // The scanned directory is the date folder itself, so every member is
    // already where this mode would put it.
    let day = archive.join("2026-11-09");
    std::fs::create_dir_all(&day).expect("date folder");
    write_at(&day.join("photo.png"), b"png", at(2026, 11, 9, 10, 0));
    write_at(&day.join("note.md"), b"md", at(2026, 11, 9, 11, 0));
    let path = day.to_string_lossy().to_string();
    let to = archive.to_string_lossy().to_string();
    let args = [
        "cluster",
        path.as_str(),
        "--by-date",
        "--to",
        to.as_str(),
        "--format",
        "json",
    ];

    let output = run(&home, &args);
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);
    assert!(
        json["cluster"]["groups"]
            .as_array()
            .expect("groups")
            .is_empty(),
        "files inside the destination folder were planned again: {json}"
    );
    assert_eq!(
        json["cluster"]["already_in_destination"]
            .as_array()
            .expect("already")
            .len(),
        2,
        "{json}"
    );

    // An execute has nothing to do, says why, and touches neither the files nor
    // the folder.
    let mut execute = args.to_vec();
    execute.push("--execute");
    let execute = run(&home, &execute);
    assert_eq!(
        execute.status.code(),
        Some(1),
        "stdout: {}",
        stdout_of(&execute)
    );
    assert!(
        stderr_of(&execute).contains("already in the destination"),
        "stderr: {}",
        stderr_of(&execute)
    );
    assert_eq!(entries(&day), vec!["note.md", "photo.png"]);
    assert_eq!(entries(&archive), vec!["2026-11-09"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_an_older_nested_date_tree_is_left_alone() {
    let root = sandbox("old-nested-tree");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    // A tree an older release made: `2026/11/09`, three levels. This run only
    // reads the folder it is scanning and creates `YYYY-MM-DD` folders, so the
    // past result is not renamed, restructured or emptied (issue #61).
    let old = archive.join("2026/11/09");
    std::fs::create_dir_all(&old).expect("old tree");
    write_at(&old.join("older.png"), b"old", at(2026, 11, 9, 10, 0));

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--execute",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));

    // The old tree is exactly as it was ...
    assert_eq!(std::fs::read(old.join("older.png")).expect("read"), b"old");
    assert_eq!(entries(&old), vec!["older.png"]);
    // ... and the new folder sits beside `2026`, not inside it.
    assert_eq!(
        entries(&archive),
        vec!["2026", "2026-11-09", "2026-11-10"],
        "the new folders are one level, beside the old tree"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_execute_creates_moves_and_the_counts_match_what_happened() {
    let root = sandbox("execute");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--execute",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);
    let batch = json["cluster"]["batch_id"].as_str().expect("batch id");
    assert!(!batch.is_empty());
    assert_eq!(json["cluster"]["executed"], true);

    // The reported destinations exist and are files.
    let planned = destinations(&json);
    assert_eq!(planned.len(), 3, "{planned:?}");
    for destination in &planned {
        assert!(Path::new(destination).is_file(), "{destination} is missing");
    }
    assert!(archive.join("2026-11-09/first-photo.png").is_file());
    assert!(archive.join("2026-11-09/second-photo.png").is_file());
    assert!(archive.join("2026-11-10/note.md").is_file());
    assert!(entries(&dir).is_empty(), "the flat folder is empty");

    // The counts are what happened: per group, the files on disk.
    for group in json["cluster"]["groups"].as_array().expect("groups") {
        let directory = PathBuf::from(group["directory"].as_str().expect("directory"));
        assert_eq!(
            entries(&directory).len(),
            group["file_count"].as_u64().expect("file_count") as usize,
            "{group}"
        );
        for assignment in group["assignments"].as_array().expect("assignments") {
            assert!(assignment["operation_id"].is_string(), "{assignment}");
            assert!(assignment["error"].is_null(), "{assignment}");
        }
    }

    // One journal batch: `undo --batch` reverses the whole run.
    let undo = run(&home, &["undo", "--batch", batch]);
    assert!(undo.status.success(), "stderr: {}", stderr_of(&undo));
    assert_eq!(
        entries(&dir),
        vec![
            "first-photo.png".to_string(),
            "note.md".to_string(),
            "second-photo.png".to_string()
        ],
        "every file is back"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_a_collision_keeps_the_existing_bytes_and_the_rest_of_the_batch_runs() {
    let root = sandbox("collision");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    let archive = root.join("archive");
    // Two members of one date: one of them is already taken at the destination.
    write_at(&dir.join("taken.png"), b"mine", at(2026, 11, 9, 10, 0));
    write_at(&dir.join("free.png"), b"free", at(2026, 11, 9, 11, 0));
    let date = archive.join("2026-11-09");
    std::fs::create_dir_all(&date).expect("date folder");
    std::fs::write(date.join("taken.png"), b"theirs").expect("taken");

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--execute",
            "--format",
            "json",
        ],
    );
    // The run reports what it could not do and says so in the exit code.
    assert_eq!(
        output.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&output)
    );
    assert!(
        stderr_of(&output).contains("1 file(s) could not be filed"),
        "stderr: {}",
        stderr_of(&output)
    );
    let json = json_of(&output);

    // The existing file's bytes are untouched and the source stayed.
    assert_eq!(
        std::fs::read(date.join("taken.png")).expect("read"),
        b"theirs"
    );
    assert!(dir.join("taken.png").is_file(), "the source left anyway");
    // The rest of the batch ran.
    assert_eq!(std::fs::read(date.join("free.png")).expect("read"), b"free");
    assert!(!dir.join("free.png").exists());

    // The collision is reported per item.
    let errors: Vec<String> = json["cluster"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .flat_map(|group| {
            group["assignments"]
                .as_array()
                .expect("assignments")
                .iter()
                .filter_map(|assignment| {
                    assignment["error"].as_str().map(|error| error.to_string())
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("refusing to overwrite"), "{errors:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_a_regular_file_where_a_date_folder_goes_is_refused() {
    let root = sandbox("file-in-the-way");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    let path = dir.to_string_lossy().to_string();
    let to = archive.to_string_lossy().to_string();
    std::fs::create_dir_all(&archive).expect("archive");
    // The one folder this day needs has to be a folder; a file in its place is
    // refused instead of being replaced.
    std::fs::write(archive.join("2026-11-09"), b"i am a file").expect("blocker");
    let before = entries(&dir);

    for extra in [vec![], vec!["--execute"]] {
        let mut args = vec!["cluster", path.as_str(), "--by-date", "--to", to.as_str()];
        args.extend(extra.iter().copied());
        let output = run(&home, &args);

        assert_eq!(
            output.status.code(),
            Some(1),
            "stderr: {}",
            stderr_of(&output)
        );
        assert!(
            stderr_of(&output).contains("not a directory"),
            "stderr: {}",
            stderr_of(&output)
        );
        assert_eq!(
            std::fs::read(archive.join("2026-11-09")).expect("read"),
            b"i am a file",
            "the blocking file was replaced"
        );
        assert_eq!(entries(&dir), before, "a refusal changes nothing");
    }
    assert_eq!(
        entries(&archive),
        vec!["2026-11-09"],
        "nothing else was created"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_undo_restores_the_moves_and_removes_only_the_created_empty_folders() {
    let root = sandbox("undo");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    let archive = root.join("archive");
    write_at(&dir.join("photo.png"), b"png", at(2026, 11, 9, 10, 0));
    write_at(&dir.join("note.md"), b"note", at(2026, 11, 10, 10, 0));
    // Pre-existing: one folder the run reuses (with its own file) and one it
    // never touches.
    let reused = archive.join("2026-11-09");
    std::fs::create_dir_all(&reused).expect("reused");
    std::fs::write(reused.join("own.txt"), b"own").expect("own");
    let unrelated = archive.join("2019-01-01");
    std::fs::create_dir_all(&unrelated).expect("unrelated");

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--execute",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let batch = json_of(&output)["cluster"]["batch_id"]
        .as_str()
        .expect("batch id")
        .to_string();
    assert!(archive.join("2026-11-10/note.md").is_file());

    let undo = run(&home, &["undo", "--batch", &batch]);
    assert!(undo.status.success(), "stderr: {}", stderr_of(&undo));

    // Every moved file is back, and only the folders this run created are gone.
    assert_eq!(
        entries(&dir),
        vec!["note.md".to_string(), "photo.png".to_string()]
    );
    assert!(
        reused.join("own.txt").is_file(),
        "a reused folder was removed"
    );
    assert!(reused.is_dir(), "a pre-existing folder was removed");
    assert!(unrelated.is_dir(), "an unrelated folder was removed");
    assert!(
        !archive.join("2026-11-10").exists(),
        "a created folder stayed"
    );
    assert!(
        !archive.join("2026-11-10/note.md").exists(),
        "the moved file stayed"
    );
    let text = stdout_of(&undo);
    assert!(text.contains("restored:"), "{text}");
    assert!(text.contains("removed created directory:"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_the_boundaries_land_in_the_documented_folders() {
    let root = sandbox("boundaries");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    let archive = root.join("archive");

    // Year, month, leap day, and the two sides of a midnight.
    write_at(&dir.join("dec31.txt"), b"a", at(2026, 12, 31, 12, 0));
    write_at(&dir.join("jan1.txt"), b"b", at(2027, 1, 1, 12, 0));
    write_at(&dir.join("jan31.txt"), b"c", at(2027, 1, 31, 12, 0));
    write_at(&dir.join("feb1.txt"), b"d", at(2027, 2, 1, 12, 0));
    write_at(&dir.join("leap.txt"), b"e", at(2028, 2, 29, 12, 0));
    write_at(&dir.join("mar1.txt"), b"f", at(2028, 3, 1, 12, 0));
    // A non-leap year has no 29 February: the 28th and the 1st are adjacent.
    write_at(&dir.join("feb28.txt"), b"g", at(2027, 2, 28, 12, 0));
    let midnight = local_instant(2026, 12, 31, 23, 59).zip(local_instant(2027, 1, 1, 0, 1));
    if let Some((late, early)) = midnight {
        write_at(&dir.join("late.txt"), b"h", late);
        write_at(&dir.join("early.txt"), b"i", early);
    }

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);

    let mut expected = vec![
        ("dec31.txt", "2026-12-31"),
        ("jan1.txt", "2027-01-01"),
        ("jan31.txt", "2027-01-31"),
        ("feb1.txt", "2027-02-01"),
        ("leap.txt", "2028-02-29"),
        ("mar1.txt", "2028-03-01"),
        ("feb28.txt", "2027-02-28"),
    ];
    if midnight.is_some() {
        // Two minutes apart, two folders: the boundary is the local day.
        expected.push(("late.txt", "2026-12-31"));
        expected.push(("early.txt", "2027-01-01"));
    }
    for (name, label) in expected {
        let destination = archive.join(label).join(name);
        assert!(
            destinations(&json)
                .iter()
                .any(|planned| Path::new(planned) == destination),
            "{name} was not planned into {}",
            destination.display()
        );
    }
    // Every planned destination is the folder of its own bucket, and no file
    // landed in a day it does not belong to.
    for group in json["cluster"]["groups"].as_array().expect("groups") {
        let label = group["date"].as_str().expect("date");
        assert!(
            group["directory"]
                .as_str()
                .expect("directory")
                .ends_with(label),
            "{group}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_a_file_without_a_usable_date_is_reported_as_undated_and_left_alone() {
    let root = sandbox("undated");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    let archive = root.join("archive");
    write_at(&dir.join("dated.txt"), b"dated", at(2026, 11, 9, 10, 0));
    // The epoch is the "clock was never set" sentinel, not a day (issue #50).
    write_at(&dir.join("no-date.bin"), b"none", SystemTime::UNIX_EPOCH);

    let preview = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--format",
            "json",
        ],
    );
    assert!(preview.status.success(), "stderr: {}", stderr_of(&preview));
    let json = json_of(&preview);
    let undated: Vec<String> = json["cluster"]["undated"]
        .as_array()
        .expect("undated")
        .iter()
        .map(|path| path.as_str().expect("path").to_string())
        .collect();
    assert_eq!(undated.len(), 1, "{undated:?}");
    assert!(undated[0].ends_with("no-date.bin"), "{undated:?}");
    assert!(
        !destinations(&json)
            .iter()
            .any(|destination| destination.contains("no-date.bin")),
        "an undated file was planned into a folder"
    );
    assert!(
        !destinations(&json).iter().any(|path| path.contains("1970")),
        "the epoch was used as a date"
    );

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--execute",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(text.contains("undated: 1 files"), "{text}");
    assert!(text.contains("left in place: no usable date"), "{text}");
    // Never dropped, never guessed.
    assert!(dir.join("no-date.bin").is_file(), "the undated file moved");
    assert!(archive.join("2026-11-09/dated.txt").is_file());
    assert!(!archive.join("undated").exists(), "an invented bucket");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_an_execute_with_only_undated_files_refuses_and_names_the_bucket() {
    let root = sandbox("only-undated");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    write_at(&dir.join("no-date.bin"), b"none", SystemTime::UNIX_EPOCH);
    let archive = root.join("archive");

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--execute",
        ],
    );

    // Nothing can be filed, and the message says why instead of inventing a
    // date or a destination.
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}",
        stdout_of(&output)
    );
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("have no readable date") && stderr.contains("undated"),
        "{stderr}"
    );
    assert!(dir.join("no-date.bin").is_file(), "the file moved");
    assert!(
        !archive.exists(),
        "a folder was created for an undated file"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_each_kind_files_under_its_own_standard_folder() {
    let root = sandbox("kind-roots");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    write_at(&dir.join("photo.png"), b"png", at(2026, 11, 9, 10, 0));
    write_at(&dir.join("note.md"), b"md", at(2026, 11, 9, 11, 0));

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--execute",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));

    // Issue #27's roots, with the date tree below them (issue #50 decision 10).
    assert!(home.join("Pictures/2026-11-09/photo.png").is_file());
    assert!(home.join("Documents/2026-11-09/note.md").is_file());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_in_place_puts_the_tree_in_the_folder_and_a_second_run_refiles_nothing() {
    let root = sandbox("in-place");
    let home = home_of(&root);
    let dir = root.join("misc");
    std::fs::create_dir_all(&dir).expect("misc");
    let nested = dir.join("sub");
    std::fs::create_dir_all(&nested).expect("sub");
    write_at(&nested.join("photo.png"), b"png", at(2026, 11, 9, 10, 0));
    write_at(&nested.join("note.md"), b"md", at(2026, 11, 10, 10, 0));

    // `--in-place` no longer needs `--create-dir` in this mode: the folders are
    // the mode's output.
    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--in-place",
            "--recursive",
            "--execute",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert!(dir.join("2026-11-09/photo.png").is_file());
    assert!(dir.join("2026-11-10/note.md").is_file());

    // A second run finds the files inside the folder it would choose.
    let again = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--in-place",
            "--recursive",
            "--format",
            "json",
        ],
    );
    assert!(again.status.success(), "stderr: {}", stderr_of(&again));
    let json = json_of(&again);
    assert!(
        json["cluster"]["groups"]
            .as_array()
            .expect("groups")
            .is_empty(),
        "a second run planned moves: {json}"
    );
    let placed = json["cluster"]["already_in_destination"]
        .as_array()
        .expect("already")
        .len();
    assert_eq!(placed, 2, "{json}");
    assert!(dir.join("2026-11-09/photo.png").is_file());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_the_flags_that_do_not_apply_are_refused_and_create_dir_is_not_required() {
    let root = sandbox("flags");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");
    let path = dir.to_string_lossy().to_string();
    let to = archive.to_string_lossy().to_string();

    // Refused: they describe a grouping this mode does not do. clap refuses
    // the ones that are a plain conflict (exit 2); `--name-source` is an enum
    // with a default, so its value is refused when the options are validated.
    for (flags, code) in [
        (vec!["--by-type"], 2),
        (vec!["--min", "3"], 2),
        (vec!["--max", "3"], 2),
        (vec!["--include-folders"], 2),
        (vec!["--name-source", "auto"], 1),
    ] {
        let mut args = vec!["cluster", path.as_str(), "--by-date"];
        args.extend(flags.iter().copied());
        let output = run(&home, &args);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{flags:?} was accepted: {}",
            stdout_of(&output)
        );
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains("--by-date") || stderr.contains("--name-source"),
            "{flags:?}: {stderr}"
        );
    }

    // Accepted: `--create-dir` says what the mode already does, and the
    // deterministic `type` is clap's default for `--name-source`.
    for extra in [vec!["--create-dir"], vec!["--name-source", "type"]] {
        let mut args = vec!["cluster", path.as_str(), "--by-date", "--to", to.as_str()];
        args.extend(extra.iter().copied());
        let output = run(&home, &args);
        assert!(
            output.status.success(),
            "{extra:?} was refused: {}",
            stderr_of(&output)
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v132_json_only_adds_keys_in_date_mode() {
    let root = sandbox("json");
    let home = home_of(&root);
    let dir = fixture(&root);
    let archive = root.join("archive");

    let output = run(
        &home,
        &[
            "cluster",
            &dir.to_string_lossy(),
            "--by-date",
            "--to",
            &archive.to_string_lossy(),
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let json = json_of(&output);

    // The old keys, with their old meanings, and the new ones beside them.
    assert_eq!(json["cluster"]["by_date"], true);
    assert_eq!(json["cluster"]["destination_mode"], "to");
    assert_eq!(
        json["cluster"]["destination_base"].as_str().expect("base"),
        archive.to_string_lossy()
    );
    assert_eq!(json["cluster"]["creates_directory"], true);
    assert_eq!(json["cluster"]["naming"]["mode"], "date");
    assert!(json["cluster"]["naming"]["note"].is_null());
    assert!(json["cluster"]["undated"].is_array());
    let group = &json["cluster"]["groups"][0];
    for key in [
        "name",
        "kind",
        "extension",
        "directory",
        "destination_base",
        "create_directories",
        "file_count",
        "bytes",
        "examples",
        "candidates",
        "name_source",
        "assignments",
        "error",
    ] {
        assert!(group.get(key).is_some(), "missing {key}");
    }
    assert_eq!(group["date"], "2026-11-09");
    assert!(group["name"].is_null(), "a date folder is not model-named");
    let _ = std::fs::remove_dir_all(&root);
}
