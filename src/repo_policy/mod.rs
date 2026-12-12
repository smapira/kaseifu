//! Repository policy file (`.kaseifu.toml`): `pattern -> destination` rules.
//!
//! kaseifu answers "where does this file belong?" from discovered evidence and
//! one classifier call. A repository can now state a placement rule itself, in
//! a file committed next to the code it governs:
//!
//! ```toml
//! [[rule]]
//! name = "site-owned-content"
//! match_glob = "content/{project}/sites/{site}/**"
//! destination = "sites/<site>/content/"
//! reason = "content filed under a site folder belongs to that site"
//! ```
//!
//! A matching rule is stronger evidence than the classifier, so a hit decides
//! the file on its own: Discovery and Jev are not consulted, the proposal states
//! the rule name and its reason, and everything else stays the same (dry run by
//! default, `--execute` only, journal plus `undo`, never-a-destination rules,
//! collision refusal). A repository without the file behaves exactly as before.
//!
//! # Matching
//!
//! `match_glob` must match the whole path relative to the workspace root, so
//! `content/{project}/**` covers everything under `content/<project>/` and
//! nothing outside it. `match_contains` (optional; every entry must appear) is a
//! substring test on the same relative path: directory names and the file name,
//! never the file body. A site the path does not name cannot be matched from the
//! path at all; a project that belongs to one site pins that destination in its
//! own rule instead.
//!
//! # Content matching (issue #41)
//!
//! `match_text_contains` (optional; one literal string) lets a single rule use
//! the candidate file's own text as one more condition:
//!
//! ```toml
//! [[rule]]
//! name = "hearing-notes-to-thch-vape"
//! match_glob = "content/cannabis-rescheduling-hearing-2026/**"
//! match_text_contains = "commissioned for thch-vape"
//! destination = "sites/thch-vape/content/"
//! reason = "this project is commissioned for thch-vape"
//! ```
//!
//! The rules of that field, as decided in #41:
//!
//! - **Opt-in per rule.** A rule without it reads nothing: the reader is only
//!   consulted after that rule's path conditions hold and only because the rule
//!   asked. An existing policy keeps its zero-I/O behaviour exactly.
//! - **AND with the path conditions.** `match_glob` stays required, and every
//!   `match_contains` entry still has to appear; the text must also contain the
//!   literal string. All conditions or no match.
//! - **A literal, case-sensitive substring.** No trimming, case folding, token
//!   boundaries or Unicode normalisation: the needle is compared byte-for-byte
//!   against the decoded text.
//! - **Plain text and Markdown only** (`.txt`, `.md`, `.markdown`, extension
//!   compared case-insensitively). The bytes must be valid UTF-8: a file that
//!   is not is refused rather than decoded with replacements, so bytes that
//!   merely spell the needle cannot become evidence. Media - PDF, images,
//!   audio, video, office documents - is not read at all: #42 decided that no
//!   media format is supported in this release, so such a file is
//!   [`TextRefusal::UnsupportedFormat`] and the rule that asked does not match.
//!   The reason for that decision, and what would reopen a format, are in
//!   `documents/plans/dev/20261201d-repo-policy-media-scope.md`. A format the
//!   list does not name is never assumed readable, and a future format arrives
//!   with its own recorded decision rather than an entry added quietly.
//! - **A refused extraction is a non-match, never a path-only match.** An
//!   unsupported format, an unreadable path, a path that is not a regular file
//!   (a symbolic link is followed to its target), a file above
//!   [`MATCH_TEXT_MAX_BYTES`] or an empty body all mean "this rule did not
//!   match"; the next rule is tried and a path-only reading of the same rule
//!   never happens. Each refusal carries a named reason ([`TextRefusal`]) at
//!   the extraction seam, so "the file was refused" is distinguishable in code
//!   and tests from "the text was there and did not contain the needle"; both
//!   are the same non-match for the rule, and neither reaches the output
//!   (#42).
//! - **No body in diagnostics.** A hit reports the rule label, its pattern, the
//!   destination and the author's `reason`, exactly as before; the text is
//!   evidence for the decision and is never printed, logged or written. The
//!   author who wants the output to explain a content match says so in `reason`.
//! - **Read once per evaluation, no persistent cache.** One `evaluate` call
//!   reads the file at most once even when several rules opt in, and keeps
//!   nothing afterwards.
//!
//! A policy that sets the field cannot be read by a kaseifu that predates it:
//! the parser rejects unknown keys, so an older binary fails to load the policy
//! and moves nothing. That is the intended fail-closed behaviour; no schema
//! version marker is involved.
//!
//! # Workspace
//!
//! The workspace of a file is the nearest directory at or above the file's own
//! directory that holds a `.kaseifu.toml`. The search stops at the user's home
//! directory, so a policy file above the home cannot govern a person's files (a
//! file outside the home is searched up to the filesystem root, so a project on
//! another volume can carry its own policy). The workspace root is also the
//! boundary for a rule's destination: a destination written as an absolute path,
//! or with a `.` or `..` element, is rejected when the file is read (an error
//! that names the file and the rule), and a destination that resolves outside
//! the root - through a symbolic link - is refused (REVIEW). The policy file is
//! read-only input that kaseifu never writes.
//!
//! This module owns parsing, matching and destination resolution. Whether a
//! resolved destination may actually be used (existing directory, not a
//! never-a-destination shape, no collision, inside the workspace) is decided by
//! `operations::plan::build_rule_move_plan`, next to the same checks the other
//! plan builders use.

mod decoding;
mod glob;
mod importer;
mod toml;
mod write;

use anyhow::{Context, Result, bail};
use std::cell::RefCell;
use std::path::{Component, Path, PathBuf};

pub use glob::{Captures, Glob, Template};
pub use toml::POLICY_FILE_NAME;
pub use write::{AddReport, AddStatus, NewRule, add_rule, list_rules};

/// Prefix the journal selection of a rule-driven move carries.
///
/// The journal column is `candidate_id`; a rule move records `rule:<label>`
/// there and leaves the classifier numbers NULL, the same way `rename` records
/// its naming rule. `undo` needs only the two paths, so no schema change is
/// involved.
pub const RULE_ID_PREFIX: &str = "rule:";

/// One validated rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// 1-based position in the file (labels a rule without a name).
    pub index: usize,
    /// Optional author-supplied label.
    pub name: Option<String>,
    /// Pattern matched against the path relative to the workspace root.
    pub match_glob: Glob,
    /// Substrings the relative path must contain (all of them, case-sensitive).
    pub match_contains: Vec<String>,
    /// One literal substring the file's text must contain (case-sensitive).
    ///
    /// `None` for a rule that reads nothing: the only rules that open the
    /// candidate file are the ones that set this (issue #41).
    pub match_text_contains: Option<String>,
    /// Destination directory template, relative to the workspace root.
    pub destination: Template,
    /// Why the rule exists.
    pub reason: Option<String>,
}

