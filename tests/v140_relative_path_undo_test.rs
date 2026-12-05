//! v140 relative-path journal tests (issue #59).
//!
//! `organize note.md --execute` run from the file's own directory recorded the
//! source as `note.md` and the destination as an absolute path. `undo` read the
//! relative source back, could not tell which directory it meant, and refused
//! with an empty path (`undo failed:  is not a usable directory...`), leaving the
//! file where the move had put it.
//!
//! The journal now stores both paths absolute, so a row is resolvable from any
//! working directory. A row written before that change still holds the spelling
//! the user typed: it is refused with a reason (neither end of the move can be
//! resolved) instead of being resolved against whatever directory `undo` happens
//! to run in.
//!
//! Every test builds its workspace under `target/v140-...` (never `$HOME` and
//! never `std::env::temp_dir()`, whose `/var` path the never-a-destination rules
//! refuse) and points `HOME` at it, so the developer's journal is never read or
//! written.

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::time::{Duration, Instant};

use kaseifu::repo_policy;
use kaseifu::storage::history::{HistoryEntry, OperationHistory};

// ---------------------------------------------------------------------------
// Sandbox and process helpers
// ---------------------------------------------------------------------------

/// The same rule the issue reproduced with: every loose `.md` belongs to
/// `inbox/`. A rule needs no key, so the runs below are offline and deterministic.
const NOTES_RULE: &str = r#"
[[rule]]
name = "notes-to-inbox"
match_glob = "*.md"
destination = "inbox/"
reason = "loose notes belong to the inbox"
"#;

