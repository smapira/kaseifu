//! v0.8.0 finish-batch tests: ZC-9 (watch wording) and ZC-10 (README quick
//! start).
//!
//! ZC-9 is pinned through the functions the watcher actually uses
//! (`generic::watch_line`, `runner::outcome_text`), because `watch` itself
//! loops forever; the CLI start line is covered by a short-lived real run in
//! the batch's measurement record. ZC-10 reads README.md from the repository
//! root: the quick start must come first, keep the old install / first-run
//! information, and resolve every in-page link.

use std::path::{Path, PathBuf};

use kaseifu::presentation::renderers::generic;
use kaseifu::watch::runner::{ProcessOutcome, outcome_text};

// ---------------------------------------------------------------------------
// ZC-9: watch wording uses the shared mode vocabulary
// ---------------------------------------------------------------------------

#[test]
fn watch_start_line_states_the_mode_with_the_shared_vocabulary() {
    let dry = generic::watch_line("start", "/tmp/inbox", true, false);
    assert_eq!(dry, "watch /tmp/inbox start (dry run (no files moved))");
    let execute = generic::watch_line("start", "/tmp/inbox", false, false);
    assert_eq!(execute, "watch /tmp/inbox start (execute mode)");
    for line in [&dry, &execute] {
        assert!(!line.contains("dry-run"), "{line}");
        assert!(
            !line.contains(": true") && !line.contains(": false"),
            "no raw boolean: {line}"
        );
        assert!(line.is_ascii(), "{line}");
    }
}

#[test]
fn watch_move_log_line_speaks_the_shared_dry_run_vocabulary() {
    let text = outcome_text(
        Path::new("/inbox/note.txt"),
        &ProcessOutcome::WouldMove {
            destination: PathBuf::from("/archive/note.txt"),
        },
    );
    assert_eq!(
        text,
        "would move /inbox/note.txt -> /archive/note.txt (dry run (no files moved))\n"
    );
    assert!(!text.contains("dry-run"), "{text}");
}

#[test]
fn watch_executed_move_log_line_is_unchanged() {
    let text = outcome_text(
        Path::new("/inbox/note.txt"),
        &ProcessOutcome::Moved {
            operation_id: "op-1".to_string(),
            destination: PathBuf::from("/archive/note.txt"),
        },
    );
    assert!(
        text.starts_with("moved   /inbox/note.txt -> /archive/note.txt"),
        "{text}"
    );
    assert!(text.contains("operation: op-1"), "{text}");
}

// ---------------------------------------------------------------------------
// ZC-10: README quick start and the documentation map
// ---------------------------------------------------------------------------

fn read_readme() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md"))
        .expect("README.md readable")
}

#[test]
fn readme_quick_start_comes_first_and_covers_the_one_command_flow() {
    let readme = read_readme();
    let quick = readme.find("## Quick Start").expect("Quick Start heading");
    let how = readme
        .find("## How it works")
        .expect("How it works heading");
    assert!(
        quick < how,
        "Quick Start must come before the design section"
    );
    assert!(
        quick < readme.len() / 2,
        "the quick start must be in the first half of the README"
    );
    let section = &readme[quick..how];
    for needle in [
        "cargo install kaseifu",
        "kaseifu classify ~/Desktop/example.pdf",
        "kaseifu doctor",
        "kaseifu setup",
        "kaseifu organize",
        "KASEIFU_KEY_SOURCE",
        "kaseifu inspect",
        "cargo install --path .",
        "git clone https://github.com/smapira/kaseifu.git",
    ] {
        assert!(section.contains(needle), "quick start lost: {needle}");
    }
}

/// The README is the landing page: it keeps the top-level sections and hands
/// the detail to the guides and the reference set. ZC-10 moved from "every
/// detail section lives in the README" to "the README links to the document
/// that owns it", so the check now follows those links instead of the old
/// headings.
#[test]
fn readme_keeps_the_landing_sections_and_every_link_resolves() {
    let readme = read_readme();
    for heading in [
        "## Introduction",
        "## Key features",
        "## Quick Start",
        "## How it works",
        "## Commands",
        "## Documentation",
        "## Safety",
        "## Benchmark",
        "## Development",
        "## License",
    ] {
        assert!(
            readme.contains(heading),
            "missing README section: {heading}"
        );
    }

    let anchors = heading_anchors(&readme);
    for target in link_targets(&readme) {
        assert!(
            anchors.contains(&target),
            "#{target} does not resolve to a README heading"
        );
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = relative_links(&readme);
    assert!(
        files.len() >= 10,
        "the README hands its detail to documents: {files:?}"
    );
    for (target, fragment) in files {
        let path = root.join(&target);
        assert!(path.exists(), "README links to a missing file: {target}");
        if let Some(fragment) = fragment {
            let document = std::fs::read_to_string(&path).expect("read the linked document");
            assert!(
                heading_anchors(&document).contains(&fragment),
                "#{fragment} does not resolve to a heading in {target}"
            );
        }
    }
}

/// Every `](#anchor)` target, in order of appearance.
fn link_targets(readme: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut rest = readme;
    while let Some(index) = rest.find("](#") {
        let after = &rest[index + 3..];
        if let Some(end) = after.find(')') {
            targets.push(after[..end].to_string());
        }
        rest = after;
    }
    targets
}

/// Every relative Markdown link target (`](path)`), excluding anchors and
/// absolute URLs, in order of appearance.
/// Every relative link, as `(path, fragment)`. A link that carries an anchor
/// splits into the file it opens and the heading inside it; an anchor-only link
/// is checked against the README's own headings instead.
fn relative_links(readme: &str) -> Vec<(String, Option<String>)> {
    let mut targets = Vec::new();
    let mut rest = readme;
    while let Some(index) = rest.find("](") {
        let after = &rest[index + 2..];
        let Some(end) = after.find(')') else { break };
        let target = &after[..end];
        if !target.starts_with('#')
            && !target.starts_with("http://")
            && !target.starts_with("https://")
            && !target.starts_with("mailto:")
        {
            let (path, fragment) = match target.split_once('#') {
                Some((path, fragment)) => (path, Some(fragment.to_string())),
                None => (target, None),
            };
            targets.push((path.trim_start_matches("./").to_string(), fragment));
        }
        rest = after;
    }
    targets
}

/// Slugified heading anchors (GitHub rules: lowercase, spaces to `-`, other
/// punctuation dropped, `_` and `-` kept).
fn heading_anchors(readme: &str) -> Vec<String> {
    readme
        .lines()
        .filter_map(|line| line.strip_prefix('#'))
        .map(|line| slugify(line.trim_start_matches('#').trim()))
        .collect()
}

fn slugify(heading: &str) -> String {
    heading
        .chars()
        .filter_map(|character| match character {
            'a'..='z' | '0'..='9' | '-' | '_' => Some(character),
            'A'..='Z' => Some(character.to_ascii_lowercase()),
            ' ' => Some('-'),
            _ => None,
        })
        .collect()
}
