use crate::models::file_context::NormalizedFileContext;

/// Extract search terms from NormalizedFileContext semantic signals
///
/// Extracts terms from M:, K:, F:, X: prefixed signals, and also uses
/// raw terms (without prefixes) as fallback for filename-derived signals
///
/// Example signals:
/// - "M:CBX", "M: カンナビノイド" -> extracts "CBX", "カンナビノイド"
/// - "FB:NATURECAN", "FB:screenshot" -> extracts "NATURECAN"
/// - Untouched raw signals are filtered for keywords
pub fn extract_terms(normalized: &NormalizedFileContext) -> Vec<String> {
    let mut terms: std::collections::HashSet<String> = std::collections::HashSet::new();

    for term in signal_terms(normalized) {
        terms.insert(term);
    }

    let result: Vec<String> = terms.into_iter().collect();
    crate::debug!("extracted search terms: {:?}", result);
    result
}

/// [`extract_terms`] with a deterministic order (benchmark-only, issue #47 V2).
///
/// The product path returns the same term set in `HashSet` iteration order,
/// which std seeds per set: the order can differ between two calls in the same
/// process, so the same input can build a different query string from one call
/// to the next. This variant sorts the terms (code point order, the tie-break
/// the body rules use), so the query string is identical for every call. *Which*
/// terms are searched does not change, and the product path does not call it.
pub fn extract_terms_sorted(normalized: &NormalizedFileContext) -> Vec<String> {
    let mut result = signal_terms(normalized);
    result.sort();
    result.dedup();
    crate::debug!("extracted search terms (sorted): {:?}", result);
    result
}

/// The terms the semantic signals name, in signal order, duplicates included.
///
/// Shared by [`extract_terms`] and [`extract_terms_sorted`], so the two can
/// only differ in the order they hand the same terms over.
fn signal_terms(normalized: &NormalizedFileContext) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();

    crate::debug!("semantic_signals: {:?}", normalized.semantic_signals);

    for signal in &normalized.semantic_signals {
        if signal.is_empty() {
            continue;
        }

        let term = if let Some(suffix) = signal.strip_prefix("M:") {
            Some(suffix.trim())
        } else if let Some(suffix) = signal.strip_prefix("K:") {
            Some(suffix.trim())
        } else if let Some(suffix) = signal.strip_prefix("F:") {
            Some(suffix.trim())
        } else if let Some(suffix) = signal.strip_prefix("X:") {
            Some(suffix.trim())
        } else if let Some(suffix) = signal.strip_prefix("FB:") {
            Some(suffix.trim())
        } else {
            // No structured prefix - treat raw signal as a term
            Some(signal.trim())
        };

        if let Some(term) = term
            && !term.is_empty()
        {
            terms.push(term.to_string());
        }
    }

    terms
}

/// Keywords to filter out from search terms (system words, common prefixes, etc.)
const KEYWORD_FILTERS: [&str; 34] = [
    // Common series patterns that indicate preview/thumbnail data
    "screenshot",
    "recents",
    "library",
    "public",
    "desktop",
    "documents",
    "downloads",
    "recent",
    "previews",
    "trash",
    // File extensions
    "html",
    "pdf",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "mp4",
    "mp3",
    "doc",
    "docx",
    "xls",
    "xlsx",
    "ppt",
    "pptx",
    "txt",
    "md",
    "csv",
    // Preview/View types
    "preview",
    "thumbnail",
    // System commands
    "selected",
    "open with",
    // Common file type indicators
    "related",
    "created",
    "modified",
];

/// How the keyword filter decides that a term is boilerplate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeywordMatch {
    /// The product rule: a filter word anywhere inside the term.
    Substring,
    /// Benchmark-only rule (issue #47 V3): a filter word as a whole word.
    WholeWord,
}

/// Normalize and filter terms suitable for mdfind search
///
/// Removes empty terms and system boilerplate
pub fn normalize_terms(terms: &[String]) -> Vec<String> {
    normalize_terms_with(terms, KeywordMatch::Substring)
}

