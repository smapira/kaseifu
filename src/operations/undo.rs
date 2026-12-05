//! Phase 5 - Undo.
//!
//! Reverses the most recent successful, not-yet-undone move using the
//! journal only. The reverse path comes from the recorded paths; collision
//! rules are identical to a move (never overwrite).
//!
//! The recorded paths are absolute (issue #59), so a restore lands where the
//! move took the file out, whatever directory `undo` runs in. A row written
//! before that change holds the spelling the user typed: a relative path does
//! not say which directory the move ran in, so such a row is refused with that
//! reason instead of being resolved against this run's working directory (a
//! guess that could restore the file into an unrelated folder, or - for a
//! relative destination - pick up an unrelated file).
//!
//! Phase 7 moved folders through the same journal: a folder rename is a `move`
//! row like any other, so undo has to accept a folder at the recorded path.
//! The selection order (newest successful move first) is what keeps a child's
//! history resolvable after an ancestor folder was renamed: the ancestor row is
//! always reversed before any row recorded under its old name, so by the time
//! that row is reached its recorded paths exist again. Nothing rewrites journal
//! rows. When a recorded path cannot be found and no row explains where it
//! went (an ancestor renamed outside kaseifu, or an interrupted operation),
//! the undo refuses with that path and mutates nothing.

use crate::storage::history::OperationHistory;
use std::path::{Path, PathBuf};

/// Which recorded path of a journal row is a relative spelling.
///
/// `undo` reads both columns: the destination is the file it has to pick up and
/// the source is where it has to put it back. A relative spelling in either one
/// names an unknown directory, so both are guarded (issue #59).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordedPath {
    /// `source_path`: where the move took the file from.
    Source,
    /// `destination_path`: where the move put the file.
    Destination,
}

impl RecordedPath {
    fn noun(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Destination => "destination",
        }
    }
}

/// Why an undo failed. In every case the filesystem is preserved.
#[derive(Debug, Clone, PartialEq)]
pub enum UndoError {
    NothingToUndo,
    SourceMissing(PathBuf),
    SourceNotAFile(PathBuf),
    DestinationNotADirectory(PathBuf),
    Collision(PathBuf),
    /// The row was written before kaseifu stored absolute paths (issue #59):
    /// one of its recorded paths is a relative spelling, so the directory the
    /// move ran in is not recoverable from the journal. `other` is the other
    /// end of the move, which the journal does record absolutely.
    RecordedPathRelative {
        path: RecordedPath,
        recorded: String,
        other: PathBuf,
    },
    Io(String),
    History(String),
}

impl std::fmt::Display for UndoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NothingToUndo => write!(f, "nothing left to undo"),
            Self::SourceMissing(path) => write!(
                f,
                "the recorded path {} no longer exists (a parent folder may have been renamed \
                 outside kaseifu); nothing was changed",
                path.display()
            ),
            Self::SourceNotAFile(path) => write!(
                f,
                "the recorded path {} is neither a file nor a folder; nothing was changed",
                path.display()
            ),
            Self::DestinationNotADirectory(path) => write!(
                f,
                "{} is not a usable directory to restore into; nothing was changed",
                path.display()
            ),
            Self::Collision(path) => write!(
                f,
                "refusing to overwrite {}; nothing was changed",
                path.display()
            ),
            Self::RecordedPathRelative {
                path,
                recorded,
                other,
            } => {
                // Two things the user cannot guess from the refusal alone, and
                // both are part of the refusal because this row stays in the
                // journal: it never becomes undoable, so `undo` stops at it
                // again, and a `kaseifu move` of the way back is itself a
                // journaled move, which is what the next `undo` reverses. The
                // sentences say what the journal holds, not where a file is:
                // the recorded column may name a file that has since been
                // moved or deleted, and claiming a location would be a guess.
                let noun = path.noun();
                let (note, action) = match path {
                    RecordedPath::Source => (
                        format!(
                            "the journal records the move's destination as {}",
                            other.display()
                        ),
                        "move the file back with `mv` to leave this row as it is, or with \
                         `kaseifu move <path> --to <folder> --execute` knowing that the next \
                         `kaseifu undo` reverses that move",
                    ),
                    RecordedPath::Destination => (
                        format!("the move took the file out of {}", other.display()),
                        "find the file under that relative path and move it back with `mv` to \
                         leave this row as it is, or with `kaseifu move <path> --to <folder> \
                         --execute` knowing that the next `kaseifu undo` reverses that move",
                    ),
                };
                write!(
                    f,
                    "the journal recorded this move's {noun} as the relative path \
                     `{recorded}`, which does not say which directory the move ran in, so this \
                     row cannot be undone; nothing was changed and `kaseifu undo` stops here \
                     again ({note}; {action})"
                )
            }
            Self::Io(detail) => write!(f, "{detail}"),
            Self::History(detail) => write!(f, "journal: {detail}"),
        }
    }
}

/// Result of a successful undo.
#[derive(Debug, Clone, PartialEq)]
pub struct UndoOutcome {
    /// The journal id of the undo operation itself.
    pub operation_id: String,
    /// The journal id of the move that was reversed.
    pub undone_move_id: String,
    /// Where the file was restored to.
    pub restored_to: PathBuf,
    /// Directories this undo removed because kaseifu created them and the
    /// restore left them empty (issue #25).
    pub removed_directories: Vec<PathBuf>,
}

