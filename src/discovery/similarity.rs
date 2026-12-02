use std::path::{Path, PathBuf};

use crate::discovery::destinations::is_excluded_destination;
use crate::discovery::{MAX_SPOTLIGHT_HITS, SimilarFile, scoring};
use crate::platform::macos::spotlight;

/// A similar-file scan plus the one index fact discovery cannot infer later.
///
/// The scan already canonicalizes every hit and compares it with the target
/// to keep the target out of its own evidence, so recording whether that
/// comparison ever matched answers "does the index know this file" for free.
#[derive(Debug, Clone, Default)]
pub struct SimilarFiles {
    pub files: Vec<SimilarFile>,
    /// Spotlight's knowledge of the target itself.
    ///
    /// - `Some(true)`: a hit resolved to the target, so the index knows it.
    /// - `Some(false)`: a search ran and no hit resolved to the target. The
    ///   index has not caught up with the file yet (it was created, copied
    ///   or moved moments ago) or the path is one `mdfind` never returns, so
    ///   the candidates built from the rest of the index are necessarily
    ///   incomplete.
    /// - `None`: no search ran (the target produced no search terms), so
    ///   nothing about the index can be claimed.
    pub target_indexed: Option<bool>,
}

pub fn find_similar_files(
    terms: &[String],
    target_file_name: &str,
    target_ext: Option<&str>,
    target_path: &Path,
    target_parent: &str,
) -> anyhow::Result<Vec<SimilarFile>> {
    find_similar_files_with(
        terms,
        target_file_name,
        target_ext,
        target_path,
        target_parent,
        spotlight::search,
    )
}

pub fn find_similar_files_with<F>(
    terms: &[String],
    target_file_name: &str,
    target_ext: Option<&str>,
    target_path: &Path,
    target_parent: &str,
    search: F,
) -> anyhow::Result<Vec<SimilarFile>>
where
    F: Fn(&str, usize) -> anyhow::Result<Vec<String>>,
{
    let scan = scan_similar_files_with(
        terms,
        target_file_name,
        target_ext,
        target_path,
        target_parent,
        search,
    )?;
    Ok(scan.files)
}

/// [`find_similar_files_with`] that also reports whether the index knows the
/// target (see [`SimilarFiles::target_indexed`]).
pub fn scan_similar_files_with<F>(
    terms: &[String],
    target_file_name: &str,
    target_ext: Option<&str>,
    target_path: &Path,
    _target_parent: &str,
    search: F,
) -> anyhow::Result<SimilarFiles>
where
    F: Fn(&str, usize) -> anyhow::Result<Vec<String>>,
{
    if terms.is_empty() {
        return Ok(SimilarFiles::default());
    }

    let mut results = Vec::new();
    let mut seen_paths: std::collections::HashSet<String> = std::collections::HashSet::new();

    let search_query = build_search_query(terms, target_file_name);

    // The number of terms, never the words: on the product path they can be
    // words from the target document's body.
    crate::debug!("mdfind query: {} terms", terms.len());

    let found_paths = search(&search_query, MAX_SPOTLIGHT_HITS)?;

    crate::debug!("Spotlight raw results: {}", found_paths.len());

    let target_canonical = canonical_key(target_path);

    let mut skipped_destinations = 0usize;
    let mut target_seen = false;

    for path_str in &found_paths {
        if seen_paths.contains(path_str) {
            continue;
        }
        seen_paths.insert(path_str.clone());

        let path_obj = Path::new(path_str.as_str());
        // Decided before the filesystem calls below: a hit inside a
        // destination the user could not have picked (system tree, app
        // store, cache, hidden tree, generated name) is not evidence, and
        // rejecting it here skips `exists`/`canonicalize`/`metadata` for it.
        // Measured on a real photo: 2276 of 3526 hits live in such folders.
        // The rules (including the macOS system roots) live in
        // `discovery::destinations` only — this is a delegation, not a
        // second copy.
        let parent = parent_directory(path_obj, path_str);
        if is_excluded_destination(&parent) {
            skipped_destinations += 1;
            continue;
        }

        if !path_obj.exists() {
            // A hit whose path is gone is index lag, not evidence. It is
            // also why a stale entry can never become a candidate: the
            // filesystem decides, never the index.
            continue;
        }
        if canonical_key(path_obj) == target_canonical {
            target_seen = true;
            continue;
        }

        let scored = scoring::score_file(target_file_name, target_ext, path_str, terms);

        results.push(SimilarFile {
            path: PathBuf::from(path_str.clone()),
            parent_directory: parent,
            matched_terms: scored.matched_terms,
            similarity_score: scored.score,
            filename_similarity: scored.filename_similarity,
            token_similarity: scored.token_similarity,
            extension_match: scored.extension_match,
            modified_at: modified_rfc3339(path_obj),
        });
    }

    if skipped_destinations > 0 {
        crate::debug!(
            "Hits skipped (unusable destination directories): {}",
            skipped_destinations
        );
    }

    crate::debug!(
        "SimilarFile candidates (after dedup + filter): {}",
        results.len()
    );
    crate::debug!("Target in Spotlight: {}", target_seen);

    Ok(SimilarFiles {
        files: results,
        target_indexed: Some(target_seen),
    })
}

