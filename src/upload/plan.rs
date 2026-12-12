//! The upload plan: which local files go to which keys, and nothing else
//! (issue #68).
//!
//! Planning reads the filesystem and never touches the network: no client, no
//! credential, no request. A plan is therefore the whole dry run, and a dry run
//! cannot reach a bucket by accident.
//!
//! Keys follow one rule: `<prefix>/<relative path under the given path>`. A
//! file keeps its own name; a folder keeps its own name and everything below it
//! (`~/Pictures/2024` -> `backup/2024/a.png`, `backup/2024/sub/b.png`). The walk
//! is sorted by file name so the same tree always produces the same plan and the
//! same output.
//!
//! Symbolic links are never followed: an upload that follows a link would send
//! bytes the owner did not name, and a link that points outside the tree would
//! leak a key that does not exist locally. A link, a socket or a device is
//! reported as `skipped`, which is not a failure. A folder with nothing to send
//! is `empty`, which is not a failure either (S3 has no directories).

use super::{Destination, UploadError, reject_dot_segments};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// The largest object one `PUT` can carry. S3 accepts at most 5 GiB in a single
/// PUT; a larger file needs multipart, which this version does not do, so it is
/// reported as a failure with the reason instead of being half-sent.
pub const MAX_SINGLE_PUT: u64 = 5 * 1024 * 1024 * 1024;

/// Where one planned file stands.
///
/// `planned` is the dry-run state (nothing was sent), `uploaded` and `failed`
/// come from a transfer, `skipped` and `empty` are decided by planning. The
/// words are also the JSON `status` values, so they never change meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    Planned,
    Uploaded,
    Failed,
    Skipped,
    Empty,
}

impl ItemState {
    /// The word used in text output and JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Uploaded => "uploaded",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Empty => "empty",
        }
    }

    /// True when this item is a failure (and the run exits 1).
    pub fn is_failure(self) -> bool {
        self == Self::Failed
    }
}

/// One entry of a plan: a file to send, a path that is skipped, or a folder
/// with nothing to send.
#[derive(Debug, Clone, PartialEq)]
pub struct UploadItem {
    /// The local path: the file itself, or the folder for `empty`.
    pub path: PathBuf,
    /// The object key. `None` for a skipped path and for an empty folder.
    pub key: Option<String>,
    /// The file's size in bytes, when it has one.
    pub bytes: Option<u64>,
    /// The content type the transfer states, inferred from the extension.
    pub content_type: Option<&'static str>,
    /// Where the item stands.
    pub state: ItemState,
    /// The ETag the endpoint answered, when it did.
    pub etag: Option<String>,
    /// Why the item failed or was skipped.
    pub error: Option<String>,
}

impl UploadItem {
    /// Why a path is skipped, for the report (`symbolic link`, `not a regular
    /// file`).
    pub fn reason(&self) -> &str {
        self.error.as_deref().unwrap_or("")
    }
}

/// A planned run: one destination, and one entry per file, skip and empty
/// folder, in the order the plan should be read and sent.
#[derive(Debug, Clone, PartialEq)]
pub struct UploadPlan {
    pub destination: Destination,
    pub items: Vec<UploadItem>,
}

impl UploadPlan {
    /// How many items carry a key (planned, uploaded or failed after a send).
    pub fn files(&self) -> usize {
        self.items.iter().filter(|item| item.key.is_some()).count()
    }

    /// How many items stand in one state.
    pub fn count(&self, state: ItemState) -> usize {
        self.items.iter().filter(|item| item.state == state).count()
    }

    /// How many items failed (the exit code is 1 when this is not zero).
    pub fn failures(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.state.is_failure())
            .count()
    }

    /// The byte total of the files this run sends (or would send).
    ///
    /// A failed item is not in it: nothing was, or will be, sent for it, and the
    /// result line must not add bytes that stay on disk.
    pub fn bytes(&self) -> u64 {
        self.items
            .iter()
            .filter(|item| matches!(item.state, ItemState::Planned | ItemState::Uploaded))
            .filter_map(|item| item.bytes)
            .sum()
    }
}

/// Plan an upload of every given path to one destination.
///
/// The whole run is refused, with nothing sent, when two paths land on the same
/// key: the same folder twice, or a file whose name the folder already sends.
/// The check happens here, before a client exists, so a duplicate can never
/// become a half-finished run.
pub fn build_plan(paths: &[PathBuf], destination: &Destination) -> Result<UploadPlan, UploadError> {
    let mut items = Vec::new();
    for path in paths {
        items.extend(plan_path(path, destination)?);
    }
    reject_duplicate_keys(&items)?;
    Ok(UploadPlan {
        destination: destination.clone(),
        items,
    })
}

/// Plan one named path: a file, a folder, or something that cannot be sent.
fn plan_path(path: &Path, destination: &Destination) -> Result<Vec<UploadItem>, UploadError> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|_| UploadError::PathMissing(path.to_path_buf()))?;
    let kind = metadata.file_type();
    if kind.is_symlink() {
        return Ok(vec![skipped(path, "symbolic link")]);
    }
    if kind.is_file() {
        return Ok(vec![file_item(path, &name_of(path), destination)?]);
    }
    if kind.is_dir() {
        return plan_folder(path, destination);
    }
    Ok(vec![skipped(path, "not a regular file")])
}

