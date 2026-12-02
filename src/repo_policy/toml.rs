//! `.kaseifu.toml` schema and parsing.
//!
//! The file is a committed, read-only input: kaseifu parses it and never
//! writes or generates it. Unknown keys are rejected so a typo fails loudly
//! instead of silently changing where files go, the same convention the user
//! configuration file follows.
//!
//! ```toml
//! [[rule]]
//! name = "site-owned-content"
//! match_glob = "content/{project}/**"
//! match_contains = "sites/thch-vape"
//! destination = "sites/thch-vape/content/"
//! reason = "content that names thch-vape belongs to that site"
//! ```
//!
//! A destination can also read a `{name}` capture of its own pattern
//! (`match_glob = "content/{project}/sites/{site}/**"` with
//! `destination = "sites/<site>/content/"`; the capture is written with angle
//! brackets there - `{site}` would be a literal directory name and is refused);
//! `match_contains` is the optional filter for a site the path does not name.
//!
//! An optional `match_text_contains` lets one rule use the candidate file's own
//! text as evidence (issue #41). It is opt-in per rule: a rule without it reads
//! nothing. Only UTF-8 plain text and Markdown are supported, the value is one
//! literal string matched case-sensitively, and a format it cannot read makes the
//! rule miss - never a path-only match. No media format (PDF, images, audio,
//! video, office documents) is read at all: issue #42 decided that none is
//! supported in this release, with the reasons and the reopening conditions in
//! `documents/plans/dev/20261201d-repo-policy-media-scope.md`.

use anyhow::{Context, Result};
use serde::Deserialize;

/// File name of the repository policy at the root of a workspace.
pub const POLICY_FILE_NAME: &str = ".kaseifu.toml";

/// Top-level policy document (`[[rule]]` array).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PolicyFile {
    /// Rules in file order; the first matching rule wins.
    #[serde(default)]
    pub rule: Vec<RuleEntry>,
}

/// One `[[rule]]` table, exactly as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RuleEntry {
    /// Optional label shown in the proposal (`rule #N` when absent).
    #[serde(default)]
    pub name: Option<String>,
    /// Pattern matched against the path relative to the policy root.
    pub match_glob: String,
    /// Substrings the same relative path must contain (all of them).
    #[serde(default)]
    pub match_contains: Option<OneOrMany>,
    /// One literal string the file's own text must contain.
    ///
    /// Only a rule that sets this reads text (issue #41): a rule without the
    /// field never opens the candidate file, so an existing policy keeps its
    /// zero-I/O behaviour. Only UTF-8 plain text and Markdown are supported, a
    /// format it cannot read makes the rule miss rather than fall back to its
    /// path, and the value is matched literally (no trim, no case folding, no
    /// Unicode normalisation). No media format is read at all (issue #42).
    #[serde(default)]
    pub match_text_contains: Option<String>,
    /// Destination directory relative to the policy root.
    pub destination: String,
    /// Why the rule exists (shown in the proposal).
    #[serde(default)]
    pub reason: Option<String>,
}

/// `match_contains` accepts one string or a list of strings.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    /// The strings as a list.
    pub fn into_vec(self) -> Vec<String> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

/// Parse the policy text (structure only; rule semantics are checked when the
/// policy is built, which has the file path for one clear message).
pub(super) fn parse(text: &str) -> Result<PolicyFile> {
    toml::from_str(text).context("parse repository policy TOML")
}
