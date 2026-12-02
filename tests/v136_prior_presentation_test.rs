//! Issue #24: how the standard-folder prior is presented.
//!
//! The prior (issue #18) is the operating system folder a file's type belongs
//! in. Measured on a real machine, an unindexed PNG produced 21 candidates with
//! the prior last (`D21`) and the classifier answered `NONE`, while an unindexed
//! ZIP produced 1 candidate (the prior at `D1`) and was answered `REVIEW`. The
//! difference was how much competition the prior had, and the payload said
//! nothing that let a reader separate "the index found related files here" from
//! "the operating system puts PNGs here".
//!
//! What these tests pin (see `documents/plans/dev/20261201-prior-presentation.md`):
//!
//! - the reproduction fixture: an unindexed PNG, 20 competing directories, the
//!   prior appended last as `D21` (candidate list, order and ids pinned);
//! - what the classifier reads about that prior: the type-default description
//!   and the reason naming the extension, plus the extra instruction sentence
//!   that appears only when a prior is offered;
//! - the ZIP-shaped case, where the prior is the only candidate and therefore
//!   `D1`;
//! - `--select` still resolving the same destinations by the same ids;
//! - `--format json` staying additive (the pre-#18 keys unchanged).
//!
//! Nothing here touches a scoring weight, a threshold or the ranking: the prior
//! is appended, not ranked (that calibration belongs to issue #23). Every
//! fixture lives under `target/test-sandboxes` (or the isolated `HOME` of a
//! child process for the CLI case), the Spotlight boundary is injected, and no
//! test reads the developer's index or home directory.

use kaseifu::classifier::jev::destination_request_bytes;
use kaseifu::discovery::{add_standard_dir_priors, discover_with_outcome};
use kaseifu::models::candidate::{CandidateDestination, CandidateOrigin};
use kaseifu::models::decision::DecisionContext;
use kaseifu::models::file_context::{NormalizedFileContext, TargetFile};
use kaseifu::operations::select::parse_select_command;
use kaseifu::platform::user_dirs::UserDirKind;
use kaseifu::presentation::renderers::select as select_view;
use std::path::{Path, PathBuf};

/// Competitors in the PNG fixture: one directory per similar picture, which is
/// the shape of the measured case (20 directories buried the prior).
const COMPETITORS: usize = 20;