/// Plan a folder: every regular file below it, in path order.
fn plan_folder(path: &Path, destination: &Destination) -> Result<Vec<UploadItem>, UploadError> {
    let base = name_of(path);
    let mut items = Vec::new();
    for entry in WalkDir::new(path).sort_by_file_name().min_depth(1) {
        let entry = entry.map_err(|error| UploadError::Io(error.to_string()))?;
        let entry_path = entry.path();
        let kind = entry.file_type();
        if kind.is_symlink() {
            items.push(skipped(entry_path, "symbolic link"));
            continue;
        }
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            items.push(skipped(entry_path, "not a regular file"));
            continue;
        }
        items.push(file_item(
            entry_path,
            &join_relative(&base, entry_path, path),
            destination,
        )?);
    }
    if items.iter().all(|item| item.key.is_none()) {
        // Nothing to send: S3 has no directories to create, so the folder is
        // reported as empty instead of inventing a placeholder object.
        items.push(UploadItem {
            path: path.to_path_buf(),
            key: None,
            bytes: None,
            content_type: None,
            state: ItemState::Empty,
            etag: None,
            error: None,
        });
    }
    Ok(items)
}

/// One sendable file, with the size rule applied.
fn file_item(
    path: &Path,
    relative: &str,
    destination: &Destination,
) -> Result<UploadItem, UploadError> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| UploadError::Io(format!("cannot read {}: {error}", path.display())))?;
    let bytes = metadata.len();
    let key = destination.key_for(relative);
    reject_dot_segments(&key)?;
    let over_limit = bytes > MAX_SINGLE_PUT;
    Ok(UploadItem {
        path: path.to_path_buf(),
        key: Some(key),
        bytes: Some(bytes),
        content_type: Some(content_type(path)),
        state: if over_limit {
            ItemState::Failed
        } else {
            ItemState::Planned
        },
        etag: None,
        error: over_limit.then(too_large_message),
    })
}

fn skipped(path: &Path, reason: &str) -> UploadItem {
    UploadItem {
        path: path.to_path_buf(),
        key: None,
        bytes: None,
        content_type: None,
        state: ItemState::Skipped,
        etag: None,
        error: Some(reason.to_string()),
    }
}

/// The reason a file over the single-PUT ceiling is not sent.
fn too_large_message() -> String {
    format!(
        "over the 5 GiB single PUT limit ({} bytes); multipart upload is not implemented yet",
        MAX_SINGLE_PUT
    )
}

/// The last component of a path, or nothing for a path with none (`.`).
fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// `<base>/<relative path>`, with `/` separators whatever the platform uses.
fn join_relative(base: &str, path: &Path, root: &Path) -> String {
    let relative = match path.strip_prefix(root) {
        Ok(relative) => relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => name_of(path),
    };
    match (base.is_empty(), relative.is_empty()) {
        (true, _) => relative,
        (false, true) => base.to_string(),
        (false, false) => format!("{base}/{relative}"),
    }
}

/// Refuse a run whose keys collide, naming both paths.
fn reject_duplicate_keys(items: &[UploadItem]) -> Result<(), UploadError> {
    let mut seen: BTreeMap<&str, &Path> = BTreeMap::new();
    for item in items {
        let Some(key) = item.key.as_deref() else {
            continue;
        };
        if let Some(first) = seen.get(key) {
            return Err(UploadError::DuplicateKey {
                key: key.to_string(),
                first: first.to_path_buf(),
                second: item.path.clone(),
            });
        }
        seen.insert(key, item.path.as_path());
    }
    Ok(())
}

/// The content type a transfer states for a path, from its extension.
///
/// The table is deliberately small and boring: the point of the field is that
/// a browser or a viewer does something sensible with a downloaded object, not
/// that kaseifu classifies files. A type the table does not name is
/// `application/octet-stream`, which every client accepts.
pub fn content_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    CONTENT_TYPES
        .iter()
        .find(|(candidate, _)| *candidate == extension)
        .map(|(_, content_type)| *content_type)
        .unwrap_or(OCTET_STREAM)
}

/// What a file with no named type is sent as.
const OCTET_STREAM: &str = "application/octet-stream";

