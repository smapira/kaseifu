//! The path-shape coefficient fixture (issue #23).
//!
//! Issue #23 asks whether the three path-shape coefficients are right. Answering
//! it needs the same inputs ranked once per coefficient value, which the product
//! cannot give: the coefficients are compile-time constants, the product CLI has
//! no flag for them, and the inputs the question really wants (a home index with
//! owner-assigned labels) exist only on a machine whose owner has labelled it.
//! This module generates the inputs instead: a home-shaped root with the
//! standard folders, a repository checkout holding copies of the same paths, a
//! deep nesting, and the folder every generated file belongs in.
//!
//! Everything here is synthetic: the paths and the text are generated, no TREC
//! document, qrels or real user path is read or written, and the tree lives in a
//! private directory the caller names (never this repository). The product path
//! is untouched: `crate::discovery` keeps its constants, its home and its CLI.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::discovery::{
    DirectoryShape, MAX_CANDIDATE_DESTINATIONS, ShapeCoefficients, discover_with_outcome_and_shape,
    is_excluded_destination, is_inside_git_worktree,
};

/// Number of labelled inputs (files to organize) the fixture generates.
pub const FIXTURE_ENTRIES: usize = 4;

/// Where the generated files wait: the file to organize sits here, and this
/// folder is the one directory the ranking never offers back.
pub const FIXTURE_INBOX_DIR: &str = "inbox";

/// Standard folders a home has. `Documents` is the one these files belong in;
/// the others exist so the fixture root looks like a home rather than a test
/// rig, and they hold no evidence of their own.
pub const FIXTURE_STANDARD_DIRS: [&str; 3] = ["Desktop", "Documents", "Pictures"];

/// The standard folder for the generated file type: the correct destination.
pub const FIXTURE_CORRECT_DIR: &str = "Documents";

/// A repository checkout holding copies of the same paths. Every copy below it
/// is inside a git working tree.
pub const FIXTURE_WORKTREE_DIR: &str = "Projects/sample-repo/assets";

/// The checkout marker that makes [`FIXTURE_WORKTREE_DIR`] a working tree.
const FIXTURE_GIT_DIR: &str = "Projects/sample-repo/.git";

/// A nesting 11 levels below the fixture root, i.e. past the 8 levels the depth
/// penalty counts, so the whole capped penalty applies to it.
pub const FIXTURE_DEEP_DIR: &str = "Archive/2024/q1/q2/q3/q4/q5/q6/q7/q8/q9";

/// The relative directories that hold one copy of every generated file name.
const COPY_DIRS: [&str; 3] = [FIXTURE_CORRECT_DIR, FIXTURE_WORKTREE_DIR, FIXTURE_DEEP_DIR];

/// Body of a generated file: its own file-name words.
///
/// Discovery reads a text file's body before its name (owner decision on
/// 2026-12-02, so the #51 body rule is the product standard), so a body that
/// said anything else would replace the name query the fixture is built around.
/// Writing the name back keeps the search on the same words under either rule,
/// and a name-word body adds no evidence the name does not already carry.
fn body_of(path: &Path) -> String {
    let words = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    format!("{words}\n")
}

/// One generated input: the file to organize and the folder it belongs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureEntry {
    /// The generated file whose destination is measured.
    pub target: PathBuf,
    /// The directory it belongs in, relative to the fixture root.
    pub correct_dir: String,
}

/// A generated fixture tree.
#[derive(Debug, Clone)]
pub struct Fixture {
    root: PathBuf,
    entries: Vec<FixtureEntry>,
}

impl Fixture {
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> &[FixtureEntry] {
        &self.entries
    }

    /// Generated files: one to organize plus one copy per [`COPY_DIRS`] entry,
    /// for every labelled input.
    pub fn file_count(&self) -> usize {
        self.entries.len() * (1 + COPY_DIRS.len())
    }

    /// The path-shape facts of this fixture: its own root plays the home and its
    /// `Documents` plays the standard folder, so the measurement never reads or
    /// writes the real home.
    pub fn shape(&self, coefficients: ShapeCoefficients) -> DirectoryShape {
        DirectoryShape {
            home: Some(self.root.clone()),
            known_dir: Some(self.root.join(FIXTURE_CORRECT_DIR)),
            coefficients,
        }
    }
}