const PNG_NAME: &str = "chart-common-scale-5y.png";

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-sandboxes")
        .join(format!("v136-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

/// The unindexed-PNG fixture: a target in `inbox/`, one similar picture in each
/// of 20 `albums/album-NN/` directories, and the machine's Pictures folder.
struct Png {
    root: PathBuf,
    target: PathBuf,
    pictures: PathBuf,
    similar: Vec<PathBuf>,
}

impl Png {
    fn new(tag: &str) -> Self {
        let root = sandbox(tag);
        let inbox = root.join("inbox");
        let pictures = root.join("home/Pictures");
        std::fs::create_dir_all(&inbox).expect("inbox");
        std::fs::create_dir_all(&pictures).expect("pictures");
        let target = inbox.join(PNG_NAME);
        std::fs::write(&target, b"png").expect("target");
        let mut similar = Vec::new();
        for index in 1..=COMPETITORS {
            let directory = root.join(format!("albums/album-{index:02}"));
            std::fs::create_dir_all(&directory).expect("album");
            let path = directory.join(format!("chart-common-scale-{index:02}.png"));
            std::fs::write(&path, b"png").expect("similar file");
            similar.push(path);
        }
        Self {
            root,
            target,
            pictures,
            similar,
        }
    }

    /// What Normalize produces for this picture: the target, its type and the
    /// filename-derived terms Discovery would search with. The image metadata
    /// is absent on purpose (it changes no candidate).
    fn normalized(&self) -> NormalizedFileContext {
        NormalizedFileContext {
            target: TargetFile {
                filename: PNG_NAME.to_string(),
                extension: Some("png".to_string()),
                size_bytes: 3,
                path: self.target.clone(),
                ..Default::default()
            },
            semantic_signals: vec!["X:chart-common-scale".to_string(), "X:scale".to_string()],
            provenance: Default::default(),
            directory_summary: Default::default(),
            file_type: Some("public.png".to_string()),
            creation_date: None,
            modification_date: None,
            size_bytes: 3,
            parent_directory: self
                .target
                .parent()
                .map(|parent| parent.to_string_lossy().to_string())
                .unwrap_or_default(),
            candidate_destinations: Vec::new(),
            image_metadata: None,
            perception: None,
            video: None,
            directory: None,
        }
    }

    /// Production Observe -> Discover with the index stubbed out: the search
    /// returns the 20 similar pictures and never the target, which is what
    /// "unindexed" means here.
    fn outcome(
        &self,
        normalized: &NormalizedFileContext,
    ) -> (Vec<CandidateDestination>, Option<bool>) {
        let hits = self.similar.clone();
        let outcome =
            discover_with_outcome(normalized.clone(), move |_query: &str, _limit: usize| {
                Ok(hits
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect())
            })
            .expect("discovery");
        let known = [(UserDirKind::Picture, self.pictures.clone())];
        let candidates = self.with_prior(outcome.candidates, &known);
        (candidates, outcome.target_indexed)
    }

    /// The candidate list the production pipeline would offer.
    fn candidates(&self, normalized: &NormalizedFileContext) -> Vec<CandidateDestination> {
        self.outcome(normalized).0
    }

    /// The standard-folder prior over an explicit directory list, so the
    /// fixture never depends on the machine's own `~/Pictures`.
    fn with_prior(
        &self,
        mut candidates: Vec<CandidateDestination>,
        known: &[(UserDirKind, PathBuf)],
    ) -> Vec<CandidateDestination> {
        add_standard_dir_priors(&mut candidates, Some("png"), known);
        candidates
    }
}

impl Drop for Png {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The offer as the adapter serializes it: `criteria` keyed by id, in the order
/// the request carries them, and the question instructions.
fn payload(context: &DecisionContext) -> (serde_json::Value, Vec<(String, String)>, String) {
    let bytes = destination_request_bytes(context, "jev-latest");
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("request JSON");
    let question = &value["questions"]["destination"];
    let criteria = question["criteria"]
        .as_object()
        .expect("criteria object")
        .iter()
        .map(|(id, text)| (id.clone(), text.as_str().unwrap_or_default().to_string()))
        .collect();
    let instructions = question["instructions"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    (value, criteria, instructions)
}

// ---------------------------------------------------------------------------
// The reproduction fixture
// ---------------------------------------------------------------------------

#[test]
fn v136_the_unindexed_png_fixture_keeps_the_prior_last_with_its_id() {
    let fixture = Png::new("png-order");
    let normalized = fixture.normalized();
    let (candidates, target_indexed) = fixture.outcome(&normalized);
    assert_eq!(
        target_indexed,
        Some(false),
        "the measured case: Spotlight has no entry for the target"
    );

    let ids: Vec<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
    let expected: Vec<String> = (1..=COMPETITORS + 1).map(|n| format!("D{n}")).collect();
    assert_eq!(ids, expected, "ids are the offer order, D1..D21");

    let prior = candidates.last().expect("the prior is appended last");
    assert_eq!(prior.id, format!("D{}", COMPETITORS + 1));
    assert_eq!(prior.path, fixture.pictures);
    assert_eq!(prior.origin, CandidateOrigin::Prior);
    assert_eq!(prior.score, 0.0, "a prior carries no similarity score");
    assert_eq!(prior.evidence_count, 0, "and no index evidence");
    assert_eq!(
        prior.reasons,
        vec!["standard folder for pictures (type default for png)".to_string()],
        "the reason names what the folder is and why: the type"
    );

    // The competition the measured case had: 20 index-backed directories, all
    // ranked above the prior, and none of them the Pictures folder.
    let spotlight: Vec<&CandidateDestination> = candidates
        .iter()
        .filter(|c| c.origin == CandidateOrigin::Spotlight)
        .collect();
    assert_eq!(spotlight.len(), COMPETITORS);
    for (index, candidate) in spotlight.iter().enumerate() {
        assert_eq!(
            candidate.path,
            fixture.root.join(format!("albums/album-{:02}", index + 1)),
            "ties break by path, so the order is stable"
        );
        assert_eq!(candidate.evidence_count, 1, "one related picture each");
        assert!(
            candidate.score > prior.score,
            "{}: every evidence-backed directory outranks the prior",
            candidate.id
        );
    }
}

// ---------------------------------------------------------------------------
// What the classifier reads
// ---------------------------------------------------------------------------

#[test]
fn v136_the_prior_is_offered_as_the_type_default_not_as_empty_evidence() {
    let fixture = Png::new("png-payload");
    let normalized = fixture.normalized();
    let candidates = fixture.candidates(&normalized);
    let context = DecisionContext::from_normalized(&normalized, &candidates);
    let (value, criteria, instructions) = payload(&context);

    let prior_id = format!("D{}", COMPETITORS + 1);
    let prior_text = criteria
        .iter()
        .find(|(id, _)| *id == prior_id)
        .map(|(_, text)| text.clone())
        .expect("the prior is one of the offered choices");

    // The two facts the measured payload lacked: this is the operating
    // system's folder for the file's *type*, and it was never a search result.
    assert!(
        prior_text.contains("standard folder for this file's type"),
        "{prior_text}"
    );
    assert!(
        prior_text.contains("offered from the file's extension rather than from the index"),
        "{prior_text}"
    );
    assert!(
        prior_text.contains("standard folder for pictures (type default for png)"),
        "the reason travels with the choice: {prior_text}"
    );
    // And the misleading phrasing is gone: a prior never had any evidence, so
    // "0 related file(s)" read as a weak match instead of as "not a search
    // result".
    assert!(
        !prior_text.contains("related file"),
        "a prior is not described by a related-file count: {prior_text}"
    );
    // It is still the directory itself, so `--select` and the plan show a path.
    assert!(
        prior_text.contains(&fixture.pictures.to_string_lossy().to_string()),
        "{prior_text}"
    );

    // The competition keeps its own description, so the reader can compare.
    for (id, text) in criteria
        .iter()
        .filter(|(id, _)| id.as_str() != prior_id.as_str())
    {
        if id == "NONE" {
            continue;
        }
        assert!(text.contains("1 related file(s)"), "{id}: {text}");
    }

    // The note explains how to weigh a prior, and it appears because one is
    // offered (see the no-prior case below).
    assert!(
        instructions.contains("operating system's standard folder for this file's type"),
        "{instructions}"
    );
    assert!(
        instructions.contains("its empty evidence says nothing about fit"),
        "{instructions}"
    );
    assert!(
        instructions.contains("Choose it when no other candidate fits the file's subject"),
        "{instructions}"
    );

    // The payload still offers `NONE` and every id is a choice: nothing about
    // the question's shape changed, only what one choice says.
    assert_eq!(
        criteria.len(),
        COMPETITORS + 2,
        "20 competitors, the prior, NONE"
    );
    assert!(criteria.iter().any(|(id, _)| id == "NONE"));
    assert_eq!(value["questions"]["destination"]["type"], "choice");
}

#[test]
fn v136_a_request_without_a_prior_gets_the_unchanged_instructions() {
    let fixture = Png::new("no-prior");
    let normalized = fixture.normalized();
    let hits = fixture.similar.clone();
    let candidates =
        discover_with_outcome(normalized.clone(), move |_query: &str, _limit: usize| {
            Ok(hits
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect())
        })
        .expect("discovery")
        .candidates;
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate.origin == CandidateOrigin::Spotlight),
        "no prior was appended for this run"
    );

    let context = DecisionContext::from_normalized(&normalized, &candidates);
    let (_, criteria, instructions) = payload(&context);
    assert_eq!(
        instructions,
        "Select the existing directory that best fits this file. Select NONE if none of the candidates is a good fit.",
        "the extra sentence belongs to runs that offer a prior"
    );
    assert_eq!(criteria.len(), COMPETITORS + 1, "20 directories and NONE");
}

#[test]
fn v136_a_prior_that_is_the_only_candidate_is_d1() {
    // The measured ZIP case: nothing in the index matched, so the standard
    // folder (Downloads for archives) was the only destination offered and the
    // classifier picked it.
    let fixture = Png::new("zip");
    let mut normalized = fixture.normalized();
    normalized.target.filename = "bundle-download-2026.zip".to_string();
    normalized.target.extension = Some("zip".to_string());

    let downloads = fixture.root.join("home/Downloads");
    std::fs::create_dir_all(&downloads).expect("downloads");
    let mut candidates: Vec<CandidateDestination> = Vec::new();
    add_standard_dir_priors(
        &mut candidates,
        Some("zip"),
        &[(UserDirKind::Download, downloads.clone())],
    );

    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].id, "D1");
    assert_eq!(candidates[0].path, downloads);
    assert_eq!(candidates[0].origin, CandidateOrigin::Prior);
    assert_eq!(
        candidates[0].reasons,
        vec!["standard folder for downloads (type default for zip)".to_string()]
    );

    let context = DecisionContext::from_normalized(&normalized, &candidates);
    let (_, criteria, instructions) = payload(&context);
    assert_eq!(criteria.len(), 2, "D1 and NONE");
    assert_eq!(criteria[0].0, "D1");
    assert!(
        criteria[0]
            .1
            .contains("standard folder for this file's type"),
        "{}",
        criteria[0].1
    );
    assert!(instructions.contains("operating system's standard folder"));
    // The answer is explainable from the payload alone: the only candidate is
    // the type default, so `D1` or `NONE` is a decision about that folder and
    // nothing else.
    assert!(context.validate_decision("D1").is_ok());
}