/// Undo the most recent successful move.
///
/// Ordering mirrors a move: verify preconditions, record the undo as
/// pending, rename, then mark the result and the original move. Any refusal
/// leaves the filesystem and the journal untouched.
pub fn undo_last_move(history: &OperationHistory) -> Result<UndoOutcome, UndoError> {
    let entry = history
        .last_successful_move()
        .map_err(|error| UndoError::History(error.to_string()))?
        .ok_or(UndoError::NothingToUndo)?;
    undo_entry(history, &entry)
}

/// Undo one journaled move (batch undo reverses each batch row through here,
/// newest first; the per-row preconditions are identical to the last-move
/// path, so a batch stops at the same refusals instead of skipping them).
pub fn undo_entry(
    history: &OperationHistory,
    entry: &crate::storage::history::HistoryEntry,
) -> Result<UndoOutcome, UndoError> {
    let paths = validate_undo_preconditions(entry)?;
    commit_undo(history, entry, &paths)
}

/// Journaled locations for the reverse move (validated before any mutation).
struct UndoPaths {
    moved_file: PathBuf,
    original_path: PathBuf,
}

/// Verify preconditions without touching the filesystem or the journal:
/// the moved target must exist exactly as journaled (a file or a folder), and
/// the original location must be free (undo never overwrites).
///
/// A row whose recorded source or destination is relative is refused first: it
/// is a structural problem with the row itself (issue #59), holds whatever the
/// filesystem says, and must not turn into a restore that involves this run's
/// working directory - for the destination that would move a *different* file
/// that happens to sit at the relative spelling.
fn validate_undo_preconditions(
    entry: &crate::storage::history::HistoryEntry,
) -> Result<UndoPaths, UndoError> {
    let moved_file = PathBuf::from(&entry.destination_path);
    let original_path = PathBuf::from(&entry.source_path);

    if original_path.is_relative() {
        return Err(UndoError::RecordedPathRelative {
            path: RecordedPath::Source,
            recorded: entry.source_path.clone(),
            other: moved_file,
        });
    }
    if moved_file.is_relative() {
        return Err(UndoError::RecordedPathRelative {
            path: RecordedPath::Destination,
            recorded: entry.destination_path.clone(),
            other: original_path,
        });
    }

    if !moved_file.exists() {
        return Err(UndoError::SourceMissing(moved_file));
    }
    // A rename moves files and folders alike (Phase 7). Anything else (a
    // socket, a device node, a dangling symlink) is refused; `exists` already
    // follows symlinks, so a symlink to a real target gets here and is undone
    // as the move it was.
    if !moved_file.is_file() && !moved_file.is_dir() {
        return Err(UndoError::SourceNotAFile(moved_file));
    }
    let original_directory = original_path
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| UndoError::DestinationNotADirectory(original_path.clone()))?;
    if !original_directory.is_dir() {
        return Err(UndoError::DestinationNotADirectory(original_directory));
    }
    if original_path.exists() {
        return Err(UndoError::Collision(original_path));
    }
    Ok(UndoPaths {
        moved_file,
        original_path,
    })
}

/// Record the undo as pending, rename, then mark the result and the original.
/// Any refusal leaves the filesystem and the journal untouched.
fn commit_undo(
    history: &OperationHistory,
    entry: &crate::storage::history::HistoryEntry,
    paths: &UndoPaths,
) -> Result<UndoOutcome, UndoError> {
    let undo_id = history
        .record_pending(
            "undo",
            &paths.moved_file,
            &paths.original_path,
            entry.candidate_id.as_deref(),
            entry.confidence,
            entry.margin,
        )
        .map_err(|error| UndoError::History(error.to_string()))?;

    match crate::operations::relocate::transfer(&paths.moved_file, &paths.original_path) {
        Ok(()) => finalize_undo_success(history, &undo_id, entry, &paths.original_path),
        Err(error) => {
            let _ = history.mark_failure(&undo_id, &error.to_string());
            Err(UndoError::Io(error.to_string()))
        }
    }
}

/// Mark both the undo and the reversed move; failures preserve the filesystem.
fn finalize_undo_success(
    history: &OperationHistory,
    undo_id: &str,
    entry: &crate::storage::history::HistoryEntry,
    original_path: &Path,
) -> Result<UndoOutcome, UndoError> {
    if let Err(error) = history.mark_success(undo_id) {
        return Err(UndoError::History(error.to_string()));
    }
    if let Err(error) = history.mark_undone(&entry.id) {
        return Err(UndoError::History(error.to_string()));
    }
    // A directory this run created is removed once the restore leaves it empty
    // (issue #25). Best effort by design: the files are already back, and a
    // directory someone started using stays exactly where it is.
    let removed_directories =
        crate::operations::relocate::remove_created_directories(history, entry.batch_id.as_deref());
    Ok(UndoOutcome {
        operation_id: undo_id.to_string(),
        undone_move_id: entry.id.clone(),
        restored_to: original_path.to_path_buf(),
        removed_directories,
    })
}