/// The aggregate numbers one coefficient set produces on the fixture.
///
/// One flat record so `--format json` is the same table the procedure asks the
/// operator to fill in, and every value is an average or a count over the
/// labelled inputs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CalibrationReport {
    /// The private directory the measurement read.
    pub fixture: String,
    /// Generated files under it.
    pub files: usize,
    /// Labelled inputs measured.
    pub inputs: usize,
    /// The folder every input belongs in, relative to the fixture root.
    pub correct_dir: String,
    /// The coefficients this run applied.
    pub depth_per_level: f64,
    pub worktree: f64,
    pub known_dir: f64,
    /// Mean `1 / log2(rank + 1)` of the correct folder, 0 outside the top 5.
    pub ndcg_at_5: f64,
    /// Share of inputs whose correct folder ranked first.
    pub top1_accuracy: f64,
    /// Share of inputs whose correct folder was among the top five.
    pub in_top5_accuracy: f64,
    /// Share of inputs that produced no candidate at all: index lag, not a
    /// coefficient effect.
    pub no_candidate_rate: f64,
    /// Inputs whose candidate list filled [`MAX_CANDIDATE_DESTINATIONS`], i.e.
    /// may have been cut before the correct folder was reached.
    pub truncated_inputs: usize,
}

/// Refuse a fixture root the measurement cannot trust.
///
/// A relative path is refused because a later run from another directory would
/// name a different tree. A root inside a folder discovery drops is refused
/// because every candidate under it would be discarded, and the run would report
/// zero candidates instead of a coefficient effect. A root inside a git working
/// tree is refused because the fixture is measurement input, never a committed
/// artefact, and because the working-tree term would then apply to every
/// candidate at once.
pub fn validate_fixture_root(root: &Path) -> Result<()> {
    anyhow::ensure!(
        root.is_absolute(),
        "the fixture directory must be an absolute path: {}",
        root.display()
    );
    anyhow::ensure!(
        !is_excluded_destination(&root.to_string_lossy()),
        "the fixture directory is inside a folder discovery never offers as a destination: {}",
        root.display()
    );
    anyhow::ensure!(
        !is_inside_git_worktree(root),
        "the fixture directory is inside a git working tree and must not be in a repository: {}",
        root.display()
    );
    Ok(())
}

/// Write the fixture under `root`.
///
/// The layout and the text are fixed (each file's body is its own name words),
/// so two generations produce the same tree and the same inputs for every
/// coefficient value. Existing files are rewritten in place rather than removed:
/// their paths stay in the Spotlight index, and their modification times stay
/// fresh, which keeps the age adjustment (a median age under one day is ignored)
/// out of the comparison.
///
/// Call [`validate_fixture_root`] first: this function writes wherever it is
/// pointed, and only the caller knows whether that place is inside a repository.
pub fn generate(root: &Path) -> Result<Fixture> {
    let root = super::normalize_path(root);
    super::ensure_private_dir(&root)?;

    let mut dirs: Vec<PathBuf> = FIXTURE_STANDARD_DIRS
        .iter()
        .map(|dir| root.join(dir))
        .collect();
    dirs.push(root.join(FIXTURE_INBOX_DIR));
    dirs.push(root.join(FIXTURE_GIT_DIR));
    dirs.extend(COPY_DIRS.iter().map(|dir| root.join(dir)));
    for dir in dirs {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("cannot create {}", dir.display()))?;
    }

    let inbox = root.join(FIXTURE_INBOX_DIR);
    let mut entries = Vec::with_capacity(FIXTURE_ENTRIES);
    for index in 1..=FIXTURE_ENTRIES {
        // The name is the fixture's whole signal: the correct folder's copy
        // differs from the target by one word and is therefore weaker than the
        // two distractors, which hold the target's exact name. Only the shape
        // terms can put the correct folder first.
        let target = inbox.join(format!("alpine meadow {index:02} scan.txt"));
        write_body(&target)?;
        for dir in COPY_DIRS {
            let copy = root.join(dir).join(copy_name(index, dir));
            write_body(&copy)?;
        }
        entries.push(FixtureEntry {
            target,
            correct_dir: FIXTURE_CORRECT_DIR.to_string(),
        });
    }
    Ok(Fixture { root, entries })
}

/// The file name a copy of input `index` gets in `dir`.
///
/// The correct folder holds the least similar copy and both distractors hold an
/// exact copy of the target's name: the coefficients are then the only reason
/// the correct folder wins, which is exactly what the calibration measures.
fn copy_name(index: usize, dir: &str) -> String {
    match dir {
        FIXTURE_CORRECT_DIR => format!("alpine meadow {index:02} scan draft.txt"),
        _ => format!("alpine meadow {index:02} scan.txt"),
    }
}

