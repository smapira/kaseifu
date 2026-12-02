//! v0.16 issue #23: the path-shape coefficients as one run-time value.
//!
//! The product reads them from [`ShapeCoefficients::default`], and
//! `kaseifu-bench calibrate` supplies others. Two things are pinned here: the
//! default set reproduces the ordering the three constants produced, and one
//! coefficient changed on its own moves only the folder it governs.
//!
//! No test runs `mdfind`: the ranking is asserted on synthetic evidence, exactly
//! as the #19 tests (`v119_spotlight_scope_test.rs`) do.

use kaseifu::discovery::{
    DirectoryShape, ShapeCoefficients, adjust_for_shape, aggregate_by_directory_with_shape,
};
use kaseifu::models::SimilarFile;
use kaseifu::models::candidate::CandidateDestination;
use std::path::{Path, PathBuf};

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v138-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

/// One evidence row in `directory` with the given document score.
fn evidence(directory: &Path, score: f64) -> SimilarFile {
    SimilarFile {
        path: directory.join("alpine meadow 01 scan.txt"),
        parent_directory: directory.to_string_lossy().to_string(),
        matched_terms: vec!["alpine".to_string()],
        similarity_score: score,
        filename_similarity: score,
        token_similarity: score,
        extension_match: 1.0,
        modified_at: None,
    }
}

fn ranked(files: Vec<SimilarFile>, shape: &DirectoryShape) -> Vec<CandidateDestination> {
    aggregate_by_directory_with_shape(files, &[], shape).expect("aggregate")
}

/// The three shapes issue #23 asks about, each with its own evidence score.
///
/// The standard folder and the deep nesting are paths this test never creates:
/// only their text matters to the shape terms, and creating them would put them
/// inside this repository's working tree. The checkout is real, because the
/// working-tree term reads the filesystem (a `.git` entry above the folder), and
/// it sits under a marker this test creates so the term fires there and nowhere
/// else.
struct ShapeFixture {
    root: PathBuf,
    home: PathBuf,
    standard: PathBuf,
    deep: PathBuf,
    checkout: PathBuf,
}

impl ShapeFixture {
    fn new(tag: &str) -> Self {
        let root = sandbox(tag);
        let checkout = root.join("Projects/sample-repo/assets");
        std::fs::create_dir_all(&checkout).expect("checkout");
        std::fs::create_dir_all(root.join("Projects/sample-repo/.git")).expect("git dir");
        let home = PathBuf::from("/Users/test");
        Self {
            standard: home.join("Documents"),
            deep: home.join("Archive/2024/q1/q2/q3/q4/q5/q6/q7/q8/q9"),
            checkout,
            home,
            root,
        }
    }

    fn shape(&self, coefficients: ShapeCoefficients) -> DirectoryShape {
        DirectoryShape {
            home: Some(self.home.clone()),
            known_dir: Some(self.standard.clone()),
            coefficients,
        }
    }

    /// The evidence score of one folder: what the filename similarity of a copy
    /// would say, with the two distractors holding a slightly better name than
    /// the folder the file belongs in.
    fn base(&self, dir: &Path) -> f64 {
        if dir == self.standard {
            0.50
        } else if dir == self.deep {
            0.65
        } else {
            0.75
        }
    }

    fn score(&self, coefficients: ShapeCoefficients, dir: &Path) -> f64 {
        adjust_for_shape(
            self.base(dir),
            &dir.to_string_lossy(),
            &self.shape(coefficients),
        )
        .0
    }

    fn order(&self, coefficients: ShapeCoefficients) -> Vec<String> {
        let mut files = vec![
            evidence(&self.standard, self.base(&self.standard)),
            evidence(&self.deep, self.base(&self.deep)),
            evidence(&self.checkout, self.base(&self.checkout)),
        ];
        files.sort_by(|a, b| a.parent_directory.cmp(&b.parent_directory));
        ranked(files, &self.shape(coefficients))
            .into_iter()
            .map(|candidate| candidate.path.to_string_lossy().to_string())
            .collect()
    }

    fn shown(&self, dir: &Path) -> String {
        dir.to_string_lossy().to_string()
    }
}

impl Drop for ShapeFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn v138_the_default_coefficients_are_the_shipped_constants() {
    let defaults = ShapeCoefficients::default();
    assert_eq!(defaults.depth_per_level, 0.015);
    assert_eq!(defaults.worktree, 0.18);
    assert_eq!(defaults.known_dir, 0.10);
}

