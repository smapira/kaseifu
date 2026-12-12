//! `kaseifu upload` report (issue #68).
//!
//! One line per file, one line per skipped path and per empty folder, then a
//! result line: the shape the issue fixed. A dry run and a transfer print the
//! same lines and differ in the result, so reading a plan and reading a run are
//! the same act. ASCII only; Rich wraps the same lines in the shared frame (see
//! `emit_report`).
//!
//! Nothing here decides anything: the plan carries every key, size and state,
//! and this module only words them. No secret ever reaches here, because none
//! is read.

use crate::upload::plan::{ItemState, UploadItem, UploadPlan};

/// What the caller knows that the plan does not: the mode, the region it would
/// use, and why the whole run could not start.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReportContext<'a> {
    /// The region the run uses, when one resolved locally.
    pub region: Option<&'a str>,
    /// The `--endpoint-url` value, when one was given.
    pub endpoint_url: Option<&'a str>,
    /// Whether the run sent anything (`--execute`).
    pub executed: bool,
    /// Whether an existing object may be replaced (`--overwrite`).
    pub overwrite: bool,
    /// Why the run could not start at all (no region, no credentials).
    pub error: Option<&'a str>,
}

/// The text report: destination, one line per item, the result, and the two
/// facts a person must not have to guess (the local copy stays, `undo` does not
/// reach the bucket).
pub fn report_lines(plan: &UploadPlan, context: &ReportContext) -> Vec<String> {
    let mut lines = vec![format!("destination: {}", plan.destination.url())];
    if let Some(region) = context.region {
        lines.push(format!("region: {region}"));
    }
    if let Some(endpoint) = context.endpoint_url {
        lines.push(format!("endpoint: {endpoint}"));
    }
    lines.push(format!(
        "mode: {}",
        if context.executed {
            "execute"
        } else {
            "dry run (nothing is sent; pass --execute to upload)"
        }
    ));
    lines.extend(plan.items.iter().map(|item| item_line(item, plan)));
    if let Some(error) = context.error {
        lines.push(format!("error: {error}"));
    }
    lines.push(result_line(plan, context));
    lines.push(
        "note: the local files are unchanged, and undo never deletes an uploaded object"
            .to_string(),
    );
    if !context.executed && plan.failures() > 0 && context.error.is_none() {
        // The failure is known before a byte moves, so a dry run says it now
        // instead of saving it for the run that sends the other files.
        lines.push("note: a file marked failed above is not sent; the others are".to_string());
    }
    lines
}

/// One item's line, in the shape the issue fixed:
/// `upload: <path> -> s3://<bucket>/<key> (<bytes> bytes)`.
fn item_line(item: &UploadItem, plan: &UploadPlan) -> String {
    match item.state {
        ItemState::Skipped => format!("skipped: {} ({})", item.path.display(), item.reason()),
        ItemState::Empty => format!(
            "empty: {} (nothing to send; S3 has no directories)",
            item.path.display()
        ),
        _ => file_line(item, plan),
    }
}

/// The line of a file: planned, uploaded (with its ETag) or failed.
fn file_line(item: &UploadItem, plan: &UploadPlan) -> String {
    let target = match item.key.as_deref() {
        Some(key) => plan.destination.object_url(key),
        None => plan.destination.url(),
    };
    let size = item.bytes.unwrap_or(0);
    let content_type = item.content_type.unwrap_or("application/octet-stream");
    let mut line = format!(
        "upload: {} -> {target} ({size} bytes, {content_type})",
        item.path.display()
    );
    match item.state {
        ItemState::Uploaded => {
            if let Some(etag) = &item.etag {
                line.push_str(&format!(" etag: {etag}"));
            }
        }
        ItemState::Failed => {
            return format!(
                "failed: {} -> {target} ({size} bytes): {}",
                item.path.display(),
                item.reason()
            );
        }
        _ => {}
    }
    line
}

/// The result line: what the run did (or would do), counted, never guessed.
///
/// A failed item is counted as failed, not as a file that was sent: the counts
/// add up to the items the plan listed.
fn result_line(plan: &UploadPlan, context: &ReportContext) -> String {
    let files = plan.count(ItemState::Planned) + plan.count(ItemState::Uploaded);
    let bytes = plan.bytes();
    let failed = plan.failures();
    let skipped = plan.count(ItemState::Skipped);
    let empty = plan.count(ItemState::Empty);
    let verb = if context.executed {
        "uploaded"
    } else {
        "planned (nothing is sent)"
    };
    let mut line = format!("result: {files} files {verb}, {bytes} bytes; {failed} failed");
    if skipped > 0 {
        line.push_str(&format!(", {skipped} skipped"));
    }
    if empty > 0 {
        line.push_str(&format!(", {empty} empty"));
    }
    if !context.executed {
        line.push_str(", dry run");
    }
    line
}