fn write_body(path: &Path) -> Result<()> {
    std::fs::write(path, body_of(path)).with_context(|| format!("cannot write {}", path.display()))
}

/// Rank the fixture's inputs with one coefficient set and report the aggregates.
///
/// `search` is the same boundary `crate::discovery` uses (a scoped `mdfind` in
/// the command, a fixture lookup in tests), so the aggregation, the exclusion
/// rules and the scoring are the product's own. The standard-folder prior is not
/// part of this: a prior candidate carries score 0.0 and no evidence, so it
/// cannot move with a coefficient and would only add a constant to every arm.
pub fn measure<F>(fixture: &Fixture, shape: &DirectoryShape, search: F) -> Result<CalibrationReport>
where
    F: Fn(&str, usize) -> Result<Vec<String>>,
{
    anyhow::ensure!(
        !fixture.entries.is_empty(),
        "the fixture has no labelled input"
    );
    let mut ndcg = 0.0;
    let mut top1 = 0usize;
    let mut in_top5 = 0usize;
    let mut no_candidate = 0usize;
    let mut truncated = 0usize;
    for entry in &fixture.entries {
        let observed = crate::context::builder::build(&entry.target)?;
        let mut normalized = crate::normalize::normalize_with_options(
            observed,
            &crate::context::image_metadata::MetadataOptions::default(),
        )?;
        // The query words are the fixture's own name words (its body carries
        // them, so the body-first product path searches the same words). The
        // machine's kind and content-type words would otherwise join a fallback
        // query and match every generated file alike - index state, not a
        // coefficient effect.
        normalized
            .semantic_signals
            .retain(|signal| signal.starts_with("F:"));
        let outcome = discover_with_outcome_and_shape(normalized, &search, shape)?;
        if outcome.candidates.is_empty() {
            no_candidate += 1;
        }
        if outcome.candidates.len() == MAX_CANDIDATE_DESTINATIONS {
            truncated += 1;
        }
        let correct = super::normalize_path(&fixture.root.join(&entry.correct_dir));
        let rank = outcome
            .candidates
            .iter()
            .position(|candidate| super::normalize_path(&candidate.path) == correct)
            .map(|index| index + 1);
        ndcg += ndcg_at_5(rank);
        if rank == Some(1) {
            top1 += 1;
        }
        if rank.is_some_and(|rank| rank <= 5) {
            in_top5 += 1;
        }
    }
    let inputs = fixture.entries.len();
    Ok(CalibrationReport {
        fixture: fixture.root.to_string_lossy().to_string(),
        files: fixture.file_count(),
        inputs,
        correct_dir: FIXTURE_CORRECT_DIR.to_string(),
        depth_per_level: shape.coefficients.depth_per_level,
        worktree: shape.coefficients.worktree,
        known_dir: shape.coefficients.known_dir,
        ndcg_at_5: ndcg / inputs as f64,
        top1_accuracy: fraction(top1, inputs),
        in_top5_accuracy: fraction(in_top5, inputs),
        no_candidate_rate: fraction(no_candidate, inputs),
        truncated_inputs: truncated,
    })
}

/// Discounted gain of one input: the correct folder is the only relevant
/// folder, so `IDCG@5` is 1 and a rank outside the top five earns nothing.
fn ndcg_at_5(rank: Option<usize>) -> f64 {
    match rank {
        Some(rank) if rank <= 5 => 1.0 / ((rank as f64) + 1.0).log2(),
        _ => 0.0,
    }
}