/// One synthetic home plus repository, removed when the test ends.
struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("v140-relative-path-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox root");
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn demo(&self) -> PathBuf {
        self.home().join("demo")
    }

    /// The repository the issue used: a policy, `note.md`, and an `inbox/`.
    fn workspace(&self) -> PathBuf {
        let demo = self.demo();
        std::fs::create_dir_all(demo.join("inbox")).expect("inbox");
        std::fs::write(demo.join(repo_policy::POLICY_FILE_NAME), NOTES_RULE).expect("policy file");
        std::fs::write(demo.join("note.md"), b"# note\n").expect("note file");
        demo
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The journal the binary resolves for an isolated `HOME`.
fn journal_of(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join("kaseifu")
        .join("kaseifu.db")
}

/// Journal rows, read through the product's own reader (in insertion order).
fn entries(home: &Path) -> Vec<HistoryEntry> {
    let history = OperationHistory::open(journal_of(home)).expect("open journal");
    history.entries().expect("read journal")
}

/// Run to completion within `timeout`; a hang is killed and fails the test.
fn run_with_deadline(mut command: ProcessCommand, timeout: Duration) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kaseifu spawns");
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let output = child.wait_with_output().expect("collect output");
                panic!(
                    "kaseifu exceeded {timeout:?}: {}",
                    String::from_utf8_lossy(&output.stdout)
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    child.wait_with_output().expect("collect output")
}

/// Run the binary in `cwd` with `home` as `HOME`; every other input is cleared
/// so nothing outside the sandbox can answer.
fn run(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
    command
        .current_dir(cwd)
        .env("HOME", home)
        // Never let the automatic completion refresh touch real directories.
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env_remove("KASEIFU_KEY_SOURCE")
        .env_remove("JEV_API_KEY")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_API_BASE_URL")
        .env_remove("JEV_MODEL")
        .env_remove("KASEIFU_DEBUG")
        .env_remove("KASEIFU_COMPLETION_DIR");
    command.args(args);
    run_with_deadline(command, Duration::from_secs(20))
}

/// [`run`] for a command that has to succeed.
fn run_ok(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    let output = run(cwd, home, args);
    assert!(
        output.status.success(),
        "kaseifu {args:?} failed: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The journal row of the one move of `name` still not undone.
fn move_row_of<'a>(rows: &'a [HistoryEntry], name: &str) -> &'a HistoryEntry {
    rows.iter()
        .find(|row| {
            row.operation == "move"
                && row.undone_at.is_none()
                && Path::new(&row.destination_path)
                    .file_name()
                    .is_some_and(|file| file == name)
        })
        .unwrap_or_else(|| panic!("no move row for {name}: {rows:#?}"))
}

/// Assert a recorded path is the absolute spelling of `expected`.
///
/// The two spellings come from different processes (the child's working
/// directory and this build's manifest directory), so the parent each names is
/// resolved before comparing: a checkout reached through a symbolic link must
/// not make a correct record look wrong.
fn assert_recorded_absolute(recorded: &str, expected: &Path) {
    let recorded_path = Path::new(recorded);
    assert!(
        recorded_path.is_absolute(),
        "the journal must not store a working-directory-relative path: {recorded:?}"
    );
    assert_eq!(resolved(recorded_path), resolved(expected), "recorded path");
}

/// `path` with its parent resolved (the leaf may be gone: a move removes it).
fn resolved(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => std::fs::canonicalize(parent)
            .map(|parent| parent.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

/// One path under `root`, as the string a journal row holds.
fn under(root: &Path, relative: &str) -> String {
    root.join(relative).to_string_lossy().to_string()
}

/// Write a `move` row the way a build before issue #59 wrote it: both paths are
/// the spellings the run was given, so either one may be relative.
fn insert_legacy_move(home: &Path, source: &str, destination: &str) -> String {
    // The product creates the schema; the row itself is inserted exactly as the
    // old writer left it (no absolute-path step).
    drop(OperationHistory::open(journal_of(home)).expect("journal schema"));
    let conn = rusqlite::Connection::open(journal_of(home)).expect("open journal");
    // One id per recorded spelling, so a test may seed more than one row.
    let id = format!(
        "op-legacy-{}-{}",
        std::process::id(),
        source.replace('/', "-")
    );
    conn.execute(
        "INSERT INTO operations (id, timestamp, operation, source_path, destination_path, result)
         VALUES (?1, '2026-12-01T00:00:00+00:00', 'move', ?2, ?3, 'success')",
        rusqlite::params![id, source, destination],
    )
    .expect("insert legacy row");
    id
}

// ---------------------------------------------------------------------------
// B1-B3: a relative organize is journaled absolute and undone from anywhere
// ---------------------------------------------------------------------------

#[test]
fn v140_a_relative_organize_is_journaled_absolute_and_undo_restores_it() {
    let sandbox = Sandbox::new("relative-organize");
    let demo = sandbox.workspace();
    let home = sandbox.home();

    // The issue's command: a relative target, run from the file's directory.
    run_ok(&demo, &home, &["organize", "note.md", "--execute"]);

    let rows = entries(&home);
    let row = move_row_of(&rows, "note.md");
    assert_recorded_absolute(&row.source_path, &demo.join("note.md"));
    assert_recorded_absolute(&row.destination_path, &demo.join("inbox/note.md"));
    assert!(demo.join("inbox/note.md").is_file(), "the move happened");

    // The reported failure: `undo` could not resolve the relative source.
    let output = run_ok(&demo, &home, &["undo"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("restored:"), "undo restores: {stdout}");
    assert!(
        !stdout.contains("undo failed"),
        "undo must not fail: {stdout}"
    );
    assert!(demo.join("note.md").is_file(), "the file is back");
    assert!(!demo.join("inbox/note.md").exists(), "inbox is empty again");
}

#[test]
fn v140_undo_restores_when_it_runs_from_another_directory() {
    let sandbox = Sandbox::new("undo-elsewhere");
    let demo = sandbox.workspace();
    let home = sandbox.home();

    run_ok(&demo, &home, &["organize", "note.md", "--execute"]);

    // A different working directory: the recorded source has to carry the
    // directory, not the shell's current one.
    let output = run_ok(&home, &home, &["undo"]);
    assert!(stdout_of(&output).contains("restored:"));
    assert!(demo.join("note.md").is_file());
    assert!(!demo.join("inbox/note.md").exists());
}

// ---------------------------------------------------------------------------
// B4: the three spellings record the same thing
// ---------------------------------------------------------------------------

#[test]
fn v140_relative_absolute_and_home_spellings_record_the_same_source() {
    let sandbox = Sandbox::new("spellings");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    for name in ["a.md", "b.md", "c.md"] {
        std::fs::write(demo.join(name), b"# note\n").expect("fixture");
    }

    run_ok(&demo, &home, &["organize", "a.md", "--execute"]);
    let absolute = demo.join("b.md");
    run_ok(
        &demo,
        &home,
        &["organize", &absolute.to_string_lossy(), "--execute"],
    );
    // What the shell makes of `~/demo/c.md`.
    let home_spelled = home.join("demo/c.md");
    run_ok(
        &demo,
        &home,
        &["organize", &home_spelled.to_string_lossy(), "--execute"],
    );

    let rows = entries(&home);
    for name in ["a.md", "b.md", "c.md"] {
        let row = move_row_of(&rows, name);
        assert_recorded_absolute(&row.source_path, &demo.join(name));
    }
}

// ---------------------------------------------------------------------------
// B5-B6: the other executed-move commands record absolute paths too
// ---------------------------------------------------------------------------

#[test]
fn v140_organize_to_a_relative_directory_journals_absolute_paths() {
    let sandbox = Sandbox::new("organize-to");
    let demo = sandbox.workspace();
    let home = sandbox.home();

    // `--to` names neither path as absolute; both end up in the journal.
    run_ok(
        &demo,
        &home,
        &["organize", "note.md", "--to", "inbox", "--execute"],
    );

    let rows = entries(&home);
    let row = move_row_of(&rows, "note.md");
    assert_recorded_absolute(&row.source_path, &demo.join("note.md"));
    assert_recorded_absolute(&row.destination_path, &demo.join("inbox/note.md"));

    run_ok(&home, &home, &["undo"]);
    assert!(demo.join("note.md").is_file());
}

#[test]
fn v140_move_with_relative_paths_journals_absolute_paths_and_undo_restores() {
    let sandbox = Sandbox::new("move-relative");
    let demo = sandbox.workspace();
    let home = sandbox.home();

    run_ok(
        &demo,
        &home,
        &["move", "note.md", "--to", "inbox", "--execute"],
    );

    let rows = entries(&home);
    let row = move_row_of(&rows, "note.md");
    assert_recorded_absolute(&row.source_path, &demo.join("note.md"));
    assert_recorded_absolute(&row.destination_path, &demo.join("inbox/note.md"));

    run_ok(&home, &home, &["undo"]);
    assert!(demo.join("note.md").is_file());
    assert!(!demo.join("inbox/note.md").exists());
}

// ---------------------------------------------------------------------------
// B7: a cluster run still records one mkdir row per level (issue #50)
// ---------------------------------------------------------------------------

#[test]
fn v140_a_cluster_run_records_one_mkdir_row_per_level_with_absolute_paths() {
    let sandbox = Sandbox::new("cluster-levels");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    std::fs::create_dir_all(demo.join("loose")).expect("loose folder");
    std::fs::write(demo.join("loose/alpha.md"), b"a\n").expect("fixture");
    std::fs::write(demo.join("loose/beta.txt"), b"b\n").expect("fixture");

    // Two groups (`.md` and `.txt`) share the base `Archive`, so the shared
    // level is the one that must be recorded once for the whole batch.
    run_ok(
        &demo,
        &home,
        &[
            "cluster",
            "loose",
            "--to",
            "Archive",
            "--create-dir",
            "--min",
            "1",
            "--execute",
        ],
    );

    let rows = entries(&home);
    let archive = demo.join("Archive");
    let archive_rows: Vec<&HistoryEntry> = rows
        .iter()
        .filter(|row| row.operation == "mkdir" && row.destination_path == archive.to_string_lossy())
        .collect();
    assert_eq!(
        archive_rows.len(),
        1,
        "one row per created level: {rows:#?}"
    );
    assert_recorded_absolute(
        &move_row_of(&rows, "alpha.md").source_path,
        &demo.join("loose/alpha.md"),
    );
    assert_recorded_absolute(
        &move_row_of(&rows, "beta.txt").source_path,
        &demo.join("loose/beta.txt"),
    );

    let batch = rows
        .iter()
        .find(|row| row.operation == "move")
        .and_then(|row| row.batch_id.clone())
        .expect("the moves share one batch id");
    run_ok(&home, &home, &["undo", "--batch", &batch]);
    assert!(demo.join("loose/alpha.md").is_file());
    assert!(demo.join("loose/beta.txt").is_file());
    assert!(!demo.join("Archive").exists(), "the created tree is gone");
}

#[test]
fn v140_a_shared_relative_destination_is_recorded_once_per_batch() {
    // `cluster` plans every group before it moves anything and then shares one
    // batch id across the groups, so a level two groups have in common must be
    // journaled once (issue #50). `create_missing_directories` compares the
    // planned spelling with the rows, and the rows are absolute (issue #59), so
    // both sides have to use `journaled_path` - otherwise a destination spelled
    // relatively records the same level once per group.
    let sandbox = Sandbox::new("shared-level");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    // Relative to this process's directory, which is the shape
    // `move --to <relative> --create-dir` plans; the two groups are planned
    // before either is executed, exactly like a cluster run.
    let base = PathBuf::from(format!(
        "target/v140-shared-level-{}/archive",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let source = demo.join("note.md");
    let other = demo.join("a.md");
    std::fs::write(&other, b"# a\n").expect("fixture");

    let history = OperationHistory::open(journal_of(&home)).expect("journal");
    let first = kaseifu::operations::relocate::plan_batch(&[source], &base, true).expect("plan");
    let second = kaseifu::operations::relocate::plan_batch(&[other], &base, true).expect("plan");
    let batch = "batch-v140-shared-level";
    kaseifu::operations::relocate::execute_batch_in(&first, &history, batch).expect("execute");
    kaseifu::operations::relocate::execute_batch_in(&second, &history, batch).expect("execute");
    drop(history);

    let rows = entries(&home);
    let archive = Path::new(&base).join("");
    let _ = archive;
    let level_rows: Vec<&HistoryEntry> = rows
        .iter()
        .filter(|row| row.operation == "mkdir" && row.destination_path.ends_with("/archive"))
        .collect();
    assert_eq!(
        level_rows.len(),
        1,
        "one row per created level, across both groups: {rows:#?}"
    );
    assert!(
        Path::new(&level_rows[0].destination_path).is_absolute(),
        "the level is recorded absolutely: {}",
        level_rows[0].destination_path
    );

    // The batch undo removes what it created and puts both files back.
    run_ok(&home, &home, &["undo", "--batch", batch]);
    assert!(demo.join("note.md").is_file());
    assert!(demo.join("a.md").is_file());
    let _ = std::fs::remove_dir_all(
        Path::new(&base)
            .parent()
            .expect("the level has a parent under target/"),
    );
}

// ---------------------------------------------------------------------------
// B8-B11: rows written before the fix are refused with a reason
// ---------------------------------------------------------------------------

#[test]
fn v140_a_legacy_relative_row_is_refused_with_its_reason() {
    let sandbox = Sandbox::new("legacy-relative");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    // The state the old, buggy run left behind: the file is in `inbox/`.
    std::fs::rename(demo.join("note.md"), demo.join("inbox/note.md")).expect("place the file");
    let legacy = insert_legacy_move(&home, "note.md", &under(&demo, "inbox/note.md"));

    let output = run_ok(&demo, &home, &["undo"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("undo failed:"), "refused: {stdout}");
    // The reason names the recorded spelling and where the file still is.
    assert!(
        stdout.contains("relative path `note.md`"),
        "the recorded value is named: {stdout}"
    );
    assert!(
        stdout.contains(&demo.join("inbox/note.md").to_string_lossy().to_string()),
        "the current location is named: {stdout}"
    );
    assert!(
        stdout.contains("kaseifu move"),
        "the next command is named: {stdout}"
    );

    // Nothing changed: the file stays put, the row stays undoable-looking and
    // no undo row was written.
    assert!(demo.join("inbox/note.md").is_file());
    assert!(!demo.join("note.md").exists());
    let rows = entries(&home);
    assert_eq!(rows.len(), 1, "no row is written for a refusal: {rows:#?}");
    assert_eq!(rows[0].id, legacy);
    assert!(rows[0].undone_at.is_none());
}

#[test]
fn v140_a_legacy_row_with_a_parent_is_not_resolved_against_the_working_directory() {
    let sandbox = Sandbox::new("legacy-parent");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    std::fs::rename(demo.join("note.md"), demo.join("inbox/note.md")).expect("place the file");
    insert_legacy_move(&home, "sub/note.md", &under(&demo, "inbox/note.md"));

    // A working directory that holds `sub/`: resolving the recorded relative
    // path here would "succeed" - into a folder the move never used.
    let elsewhere = sandbox.home().join("run");
    std::fs::create_dir_all(elsewhere.join("sub")).expect("decoy folder");

    let output = run_ok(&elsewhere, &home, &["undo"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("undo failed:"), "refused: {stdout}");
    assert!(
        stdout.contains("relative path `sub/note.md`"),
        "the recorded value is named: {stdout}"
    );
    assert!(
        !elsewhere.join("sub/note.md").exists(),
        "nothing is restored into the working directory"
    );
    assert!(demo.join("inbox/note.md").is_file());
}

#[test]
fn v140_a_newer_absolute_row_is_undone_beside_an_older_relative_row() {
    let sandbox = Sandbox::new("legacy-then-absolute");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    // An older row from the buggy build, pointing at a file that is not here.
    insert_legacy_move(&home, "old.md", &under(&demo, "inbox/old.md"));

    // A newer, correctly recorded move.
    run_ok(&demo, &home, &["organize", "note.md", "--execute"]);
    let output = run_ok(&demo, &home, &["undo"]);
    assert!(stdout_of(&output).contains("restored:"));
    assert!(demo.join("note.md").is_file());

    // The relative row is only in the way once it is the newest one.
    let output = run_ok(&demo, &home, &["undo"]);
    assert!(stdout_of(&output).contains("relative path `old.md`"));
}

#[test]
fn v140_a_legacy_relative_destination_is_not_resolved_against_the_working_directory() {
    // `move <absolute> --to <relative>` (and `organize --to <relative>`) used to
    // record a relative destination beside an absolute source, so this row
    // shape exists in journals written before the fix. `undo` acts on the
    // destination too: resolving it against this run's directory would pick up
    // an unrelated file and move it to the recorded source, reporting
    // `restored:`.
    let sandbox = Sandbox::new("legacy-relative-destination");
    let home = sandbox.home();
    let desktop = home.join("Desktop");
    std::fs::create_dir_all(&desktop).expect("desktop folder");
    insert_legacy_move(&home, &under(&desktop, "x.pdf"), "inbox/x.pdf");

    // A working directory that holds `inbox/x.pdf`: the decoy the guess would
    // move into the recorded source.
    let elsewhere = home.join("run");
    std::fs::create_dir_all(elsewhere.join("inbox")).expect("decoy folder");
    std::fs::write(elsewhere.join("inbox/x.pdf"), b"decoy\n").expect("decoy file");

    let output = run_ok(&elsewhere, &home, &["undo"]);
    let stdout = stdout_of(&output);
    assert!(stdout.contains("undo failed:"), "refused: {stdout}");
    assert!(
        stdout.contains("destination as the relative path `inbox/x.pdf`"),
        "the recorded value is named: {stdout}"
    );
    assert!(
        elsewhere.join("inbox/x.pdf").is_file(),
        "the working directory's file is not moved"
    );
    assert!(
        !desktop.join("x.pdf").exists(),
        "nothing is restored to the recorded source"
    );
    let rows = entries(&home);
    assert_eq!(rows.len(), 1, "no row is written for a refusal: {rows:#?}");
}

// ---------------------------------------------------------------------------
// B12: a parent-directory spelling names the same file
// ---------------------------------------------------------------------------

#[test]
fn v140_a_parent_directory_spelling_is_reversible() {
    // `../a.md` is a relative spelling as well: the journal keeps the path the
    // operating system resolved (`..` is not rewritten), and the record is still
    // absolute, so the undo lands on the file the move touched.
    let sandbox = Sandbox::new("parent-spelling");
    let demo = sandbox.workspace();
    let home = sandbox.home();
    let sub = demo.join("sub");
    std::fs::create_dir_all(&sub).expect("sub folder");
    std::fs::write(demo.join("a.md"), b"# a\n").expect("fixture");

    run_ok(
        &sub,
        &home,
        &["move", "../a.md", "--to", "../inbox", "--execute"],
    );

    let rows = entries(&home);
    let row = move_row_of(&rows, "a.md");
    assert!(
        Path::new(&row.source_path).is_absolute(),
        "the recorded source is absolute: {}",
        row.source_path
    );
    assert!(demo.join("inbox/a.md").is_file());

    run_ok(&home, &home, &["undo"]);
    assert!(demo.join("a.md").is_file());
    assert!(!demo.join("inbox/a.md").exists());
}
