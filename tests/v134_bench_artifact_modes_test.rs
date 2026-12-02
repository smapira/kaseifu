//! v130 benchmark artifacts stay owner-only under a loose umask (issue #36).
//!
//! Issue #36 asks for the *measured* mode on disk, not the writer's intent:
//! under a umask that removes nothing (`0o000`), `runs/` is still `0700` and the
//! artifacts that name documents (run JSON, CSV and the candidate sidecar) are
//! still `0600`.
//!
//! A umask is process state, so setting it here would also change what every
//! other test running in a parallel thread of this binary creates. The test
//! therefore spawns the real `kaseifu-bench` as a child through
//! `sh -c 'umask 000; exec ...'` (the standard library has no `umask` API and
//! the test crate does not depend on `libc`) and measures what that child left
//! on disk. The measurement consequently covers the producing paths
//! (`write_outputs` -> `write_json` + `write_private_file`, `write_candidates`
//! -> `write_json`), not the private-writer helpers in isolation.
//!
//! The child also creates a probe file by plain shell redirection in the same
//! process: it lands at `0666`, which proves the umask really was permissive
//! and that a default-mode write really would have leaked the artifacts next to
//! it.
//!
//! Tightening a file an earlier version already wrote as `0644` is *not* part of
//! this test: a run never reuses an artifact name, so nothing it writes
//! overwrites an older file. The in-process `run_artifacts_are_owner_only` test
//! pins that half, and the two together cover both ways a mode can follow the
//! umask.

#[cfg(unix)]
mod loose_umask {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use kaseifu::benchmark::qrels::{DatasetInfo, Qrels, build_manifest};
    use kaseifu::benchmark::scatter::{STRATEGY_UNIFORM, scatter};
    use kaseifu::benchmark::{Workspace, write_json};

    const QRELS_TEXT: &str =
        "301 0 DOC-1 1\n301 0 DOC-2 2\n302 0 DOC-3 1\n302 0 DOC-4 2\n303 0 DOC-3 1\n";

