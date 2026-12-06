//! The date a file belongs to, for `cluster --by-date` (issue #50).
//!
//! Membership is unchanged (`grouping`): this module only answers *which date
//! folder* a member goes into, and it never asks a model - a date is a date.
//!
//! The rule, decided once here so the preview, the execution and the tests
//! cannot drift apart:
//!
//! - **The date is the file's modification time, then its creation time.**
//!   `cluster` runs offline: it has no Spotlight terms, no metadata bridge and
//!   no document scan, so capture/recording times and dates found in text are
//!   not available to it. Of the two dates the filesystem does have, mtime is
//!   the one a copied, unzipped, exported or `cp -p`'d file keeps, while the
//!   birth time on macOS is always "when it arrived" - a fresh download has
//!   both at "now". So mtime answers "the day this file belongs to" and the
//!   birth time answers "the day it appeared here" when mtime is unusable.
//! - **`now` is never a date.** A guessed date files a file under a day it does
//!   not belong to, and would make two runs of the same folder disagree. A file
//!   with no usable date is [`UNDATED`] instead: reported, and left where it is.
//! - **The calendar date is the local one**, taken from the stored instant when
//!   the plan runs. A folder named `2026-11-09` has to mean the day the person
//!   remembers, which is their wall clock, not UTC.
//! - **The folder is `YYYY-MM-DD`: one level, zero-padded and sortable.** One
//!   day is one folder, so `find`, `rsync` and a photo app's date grouping all
//!   see the day as a single name instead of a `2026/11/09` subtree three
//!   levels deep (issue #61).
//!
//! The resolved value is [`Date`] - `rename`'s type - so both commands
//! mean the same thing by "the file's date" and the report names the source
//! (`modified` / `created`) in the words `rename` already uses.

/// `rename` owns the meaning of "the file's date", so its type is re-exported
/// here instead of being copied: both commands answer the same shape, and a
/// reader of one report can compare it with the other.
pub use crate::rename::rules::ResolvedDate as Date;
use chrono::{DateTime, Datelike, Local, Timelike};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folder shape this mode builds (`--help` and the report say the same).
pub const SHAPE: &str = "YYYY-MM-DD";

/// The word the report uses for a file without a usable date, and the rule
/// that goes with it: it stays where it is.
pub const UNDATED: &str = "undated";

/// The earliest day a filesystem date is believed to name.
///
/// `1970-01-01` is what an unset clock, an archive entry with no time and a
/// broken copy all write. Filing a file under a `1970-01-01` folder would be a
/// guess dressed as a date, so any timestamp on or before that local day is
/// treated as no date at all (issue #50, decision 4).
const FIRST_PLAUSIBLE_YEAR: i32 = 1970;

/// The date of one file, or `None` when it has no usable one.
///
/// Unreadable metadata is no date, not an error: one entry must not stop the
/// plan, which is the same reason `Member::read` skips what it cannot read.
pub fn resolve(path: &Path) -> Option<Date> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok();
    let created = metadata.created().ok();
    resolve_from(modified, created)
}

/// The documented precedence, with the filesystem kept out of the picture so
/// the order and the fallback can be pinned by a unit test.
///
/// The first timestamp that turns into a plausible calendar day wins; both
/// unusable is `None`, which is the `undated` bucket - never `now`.
pub fn resolve_from(modified: Option<SystemTime>, created: Option<SystemTime>) -> Option<Date> {
    local_date(modified, "modified").or_else(|| local_date(created, "created"))
}

/// One timestamp as the local calendar day, or `None` when it is not a day.
fn local_date(time: Option<SystemTime>, source: &'static str) -> Option<Date> {
    let time = time?;
    let local: DateTime<Local> = DateTime::from(time);
    // The sentinel day is rejected as a whole local day: `1970-01-01` in Tokyo
    // starts at `1969-12-31T15:00Z`, so a UTC comparison would let half of the
    // sentinel through.
    let day = local.date_naive();
    let sentinel = day.year() == FIRST_PLAUSIBLE_YEAR && day.ordinal() == 1;
    if day.year() < FIRST_PLAUSIBLE_YEAR || sentinel {
        return None;
    }
    Some(Date {
        year: local.year(),
        month: local.month(),
        day: local.day(),
        hour: local.hour(),
        minute: local.minute(),
        second: local.second(),
        source,
    })
}

