use std::path::{Path, PathBuf};

use crate::discovery::destinations::is_excluded_destination;
use crate::discovery::{MAX_SPOTLIGHT_HITS, QueryTermSource, SimilarFile, scoring};
use crate::platform::macos::spotlight;

use super::query_terms::{BODY_QUERY_RETRY_TERM_LIMIT, contains_cjk};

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
///
/// The second attempt of issue #67 (decision C): a body query that matched no
/// file is asked once more with its first [`BODY_QUERY_RETRY_TERM_LIMIT`] terms,
/// and one retry is the most any input gets. A query that matched something is
/// never widened, so the retry cannot pull unrelated files out of an input that
/// already worked; the price is one extra `mdfind` call, paid only by the inputs
/// that returned nothing.
pub fn scan_similar_files_with<F>(
    terms: &[String],
    source: QueryTermSource,
    target_file_name: &str,
    target_ext: Option<&str>,
    target_path: &Path,
    target_parent: &str,
    search: F,
) -> anyhow::Result<SimilarFiles>
where
    F: Fn(&str, usize) -> anyhow::Result<Vec<String>>,
{
    let first = scan_similar_files_once(
        terms,
        source,
        target_file_name,
        target_ext,
        target_path,
        target_parent,
        &search,
    )?;
    if !retry_applies(&first, terms, source) {
        return Ok(first);
    }
    let retry_terms = &terms[..BODY_QUERY_RETRY_TERM_LIMIT];
    // The counts, never the words: on the product path they can be words from
    // the target document's body.
    crate::debug!(
        "no file matched {} body terms; retrying with {}",
        terms.len(),
        retry_terms.len()
    );
    let retried = scan_similar_files_once(
        retry_terms,
        source,
        target_file_name,
        target_ext,
        target_path,
        target_parent,
        &search,
    )?;
    Ok(SimilarFiles {
        // The index fact is about the target, not about the query, so the first
        // answer stays: the retry must not turn "the index does not know this
        // file" into "it does" by matching something else.
        target_indexed: first.target_indexed,
        ..retried
    })
}

/// Whether the first attempt earned the second one: a body query that matched no
/// file and carries more terms than the retry would use. Name-and-metadata terms
/// are never retried - the file name is short already, and narrowing it further
/// would search for a fragment of it.
fn retry_applies(scan: &SimilarFiles, terms: &[String], source: QueryTermSource) -> bool {
    scan.files.is_empty()
        && source == QueryTermSource::Body
        && terms.len() > BODY_QUERY_RETRY_TERM_LIMIT
}