#[test]
fn v138_the_default_coefficients_reproduce_the_current_ordering() {
    let fixture = ShapeFixture::new("ordering");
    let shipped = ShapeCoefficients::default();
    let order = fixture.order(shipped);

    // The #19 ranking, unchanged: the standard folder wins the evidence it
    // shares with the two distractors, because the shipped coefficients hold
    // them back. The numbers are the constants' own
    // (0.50 + 0.10 > 0.65 - 8 x 0.015 and > 0.75 - 0.18 - depth).
    assert_eq!(order[0], fixture.shown(&fixture.standard));
    assert!(fixture.score(shipped, &fixture.standard) > fixture.score(shipped, &fixture.deep));
    assert_eq!(order.len(), 3, "every folder stays a candidate: {order:?}");
}

#[test]
fn v138_one_coefficient_changed_alone_moves_only_its_own_folder() {
    let fixture = ShapeFixture::new("isolation");
    let shipped = ShapeCoefficients::default();
    let standard = fixture.score(shipped, &fixture.standard);
    let deep = fixture.score(shipped, &fixture.deep);
    let checkout = fixture.score(shipped, &fixture.checkout);

    let deeper = ShapeCoefficients {
        depth_per_level: shipped.depth_per_level + 0.005,
        ..shipped
    };
    // The deep nesting is 11 levels below home, so the penalty counts its capped
    // 8 levels. The standard folder is one level down and stays untouched: the
    // depth term reads a depth per folder and never picks one out.
    let deep_with_more = fixture.score(deeper, &fixture.deep);
    assert!((deep - deep_with_more - 0.005 * 8.0).abs() < 1e-12);
    assert_eq!(fixture.score(deeper, &fixture.standard), standard);

    let more_worktree = ShapeCoefficients {
        worktree: shipped.worktree + 0.005,
        ..shipped
    };
    let checkout_with_more = fixture.score(more_worktree, &fixture.checkout);
    assert!((checkout - checkout_with_more - 0.005).abs() < 1e-12);
    assert_eq!(fixture.score(more_worktree, &fixture.standard), standard);
    assert_eq!(fixture.score(more_worktree, &fixture.deep), deep);

    let more_bonus = ShapeCoefficients {
        known_dir: shipped.known_dir + 0.005,
        ..shipped
    };
    let standard_with_more = fixture.score(more_bonus, &fixture.standard);
    assert!((standard_with_more - standard - 0.005).abs() < 1e-12);
    assert_eq!(fixture.score(more_bonus, &fixture.deep), deep);
    assert_eq!(fixture.score(more_bonus, &fixture.checkout), checkout);
}

#[test]
fn v138_a_coefficient_can_only_move_the_ranking_in_the_direction_it_names() {
    let fixture = ShapeFixture::new("directions");
    let shipped = ShapeCoefficients::default();
    assert_eq!(fixture.order(shipped)[0], fixture.shown(&fixture.standard));

    // Without the depth penalty the nested copy overtakes the standard folder:
    // the penalty is the only reason it was behind.
    let no_depth_coefficients = ShapeCoefficients {
        depth_per_level: 0.0,
        ..shipped
    };
    let no_depth = fixture.order(no_depth_coefficients);
    assert_eq!(no_depth[0], fixture.shown(&fixture.deep));
    assert_eq!(no_depth[1], fixture.shown(&fixture.standard));

    // The same for the working tree: without that term the checkout takes the
    // first place and the standard folder stays above the deep nesting.
    let no_worktree_coefficients = ShapeCoefficients {
        worktree: 0.0,
        ..shipped
    };
    let no_worktree = fixture.order(no_worktree_coefficients);
    assert_eq!(no_worktree[0], fixture.shown(&fixture.checkout));
    assert_eq!(no_worktree[1], fixture.shown(&fixture.standard));
    assert_eq!(
        fixture.score(no_worktree_coefficients, &fixture.deep),
        fixture.score(shipped, &fixture.deep)
    );

    // Without the standard-folder bonus the correct folder loses its place to
    // the deep nesting (where the checkout lands depends on how deep this
    // repository lives, so only the relation to the deep copy is asserted).
    let no_bonus_coefficients = ShapeCoefficients {
        known_dir: 0.0,
        ..shipped
    };
    let no_bonus = fixture.order(no_bonus_coefficients);
    assert_ne!(no_bonus[0], fixture.shown(&fixture.standard));
    assert!(
        fixture.score(no_bonus_coefficients, &fixture.deep)
            > fixture.score(no_bonus_coefficients, &fixture.standard),
        "the deep nesting passes the standard folder once the bonus is gone"
    );

    // Sharper values keep the correct folder first: a term can only hold its
    // distractor back harder, never overtake the folder it favours.
    for coefficients in [
        ShapeCoefficients {
            depth_per_level: 0.030,
            ..shipped
        },
        ShapeCoefficients {
            worktree: 0.300,
            ..shipped
        },
        ShapeCoefficients {
            known_dir: 0.200,
            ..shipped
        },
    ] {
        assert_eq!(
            fixture.order(coefficients)[0],
            fixture.shown(&fixture.standard),
            "{coefficients:?} must keep the correct folder first"
        );
    }
}