fn modified_rfc3339(p: &Path) -> Option<String> {
    let mtime = std::fs::metadata(p).ok()?.modified().ok()?;
    let dt: chrono::DateTime<chrono::Utc> = mtime.into();
    Some(dt.to_rfc3339())
}

/// Parent directory of a hit as a path string, or the hit itself when it has
/// no parent component (a direct child of the filesystem root).
fn parent_directory(path: &Path, raw: &str) -> String {
    path.parent()
        .map(|parent| parent.to_string_lossy().to_string())
        .unwrap_or_else(|| raw.to_string())
}

fn canonical_key(p: &Path) -> String {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c.to_string_lossy().to_string();
    }
    p.to_string_lossy().to_string()
}

/// mdfind query for one discovery run.
///
/// `mdfind` accepts either a bare word sequence ("sequence of words", AND
/// semantics) or an attribute expression, but never both: mixing them fails
/// with `Failed to create query` (verified against the real CLI). Image
/// targets therefore express their file-name words as attribute conditions
/// and AND them with the image content type tree scope, so the scope is
/// applied while Spotlight searches — a Rust-side filter only ever sees the
/// truncated hit list, in which images never appear.
///
/// Non-image targets keep the historical word query unchanged.
fn build_search_query(terms: &[String], target_file_name: &str) -> String {
    let word_query = || terms.join(" ");
    if !crate::context::image_metadata::is_image_file(Path::new(target_file_name)) {
        return word_query();
    }
    image_scoped_query(terms, target_file_name).unwrap_or_else(word_query)
}

/// Image scope plus file-name conditions, or `None` when no usable word is
/// left (the caller then falls back to the word query).
///
/// The conditions are ORed: the words describe a series ("IMG", "3020"),
/// and requiring all of them returns the target itself only (measured).
/// Words that do not occur in the file name are dropped, which keeps type
/// noise such as `kMDItemKind`'s "image" out of the query — including it only
/// widened the result with system frameworks and app media caches.
fn image_scoped_query(terms: &[String], target_file_name: &str) -> Option<String> {
    let name_terms = filename_terms(terms, target_file_name);
    if name_terms.is_empty() {
        return None;
    }
    let conditions: Vec<String> = name_terms
        .iter()
        .map(|term| format!("kMDItemFSName == '*{term}*'c"))
        .collect();
    Some(format!(
        "kMDItemContentTypeTree == 'public.image' && ({})",
        conditions.join(" || ")
    ))
}

/// Terms that occur in the target file name and are safe to embed in a
/// query, sorted and deduplicated so the query string is deterministic.
fn filename_terms(terms: &[String], target_file_name: &str) -> Vec<String> {
    let name = target_file_name.to_lowercase();
    let mut found: Vec<String> = terms
        .iter()
        .filter(|term| is_query_safe(term))
        .filter(|term| name.contains(&term.to_lowercase()))
        .cloned()
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Query-language safety: quotes, operators and wildcards would either break
/// the query or silently widen the name pattern, so such terms are skipped.
fn is_query_safe(term: &str) -> bool {
    !term.is_empty()
        && term
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | '#' | '+'))
}
