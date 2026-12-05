//! The one writer of `.kaseifu.toml` (issue #60).
//!
//! The file is a committed, shared input, so this module appends and never
//! rewrites: the bytes already in the file stay a prefix of the result, which
//! keeps comments, order and quote style and keeps a diff to the one rule that
//! was added. Nothing here decides that a write should happen - the caller's
//! `--write` does - and the text is verified by the same parser `organize` uses
//! before it reaches the disk.
//!
//! Writing it by hand is still supported and documented; this exists because a
//! script, an agent or a recording tool assembling TOML has to know the quoting
//! rules, and a missing quote used to surface as a parser message with no
//! next step (the hint for that is the other half of #60).

use super::toml::{OneOrMany, RuleEntry};
use super::{POLICY_FILE_NAME, Rule, rules_from_text};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// One rule a caller asked to add, as typed (no TOML in it yet).
pub struct NewRule {
    /// Optional label; a duplicate of an existing label is refused.
    pub name: Option<String>,
    /// Pattern matched against the path relative to the policy root.
    pub match_glob: String,
    /// Destination directory, relative to the policy root.
    pub destination: String,
    /// Why the rule exists (shown in the proposal).
    pub reason: Option<String>,
    /// Substrings the same relative path must contain.
    pub match_contains: Vec<String>,
    /// One literal string the file's text must contain.
    pub match_text_contains: Option<String>,
}

/// What happened to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddStatus {
    /// `--write` was not given: the rule is printed and nothing is written.
    Preview,
    /// The rule is in the file and the file still parses.
    Added,
}

/// The result of one `policy add`.
#[derive(Debug, Clone)]
pub struct AddReport {
    /// The file that was (or would be) written.
    pub file: PathBuf,
    /// Whether anything was written.
    pub status: AddStatus,
    /// 1-based position the rule has (or would have) in the file.
    pub rule_index: usize,
    /// The block, exactly as appended.
    pub block: String,
    /// True when the run created the file.
    pub created_file: bool,
}

/// Append one rule to the policy at `file` (default `./.kaseifu.toml`).
///
/// The existing text is read and kept as a prefix; a missing file starts from
/// an empty document. The rule is compiled by the same code that loads a file
/// (glob syntax, destination template, placeholders), the resulting text is
/// parsed in full (so a duplicate label or an unreadable file is caught), and
/// only then is anything written - atomically, and verified again from disk. A
/// failure after the write restores the previous bytes.
pub fn add_rule(file: &Path, rule: &NewRule, write: bool) -> Result<AddReport> {
    if file.file_name().is_none() {
        bail!("policy file path must name a file: {}", file.display());
    }
    let (existing, existed) = read_existing(file)?;
    // The text that is already there has to be readable: appending to a file
    // kaseifu cannot parse would produce a second, unrelated failure.
    if !existing.is_empty() {
        rules_from_text(file, &existing)?;
    }

    let block = render_block(&entry_for(rule));
    let next = appended(&existing, &block);
    let rule_index = rules_from_text(file, &next)?.len();
    let report = AddReport {
        file: file.to_path_buf(),
        status: if write {
            AddStatus::Added
        } else {
            AddStatus::Preview
        },
        rule_index,
        block,
        created_file: !existed,
    };
    if write {
        write_verified(file, existing.as_bytes(), next.as_bytes())?;
    }
    Ok(report)
}

/// The text already in `file` and whether the file was there.
fn read_existing(file: &Path) -> Result<(String, bool)> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok((text, true)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((String::new(), false)),
        Err(error) => Err(error).with_context(|| format!("read policy {}", file.display())),
    }
}

/// The `[[rule]]` table a [`NewRule`] describes.
fn entry_for(rule: &NewRule) -> RuleEntry {
    RuleEntry {
        name: rule.name.clone(),
        match_glob: rule.match_glob.clone(),
        match_contains: match rule.match_contains.len() {
            0 => None,
            1 => Some(OneOrMany::One(rule.match_contains[0].clone())),
            _ => Some(OneOrMany::Many(rule.match_contains.clone())),
        },
        match_text_contains: rule.match_text_contains.clone(),
        destination: rule.destination.clone(),
        reason: rule.reason.clone(),
    }
}