    /// The mode other local users see, read back from the filesystem.
    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path)
            .unwrap_or_else(|error| panic!("cannot stat {}: {error}", path.display()))
            .permissions()
            .mode()
            & 0o777
    }

    fn write_trec_doc(path: &Path, docno: &str, body: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("document directory");
        }
        let text = format!("<DOC>\n<DOCNO>{docno}</DOCNO>\n<TEXT>\n{body}\n</TEXT>\n</DOC>\n");
        std::fs::write(path, text).expect("write document");
    }

    struct Fixture {
        root: PathBuf,
        workspace: Workspace,
    }

    impl Fixture {
        fn probe(&self) -> PathBuf {
            self.root.join("umask-probe.txt")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// A workspace `kaseifu-bench run --system bm25` can read: qrels, a
    /// scattered corpus and the D2D manifest the CLI reloads from disk.
    fn fixture(name: &str) -> Fixture {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-sandboxes")
            .join(format!("v134-umask-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("sandbox");

        let workspace = Workspace::from_root(root.join("workspace"));
        workspace.ensure_layout().expect("workspace layout");

        let source = root.join("datasets/imported");
        write_trec_doc(
            &source.join("DOC-1.txt"),
            "DOC-1",
            "alpha banana cherry shared topic",
        );
        write_trec_doc(
            &source.join("DOC-2.txt"),
            "DOC-2",
            "alpha banana related body",
        );
        write_trec_doc(
            &source.join("DOC-3.txt"),
            "DOC-3",
            "delta echo foxtrot other topic",
        );
        write_trec_doc(
            &source.join("DOC-4.txt"),
            "DOC-4",
            "golf hotel india unrelated body",
        );

        let qrels = Qrels::parse(QRELS_TEXT).expect("fixture qrels");
        std::fs::write(workspace.qrels_path(), QRELS_TEXT).expect("write qrels");
        let known = qrels.positive_doc_ids();
        let scattered = scatter(&workspace, &source, STRATEGY_UNIFORM, 42, 3, &known)
            .expect("scatter the corpus");
        write_json(&workspace.scatter_manifest_path(), &scattered).expect("scatter manifest");

        let qrels_path = workspace.qrels_path();
        let dataset = DatasetInfo::from_file(&qrels_path, &qrels).expect("dataset info");
        let manifest = build_manifest(&qrels, dataset, 42, 0).expect("D2D manifest");
        assert_eq!(manifest.entries.len(), 4, "one input per document");
        write_json(
            &workspace.manifests_dir().join("d2d-seed42-all.json"),
            &manifest,
        )
        .expect("D2D manifest file");

        Fixture { root, workspace }
    }

    /// Run the real binary with `umask` in effect for the whole child process.
    ///
    /// The shell also leaves a probe file behind: `>` creates it with the
    /// default `0666`, so its mode reports the umask the artifacts were written
    /// under.
    fn run_under_umask(fixture: &Fixture, umask: &str) -> Output {
        let workspace = fixture.workspace.root();
        Command::new("/bin/sh")
            .arg("-c")
            .arg(format!(
                "umask {umask}; : > \"$KASEIFU_TEST_UMASK_PROBE\"; exec \"$0\" \"$@\""
            ))
            .arg(env!("CARGO_BIN_EXE_kaseifu-bench"))
            .arg("--workspace")
            .arg(workspace)
            .args(["run", "--system", "bm25"])
            .current_dir(workspace)
            .env("HOME", fixture.root.join("home"))
            .env("KASEIFU_TEST_UMASK_PROBE", fixture.probe())
            .env_remove("KASEIFU_DEBUG")
            .stdin(Stdio::null())
            .output()
            .expect("kaseifu-bench runs")
    }

    fn combined(output: &Output) -> String {
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }

    /// Names of the entries in `dir`, sorted.
    fn entry_names(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = std::fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        found.sort();
        found
    }

    /// Every entry under `runs/` is owner-only: files `0600`, directories
    /// `0700`. Reading each mode back from the filesystem is the point of the
    /// test, so nothing here asks the writer what it intended.
    fn assert_runs_dir_is_owner_only(runs: &Path) {
        assert_eq!(mode_of(runs), 0o700, "runs/ itself is owner-only");
        let names = entry_names(runs);
        for name in &names {
            let path = runs.join(name);
            let metadata = std::fs::metadata(&path).expect("metadata");
            let expected = if metadata.is_dir() { 0o700 } else { 0o600 };
            assert_eq!(
                mode_of(&path),
                expected,
                "{} carries document ids, so it must be {expected:o}",
                path.display()
            );
        }
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("bm25-") && name.ends_with(".json")),
            "the run JSON is one of {names:?}"
        );
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("bm25-") && name.ends_with(".csv")),
            "the per-input CSV is one of {names:?}"
        );
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("candidates-bm25-")),
            "the candidate sidecar is one of {names:?}"
        );
    }

    /// Acceptance criterion of #36: `runs/` and the artifacts inside it are
    /// owner-only even when the writing process runs with a permissive umask.
    #[test]
    fn v134_run_artifacts_are_owner_only_under_a_loose_umask() {
        let fixture = fixture("run");
        let runs = fixture.workspace.runs_dir();
        // Start without `runs/`, so the directory in the first part is the
        // child's own creation under the loose umask.
        std::fs::remove_dir_all(&runs).expect("no runs directory yet");

        let first = run_under_umask(&fixture, "000");
        assert!(
            first.status.success(),
            "the run has to produce its artifacts: {}",
            combined(&first)
        );
        // Positive control: the same child, the same umask, a default-mode
        // write. This is what an artifact would look like without the private
        // writer, so the assertions below are not vacuous.
        assert_eq!(
            mode_of(&fixture.probe()),
            0o666,
            "the child really ran with a umask that removes nothing"
        );
        assert_runs_dir_is_owner_only(&runs);
        let after_first = entry_names(&runs);

        // A directory an older, permission-blind writer left wide open is
        // closed by the run that writes into it.
        std::fs::set_permissions(&runs, std::fs::Permissions::from_mode(0o777))
            .expect("loosen runs/ like a pre-#36 tree");
        let second = run_under_umask(&fixture, "000");
        assert!(
            second.status.success(),
            "the second run has to produce its artifacts: {}",
            combined(&second)
        );
        assert_eq!(
            mode_of(&runs),
            0o700,
            "an existing loose runs/ is tightened by the next run"
        );
        assert_runs_dir_is_owner_only(&runs);
        assert!(
            entry_names(&runs).len() > after_first.len(),
            "the second run added its own artifacts: {:?}",
            entry_names(&runs)
        );
    }
}

/// File modes are a unix concept: off unix the private writer sets no mode, so
/// this file has nothing to assert there and stays a no-op.
#[cfg(not(unix))]
#[test]
fn v134_is_a_noop_off_unix() {}