// ---------------------------------------------------------------------------
// `--select` and `--format json`
// ---------------------------------------------------------------------------

#[test]
fn v136_select_still_names_the_same_destinations() {
    let fixture = Png::new("select");
    let normalized = fixture.normalized();
    let candidates = fixture.candidates(&normalized);

    // The menu numbers rows 1..n next to the ids; the answer is a number, so the
    // number has to keep meaning the same destination.
    let menu = select_view::render_menu(&fixture.target, &candidates, false, false);
    let prior_row = format!("{:>3}) D{}", COMPETITORS + 1, COMPETITORS + 1);
    assert!(
        menu.contains(&prior_row),
        "the prior is row {} (id D{}): {menu}",
        COMPETITORS + 1,
        COMPETITORS + 1
    );
    // The menu does not print `0 related files` for it either: a human sees the
    // same basis the classifier is given.
    assert!(
        menu.contains("score 0.00  (type default, no index evidence)"),
        "{menu}"
    );
    assert!(!menu.contains("(0 related files)"), "{menu}");

    // Answering that number still resolves the prior by position.
    let chosen = parse_select_command(&format!("{}", COMPETITORS + 1), candidates.len())
        .expect("a valid answer");
    match chosen {
        kaseifu::operations::select::SelectCommand::Choose(index) => {
            assert_eq!(
                candidates[index].path,
                fixture.pictures,
                "number {} selects the prior",
                COMPETITORS + 1
            );
            assert_eq!(candidates[index].id, format!("D{}", COMPETITORS + 1));
        }
        other => panic!("expected a selection, got {other:?}"),
    }
    // Row 1 and its id are still the top-ranked directory.
    assert_eq!(candidates[0].id, "D1");
    assert_eq!(candidates[0].path, fixture.root.join("albums/album-01"));
}