fn fraction(count: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        count as f64 / total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(tag: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-sandboxes")
            .join(format!("bench-calibration-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox");
        root
    }

    /// What a scoped `mdfind` word query returns for this fixture: every
    /// generated file whose name holds every word of the query.
    fn name_search(fixture: &Fixture, query: &str) -> Vec<String> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect();
        let mut hits: Vec<String> = walkdir::WalkDir::new(fixture.root())
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| entry.path().to_string_lossy().to_string())
            .filter(|path| {
                let shown = path.to_lowercase();
                words.iter().all(|word| shown.contains(word))
            })
            .collect();
        hits.sort();
        hits
    }

    /// The copies of the standard folder and of the deep nesting.
    ///
    /// The working-tree copies are left out on purpose: a fixture built inside
    /// this repository has a working tree above every directory, so that term is
    /// uniform there and cannot separate the folders (the command refuses such a
    /// root for exactly this reason). The coefficient itself is pinned per
    /// folder in `tests/v138_path_shape_coefficients_test.rs`.
    fn depth_and_standard_search(fixture: &Fixture, query: &str) -> Vec<String> {
        name_search(fixture, query)
            .into_iter()
            .filter(|hit| !hit.contains(FIXTURE_WORKTREE_DIR))
            .collect()
    }

    fn run_with<F>(
        fixture: &Fixture,
        coefficients: ShapeCoefficients,
        search: F,
    ) -> CalibrationReport
    where
        F: Fn(&Fixture, &str) -> Vec<String>,
    {
        measure(fixture, &fixture.shape(coefficients), |query, _limit| {
            Ok(search(fixture, query))
        })
        .expect("measure")
    }

    fn file_list(fixture: &Fixture) -> Vec<String> {
        let mut paths: Vec<String> = walkdir::WalkDir::new(fixture.root())
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| {
                entry
                    .path()
                    .strip_prefix(fixture.root())
                    .expect("inside the fixture")
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        paths.sort();
        paths
    }

    #[test]
    fn the_fixture_holds_every_shape_it_promises() {
        let root = sandbox("layout");
        let fixture = generate(&root).expect("generate");

        assert_eq!(fixture.entries().len(), FIXTURE_ENTRIES);
        assert_eq!(
            fixture.file_count(),
            FIXTURE_ENTRIES * (1 + COPY_DIRS.len())
        );
        for dir in FIXTURE_STANDARD_DIRS {
            assert!(root.join(dir).is_dir(), "standard folder {dir} is missing");
        }
        assert!(
            root.join(FIXTURE_GIT_DIR).is_dir(),
            "the checkout marker is missing"
        );

        // Every labelled input waits in the inbox and has one copy per shape.
        for entry in fixture.entries() {
            assert!(
                entry.target.is_file(),
                "{} is missing",
                entry.target.display()
            );
            assert_eq!(entry.correct_dir, FIXTURE_CORRECT_DIR);
            assert_eq!(
                entry.target.parent().expect("parent"),
                root.join(FIXTURE_INBOX_DIR)
            );
            let name = entry
                .target
                .file_name()
                .expect("file name")
                .to_string_lossy()
                .to_string();
            let index: usize = name
                .split_whitespace()
                .nth(2)
                .expect("the index word")
                .parse()
                .expect("a number");
            for dir in COPY_DIRS {
                let copy = root.join(dir).join(copy_name(index, dir));
                assert!(copy.is_file(), "{} is missing", copy.display());
            }
        }

        // The shapes the scoring reads: past the capped depth, and a working
        // tree below the checkout marker.
        let deep = root.join(FIXTURE_DEEP_DIR);
        assert_eq!(
            crate::discovery::depth_below_home(&deep.to_string_lossy(), Some(&root)),
            11,
            "the deep nesting must be past the capped depth"
        );
        assert!(
            crate::discovery::is_inside_git_worktree(root.join(FIXTURE_WORKTREE_DIR)),
            "the checkout must read as a working tree"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn generating_twice_produces_the_same_tree() {
        let root = sandbox("idempotent");
        let first = file_list(&generate(&root).expect("generate"));
        let second = file_list(&generate(&root).expect("generate again"));
        assert_eq!(first, second, "the fixture is rebuilt, not reshaped");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_fixture_root_is_validated_before_anything_is_written() {
        let error = validate_fixture_root(Path::new("fixtures/calibration"))
            .expect_err("a relative root names a different tree next run");
        assert!(error.to_string().contains("absolute"), "{error}");

        let error = validate_fixture_root(Path::new("/tmp/kaseifu-calibration"))
            .expect_err("a system tree is never a destination");
        assert!(
            error.to_string().contains("never offers as a destination"),
            "{error}"
        );

        let in_repository =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("target/fixtures/calibration");
        let error = validate_fixture_root(&in_repository)
            .expect_err("the fixture is measurement input, not a committed artifact");
        assert!(error.to_string().contains("git working tree"), "{error}");

        validate_fixture_root(Path::new("/Volumes/CalibrationFixture"))
            .expect("a private directory outside the repository is valid");
    }

    #[test]
    fn the_rank_curve_is_the_documented_one() {
        assert_eq!(ndcg_at_5(None), 0.0);
        assert_eq!(ndcg_at_5(Some(1)), 1.0);
        assert_eq!(ndcg_at_5(Some(6)), 0.0);
        assert!((ndcg_at_5(Some(2)) - 1.0 / 3.0_f64.log2()).abs() < 1e-12);
        assert!((ndcg_at_5(Some(5)) - 1.0 / 6.0_f64.log2()).abs() < 1e-12);
    }

    /// The procedure reads these names out of the JSON, so they are a contract.
    #[test]
    fn the_report_carries_the_fields_the_procedure_reads() {
        let root = sandbox("report");
        let fixture = generate(&root).expect("generate");
        let report = run_with(
            &fixture,
            ShapeCoefficients::default(),
            depth_and_standard_search,
        );
        let json = serde_json::to_value(&report).expect("json");
        for field in [
            "fixture",
            "files",
            "inputs",
            "correct_dir",
            "depth_per_level",
            "worktree",
            "known_dir",
            "ndcg_at_5",
            "top1_accuracy",
            "in_top5_accuracy",
            "no_candidate_rate",
            "truncated_inputs",
        ] {
            assert!(json.get(field).is_some(), "missing {field}: {json}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_default_coefficients_place_every_file_in_the_standard_folder() {
        let root = sandbox("default");
        let fixture = generate(&root).expect("generate");
        let report = run_with(
            &fixture,
            ShapeCoefficients::default(),
            depth_and_standard_search,
        );

        assert_eq!(report.inputs, FIXTURE_ENTRIES);
        assert_eq!(report.files, FIXTURE_ENTRIES * (1 + COPY_DIRS.len()));
        assert_eq!(report.correct_dir, FIXTURE_CORRECT_DIR);
        assert_eq!(report.no_candidate_rate, 0.0, "every input is ranked");
        assert_eq!(report.truncated_inputs, 0);
        assert_eq!(report.ndcg_at_5, 1.0);
        assert_eq!(report.top1_accuracy, 1.0);
        assert_eq!(report.in_top5_accuracy, 1.0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Removing a term lets the folder it held back through; sharpening it
    /// changes nothing, because the correct folder is already first.
    #[test]
    fn a_coefficient_moves_the_ranking_only_away_from_the_shipped_one() {
        let root = sandbox("arms");
        let fixture = generate(&root).expect("generate");
        let shipped = ShapeCoefficients::default();
        let baseline = run_with(&fixture, shipped, depth_and_standard_search);

        for coefficients in [
            ShapeCoefficients {
                depth_per_level: 0.0,
                ..shipped
            },
            ShapeCoefficients {
                known_dir: 0.0,
                ..shipped
            },
        ] {
            let report = run_with(&fixture, coefficients, depth_and_standard_search);
            assert!(
                report.ndcg_at_5 < baseline.ndcg_at_5,
                "{coefficients:?} must lose the correct folder"
            );
        }

        for coefficients in [
            ShapeCoefficients {
                depth_per_level: 0.030,
                ..shipped
            },
            ShapeCoefficients {
                known_dir: 0.200,
                ..shipped
            },
        ] {
            let report = run_with(&fixture, coefficients, depth_and_standard_search);
            assert_eq!(
                report.ndcg_at_5, baseline.ndcg_at_5,
                "{coefficients:?} cannot rank better than first place"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Pinned because it is the reason the command refuses such a root: with a
    /// working tree above every generated directory, the checkout copy is not
    /// held back and the working-tree coefficient cannot be measured at all.
    #[test]
    fn a_fixture_inside_a_working_tree_cannot_measure_the_working_tree_term() {
        let root = sandbox("inside-repository");
        let fixture = generate(&root).expect("generate");
        let shipped = ShapeCoefficients::default();
        let baseline = run_with(&fixture, shipped, name_search);

        assert!(
            baseline.ndcg_at_5 < 1.0,
            "the checkout copy takes the first place: {}",
            baseline.ndcg_at_5
        );
        for worktree in [0.0, 0.300] {
            let report = run_with(
                &fixture,
                ShapeCoefficients {
                    worktree,
                    ..shipped
                },
                name_search,
            );
            assert_eq!(
                report.ndcg_at_5, baseline.ndcg_at_5,
                "a worktree {worktree} applies to every candidate at once"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
