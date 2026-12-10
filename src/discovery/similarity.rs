use std::path::{Path, PathBuf};

use crate::discovery::destinations::is_excluded_destination;
use crate::discovery::{MAX_SPOTLIGHT_HITS, QueryTermSource, SimilarFile, scoring};
use crate::platform::macos::spotlight;

use super::query_terms::contains_cjk;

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
    source: QueryTermSource,
    target_file_name: &str,
    target_ext: Option<&str>,
    target_path: &Path,
    target_parent: &str,
) -> anyhow::Result<Vec<SimilarFile>> {
    find_similar_files_with(
        terms,
        source,
        target_file_name,
        target_ext,
        target_path,
        target_parent,
        spotlight::search,
    )
}

pub fn find_similar_files_with<F>(
    terms: &[String],
    source: QueryTermSource,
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
        source,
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
    source: QueryTermSource,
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

    let search_query = build_search_query(terms, source, target_file_name);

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
/// with `Failed to create query` (verified against the real CLI). Two kinds of
/// target therefore express their conditions as attribute expressions: images
/// (file-name words ANDed with the image content type tree) and bodies written
/// in Han or Katakana (one content predicate per term, ORed). Both fall back to
/// the word query when their conditions cannot be built, so a target whose
/// query shape is unknown keeps the historical one.
///
/// ASCII body terms and file-name/metadata terms keep the word query, which is
/// why the measured TREC comparison (English corpus) does not move.
fn build_search_query(terms: &[String], source: QueryTermSource, target_file_name: &str) -> String {
    let word_query = || terms.join(" ");
    if crate::context::image_metadata::is_image_file(Path::new(target_file_name)) {
        return image_scoped_query(terms, target_file_name).unwrap_or_else(word_query);
    }
    content_or_query(terms, source).unwrap_or_else(word_query)
}

/// One `kMDItemTextContent` predicate per term, ORed, for a body written in Han
/// or Katakana; `None` for every other target, which keeps the word query.
///
/// Measured on an isolated indexed APFS volume (2026-12-10, record in
/// `documents/plans/dev/20261205c-non-ascii-proposal.md` §10): the same three
/// terms returned no sibling document for either Japanese body when ANDed
/// (0 of 3) and all three and two of three when ORed. A bare `東京 || 会社` is
/// not a query `mdfind` accepts (0 hits); these predicates are, and each one
/// matches exactly like the bare word it replaces.
///
/// Only body terms take this shape: file-name and metadata terms are searched
/// across all fields, so a content predicate would narrow them by mistake.
/// Terms the query language would misread also keep the word query, so no term
/// is silently dropped from the search.
fn content_or_query(terms: &[String], source: QueryTermSource) -> Option<String> {
    if source != QueryTermSource::Body {
        return None;
    }
    if !terms.iter().any(|term| contains_cjk(term)) {
        return None;
    }
    if !terms.iter().all(|term| is_query_safe(term)) {
        return None;
    }
    let conditions: Vec<String> = terms
        .iter()
        .map(|term| format!("kMDItemTextContent == '{term}'"))
        .collect();
    Some(conditions.join(" || "))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(list: &[&str]) -> Vec<String> {
        list.iter().map(|term| (*term).to_string()).collect()
    }

    #[test]
    fn a_japanese_body_ors_one_content_predicate_per_term() {
        assert_eq!(
            build_search_query(
                &terms(&["コーヒー", "会社", "住"]),
                QueryTermSource::Body,
                "note.txt"
            ),
            "kMDItemTextContent == 'コーヒー' || kMDItemTextContent == '会社' || kMDItemTextContent == '住'"
        );
    }

    #[test]
    fn an_ascii_body_keeps_the_word_query() {
        assert_eq!(
            build_search_query(
                &terms(&["harbour", "lantern"]),
                QueryTermSource::Body,
                "note.txt"
            ),
            "harbour lantern"
        );
    }

    #[test]
    fn metadata_terms_keep_the_word_query_even_in_japanese() {
        // Name and metadata terms are searched across all fields, so a content
        // predicate would narrow them by mistake.
        assert_eq!(
            build_search_query(
                &terms(&["議事録"]),
                QueryTermSource::NameAndMetadata,
                "議事録.txt"
            ),
            "議事録"
        );
    }

    #[test]
    fn a_term_the_query_language_would_misread_keeps_the_word_query() {
        // No term is silently dropped: the whole query falls back instead.
        assert_eq!(
            build_search_query(&terms(&["東京", "a'b"]), QueryTermSource::Body, "note.txt"),
            "東京 a'b"
        );
    }

    #[test]
    fn an_image_target_keeps_its_scoped_query() {
        let query = build_search_query(
            &terms(&["IMG", "3020"]),
            QueryTermSource::NameAndMetadata,
            "IMG_3020.jpeg",
        );
        assert!(
            query.starts_with("kMDItemContentTypeTree == 'public.image' && ("),
            "{query}"
        );
        assert!(query.contains("kMDItemFSName == '*IMG*'c"), "{query}");
        assert!(query.contains("kMDItemFSName == '*3020*'c"), "{query}");
    }
}