#[test]
fn v136_discover_json_stays_additive_for_a_prior() {
    let fixture = Png::new("json");
    let normalized = fixture.normalized();
    let candidates = fixture.candidates(&normalized);

    // The `discover --format json` document is `Vec<CandidateDestination>`.
    // Issue #24 changes what the prior's `reasons` say and nothing else about
    // the document: the same keys in the same order, with `origin` as the one
    // key #18 added. Key order is a property of the struct, so it is asserted on
    // the serialized text (serde_json parses objects into a sorted map).
    let keys = [
        "\"id\"",
        "\"path\"",
        "\"score\"",
        "\"evidence_count\"",
        "\"reasons\"",
        "\"origin\"",
    ];
    let prior = candidates.last().expect("the prior is last");
    assert_eq!(prior.id, format!("D{}", COMPETITORS + 1));
    let prior_text = serde_json::to_string(prior).expect("prior JSON");
    let spotlight = &candidates[0];
    let spotlight_text = serde_json::to_string(spotlight).expect("candidate JSON");
    for text in [&spotlight_text, &prior_text] {
        let positions: Vec<usize> = keys
            .iter()
            .map(|key| text.find(key).unwrap_or_else(|| panic!("{key} in {text}")))
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "the historical keys keep their order: {text}"
        );
    }
    assert!(
        prior_text.ends_with("\"origin\":\"prior\"}"),
        "{prior_text}"
    );
    assert!(
        spotlight_text.ends_with("\"origin\":\"spotlight\"}"),
        "{spotlight_text}"
    );

    // Nothing was removed or renamed, so a reader that only knows the five
    // historical keys still reads the document; a reader that never learned
    // about `origin` reads it back as the historical default.
    let parsed: serde_json::Value = serde_json::from_str(&prior_text).expect("JSON");
    let mut present: Vec<&str> = parsed
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    present.sort_unstable();
    assert_eq!(
        present,
        vec!["evidence_count", "id", "origin", "path", "reasons", "score"],
        "the historical key set plus origin, nothing else"
    );
    let historical = spotlight_text.replace(",\"origin\":\"spotlight\"", "");
    let without_origin: CandidateDestination =
        serde_json::from_str(&historical).expect("a pre-#18 document still reads");
    assert_eq!(without_origin.origin, CandidateOrigin::Spotlight);
    assert_eq!(without_origin.id, spotlight.id);
    assert_eq!(without_origin.path, spotlight.path);

    // The prior's reason is the only content change: it names the type now.
    assert_eq!(
        prior.reasons,
        vec!["standard folder for pictures (type default for png)".to_string()]
    );
}