/// [`normalize_terms`] with whole-word matching (benchmark-only, issue #47 V3).
///
/// The product rule drops a term when a filter word occurs anywhere inside it,
/// so a real word that merely contains one (`html5`, `pdfs`) disappears with the
/// boilerplate. This variant drops a term only when a filter word occurs in it
/// as a whole word, which still removes the boilerplate entries themselves and
/// the two-word entry `open with`. The product path does not call it.
pub fn normalize_terms_whole_words(terms: &[String]) -> Vec<String> {
    normalize_terms_with(terms, KeywordMatch::WholeWord)
}

fn normalize_terms_with(terms: &[String], keyword_match: KeywordMatch) -> Vec<String> {
    // Whole-word matching compares word runs, so the filter list is tokenized
    // once per call instead of once per term. The substring rule needs nothing.
    let filter_words: Vec<Vec<String>> = if keyword_match == KeywordMatch::WholeWord {
        KEYWORD_FILTERS.iter().map(|filter| words(filter)).collect()
    } else {
        Vec::new()
    };
    let result: Vec<String> = terms
        .iter()
        .filter(|t| !t.is_empty())
        // Convert to lowercase for case-insensitive filtering
        .filter(|t| {
            let lower = t.to_lowercase();
            match keyword_match {
                KeywordMatch::Substring => !KEYWORD_FILTERS.iter().any(|f| lower.contains(f)),
                KeywordMatch::WholeWord => {
                    let term_words = words(&lower);
                    !filter_words
                        .iter()
                        .any(|filter| contains_word_run(&term_words, filter))
                }
            }
        })
        .map(ToOwned::to_owned)
        .collect();
    crate::debug!("normalized terms (after filter): {:?}", result);
    result
}