impl Rule {
    /// The label shown to the user (`<name>`, or `rule #<index>`).
    pub fn label(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| format!("rule #{}", self.index))
    }

    /// Whether this rule reads the candidate file at all (issue #41).
    pub fn reads_text(&self) -> bool {
        self.match_text_contains.is_some()
    }

    /// Compile and validate one `[[rule]]` table.
    fn compile(index: usize, entry: toml::RuleEntry) -> Result<Self> {
        let match_glob = Glob::compile(entry.match_glob.trim())
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        let destination = Template::parse(entry.destination.trim())
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        validate_destination_path(&destination)?;
        validate_placeholders(&match_glob, &destination)?;
        let match_contains = entry
            .match_contains
            .map(toml::OneOrMany::into_vec)
            .unwrap_or_default();
        validate_contains("match_contains", &match_contains)?;
        // The needle is kept exactly as written (no trim): the comparison is
        // literal. A value that is empty or only whitespace cannot say anything
        // about a file, so it is a policy error rather than a silent no-match.
        if let Some(needle) = entry.match_text_contains.as_deref()
            && needle.trim().is_empty()
        {
            bail!("match_text_contains is empty; a rule that reads text needs a substring");
        }
        Ok(Self {
            index,
            name: entry
                .name
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty()),
            match_glob,
            match_contains,
            match_text_contains: entry.match_text_contains,
            destination,
            reason: entry.reason.filter(|reason| !reason.trim().is_empty()),
        })
    }

    /// True when this rule matches one file.
    ///
    /// The path conditions are tested first, so a rule that opts in to text
    /// matching still reads nothing when its path already fails. Only then is
    /// [`RuleText::read`] called, and only when the rule set
    /// `match_text_contains` (issue #41): a rule without the field performs no
    /// I/O at all.
    ///
    /// `None` means the rule does not match - including "the text could not be
    /// read or is not a supported format". A refused extraction never degrades
    /// into a path-only match.
    fn matches(&self, file: &Path, relative: &str, text: &dyn RuleText) -> Option<Captures> {
        if !self
            .match_contains
            .iter()
            .all(|needle| relative.contains(needle.as_str()))
        {
            return None;
        }
        let captures = self.match_glob.matches(relative)?;
        let Some(needle) = self.match_text_contains.as_deref() else {
            return Some(captures);
        };
        let body = text.read(file)?;
        body.contains(needle).then_some(captures)
    }
}

/// A policy file loaded from one workspace root.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoPolicy {
    /// The directory that holds `.kaseifu.toml` (the workspace root).
    pub root: PathBuf,
    /// Rules in file order; the first match wins.
    pub rules: Vec<Rule>,
}

impl RepoPolicy {
    /// The first rule that matches `file`, with its captures.
    ///
    /// `file` is the candidate (absolute), `relative` its spelling under the
    /// policy root, and `text` the reader a rule may opt into. The reader is
    /// consulted only by a rule that sets `match_text_contains` and whose path
    /// conditions already hold, and the same reader reuses the text it already
    /// read, so a file behind several opted-in rules is read once.
    pub fn matching_rule(
        &self,
        file: &Path,
        relative: &str,
        text: &dyn RuleText,
    ) -> Option<(&Rule, Captures)> {
        self.rules.iter().find_map(|rule| {
            rule.matches(file, relative, text)
                .map(|captures| (rule, captures))
        })
    }
}

/// The body text a rule opted in to match (issue #41).
///
/// Implementations are only asked for a rule that sets `match_text_contains`
/// and whose path conditions already hold, so a policy written the pre-#41 way
/// performs no I/O. `None` means "this text is not available" - an unsupported
/// format, an unreadable or oversized file, an empty body - and the rule that
/// asked does not match rather than falling back to its path. The production
/// implementation names the reason for its refusal ([`extract_text`] and
/// [`TextRefusal`]), so "refused" and "the text did not contain the needle"
/// are distinguishable where the extraction happens (issue #42).
///
/// Implementations must not log the body or carry it into a report: the text is
/// only evidence for the decision, and diagnostics name the rule and its author
/// reason, never the body or a matched snippet.
pub trait RuleText {
    fn read(&self, file: &Path) -> Option<String>;
}

/// The largest file `match_text_contains` will read (1 MiB).
///
/// A rule is written about a committed note or document, so the cap keeps a
/// stray large file from being read at all; a larger file simply does not match.
/// The size is checked from metadata before the file is opened, and again on
/// the read itself (one byte over the limit) so a file that grew in between
/// cannot be read past it.
pub const MATCH_TEXT_MAX_BYTES: u64 = 1 << 20;

/// Extensions read directly as UTF-8 (lowercase, compared against the file's
/// extension case-insensitively). Issue #63 kept these on the plain read: it is
/// stricter than an importer (no lossy decode, no prefix) and needs no process.
const MATCH_TEXT_EXTENSIONS: [&str; 3] = ["txt", "md", "markdown"];

/// Container formats whose text comes from the platform's Spotlight importer
/// (issue #63). Measured 2026-12-12: the importer returns each format's own text
/// for a file that is not in the index, while `mdls` returns `(null)` for
/// `kMDItemTextContent` even when the file is indexed and searchable.
const IMPORTED_TEXT_EXTENSIONS: [&str; 5] = ["pdf", "docx", "html", "htm", "rtf"];

/// The largest container file handed to the importer (20 MiB, issue #63).
///
/// A PDF's text layer is small next to its imaging and fonts, so the extracted
/// bodies stay under [`MATCH_TEXT_MAX_BYTES`] while the container is large. Checked
/// from metadata before the importer is started, so an oversized file costs no
/// process and no read.
pub const IMPORTER_INPUT_MAX_BYTES: u64 = 20 << 20;