/// One scan: build the query, ask the index, keep the usable hits.
fn scan_similar_files_once<F>(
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
    use std::cell::RefCell;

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

    // -----------------------------------------------------------------------
    // The second attempt (issue #67 decision C)
    // -----------------------------------------------------------------------

    /// A scratch directory under the build tree.
    ///
    /// It is inside `target/` rather than `std::env::temp_dir()` because on
    /// macOS the temporary directory's first component is a directory kaseifu's
    /// destination rules exclude.
    struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        fn new(tag: &str) -> Self {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("tmp")
                .join(format!("kaseifu-retry-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("dir")).expect("scratch directory");
            Self { root }
        }

        fn write(&self, name: &str) -> String {
            let path = self.root.join(name);
            std::fs::write(&path, "harbour lantern night tide").expect("scratch file");
            path.to_string_lossy().to_string()
        }

        fn target(&self) -> String {
            self.write("target.txt")
        }

        /// A file the search boundary would return, in a directory of its own.
        fn sibling(&self) -> String {
            self.write("dir/sibling.txt")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// One scan through a search boundary that answers from `answers` (one list
    /// per call) and records every query it was asked.
    fn scan_with(
        terms: &[String],
        source: QueryTermSource,
        target: &str,
        answers: Vec<Vec<String>>,
    ) -> (SimilarFiles, Vec<String>) {
        let queries: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let answers = RefCell::new(answers.into_iter());
        let scan = scan_similar_files_with(
            terms,
            source,
            "target.txt",
            Some("txt"),
            Path::new(target),
            "",
            |query, _limit| {
                queries.borrow_mut().push(query.to_string());
                Ok(answers.borrow_mut().next().unwrap_or_default())
            },
        )
        .expect("the scan runs");
        let queries = queries.into_inner();
        (scan, queries)
    }

    /// A body query that matched nothing is asked once more, with the first
    /// [`BODY_QUERY_RETRY_TERM_LIMIT`] terms and no more.
    #[test]
    fn a_body_query_that_matched_nothing_is_asked_once_more_with_three_terms() {
        let scratch = Scratch::new("retry-fires");
        let target = scratch.target();
        let sibling = scratch.sibling();
        let terms = terms(&["harbour", "lantern", "night", "tide", "buoy"]);
        let (scan, queries) = scan_with(
            &terms,
            QueryTermSource::Body,
            &target,
            vec![Vec::new(), vec![sibling.clone()]],
        );
        assert_eq!(queries.len(), 2, "one retry: {queries:?}");
        assert_eq!(queries[0], "harbour lantern night tide buoy");
        assert_eq!(queries[1], "harbour lantern night");
        assert_eq!(scan.files.len(), 1, "the retry's hit is the candidate");
        assert_eq!(scan.files[0].path, PathBuf::from(sibling));
    }

    /// A body query that already matched a file keeps its full term set: the
    /// retry is for inputs that returned nothing.
    #[test]
    fn a_body_query_that_matched_a_file_is_never_widened() {
        let scratch = Scratch::new("retry-skipped");
        let target = scratch.target();
        let sibling = scratch.sibling();
        let terms = terms(&["harbour", "lantern", "night", "tide", "buoy"]);
        let (scan, queries) = scan_with(
            &terms,
            QueryTermSource::Body,
            &target,
            vec![vec![sibling.clone()]],
        );
        assert_eq!(queries.len(), 1, "no retry: {queries:?}");
        assert_eq!(queries[0], "harbour lantern night tide buoy");
        assert_eq!(scan.files.len(), 1);
    }

    /// Name-and-metadata terms are never retried: the file name is short
    /// already, and narrowing it would search for a fragment of it.
    #[test]
    fn name_and_metadata_terms_are_never_retried() {
        let scratch = Scratch::new("retry-metadata");
        let target = scratch.target();
        let terms = terms(&["harbour", "lantern", "night", "tide", "buoy", "chart"]);
        let (scan, queries) = scan_with(
            &terms,
            QueryTermSource::NameAndMetadata,
            &target,
            vec![Vec::new(), vec![scratch.sibling()]],
        );
        assert_eq!(queries.len(), 1, "no retry: {queries:?}");
        assert!(scan.files.is_empty());
    }

    /// A body query at the retry limit has nothing to narrow to, so it is asked
    /// once - the retry never loops.
    #[test]
    fn a_body_query_at_the_retry_limit_is_not_retried() {
        let scratch = Scratch::new("retry-at-limit");
        let target = scratch.target();
        let terms = terms(&["harbour", "lantern", "night"]);
        let (scan, queries) = scan_with(
            &terms,
            QueryTermSource::Body,
            &target,
            vec![Vec::new(), vec![scratch.sibling()]],
        );
        assert_eq!(queries.len(), 1, "no retry: {queries:?}");
        assert!(scan.files.is_empty());
    }

    /// The retry's hits become the candidates, the target stays out of its own
    /// evidence, and the index fact stays the first answer.
    #[test]
    fn the_retry_result_becomes_the_candidates_without_moving_the_index_fact() {
        let scratch = Scratch::new("retry-result");
        let target = scratch.target();
        let sibling = scratch.sibling();
        let terms = terms(&["harbour", "lantern", "night", "tide", "buoy"]);
        let (scan, queries) = scan_with(
            &terms,
            QueryTermSource::Body,
            &target,
            vec![Vec::new(), vec![target.clone(), sibling.clone()]],
        );
        assert_eq!(queries.len(), 2);
        assert_eq!(scan.files.len(), 1, "the target is never its own evidence");
        assert_eq!(scan.files[0].path, PathBuf::from(sibling));
        assert_eq!(
            scan.target_indexed,
            Some(false),
            "the first attempt is what says whether the index knows the target"
        );
    }
}