// ---------------------------------------------------------------------------
// The same documents as the CLI prints them
// ---------------------------------------------------------------------------

/// One child process' view of the fixture: an isolated `HOME` holding both the
/// target and its Pictures folder, and a fake `mdfind` first on `PATH`.
struct Cli {
    root: PathBuf,
    home: PathBuf,
    bin: PathBuf,
    target: PathBuf,
}

impl Cli {
    fn new(tag: &str) -> Self {
        // `CARGO_TARGET_TMPDIR` is the sanctioned sandbox; the `/var` and
        // `$TMPDIR` shapes are refused destinations by design, so a fixture
        // there would never produce a candidate.
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("v136-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let bin = root.join("bin");
        let pictures = home.join("Pictures");
        std::fs::create_dir_all(home.join("inbox")).expect("inbox");
        std::fs::create_dir_all(&pictures).expect("pictures");
        std::fs::create_dir_all(&bin).expect("bin");
        let target = home.join("inbox").join(PNG_NAME);
        std::fs::write(&target, b"png").expect("target");

        let mut script = String::from("#!/bin/sh\n");
        for index in 1..=COMPETITORS {
            let directory = pictures.join(format!("album-{index:02}"));
            std::fs::create_dir_all(&directory).expect("album");
            let path = directory.join(format!("chart-common-scale-{index:02}.png"));
            std::fs::write(&path, b"png").expect("similar file");
            script.push_str(&format!(
                "printf '%s\\n' '{}'\n",
                path.to_string_lossy().replace('\'', "'\\''")
            ));
        }
        let mdfind = bin.join("mdfind");
        std::fs::write(&mdfind, script).expect("fake mdfind");
        std::fs::set_permissions(
            &mdfind,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
        )
        .expect("fake mdfind executable");

        Self {
            root,
            home,
            bin,
            target,
        }
    }

    /// Isolated home, stubbed index, no key, unreachable Jev endpoint: the two
    /// commands under test never consult Jev.
    fn run(&self, args: &[&str]) -> String {
        use std::process::{Command as ProcessCommand, Stdio};
        use std::time::{Duration, Instant};

        let path = format!(
            "{}:{}",
            self.bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut child = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"))
            .args(args)
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .env("PATH", path)
            .env("NO_COLOR", "1")
            .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
            .env("KASEIFU_KEY_SOURCE", "env")
            .env("JEV_API_URL", "http://127.0.0.1:9")
            .env_remove("JEV_API_BASE_URL")
            .env_remove("JEV_API_KEY")
            .env_remove("JEV_MODEL")
            .env_remove("KASEIFU_DEBUG")
            .env_remove("KASEIFU_COMPLETION_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("kaseifu spawns");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match child.try_wait().expect("try_wait") {
                Some(_) => break,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let output = child.wait_with_output().expect("collect output");
                    panic!(
                        "kaseifu {args:?} exceeded the deadline: {} {}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        let output = child.wait_with_output().expect("collect output");
        assert!(
            output.status.success(),
            "kaseifu {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn candidate_documents(json: &str) -> Vec<serde_json::Value> {
    serde_json::from_str(json.trim()).expect("a candidate list document")
}

#[test]
fn v136_the_cli_offers_the_same_prior_in_discover_and_select_json() {
    let cli = Cli::new("json");
    let target = cli.target.to_string_lossy().to_string();

    let discovered = candidate_documents(&cli.run(&["discover", &target, "--format", "json"]));
    assert_eq!(discovered.len(), COMPETITORS + 1, "{discovered:?}");
    let ids: Vec<&str> = discovered
        .iter()
        .map(|c| c["id"].as_str().unwrap_or_default())
        .collect();
    let expected: Vec<String> = (1..=COMPETITORS + 1).map(|n| format!("D{n}")).collect();
    assert_eq!(ids, expected);

    let prior = discovered.last().expect("the prior is last");
    assert_eq!(prior["origin"], "prior");
    assert_eq!(prior["score"], 0.0);
    assert_eq!(prior["evidence_count"], 0);
    assert_eq!(
        prior["path"].as_str().unwrap_or_default(),
        cli.home.join("Pictures").to_string_lossy(),
        "the prior is the standard folder of the isolated home"
    );
    assert_eq!(
        prior["reasons"][0],
        "standard folder for pictures (type default for png)"
    );
    // The ranked candidates keep the document #18 shipped, including the
    // `origin` key it added; nothing else changed for them.
    assert_eq!(discovered[0]["origin"], "spotlight");
    assert!(discovered[0]["evidence_count"].as_u64().unwrap_or(0) >= 1);

    // `--select --format json` lists the same candidates, so the number a human
    // answers in the menu still names the destination it did before.
    let offered =
        candidate_documents(&cli.run(&["organize", &target, "--select", "--format", "json"]));
    assert_eq!(offered.len(), discovered.len());
    for (listed, selected) in discovered.iter().zip(offered.iter()) {
        assert_eq!(listed["id"], selected["id"]);
        assert_eq!(listed["path"], selected["path"]);
        assert_eq!(listed["origin"], selected["origin"]);
    }
    // Listing moves nothing and writes no journal.
    assert!(cli.target.exists(), "nothing moved");
    assert!(
        !cli.home
            .join("Library/Application Support/kaseifu/kaseifu.db")
            .exists(),
        "no journal was written"
    );
}
