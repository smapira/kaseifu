//! `kaseifu policy` report (add / list, display-only).
//!
//! `add` states the file, whether anything was written, the index the rule has
//! and the block itself, so a preview shows exactly the bytes a `--write` run
//! would append. `list` prints the rules the parser loaded, in file order: what
//! `organize` will actually use. ASCII only; Rich wraps the same lines in the
//! shared frame (see `emit_report`).
//!
//! Nothing here decides anything: the text and the rules come from
//! [`crate::repo_policy`], and only the caller's `--write` decides what is
//! written.

use crate::repo_policy::{AddReport, AddStatus, Rule};
use std::path::Path;

/// Report lines of `policy add`.
pub fn add_lines(report: &AddReport) -> Vec<String> {
    let mut lines = vec![
        format!("file: {}", report.file.display()),
        format!(
            "status: {} ({})",
            add_word(report.status),
            add_detail(report)
        ),
        format!("rule: #{}", report.rule_index),
        "block:".to_string(),
    ];
    lines.extend(report.block.lines().map(|line| format!("  {line}")));
    lines
}

/// Structured report of `policy add`.
pub fn add_json(report: &AddReport) -> serde_json::Value {
    serde_json::json!({
        "policy": {
            "action": "add",
            "file": report.file.display().to_string(),
            "status": add_word(report.status),
            "detail": add_detail(report),
            "rule": report.rule_index,
            "created_file": report.created_file,
            "block": report.block,
        }
    })
}

/// Report lines of `policy list`.
pub fn list_lines(file: &Path, rules: &[Rule]) -> Vec<String> {
    let mut lines = vec![
        format!("file: {}", file.display()),
        format!("rules: {}", rules.len()),
    ];
    lines.extend(rules.iter().map(rule_line));
    lines
}

/// Structured report of `policy list`.
pub fn list_json(file: &Path, rules: &[Rule]) -> serde_json::Value {
    serde_json::json!({
        "policy": {
            "action": "list",
            "file": file.display().to_string(),
            "rules": rules.iter().map(rule_json).collect::<Vec<_>>(),
        }
    })
}

fn add_word(status: AddStatus) -> &'static str {
    match status {
        AddStatus::Preview => "preview",
        AddStatus::Added => "added",
    }
}

fn add_detail(report: &AddReport) -> &'static str {
    match report.status {
        AddStatus::Preview => "nothing was written; run again with --write",
        AddStatus::Added if report.created_file => "created the file and appended the rule",
        AddStatus::Added => "appended the rule; the rest of the file is unchanged",
    }
}

fn rule_line(rule: &Rule) -> String {
    format!(
        "#{index} {label}: {glob} -> {destination}",
        index = rule.index,
        label = rule.label(),
        glob = rule.match_glob.source(),
        destination = rule.destination.source(),
    )
}

fn rule_json(rule: &Rule) -> serde_json::Value {
    serde_json::json!({
        "index": rule.index,
        "label": rule.label(),
        "name": rule.name,
        "match_glob": rule.match_glob.source(),
        "match_contains": rule.match_contains,
        "match_text_contains": rule.match_text_contains,
        "destination": rule.destination.source(),
        "reason": rule.reason,
    })
}
