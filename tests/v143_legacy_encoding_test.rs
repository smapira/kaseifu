//! Issue #65: a text file in a legacy encoding is read, not refused.
//!
//! The owner measured on an isolated indexed volume (2026-12-12) that a folder of
//! Shift_JIS documents had no body text in the Spotlight index at all (0 of 2
//! matched a term that matched 2 of 2 as UTF-8), while a mixed folder gained the
//! sibling (0 of 1 -> 1 of 1) once the target's bytes were decoded. So the
//! Discovery gain is a mixed folder, and the policy gain is every file: a
//! `match_text_contains` rule used to miss silently on non-UTF-8 bytes.
//!
//! Fixtures are synthetic: the Shift_JIS and EUC-JP bytes were produced with
//! `iconv -f UTF-8 -t SHIFT_JIS` and `iconv -f UTF-8 -t EUC-JP`.

use std::path::{Path, PathBuf};

use kaseifu::repo_policy::{self, LocalRuleText, TextRefusal};

/// `会議の議事録` in Shift_JIS, produced with `iconv -f UTF-8 -t SHIFT_JIS`.
const MEETING_SJIS: &[u8] = b"\x89\xEF\x8B\x63\x82\xCC\x8B\x63\x8E\x96\x98\x5E";

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-sandboxes")
            .join(format!("v143-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox");
        Self { root }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The reader decodes a legacy body, and Discovery gets the same terms a UTF-8
/// copy of the same file would give.
#[test]
fn v143_a_shift_jis_body_is_read_and_becomes_terms() {
    let sandbox = Sandbox::new("terms");
    let legacy = sandbox.root.join("legacy.txt");
    std::fs::write(&legacy, MEETING_SJIS).expect("legacy fixture");
    let utf8 = sandbox.root.join("utf8.txt");
    std::fs::write(&utf8, "会議の議事録".as_bytes()).expect("utf8 fixture");

    let decoded = repo_policy::extract_text(&legacy).expect("a Shift_JIS body is evidence");
    assert_eq!(decoded, "会議の議事録");
    assert_eq!(
        kaseifu::discovery::body_query_terms(&legacy),
        kaseifu::discovery::body_query_terms(&utf8),
        "the same words, whichever encoding the file was saved in"
    );
}

/// A policy rule that opts into the body now matches a legacy file. Before this
/// change the rule missed silently, which is the failure the owner asked to fix.
#[test]
fn v143_a_policy_rule_matches_a_shift_jis_body() {
    let sandbox = Sandbox::new("policy");
    let repo = sandbox.root.join("repo");
    std::fs::create_dir_all(repo.join("content")).expect("content dir");
    std::fs::create_dir_all(repo.join("filed")).expect("destination dir");
    let target = repo.join("content/minutes.txt");
    std::fs::write(&target, MEETING_SJIS).expect("legacy fixture");
    std::fs::write(
        repo.join(repo_policy::POLICY_FILE_NAME),
        r#"
[[rule]]
name = "by-body"
match_glob = "content/**"
match_text_contains = "会議"
destination = "filed/"
reason = "the body is a meeting note"
"#,
    )
    .expect("policy file");

    let policy = repo_policy::load(&repo).expect("the policy compiles");
    let rule = policy
        .matching_rule(&target, "content/minutes.txt", &LocalRuleText::default())
        .expect("the body rule matches the decoded Shift_JIS body");
    assert_eq!(rule.0.label(), "by-body");
}

/// A binary file is still not evidence: decoding must not turn an image or an
/// archive into a body.
#[test]
fn v143_a_binary_file_is_still_refused() {
    let sandbox = Sandbox::new("binary");
    let png = sandbox.root.join("photo.txt");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR").expect("binary fixture");
    assert_eq!(
        repo_policy::extract_text(&png),
        Err(TextRefusal::Binary),
        "a .txt name does not make binary bytes text"
    );
}