/// The folder name of one date: `2026-11-09`, zero-padded and one level.
///
/// It is the path *below* the base, so the same string is the report's label
/// and the folder's relative path - there is no second spelling to keep in
/// step, and the text report and `--format json` both print this one string.
pub fn label(date: &Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

/// The date folder below `base` (`<base>/2026-11-09`).
///
/// Built from [`label`] rather than by joining year, month and day, so the
/// folder's name and the report's label cannot disagree (issue #61).
pub fn directory(base: &Path, date: &Date) -> PathBuf {
    base.join(label(date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{LocalResult, NaiveDate, TimeZone};
    use std::time::Duration;

    /// One local wall-clock time as the instant the filesystem would store.
    ///
    /// `None` when the zone skips that wall clock (a DST gap), which is the
    /// only case a test cannot build an instant for.
    fn instant(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<SystemTime> {
        let naive = NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, minute, 0)?;
        match Local.from_local_datetime(&naive) {
            LocalResult::Single(local) => Some(SystemTime::from(local)),
            LocalResult::Ambiguous(earliest, _) => Some(SystemTime::from(earliest)),
            LocalResult::None => None,
        }
    }

    fn on(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Date {
        let time = instant(year, month, day, hour, minute).expect("the zone has this wall clock");
        resolve_from(Some(time), None).expect("a date")
    }

    #[test]
    fn the_modification_time_wins_and_names_the_source() {
        let modified = instant(2026, 11, 9, 12, 0).expect("instant");
        let created = instant(2027, 1, 1, 12, 0).expect("instant");

        let date = resolve_from(Some(modified), Some(created)).expect("a date");

        assert_eq!(label(&date), "2026-11-09");
        assert_eq!(date.source, "modified");
    }

    #[test]
    fn the_creation_time_answers_when_the_modification_is_absent() {
        let created = instant(2026, 11, 9, 12, 0).expect("instant");

        let date = resolve_from(None, Some(created)).expect("a date");

        assert_eq!(label(&date), "2026-11-09");
        assert_eq!(date.source, "created");
    }

    #[test]
    fn no_usable_date_is_none_and_never_now() {
        assert!(resolve_from(None, None).is_none());
        // The epoch is the "clock was never set" sentinel, not a day a person
        // looks for (issue #50 decision 4).
        assert!(resolve_from(Some(SystemTime::UNIX_EPOCH), None).is_none());
        // A pre-1970 timestamp is the same artefact, and a usable creation
        // time still answers for it.
        let before_epoch = SystemTime::UNIX_EPOCH - Duration::from_secs(86_400);
        assert!(resolve_from(Some(before_epoch), None).is_none());
        let created = instant(2026, 11, 9, 12, 0).expect("instant");
        let date = resolve_from(Some(before_epoch), Some(created)).expect("a date");
        assert_eq!(label(&date), "2026-11-09");
        assert_eq!(date.source, "created");
    }

    #[test]
    fn the_boundaries_each_land_in_their_own_day() {
        // Year: December 31 -> January 1.
        assert_eq!(label(&on(2026, 12, 31, 12, 0)), "2026-12-31");
        assert_eq!(label(&on(2027, 1, 1, 12, 0)), "2027-01-01");
        // Month: January 31 -> February 1 (February has no 30th).
        assert_eq!(label(&on(2027, 1, 31, 12, 0)), "2027-01-31");
        assert_eq!(label(&on(2027, 2, 1, 12, 0)), "2027-02-01");
        // Leap day: 2028 is a leap year, 2027 is not.
        assert_eq!(label(&on(2028, 2, 29, 12, 0)), "2028-02-29");
        assert_eq!(label(&on(2028, 3, 1, 12, 0)), "2028-03-01");
        assert_eq!(label(&on(2027, 2, 28, 12, 0)), "2027-02-28");
        assert_eq!(label(&on(2027, 3, 1, 12, 0)), "2027-03-01");
    }

    #[test]
    fn midnight_separates_two_days_of_one_local_zone() {
        let Some(late) = instant(2026, 12, 31, 23, 59) else {
            // A zone whose DST starts at midnight does not have this wall
            // clock; the fixed-hour cases above still pin the rule.
            return;
        };
        let Some(early) = instant(2027, 1, 1, 0, 1) else {
            return;
        };

        let last = resolve_from(Some(late), None).expect("a date");
        let first = resolve_from(Some(early), None).expect("a date");

        assert_eq!(label(&last), "2026-12-31");
        assert_eq!(label(&first), "2027-01-01");
        assert_eq!(
            early.duration_since(late).expect("later").as_secs() / 60,
            2,
            "the two instants are two minutes apart"
        );
    }

    #[test]
    fn the_same_local_day_shares_one_label_and_the_folder_is_the_label() {
        let morning = on(2026, 11, 9, 9, 15);
        let evening = on(2026, 11, 9, 21, 45);
        let next = on(2026, 11, 10, 0, 5);

        assert_eq!(label(&morning), label(&evening));
        assert_ne!(label(&morning), label(&next));
        assert_eq!(
            directory(Path::new("/base"), &morning),
            PathBuf::from("/base/2026-11-09")
        );
    }

    #[test]
    fn a_day_is_one_folder_one_level_below_the_base() {
        // Issue #61: the day is a single name, not a year/month/day subtree.
        let date = on(2026, 11, 9, 12, 0);
        let folder = directory(Path::new("/base"), &date);

        assert_eq!(folder.parent(), Some(Path::new("/base")));
        assert_eq!(
            folder.file_name().and_then(|name| name.to_str()),
            Some(label(&date).as_str())
        );
    }

    #[test]
    fn the_shape_and_the_path_levels_are_the_documented_ones() {
        let date = on(2026, 11, 9, 12, 0);
        assert_eq!(SHAPE, "YYYY-MM-DD");
        assert_eq!(label(&date), "2026-11-09");
        // Zero padding is what keeps a listing chronological.
        assert_eq!(label(&on(2026, 1, 5, 12, 0)), "2026-01-05");
        assert_eq!(UNDATED, "undated");
    }
}