/// How long the importer may take for one file before the body is refused
/// (issue #63).
///
/// Measured 2026-12-12 on a synthetic corpus: 0.03 s for a one-page PDF and
/// 0.8-1.0 s for a DOCX or an HTML file, process start included.
///
/// A cold importer is much slower than that: on the CI runner the first PDF and
/// DOCX of a run each exceeded 5 s, which failed three tests while the same suite
/// passed locally in under a second. Fifteen seconds covers that cold start and
/// still bounds the stall: a file that needs longer is refused rather than
/// allowed to hold `select` or a batch.
pub const IMPORTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Why the candidate file's own text is not available as evidence (#42).
///
/// Issue #41 made every refusal a non-match. This type keeps the *reason*, so a
/// refused extraction is distinguishable from "the text was there and did not
/// contain the needle" - which is an `Ok` text whose `contains` is false. The
/// reason never reaches the report, the journal or a log: the rule outcome and
/// the printed explanation are the same for every variant, and a hit still
/// carries exactly the rule label, its pattern, the destination and the
/// author's `reason`.
///
/// There is deliberately no media variant. The formats this reader accepts are
/// [`MATCH_TEXT_EXTENSIONS`] and [`IMPORTED_TEXT_EXTENSIONS`], so an image, an
/// audio file or a video is [`TextRefusal::UnsupportedFormat`] rather than a
/// format someone assumed; adding one means recording the decision for it first
/// (issue #42, revised for documents by issue #63).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRefusal {
    /// The extension is not a text, Markdown or imported-document one: every media
    /// format, and every format nobody decided. Checked before the file is touched,
    /// so the verdict does not depend on the file's contents and no media byte is
    /// read to reach it.
    UnsupportedFormat,
    /// The path is not a regular file (a directory, a socket, ...).
    NotAFile,
    /// Larger than [`MATCH_TEXT_MAX_BYTES`] for the text, or than
    /// [`IMPORTER_INPUT_MAX_BYTES`] for a container file.
    TooLarge,
    /// `metadata`, `open` or `read` failed (missing, unreadable, permission).
    Unreadable,
    /// Not valid UTF-8 and not a legacy encoding this reader is confident about:
    /// a byte-order-marked UTF-16 or UTF-8 file is decoded, and Shift_JIS or EUC-JP
    /// is decoded when the detector names one of them (issue #65).
    NotUtf8,
    /// No byte-order mark and no legacy encoding this reader accepts: the bytes
    /// look like an image, an archive, a PDF or other binary. Refused rather than
    /// guessed into a body, so a rule cannot match on a decoded blob of noise.
    Binary,
    /// Valid UTF-8 with nothing in it, or an importer that reported no text (a
    /// scanned PDF without a text layer, an image-only document).
    Empty,
    /// The platform importer could not be started on this host, or its output did
    /// not carry a text attribute this reader understands. The body is not
    /// evidence in either case, so the rule does not match (issue #63).
    ImporterUnavailable,
    /// The importer did not answer within [`IMPORTER_TIMEOUT`], and its process was
    /// killed (issue #63).
    Timeout,
}

/// Read one supported file as text, or name the reason it is not evidence.
///
/// This is the production extraction step [`LocalRuleText`] uses, and the seam a
/// format enters: a format returns `Ok(text)` only when the text is the file's own
/// content, and a [`TextRefusal`] otherwise - never a partial or approximated text,
/// which could turn a truncated body into a false match (issue #42). Text and
/// Markdown are read directly; a document container is asked of the platform
/// importer ([`IMPORTED_TEXT_EXTENSIONS`], issue #63).
pub fn extract_text(file: &Path) -> std::result::Result<String, TextRefusal> {
    extract_text_with(&LocalTextSource, file)
}

/// [`extract_text`] with the text sources supplied.
///
/// The seam exists so a unit test can pin the dispatch, the caps and the refusal
/// handling without starting the platform importer: the real importer is exercised
/// by its own parser tests and by a test that skips when `mdimport` is absent.
pub fn extract_text_with(
    source: &dyn TextSource,
    file: &Path,
) -> std::result::Result<String, TextRefusal> {
    let Some(extension) = text_extension(file) else {
        return Err(TextRefusal::UnsupportedFormat);
    };
    if MATCH_TEXT_EXTENSIONS.contains(&extension.as_str()) {
        return source.read_plain(file);
    }
    if !IMPORTED_TEXT_EXTENSIONS.contains(&extension.as_str()) {
        return Err(TextRefusal::UnsupportedFormat);
    }
    // The container's own caps are checked before the source is asked, so an
    // oversized file costs no process and no read whichever source is in use.
    let metadata = std::fs::metadata(file).map_err(|_| TextRefusal::Unreadable)?;
    if !metadata.is_file() {
        return Err(TextRefusal::NotAFile);
    }
    if metadata.len() > IMPORTER_INPUT_MAX_BYTES {
        return Err(TextRefusal::TooLarge);
    }
    let body = source.read_imported(file)?;
    if body.is_empty() {
        return Err(TextRefusal::Empty);
    }
    if body.len() as u64 > MATCH_TEXT_MAX_BYTES {
        return Err(TextRefusal::TooLarge);
    }
    Ok(body)
}

/// Where a file's own text comes from, one method per reader.
///
/// The production implementation is [`LocalTextSource`]; a test supplies its own
/// to pin dispatch and refusal handling without a process or a fixture on disk.
pub trait TextSource {
    /// Read a plain-text or Markdown file as strict UTF-8.
    fn read_plain(&self, file: &Path) -> std::result::Result<String, TextRefusal>;

    /// Ask the platform importer for a container format's text.
    fn read_imported(&self, file: &Path) -> std::result::Result<String, TextRefusal>;
}

/// The production sources: a UTF-8 read for text and Markdown, the platform
/// importer for document containers.
pub struct LocalTextSource;

impl TextSource for LocalTextSource {
    fn read_plain(&self, file: &Path) -> std::result::Result<String, TextRefusal> {
        read_plain_text(file)
    }

    fn read_imported(&self, file: &Path) -> std::result::Result<String, TextRefusal> {
        importer::read_text(file, IMPORTER_TIMEOUT)
    }
}

/// Read a text or Markdown file as strict UTF-8, refusing early on size.
fn read_plain_text(file: &Path) -> std::result::Result<String, TextRefusal> {
    use std::io::Read as _;

    // Size first: an oversized file is refused from metadata, so its bytes are
    // not read at all.
    let metadata = std::fs::metadata(file).map_err(|_| TextRefusal::Unreadable)?;
    if !metadata.is_file() {
        return Err(TextRefusal::NotAFile);
    }
    if metadata.len() > MATCH_TEXT_MAX_BYTES {
        return Err(TextRefusal::TooLarge);
    }
    // The cap is enforced on the read as well, so a file that grew between the
    // two calls (or a link repointed at a huge file) cannot be read past it: one
    // byte over the limit means "not evidence" rather than a larger match.
    let mut bytes: Vec<u8> = Vec::with_capacity(metadata.len() as usize + 1);
    let mut reader = std::fs::File::open(file)
        .map_err(|_| TextRefusal::Unreadable)?
        .take(MATCH_TEXT_MAX_BYTES + 1);
    reader
        .read_to_end(&mut bytes)
        .map_err(|_| TextRefusal::Unreadable)?;
    if bytes.len() as u64 > MATCH_TEXT_MAX_BYTES {
        return Err(TextRefusal::TooLarge);
    }
    // Encodings (issue #65): a byte-order mark wins, valid UTF-8 needs no guess,
    // and Shift_JIS / EUC-JP are decoded when the detector names one of them. A
    // refused decode is still a non-match, so an undecodable file binds no rule.
    let body = decoding::decode_text(&bytes)?;
    if body.is_empty() {
        return Err(TextRefusal::Empty);
    }
    Ok(body)
}

/// The production reader: UTF-8 plain text and Markdown, read at most once per
/// evaluation.
///
/// One `evaluate` call is about one file and several rules may opt in, so the
/// text is kept in memory for the length of that call (no persistent cache, no
/// invalidation to reason about). If the file key differs, the text is read
/// again: the struct never answers for a file it was not asked about.
#[derive(Default)]
pub struct LocalRuleText {
    loaded: RefCell<Option<(PathBuf, Option<String>)>>,
}

impl RuleText for LocalRuleText {
    fn read(&self, file: &Path) -> Option<String> {
        if let Some((known, body)) = self.loaded.borrow().as_ref()
            && known == file
        {
            return body.clone();
        }
        let body = extract_text(file).ok();
        *self.loaded.borrow_mut() = Some((file.to_path_buf(), body.clone()));
        body
    }
}