/// The words of `text`, lowercased and split on everything that is not
/// alphanumeric: the same token rule the sanitized body query uses.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether `filter` occurs in `term_words` as a contiguous run of whole words.
fn contains_word_run(term_words: &[String], filter: &[String]) -> bool {
    !filter.is_empty() && term_words.windows(filter.len()).any(|run| run == filter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::file_context::DirectorySummary;

    #[test]
    fn test_extract_terms_from_signals() {
        let normalized = NormalizedFileContext {
            semantic_signals: vec![
                "M:CBX".to_string(),
                "M:カンナビノイド".to_string(),
                "M:NATURECAN".to_string(),
            ],
            provenance: Default::default(),
            file_type: None,
            target: Default::default(),
            parent_directory: Default::default(),
            creation_date: Default::default(),
            modification_date: Default::default(),
            size_bytes: 0,
            candidate_destinations: Default::default(),
            directory_summary: DirectorySummary::default(),
            image_metadata: None,
            perception: None,
            video: None,
            directory: None,
        };

        let terms = extract_terms(&normalized);
        assert_eq!(terms.len(), 3);
        assert!(terms.iter().any(|t| t == "CBX"));
        assert!(terms.iter().any(|t| t == "カンナビノイド"));
        assert!(terms.iter().any(|t| t == "NATURECAN"));
    }

    #[test]
    fn test_extract_terms_raw_signals() {
        let normalized = NormalizedFileContext {
            semantic_signals: vec!["fallback".to_string(), "rawterm".to_string()],
            provenance: Default::default(),
            file_type: None,
            target: Default::default(),
            parent_directory: Default::default(),
            creation_date: Default::default(),
            modification_date: Default::default(),
            size_bytes: 0,
            candidate_destinations: Default::default(),
            directory_summary: DirectorySummary::default(),
            image_metadata: None,
            perception: None,
            video: None,
            directory: None,
        };

        let terms = extract_terms(&normalized);
        assert!(terms.contains(&"fallback".to_string()));
        assert!(terms.contains(&"rawterm".to_string()));
    }

    #[test]
    fn test_normalize_terms_filter_screenshot() {
        let terms = vec!["CBX".to_string(), "screenshot".to_string()];

        let normalized = normalize_terms(&terms);
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized, vec!["CBX".to_string()]);
    }

    #[test]
    fn test_normalize_terms_basic() {
        let terms = vec!["CBX".to_string(), "palette".to_string()];

        let normalized = normalize_terms(&terms);
        assert_eq!(normalized.len(), 2);
    }

    fn context(signals: &[&str]) -> NormalizedFileContext {
        NormalizedFileContext {
            semantic_signals: signals.iter().map(|signal| signal.to_string()).collect(),
            provenance: Default::default(),
            file_type: None,
            target: Default::default(),
            parent_directory: Default::default(),
            creation_date: Default::default(),
            modification_date: Default::default(),
            size_bytes: 0,
            candidate_destinations: Default::default(),
            directory_summary: DirectorySummary::default(),
            image_metadata: None,
            perception: None,
            video: None,
            directory: None,
        }
    }

    /// Issue #47 V2: the sorted variant searches the same terms the product
    /// extraction finds, in one order that does not depend on the call.
    #[test]
    fn test_extract_terms_sorted_searches_the_same_terms_in_one_order() {
        let normalized = context(&[
            "M:lantern",
            "F:Tide",
            "M:harbour",
            "raw signal",
            "M:lantern",
        ]);

        let sorted = extract_terms_sorted(&normalized);
        assert_eq!(
            sorted,
            vec!["Tide", "harbour", "lantern", "raw signal"],
            "code point order, each term once, and a raw signal is not re-split"
        );
        assert_eq!(sorted, extract_terms_sorted(&normalized), "deterministic");

        let product = extract_terms(&normalized);
        let mut as_sets = (sorted.clone(), product.clone());
        as_sets.0.sort();
        as_sets.1.sort();
        assert_eq!(
            as_sets.0, as_sets.1,
            "the variant changes the order only: {sorted:?} vs {product:?}"
        );
        assert_eq!(product.len(), 4, "the product path still deduplicates");
    }

    /// Issue #47 V3: whole-word matching keeps a real word that merely contains
    /// a filtered word, and still drops the boilerplate entries themselves.
    #[test]
    fn test_normalize_terms_whole_words_keeps_words_that_contain_a_filter() {
        let terms: Vec<String> = [
            "html5",
            "pdfs",
            "Relatedness",
            "previewer",
            "lantern",
            "screenshot",
            "open with",
        ]
        .iter()
        .map(|term| term.to_string())
        .collect();

        assert_eq!(
            normalize_terms(&terms),
            vec!["lantern"],
            "the product rule drops every term that contains a filter word"
        );
        assert_eq!(
            normalize_terms_whole_words(&terms),
            vec!["html5", "pdfs", "Relatedness", "previewer", "lantern"],
            "whole words survive; the boilerplate entries and the two-word phrase do not"
        );
    }

    /// Issue #47 V3 does not weaken the filter: every entry of the list is still
    /// removed when it is the term, in any case, and as one word of a longer
    /// term.
    #[test]
    fn test_normalize_terms_whole_words_still_drops_the_filter_words() {
        for filter in KEYWORD_FILTERS {
            for spelling in [filter.to_string(), filter.to_uppercase()] {
                assert!(
                    normalize_terms_whole_words(std::slice::from_ref(&spelling)).is_empty(),
                    "{spelling:?} is boilerplate under the whole-word rule"
                );
            }
            assert!(
                normalize_terms_whole_words(&[format!("my {filter} folder")]).is_empty(),
                "a filter word inside a longer term is still matched: {filter:?}"
            );
        }
        assert_eq!(
            normalize_terms_whole_words(&["lantern".to_string(), "palette".to_string()]),
            vec!["lantern", "palette"],
            "terms with no filter word are untouched"
        );
    }
}