/// The JSON report: one `upload` document, with the item keys the issue fixed
/// (`path`, `bucket`, `key`, `bytes`, `content_type`, `etag`, `status`,
/// `error`) and nothing that can disappear later.
pub fn report_json(plan: &UploadPlan, context: &ReportContext) -> serde_json::Value {
    let bucket = plan.destination.bucket.clone();
    let items: Vec<serde_json::Value> = plan
        .items
        .iter()
        .map(|item| item_json(item, &bucket))
        .collect();
    serde_json::json!({
        "upload": {
            "destination": plan.destination.url(),
            "bucket": bucket,
            "prefix": plan.destination.prefix,
            "region": context.region,
            "endpoint_url": context.endpoint_url,
            "executed": context.executed,
            "overwrite": context.overwrite,
            "items": items,
            "files": plan.files(),
            "bytes": plan.bytes(),
            "failed": plan.failures(),
            "skipped": plan.count(ItemState::Skipped),
            "empty": plan.count(ItemState::Empty),
            "error": context.error,
        }
    })
}

/// One item as JSON. Every key is always there, with `null` where it has no
/// value, so a consumer never has to tell "absent" from "not yet known".
fn item_json(item: &UploadItem, bucket: &str) -> serde_json::Value {
    serde_json::json!({
        "path": item.path.to_string_lossy(),
        "bucket": bucket,
        "key": item.key,
        "bytes": item.bytes,
        "content_type": item.content_type,
        "etag": item.etag,
        "status": item.state.as_str(),
        "error": item.error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upload::Destination;
    use std::path::PathBuf;

    fn plan_with(items: Vec<UploadItem>) -> UploadPlan {
        UploadPlan {
            destination: Destination {
                bucket: "bkt".to_string(),
                prefix: Some("backup".to_string()),
            },
            items,
        }
    }

    fn item(state: ItemState, name: &str) -> UploadItem {
        UploadItem {
            path: PathBuf::from(format!("/tmp/{name}")),
            key: Some(format!("backup/{name}")),
            bytes: Some(3),
            content_type: Some("image/png"),
            state,
            etag: (state == ItemState::Uploaded).then(|| "abc123".to_string()),
            error: (state == ItemState::Failed).then(|| "boom".to_string()),
        }
    }

    #[test]
    fn a_dry_run_states_the_file_the_key_and_the_mode() {
        let plan = plan_with(vec![item(ItemState::Planned, "a.png")]);
        let lines = report_lines(&plan, &ReportContext::default());
        assert_eq!(lines[0], "destination: s3://bkt/backup");
        assert!(
            lines.contains(
                &"upload: /tmp/a.png -> s3://bkt/backup/a.png (3 bytes, image/png)".to_string()
            ),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("result: 1 files planned")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("dry run")),
            "{lines:?}"
        );
    }

    #[test]
    fn an_uploaded_file_shows_its_etag_and_a_failed_one_its_reason() {
        let plan = plan_with(vec![
            item(ItemState::Uploaded, "a.png"),
            item(ItemState::Failed, "b.png"),
        ]);
        let context = ReportContext {
            executed: true,
            ..ReportContext::default()
        };
        let lines = report_lines(&plan, &context);
        assert!(
            lines.iter().any(|line| line.contains("etag: abc123")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("failed:") && line.ends_with("boom")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "result: 1 files uploaded, 3 bytes; 1 failed"),
            "a failed file is not counted as sent: {lines:?}"
        );
    }

    #[test]
    fn the_json_carries_every_fixed_item_key() {
        let plan = plan_with(vec![item(ItemState::Uploaded, "a.png")]);
        let context = ReportContext {
            executed: true,
            ..ReportContext::default()
        };
        let document = report_json(&plan, &context);
        let first = &document["upload"]["items"][0];
        for key in [
            "path",
            "bucket",
            "key",
            "bytes",
            "content_type",
            "etag",
            "status",
            "error",
        ] {
            assert!(first.get(key).is_some(), "missing {key}: {document}");
        }
        assert_eq!(first["status"], "uploaded");
        assert_eq!(document["upload"]["bucket"], "bkt");
        assert_eq!(document["upload"]["executed"], true);
    }

    #[test]
    fn a_skipped_and_an_empty_item_are_not_failures() {
        let mut skipped = item(ItemState::Skipped, "link.png");
        skipped.key = None;
        skipped.bytes = None;
        skipped.error = Some("symbolic link".to_string());
        let mut empty = item(ItemState::Empty, "folder");
        empty.key = None;
        empty.bytes = None;
        empty.error = None;
        let plan = plan_with(vec![skipped, empty]);
        let lines = report_lines(&plan, &ReportContext::default());
        assert!(
            lines.contains(&"skipped: /tmp/link.png (symbolic link)".to_string()),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("empty: /tmp/folder")),
            "{lines:?}"
        );
        assert_eq!(plan.failures(), 0);
    }
}