/// The lowercased extension of `file`, or `None` when it has none.
fn text_extension(file: &Path) -> Option<String> {
    file.extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
}

/// A rule that matched one file, with its destination already resolved.
///
/// The destination is absolute and normalized; whether it may be used is
/// decided by the plan layer.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleMatch {
    /// The rule label (`<name>` or `rule #N`).
    pub rule: String,
    /// The glob as written (shown next to the label).
    pub match_glob: String,
    /// The author's reason, when stated.
    pub reason: Option<String>,
    /// The resolved destination directory.
    pub destination: PathBuf,
    /// The workspace root the destination is confined to.
    pub workspace: PathBuf,
}

impl RuleMatch {
    /// The selection the journal records for a move this rule chose.
    pub fn journal_id(&self) -> String {
        format!("{RULE_ID_PREFIX}{}", self.rule)
    }
}

/// The line printed after a policy fails to parse because a TOML string was
/// written without quotes (issue #60).
///
/// The parser already names the line, the column and the token; what it cannot
/// say is which rule of the language was broken. A file assembled by a script,
/// an agent or a demo tape hits this most, because the quotes are the one part
/// the author did not type by hand.
pub const UNQUOTED_STRING_HINT: &str =
    "hint: TOML strings need quotes: name = \"notes-to-inbox\" or name = 'notes-to-inbox'";

/// True when the failure is a TOML string written without quotes.
///
/// Only the parser's own wording is inspected, so a policy that fails for any
/// other reason keeps exactly the message and exit code it had.
pub fn is_unquoted_string(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.to_string().contains("invalid string"))
}

/// Load the policy of one workspace root.
///
/// A missing file is not an error here (callers look the root up first); a
/// file that exists but cannot be read, parsed or validated is an error, and
/// nothing is moved: a broken policy must not silently fall back to the
/// classifier.
pub fn load(root: &Path) -> Result<RepoPolicy> {
    let path = root.join(POLICY_FILE_NAME);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("read repository policy {}", path.display()))?;
    Ok(RepoPolicy {
        root: root.to_path_buf(),
        rules: rules_from_text(&path, &text)?,
    })
}

/// Parse and validate the rules of one policy file's text.
///
/// `path` is only used in messages. A caller that is about to write the file
/// runs this on the text it intends to write, so a rule that would make the
/// policy unreadable is refused before anything is written (issue #60).
pub(super) fn rules_from_text(path: &Path, text: &str) -> Result<Vec<Rule>> {
    let file =
        toml::parse(text).with_context(|| format!("repository policy {}", path.display()))?;
    let mut rules: Vec<Rule> = Vec::with_capacity(file.rule.len());
    for (offset, entry) in file.rule.into_iter().enumerate() {
        let index = offset + 1;
        let rule = Rule::compile(index, entry)
            .with_context(|| format!("repository policy {} (rule #{index})", path.display()))?;
        if let Some(name) = rule.name.as_deref()
            && rules
                .iter()
                .any(|existing| existing.name.as_deref() == Some(name))
        {
            bail!(
                "repository policy {} (rule #{index}): duplicate rule name `{name}`",
                path.display()
            );
        }
        rules.push(rule);
    }
    Ok(rules)
}

/// The nearest workspace root at or above `start`.
///
/// `home` bounds the search: the walk never ascends above it, so a policy file
/// outside the user's home cannot govern their files. `None` means "walk to the
/// filesystem root".
pub fn locate_root(start: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(dir) = current {
        if dir.join(POLICY_FILE_NAME).is_file() {
            return Some(dir.to_path_buf());
        }
        if home.is_some_and(|home| home == dir) {
            return None;
        }
        current = dir.parent();
    }
    None
}

/// Consult the policy that governs `file`.
///
/// - `Ok(None)`: no policy file, or no rule matched (the classifier decides,
///   exactly as before),
/// - `Ok(Some(hit))`: a rule matched; the caller plans the move,
/// - `Err`: the policy exists but is broken (nothing must move).
///
/// `home` bounds the workspace lookup (see [`locate_root`]); production passes
/// the user's home directory, tests pass an isolated sandbox.
pub fn evaluate(file: &Path, home: Option<&Path>) -> Result<Option<RuleMatch>> {
    let source = absolute(file);
    let Some(parent) = source.parent() else {
        return Ok(None);
    };
    let Some(root) = locate_root(parent, home) else {
        return Ok(None);
    };
    let policy = load(&root)?;
    let Ok(relative) = source.strip_prefix(&root) else {
        // A path that does not sit under the root (only reachable through a
        // `..` spelling) is not governed by this policy.
        return Ok(None);
    };
    let relative = relative.to_string_lossy().into_owned();
    // One reader per evaluation: the file is read at most once even when
    // several rules opt in, and nothing is kept beyond this call (#41).
    let text = LocalRuleText::default();
    let Some((rule, captures)) = policy.matching_rule(&source, &relative, &text) else {
        return Ok(None);
    };
    let resolved = root.join(rule.destination.expand(&captures));
    Ok(Some(RuleMatch {
        rule: rule.label(),
        match_glob: rule.match_glob.source().to_string(),
        reason: rule.reason.clone(),
        destination: crate::benchmark::normalize_path(&resolved),
        workspace: crate::benchmark::normalize_path(&root),
    }))
}

/// Absolute spelling of a file the user named (`.`/`..` resolved textually,
/// symbolic links kept: a file's policy is the one where the entry lives).
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Reject a destination that is absolute, empty, or escapes its root.
fn validate_destination_path(destination: &Template) -> Result<()> {
    let text = destination.source().trim();
    if text.is_empty() {
        bail!("destination must not be empty");
    }
    if text.starts_with('~') {
        bail!("destination `{text}` must be relative to the repository root, not a home path");
    }
    let path = Path::new(text);
    if path.is_absolute() {
        bail!("destination `{text}` must be relative to the repository root");
    }
    // A capture is written `<name>` in a destination; `{name}` is the pattern
    // spelling and would become a literal directory name, so a rule copied from
    // a `match_glob` fails here instead of filing files under `{site}`.
    if text.contains('{') || text.contains('}') {
        bail!("destination `{text}` must read a capture as `<name>`, not `{{name}}`");
    }
    for component in path.components() {
        match component {
            Component::Normal(_) => {}
            _ => {
                bail!("destination `{text}` must stay inside the repository root (no `.` or `..`)");
            }
        }
    }
    Ok(())
}

/// Every placeholder a destination reads must be a capture of its glob.
fn validate_placeholders(match_glob: &Glob, destination: &Template) -> Result<()> {
    for name in destination.placeholders() {
        if !match_glob
            .capture_names()
            .iter()
            .any(|capture| capture == name)
        {
            bail!(
                "destination placeholder `<{name}>` has no capture: match_glob `{}` captures {}",
                match_glob.source(),
                describe_captures(match_glob)
            );
        }
    }
    Ok(())
}