/// `existing` with `block` after it, separated by one blank line.
fn appended(existing: &str, block: &str) -> String {
    let mut next = existing.to_string();
    if !next.is_empty() {
        if !next.ends_with('\n') {
            next.push('\n');
        }
        next.push('\n');
    }
    next.push_str(block);
    next
}

/// The rules of a policy file, for `policy list` (read-only).
pub fn list_rules(file: &Path) -> Result<Vec<Rule>> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("read policy {}", file.display()))?;
    rules_from_text(file, &text)
}

/// Write `next` and keep it only when it parses from disk.
///
/// The temporary file is a sibling, so the rename stays inside one directory;
/// a failure restores the bytes that were there (and removes the file this run
/// created), so the policy is never left half-written.
fn write_verified(file: &Path, previous: &[u8], next: &[u8]) -> Result<()> {
    let parent = file.parent().unwrap_or_else(|| Path::new("."));
    let temp = parent.join(format!(
        ".{}.tmp-{}",
        file.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| POLICY_FILE_NAME.to_string()),
        std::process::id()
    ));
    std::fs::write(&temp, next).with_context(|| format!("write {}", temp.display()))?;
    std::fs::rename(&temp, file).with_context(|| {
        format!(
            "replace policy {} (temp file at {})",
            file.display(),
            temp.display()
        )
    })?;
    if let Err(error) = std::fs::read_to_string(file)
        .context("read back the written policy")
        .and_then(|text| rules_from_text(file, &text))
    {
        let _ = std::fs::remove_file(file);
        if !previous.is_empty() {
            std::fs::write(file, previous).with_context(|| {
                format!("restore policy {} after a failed check", file.display())
            })?;
        }
        return Err(error.context("the appended rule was rolled back"));
    }
    Ok(())
}

/// One `[[rule]]` block, quoted so the text is always valid TOML.
fn render_block(entry: &RuleEntry) -> String {
    let mut out = String::from("[[rule]]\n");
    if let Some(name) = entry.name.as_deref() {
        out.push_str(&format!("name = {}\n", quote(name)));
    }
    out.push_str(&format!("match_glob = {}\n", quote(&entry.match_glob)));
    if let Some(contains) = entry.match_contains.as_ref() {
        match contains {
            OneOrMany::One(value) => {
                out.push_str(&format!("match_contains = {}\n", quote(value)));
            }
            OneOrMany::Many(values) => {
                let rendered: Vec<String> = values.iter().map(|value| quote(value)).collect();
                out.push_str(&format!("match_contains = [{}]\n", rendered.join(", ")));
            }
        }
    }
    if let Some(needle) = entry.match_text_contains.as_deref() {
        out.push_str(&format!("match_text_contains = {}\n", quote(needle)));
    }
    out.push_str(&format!("destination = {}\n", quote(&entry.destination)));
    if let Some(reason) = entry.reason.as_deref() {
        out.push_str(&format!("reason = {}\n", quote(reason)));
    }
    out
}

/// A TOML basic string: quotes and backslashes escaped, control characters
/// written as their short escapes.
fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04X}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_are_escaped() {
        assert_eq!(quote("plain"), "\"plain\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote("a\\b"), "\"a\\\\b\"");
        assert_eq!(quote("a\nb"), "\"a\\nb\"");
    }

    #[test]
    fn a_block_lists_its_fields_in_a_stable_order() {
        let entry = RuleEntry {
            name: Some("notes".to_string()),
            match_glob: "*.md".to_string(),
            match_contains: None,
            match_text_contains: None,
            destination: "inbox/".to_string(),
            reason: Some("loose notes".to_string()),
        };
        let block = render_block(&entry);
        let expected = "[[rule]]\nname = \"notes\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\nreason = \"loose notes\"\n";
        assert_eq!(block, expected);
    }
}