/// Extension to content type, in one lookup table (no branching to measure).
const CONTENT_TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("heic", "image/heic"),
    ("heif", "image/heif"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("svg", "image/svg+xml"),
    ("pdf", "application/pdf"),
    ("txt", "text/plain"),
    ("md", "text/markdown"),
    ("markdown", "text/markdown"),
    ("csv", "text/csv"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("xml", "application/xml"),
    ("json", "application/json"),
    ("zip", "application/zip"),
    ("gz", "application/gzip"),
    ("tar", "application/x-tar"),
    ("mp4", "video/mp4"),
    ("mov", "video/quicktime"),
    ("m4v", "video/x-m4v"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("wav", "audio/wav"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("xls", "application/vnd.ms-excel"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("rtf", "application/rtf"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("kaseifu-upload-plan-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp directory");
        dir
    }

    fn destination(prefix: Option<&str>) -> Destination {
        Destination {
            bucket: "bkt".to_string(),
            prefix: prefix.map(str::to_string),
        }
    }

    #[test]
    fn a_folder_keeps_its_own_name_in_the_key() {
        let root = sandbox("folder");
        let folder = root.join("2024");
        std::fs::create_dir_all(folder.join("sub")).expect("tree");
        std::fs::write(folder.join("a.png"), b"aaa").expect("a");
        std::fs::write(folder.join("sub").join("b.png"), b"bbbb").expect("b");

        let plan = build_plan(&[folder], &destination(Some("backup"))).expect("plan");
        let keys: Vec<&str> = plan
            .items
            .iter()
            .filter_map(|item| item.key.as_deref())
            .collect();
        assert_eq!(keys, vec!["backup/2024/a.png", "backup/2024/sub/b.png"]);
        assert_eq!(plan.bytes(), 7);
        assert_eq!(plan.count(ItemState::Planned), 2);
    }

    #[test]
    fn a_symlink_is_skipped_and_never_followed() {
        let root = sandbox("link");
        let folder = root.join("2024");
        std::fs::create_dir_all(&folder).expect("tree");
        std::fs::write(folder.join("a.png"), b"aaa").expect("a");
        std::os::unix::fs::symlink(folder.join("a.png"), folder.join("link.png")).expect("symlink");

        let plan = build_plan(&[folder], &destination(None)).expect("plan");
        assert_eq!(plan.count(ItemState::Skipped), 1);
        assert_eq!(plan.count(ItemState::Planned), 1);
        let skipped = plan
            .items
            .iter()
            .find(|item| item.state == ItemState::Skipped)
            .expect("skipped item");
        assert_eq!(skipped.reason(), "symbolic link");
        assert!(skipped.key.is_none());
    }

    #[test]
    fn an_empty_folder_reports_empty_without_a_key() {
        let root = sandbox("empty");
        let folder = root.join("nothing");
        std::fs::create_dir_all(&folder).expect("tree");

        let plan = build_plan(&[folder], &destination(None)).expect("plan");
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].state, ItemState::Empty);
        assert!(plan.items[0].key.is_none());
        assert_eq!(plan.failures(), 0);
    }

    #[test]
    fn the_same_folder_twice_is_a_duplicate_key() {
        let root = sandbox("duplicate");
        let folder = root.join("2024");
        std::fs::create_dir_all(&folder).expect("tree");
        std::fs::write(folder.join("a.png"), b"aaa").expect("a");

        let error = build_plan(&[folder.clone(), folder], &destination(None)).unwrap_err();
        assert!(
            matches!(error, UploadError::DuplicateKey { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("nothing was sent"));
    }

    #[test]
    fn the_walk_is_sorted_so_the_plan_is_deterministic() {
        let root = sandbox("sorted");
        let folder = root.join("tree");
        std::fs::create_dir_all(folder.join("b")).expect("tree");
        for name in ["z.txt", "a.txt", "m.txt"] {
            std::fs::write(folder.join(name), b"x").expect("file");
        }
        std::fs::write(folder.join("b").join("c.txt"), b"x").expect("file");

        let plan = build_plan(&[folder], &destination(None)).expect("plan");
        let keys: Vec<&str> = plan
            .items
            .iter()
            .filter_map(|item| item.key.as_deref())
            .collect();
        assert_eq!(
            keys,
            vec!["tree/a.txt", "tree/b/c.txt", "tree/m.txt", "tree/z.txt"]
        );
    }

    #[test]
    fn a_file_over_the_single_put_limit_fails_alone() {
        let root = sandbox("large");
        let folder = root.join("tree");
        std::fs::create_dir_all(&folder).expect("tree");
        std::fs::write(folder.join("small.txt"), b"x").expect("small");
        // A sparse file: the size is reported, no bytes are allocated.
        let large = folder.join("large.bin");
        let file = std::fs::File::create(&large).expect("large");
        file.set_len(MAX_SINGLE_PUT + 1).expect("sparse length");

        let plan = build_plan(&[folder], &destination(None)).expect("plan");
        assert_eq!(plan.count(ItemState::Planned), 1);
        assert_eq!(plan.failures(), 1);
        let failed = plan
            .items
            .iter()
            .find(|item| item.state == ItemState::Failed)
            .expect("failed item");
        assert!(failed.reason().contains("5 GiB"), "{}", failed.reason());
        assert!(failed.reason().contains("multipart"), "{}", failed.reason());
    }

    #[test]
    fn a_missing_path_is_named() {
        let root = sandbox("missing");
        let error = build_plan(&[root.join("gone.png")], &destination(None)).unwrap_err();
        assert!(matches!(error, UploadError::PathMissing(_)), "{error:?}");
    }

    #[test]
    fn the_content_type_comes_from_the_extension() {
        assert_eq!(content_type(Path::new("a.PNG")), "image/png");
        assert_eq!(content_type(Path::new("a.pdf")), "application/pdf");
        assert_eq!(
            content_type(Path::new("no-extension")),
            "application/octet-stream"
        );
    }
}