/// Human list of the captures a glob declares (for one clear message).
fn describe_captures(match_glob: &Glob) -> String {
    match match_glob.capture_names() {
        [] => "none (use `{name}` to capture a path segment)".to_string(),
        names => names
            .iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// `match_contains` entries are non-empty substrings.
fn validate_contains(field: &str, match_contains: &[String]) -> Result<()> {
    if let Some(empty) = match_contains
        .iter()
        .find(|needle| needle.trim().is_empty())
    {
        bail!("{field} has an empty entry `{empty}`");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compile a policy from text (no filesystem involved).
    fn compile(text: &str) -> Result<RepoPolicy> {
        let file = toml::parse(text)?;
        let mut rules = Vec::new();
        for (offset, entry) in file.rule.into_iter().enumerate() {
            rules.push(Rule::compile(offset + 1, entry)?);
        }
        Ok(RepoPolicy {
            root: PathBuf::from("/repo"),
            rules,
        })
    }

    /// A reader that fails the test the moment any rule asks for text. Used to
    /// prove the no-I/O promise structurally instead of inferring it from the
    /// output (issue #41 acceptance).
    struct NoRead;

    impl RuleText for NoRead {
        fn read(&self, file: &Path) -> Option<String> {
            panic!("a rule must not read text here: {}", file.display());
        }
    }

    /// A reader that hands back a fixed body and counts how often it was asked.
    struct Recorded {
        body: Option<String>,
        calls: std::cell::Cell<usize>,
    }

    impl Recorded {
        fn new(body: Option<&str>) -> Self {
            Self {
                body: body.map(str::to_string),
                calls: std::cell::Cell::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.get()
        }
    }

    impl RuleText for Recorded {
        fn read(&self, _file: &Path) -> Option<String> {
            self.calls.set(self.calls.get() + 1);
            self.body.clone()
        }
    }

    /// A fixed absolute file for the tests that keep the matcher pure (nothing
    /// is opened).
    fn file_of(relative: &str) -> PathBuf {
        PathBuf::from("/repo").join(relative)
    }

    const SITE_RULE: &str = r#"
        [[rule]]
        name = "site-owned-content"
        match_glob = "content/{project}/**"
        match_contains = "sites/thch-vape"
        destination = "sites/<project>/content/"
        reason = "site-owned content"
    "#;

    #[test]
    fn a_matching_rule_resolves_captures_into_the_destination() {
        let policy = compile(SITE_RULE).expect("policy compiles");
        let relative = "content/hearing/sites/thch-vape/brief.md";
        let (rule, captures) = policy
            .matching_rule(&file_of(relative), relative, &NoRead)
            .expect("rule matches");
        assert_eq!(rule.label(), "site-owned-content");
        assert_eq!(rule.destination.expand(&captures), "sites/hearing/content/");
    }

    #[test]
    fn a_rule_without_a_name_is_labelled_by_position() {
        let policy = compile(
            r#"
            [[rule]]
            match_glob = "**"
            destination = "archive"
        "#,
        )
        .expect("policy compiles");
        assert_eq!(policy.rules[0].label(), "rule #1");
    }

    #[test]
    fn every_contains_string_must_appear() {
        let policy = compile(SITE_RULE).expect("policy compiles");
        let matching = "content/hearing/sites/thch-vape/brief.md";
        assert!(
            policy
                .matching_rule(&file_of(matching), matching, &NoRead)
                .is_some()
        );
        let other = "content/hearing/brief.md";
        assert!(
            policy
                .matching_rule(&file_of(other), other, &NoRead)
                .is_none()
        );
    }

    #[test]
    fn broken_rules_are_rejected_with_one_sentence() {
        for text in [
            r#"[[rule]]
               match_glob = "content/*"
               destination = "../outside""#,
            r#"[[rule]]
               match_glob = "content/*"
               destination = "/abs""#,
            r#"[[rule]]
               match_glob = "content/*"
               destination = "sites/<missing>""#,
            r#"[[rule]]
               match_glob = "content/{site}/**"
               destination = "sites/{site}/content/""#,
            r#"[[rule]]
               match_glob = "content/*"
               match_contains = [""]
               destination = "sites""#,
            r#"[[rule]]
               match_glob = "content/*"
               destination = """#,
        ] {
            assert!(compile(text).is_err(), "expected a refusal for: {text}");
        }
    }

    #[test]
    fn unknown_keys_and_duplicate_names_are_rejected() {
        assert!(
            compile(
                r#"
                [[rule]]
                match_glob = "a/*"
                destination = "b"
                dest = "typo"
            "#
            )
            .is_err()
        );
        assert!(
            compile(
                r#"
                [[rule]]
                match_glob = "a/*"
                destination = "b"
                [[rule]]
                match_glob = "c/*"
                destination = "d"
                extra = true
            "#
            )
            .is_err()
        );
    }

    #[test]
    fn the_first_matching_rule_wins() {
        let policy = compile(
            r#"
            [[rule]]
            name = "first"
            match_glob = "content/**"
            destination = "one"
            [[rule]]
            name = "second"
            match_glob = "content/**"
            destination = "two"
        "#,
        )
        .expect("policy compiles");
        let relative = "content/a.md";
        let (rule, _) = policy
            .matching_rule(&file_of(relative), relative, &NoRead)
            .expect("matches");
        assert_eq!(rule.label(), "first");
    }

    // -----------------------------------------------------------------
    // Issue #41: opt-in content matching
    // -----------------------------------------------------------------

    const TEXT_RULE: &str = r#"
        [[rule]]
        name = "commissioned-project"
        match_glob = "content/{project}/**"
        match_text_contains = "commissioned for thch-vape"
        destination = "sites/<project>/content/"
        reason = "this project is commissioned for thch-vape"
    "#;

    /// Acceptance: "a rule without the content field keeps current behavior and
    /// reads nothing". The panicking reader turns any read into a failure.
    #[test]
    fn a_rule_without_the_text_field_never_reads_the_file() {
        let policy = compile(SITE_RULE).expect("policy compiles");
        let relative = "content/hearing/sites/thch-vape/brief.md";
        let matched = policy.matching_rule(&file_of(relative), relative, &NoRead);
        assert!(matched.is_some(), "the path rule still decides");
        assert!(!policy.rules[0].reads_text());
    }

    /// Acceptance: "a rule that opts in can decide from extracted text".
    #[test]
    fn an_opted_in_rule_matches_when_the_text_contains_the_needle() {
        let policy = compile(TEXT_RULE).expect("policy compiles");
        let relative = "content/hearing/brief.md";
        let text = Recorded::new(Some("draft\nThis work is commissioned for thch-vape.\n"));
        let (rule, captures) = policy
            .matching_rule(&file_of(relative), relative, &text)
            .expect("the text satisfies the rule");
        assert_eq!(rule.label(), "commissioned-project");
        assert_eq!(rule.destination.expand(&captures), "sites/hearing/content/");
        assert_eq!(text.calls(), 1, "one read for one opted-in rule");
    }

    /// Acceptance: "content affects the rule decision" - the same path, two
    /// bodies, only the satisfying one matches.
    #[test]
    fn the_same_path_matches_only_when_the_text_satisfies_it() {
        let policy = compile(TEXT_RULE).expect("policy compiles");
        let relative = "content/hearing/brief.md";
        let yes = Recorded::new(Some("commissioned for thch-vape"));
        let no = Recorded::new(Some("commissioned for someone else"));
        assert!(
            policy
                .matching_rule(&file_of(relative), relative, &yes)
                .is_some()
        );
        assert!(
            policy
                .matching_rule(&file_of(relative), relative, &no)
                .is_none()
        );
    }

    /// The comparison is a literal, case-sensitive substring: no case folding
    /// and no trimming of the needle.
    #[test]
    fn the_text_comparison_is_literal_and_case_sensitive() {
        let policy = compile(TEXT_RULE).expect("policy compiles");
        let relative = "content/hearing/brief.md";
        for body in [
            "Commissioned for thch-vape",
            "commissioned for THCH-VAPE",
            "acommissioned for thch-vapeb",
        ] {
            let text = Recorded::new(Some(body));
            let expected = body.contains("commissioned for thch-vape");
            assert_eq!(
                policy
                    .matching_rule(&file_of(relative), relative, &text)
                    .is_some(),
                expected,
                "body {body:?}"
            );
        }
    }

    /// Acceptance: "only opted-in rules trigger extraction", and a rule whose
    /// path already fails does not read either.
    #[test]
    fn the_text_is_read_only_after_the_path_conditions_hold() {
        let policy = compile(TEXT_RULE).expect("policy compiles");
        let elsewhere = "other/hearing/brief.md";
        let text = Recorded::new(Some("commissioned for thch-vape"));
        assert!(
            policy
                .matching_rule(&file_of(elsewhere), elsewhere, &text)
                .is_none()
        );
        assert_eq!(text.calls(), 0, "the path failed, so nothing was read");
    }

    /// Several opted-in rules each ask the reader; one evaluation means one
    /// evaluation, so the production reader is what makes the read single.
    #[test]
    fn every_opted_in_rule_asks_the_reader() {
        let policy = compile(
            r#"
            [[rule]]
            name = "wants-a"
            match_glob = "content/**"
            match_text_contains = "absent"
            destination = "one"
            [[rule]]
            name = "wants-b"
            match_glob = "content/**"
            match_text_contains = "commissioned for thch-vape"
            destination = "two"
        "#,
        )
        .expect("policy compiles");
        let relative = "content/brief.md";
        let text = Recorded::new(Some("commissioned for thch-vape"));
        let (rule, _) = policy
            .matching_rule(&file_of(relative), relative, &text)
            .expect("the second rule matches");
        assert_eq!(rule.label(), "wants-b");
        assert_eq!(text.calls(), 2, "one call per opted-in rule");
    }

    /// Acceptance: a refused extraction is a non-match, not a path-only match.
    #[test]
    fn a_refused_extraction_is_not_a_path_only_match() {
        let policy = compile(TEXT_RULE).expect("policy compiles");
        let relative = "content/hearing/brief.md";
        let unreadable = Recorded::new(None);
        assert!(
            policy
                .matching_rule(&file_of(relative), relative, &unreadable)
                .is_none(),
            "a rule that asked for text cannot match without it"
        );
        assert_eq!(unreadable.calls(), 1);
    }

    /// `match_text_contains` takes one string; a list is a policy error, and an
    /// empty needle is refused rather than silently matching everything.
    #[test]
    fn the_text_field_takes_one_non_empty_string() {
        assert!(
            compile(
                r#"
                [[rule]]
                match_glob = "a/**"
                match_text_contains = ["one", "two"]
                destination = "b"
            "#
            )
            .is_err(),
            "a list is not the shape of this field"
        );
        for empty in ["", "   "] {
            assert!(
                compile(&format!(
                    r#"
                    [[rule]]
                    match_glob = "a/**"
                    match_text_contains = "{empty}"
                    destination = "b"
                "#
                ))
                .is_err(),
                "expected a refusal for needle {empty:?}"
            );
        }
        assert!(
            compile(
                r#"
                [[rule]]
                match_glob = "a/**"
                match_text_contains = "x"
                destination = "b"
            "#
            )
            .is_ok()
        );
    }

    /// The reader's formats: text and Markdown are read directly, the four
    /// document containers are asked of the importer (#63), and an image, an
    /// audio/video file, a spreadsheet or an archive is unsupported - decided from
    /// the name, so nothing is opened. `mdls` is not the importer: it returned
    /// `(null)` for every format in the 2026-12-12 measurement, indexed or not.
    #[test]
    fn the_reader_names_its_formats() {
        for plain in ["note.txt", "note.md", "note.markdown", "NOTE.TXT"] {
            let extension = text_extension(Path::new(plain)).expect("an extension");
            assert!(
                MATCH_TEXT_EXTENSIONS.contains(&extension.as_str()),
                "{plain} is read as text"
            );
        }
        for imported in [
            "brief.pdf",
            "report.docx",
            "page.html",
            "page.htm",
            "memo.rtf",
        ] {
            let extension = text_extension(Path::new(imported)).expect("an extension");
            assert!(
                IMPORTED_TEXT_EXTENSIONS.contains(&extension.as_str()),
                "{imported} is asked of the importer"
            );
        }
        for unsupported in [
            "photo.png",
            "clip.mp4",
            "sheet.xlsx",
            "brief.PDF.old",
            "archive.zip",
            "no-extension",
        ] {
            assert_eq!(
                extract_text(Path::new(unsupported)),
                Err(TextRefusal::UnsupportedFormat),
                "{unsupported}: refused from the name, and no file is touched"
            );
        }
    }

    /// A source that answers from memory and counts how often it was asked, so
    /// dispatch, caps and refusals can be pinned without the platform importer.
    struct FakeSource {
        plain_calls: std::cell::Cell<usize>,
        imported_calls: std::cell::Cell<usize>,
        imported: std::result::Result<String, TextRefusal>,
    }

    impl FakeSource {
        fn new(imported: std::result::Result<String, TextRefusal>) -> Self {
            Self {
                plain_calls: std::cell::Cell::new(0),
                imported_calls: std::cell::Cell::new(0),
                imported,
            }
        }
    }

    impl TextSource for FakeSource {
        fn read_plain(&self, _file: &Path) -> std::result::Result<String, TextRefusal> {
            self.plain_calls.set(self.plain_calls.get() + 1);
            Ok("plain body".to_string())
        }

        fn read_imported(&self, _file: &Path) -> std::result::Result<String, TextRefusal> {
            self.imported_calls.set(self.imported_calls.get() + 1);
            self.imported.clone()
        }
    }

    /// Each extension reaches exactly one source, and an unsupported one reaches
    /// neither.
    #[test]
    fn the_dispatch_asks_the_matching_source() {
        let root = sandbox("dispatch");
        let text = root.join("note.txt");
        std::fs::write(&text, b"plain body").expect("text file");
        let document = root.join("brief.pdf");
        std::fs::write(&document, b"%PDF-1.4").expect("document file");

        let source = FakeSource::new(Ok("document body".to_string()));
        assert_eq!(
            extract_text_with(&source, &text),
            Ok("plain body".to_string())
        );
        assert_eq!(source.plain_calls.get(), 1);
        assert_eq!(
            source.imported_calls.get(),
            0,
            "a text file uses no importer"
        );

        let source = FakeSource::new(Ok("document body".to_string()));
        assert_eq!(
            extract_text_with(&source, &document),
            Ok("document body".to_string())
        );
        assert_eq!(source.imported_calls.get(), 1);
        assert_eq!(
            source.plain_calls.get(),
            0,
            "a document is not read as bytes"
        );

        let source = FakeSource::new(Ok("never".to_string()));
        let image = root.join("photo.png");
        std::fs::write(&image, b"\x89PNG").expect("image file");
        assert_eq!(
            extract_text_with(&source, &image),
            Err(TextRefusal::UnsupportedFormat)
        );
        assert_eq!(source.plain_calls.get(), 0);
        assert_eq!(source.imported_calls.get(), 0);
    }

    /// Every refusal the importer can answer with is a refusal, never partial text,
    /// and an empty answer is its own reason.
    #[test]
    fn the_importer_refusals_are_kept() {
        let root = sandbox("importer-refusals");
        let document = root.join("brief.docx");
        std::fs::write(&document, b"PK").expect("document file");
        for refusal in [
            TextRefusal::Empty,
            TextRefusal::Timeout,
            TextRefusal::ImporterUnavailable,
            TextRefusal::TooLarge,
        ] {
            let source = FakeSource::new(Err(refusal));
            assert_eq!(
                extract_text_with(&source, &document),
                Err(refusal),
                "{refusal:?} clears through unchanged"
            );
        }
        let source = FakeSource::new(Ok(String::new()));
        assert_eq!(
            extract_text_with(&source, &document),
            Err(TextRefusal::Empty),
            "an empty body is a refusal even when the source succeeded"
        );
        let source = FakeSource::new(Ok("x".repeat(MATCH_TEXT_MAX_BYTES as usize + 1)));
        assert_eq!(
            extract_text_with(&source, &document),
            Err(TextRefusal::TooLarge),
            "one byte over the text cap is refused, not truncated"
        );
    }

    /// The container cap is checked before the source is asked: an oversized file
    /// costs no process, and the boundary is exact.
    #[test]
    fn the_container_cap_is_checked_before_the_importer_runs() {
        let root = sandbox("container-cap");
        let at_cap = root.join("at-cap.pdf");
        let file = std::fs::File::create(&at_cap).expect("sparse file");
        file.set_len(IMPORTER_INPUT_MAX_BYTES).expect("size set");
        let over_cap = root.join("over-cap.pdf");
        let file = std::fs::File::create(&over_cap).expect("sparse file");
        file.set_len(IMPORTER_INPUT_MAX_BYTES + 1)
            .expect("size set");

        let source = FakeSource::new(Ok("document body".to_string()));
        assert_eq!(
            extract_text_with(&source, &at_cap),
            Ok("document body".to_string()),
            "a file exactly at the cap is read"
        );
        assert_eq!(
            extract_text_with(&source, &over_cap),
            Err(TextRefusal::TooLarge),
            "one byte over the cap is refused from metadata"
        );
        assert_eq!(
            source.imported_calls.get(),
            1,
            "the oversized file never reached the importer"
        );
    }

    /// A directory the test owns, for the cases that have to touch a file.
    fn sandbox(tag: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-sandboxes")
            .join(format!("repo-policy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox");
        root
    }

    /// One evaluation reads a file once and then answers from memory: deleting
    /// the file between the two calls proves the second answer did not read it
    /// again.
    #[test]
    fn the_local_reader_reuses_the_text_within_one_evaluation() {
        let root = sandbox("reuse");
        let dir = root.clone();
        let file = dir.join("note.md");
        std::fs::write(&file, b"commissioned for thch-vape").expect("write");

        let reader = LocalRuleText::default();
        assert_eq!(
            reader.read(&file).as_deref(),
            Some("commissioned for thch-vape")
        );
        std::fs::remove_file(&file).expect("remove");
        assert_eq!(
            reader.read(&file).as_deref(),
            Some("commissioned for thch-vape"),
            "the second call is answered from memory, not from disk"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The reader never answers for a file it was not asked about: a second
    /// path with the same reader reads that path.
    #[test]
    fn the_local_reader_does_not_answer_for_another_file() {
        let root = sandbox("two-files");
        let dir = root.clone();
        let first = dir.join("first.md");
        let second = dir.join("second.md");
        std::fs::write(&first, b"one").expect("write");
        std::fs::write(&second, b"two").expect("write");

        let reader = LocalRuleText::default();
        assert_eq!(reader.read(&first).as_deref(), Some("one"));
        assert_eq!(reader.read(&second).as_deref(), Some("two"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An unsupported format is refused before the file is opened, an empty
    /// file carries no evidence, and a file above the cap is never read.
    #[test]
    fn the_local_reader_refuses_what_cannot_be_evidence() {
        let root = sandbox("refusals");
        let dir = root.clone();
        let reader = LocalRuleText::default();

        let pdf = dir.join("brief.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 text layer").expect("write");
        assert_eq!(reader.read(&pdf), None, "PDF is out of scope");

        let empty = dir.join("empty.md");
        std::fs::write(&empty, b"").expect("write");
        assert_eq!(reader.read(&empty), None, "an empty body is no evidence");

        let big = dir.join("big.md");
        std::fs::write(&big, vec![b'x'; (MATCH_TEXT_MAX_BYTES + 1) as usize]).expect("write");
        assert_eq!(reader.read(&big), None, "over the cap");

        // The cap is enforced on the read too, so a file that grows between the
        // size check and the read cannot be matched on bytes past the limit.
        let exact = dir.join("exact.md");
        std::fs::write(&exact, vec![b'y'; MATCH_TEXT_MAX_BYTES as usize]).expect("write");
        assert_eq!(
            reader.read(&exact).map(|body| body.len()),
            Some(MATCH_TEXT_MAX_BYTES as usize),
            "exactly at the cap is still evidence"
        );

        // Not text at all: a binary file never becomes evidence, whatever it
        // happens to spell.
        let binary = dir.join("binary.md");
        std::fs::write(&binary, b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR").expect("write");
        assert_eq!(reader.read(&binary), None, "binary bytes are no evidence");

        // A legacy encoding is evidence since issue #65: `会社` saved as Shift_JIS
        // (`iconv -f UTF-8 -t SHIFT_JIS`) reads as the same two characters.
        let legacy = dir.join("legacy.md");
        std::fs::write(&legacy, b"\x89\xEF\x8E\xD0 note").expect("write");
        assert_eq!(
            reader.read(&legacy).as_deref(),
            Some("会社 note"),
            "Shift_JIS is decoded rather than refused"
        );

        let missing = dir.join("gone.md");
        assert_eq!(
            reader.read(&missing),
            None,
            "an unreadable path is no match"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // -----------------------------------------------------------------
    // Issue #42: media formats are not inputs. Decision record:
    // `documents/plans/dev/20261201d-repo-policy-media-scope.md`
    // -----------------------------------------------------------------

    /// The needle itself inside a file of a media format is not evidence: the
    /// extension is refused before the file is touched, so no decoder is ever
    /// involved and the verdict does not depend on the contents. The same bytes
    /// in a `.md` are evidence, which is what makes this a format decision
    /// rather than a byte decision.
    #[test]
    fn a_media_format_is_refused_before_the_file_is_touched() {
        const NEEDLE: &[u8] = b"commissioned for thch-vape";
        let root = sandbox("media-refusals");
        let media = |name: &str, signature: &[u8]| {
            let mut bytes = signature.to_vec();
            bytes.extend_from_slice(NEEDLE);
            let path = root.join(name);
            std::fs::write(&path, bytes).expect("write");
            path
        };
        // Deterministic synthetic signatures: PNG, MP4 (`ftyp`), MP3 (ID3), ZIP.
        let png = media("photo.png", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR");
        let mp4 = media("clip.mp4", b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom");
        let mp3 = media("call.mp3", b"ID3\x04\0\0\0\0\0\0");
        let archive = media("bundle.zip", b"PK\x03\x04");
        for path in [&png, &mp4, &mp3, &archive] {
            assert_eq!(
                extract_text(path),
                Err(TextRefusal::UnsupportedFormat),
                "{}",
                path.display()
            );
        }

        // A document container is a supported format since issue #63, so the
        // verdict is no longer decided from the name: the importer answers, and its
        // answer is a refusal only when the file really carries no text.
        let pdf = media("brief.pdf", b"%PDF-1.7\n1 0 obj <</Type/Page>>\nBT (");
        assert_ne!(
            extract_text(&pdf),
            Err(TextRefusal::UnsupportedFormat),
            "{}",
            pdf.display()
        );

        let note = root.join("brief.md");
        std::fs::write(&note, NEEDLE).expect("write");
        assert_eq!(
            extract_text(&note),
            Ok("commissioned for thch-vape".to_string()),
            "the same bytes are evidence as UTF-8 text"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A refusal is memoised like a text: rewriting the file between two calls
    /// of one evaluation does not make the second call extract it again, so K
    /// opted-in rules cost one refusal, not K (decision 8 of issue #42).
    #[test]
    fn the_local_reader_reuses_a_refusal_within_one_evaluation() {
        let root = sandbox("refusal-reuse");
        let dir = root.clone();
        let file = dir.join("note.md");
        std::fs::write(&file, b"\xff\xfe not text").expect("write");

        let reader = LocalRuleText::default();
        assert_eq!(reader.read(&file), None, "invalid UTF-8 is no evidence");
        std::fs::write(&file, b"commissioned for thch-vape").expect("rewrite");
        assert_eq!(
            reader.read(&file),
            None,
            "the refusal came from memory, not from a second extraction"
        );

        // A new evaluation (a new reader) reads the file again and now sees it.
        let next = LocalRuleText::default();
        assert_eq!(
            next.read(&file).as_deref(),
            Some("commissioned for thch-vape")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every way the reader says no has a name, so a caller and a test can tell
    /// a format decision from a permission problem from a cap - and a future
    /// media format has to add a reason rather than an `if` arm.
    #[test]
    fn every_refusal_has_a_named_reason() {
        let root = sandbox("refusal-taxonomy");
        // A media extension nobody decided.
        assert_eq!(
            extract_text(&root.join("clip.mov")),
            Err(TextRefusal::UnsupportedFormat)
        );
        // A directory that carries a text extension is still not a file.
        let directory = root.join("notes.md");
        std::fs::create_dir(&directory).expect("directory");
        assert_eq!(extract_text(&directory), Err(TextRefusal::NotAFile));
        // Over the cap, empty, not UTF-8, and missing.
        let big = root.join("big.md");
        std::fs::write(&big, vec![b'x'; (MATCH_TEXT_MAX_BYTES + 1) as usize]).expect("write");
        assert_eq!(extract_text(&big), Err(TextRefusal::TooLarge));
        let empty = root.join("empty.md");
        std::fs::write(&empty, b"").expect("write");
        assert_eq!(extract_text(&empty), Err(TextRefusal::Empty));
        let binary = root.join("binary.md");
        std::fs::write(&binary, b"\xff\xfe needle \x80").expect("write");
        assert_eq!(extract_text(&binary), Err(TextRefusal::NotUtf8));
        assert_eq!(
            extract_text(&root.join("gone.md")),
            Err(TextRefusal::Unreadable)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Acceptance (#42): a refused extraction stays distinguishable from "the
    /// text was there and did not contain the substring". The seam answers
    /// `Err(UnsupportedFormat)` for the media file and `Ok` with a failing
    /// `contains` for the text file; the rule turns both into a non-match, so
    /// the distinction is diagnostic and never a third user-visible outcome.
    #[test]
    fn a_refusal_is_distinguishable_from_an_absent_needle() {
        let root = sandbox("refusal-vs-absent");
        let policy = compile(TEXT_RULE).expect("policy compiles");
        let relative = "content/hearing/brief.md";

        let media = root.join("brief.png");
        std::fs::write(&media, b"\x89PNG\r\n\x1a\ncommissioned for thch-vape").expect("write");
        assert_eq!(extract_text(&media), Err(TextRefusal::UnsupportedFormat));

        let absent = root.join("absent.md");
        std::fs::write(&absent, b"commissioned for someone else").expect("write");
        let body = extract_text(&absent).expect("valid UTF-8 text is evidence");
        assert!(!body.contains("commissioned for thch-vape"));

        let reader = LocalRuleText::default();
        assert!(
            policy.matching_rule(&media, relative, &reader).is_none(),
            "a refused extraction is a non-match"
        );
        assert!(
            policy.matching_rule(&absent, relative, &reader).is_none(),
            "a body without the needle is the same non-match"
        );
        let hit = root.join("hit.md");
        std::fs::write(&hit, b"commissioned for thch-vape").expect("write");
        assert!(
            policy.matching_rule(&hit, relative, &reader).is_some(),
            "the same rule matches when the text is there"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Acceptance (#42): a rule without `match_text_contains` performs no media
    /// extraction at all - the seam records zero calls, so no decode, no open
    /// and no size check is involved for a media candidate.
    #[test]
    fn a_path_only_rule_reads_nothing_from_a_media_file() {
        let policy = compile(SITE_RULE).expect("policy compiles");
        let text = Recorded::new(None);
        for relative in [
            "content/hearing/sites/thch-vape/clip.mp4",
            "content/hearing/sites/thch-vape/photo.png",
            "content/hearing/sites/thch-vape/brief.pdf",
        ] {
            let (rule, _) = policy
                .matching_rule(&file_of(relative), relative, &text)
                .expect("the path rule decides a media file");
            assert_eq!(rule.label(), "site-owned-content");
        }
        assert_eq!(text.calls(), 0, "no media extraction was attempted");
    }
}
