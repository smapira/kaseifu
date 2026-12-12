//! `kaseifu upload`: send files and folders to Amazon S3 (issue #68).
//!
//! This is the first path out of the machine that carries file bytes. The
//! rules the issue fixed:
//!
//! - The local copy is untouched: an upload is a copy, never a move. Nothing is
//!   journaled, so `undo` has nothing to reverse - and `undo` never deletes a
//!   remote object, because that cannot be undone.
//! - The destination is `s3://<bucket>[/<prefix>]` and nothing else. Any other
//!   scheme is refused as not implemented; a provider trait waits for the
//!   second provider.
//! - One key rule: `<prefix>/<relative path under the given path>`. A folder
//!   keeps its own name (`upload ~/Pictures/2024 --to s3://bkt/backup` sends
//!   `backup/2024/a.png`). No date, hash or content classification.
//! - A dry run is the default and is the confirmation: it reads no credential
//!   and builds no SDK client, so it cannot reach the network by accident.
//!
//! Signing, retries, region resolution and streamed bodies belong to
//! `aws-sdk-s3` (the owner's decision, 2026-12-12: no hand-written SigV4).

pub mod plan;
pub mod s3;

pub use plan::{ItemState, MAX_SINGLE_PUT, UploadItem, UploadPlan};
pub use s3::{RunOptions, RunOutcome};

/// Where an upload sends to: one bucket and an optional key prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    /// The bucket name, as written in the URL.
    pub bucket: String,
    /// The key prefix, with no leading or trailing `/`. `None` is the bucket
    /// root.
    pub prefix: Option<String>,
}

impl Destination {
    /// The key for a path relative to the given source (`a/b.png`).
    pub fn key_for(&self, relative: &str) -> String {
        match &self.prefix {
            Some(prefix) if !prefix.is_empty() && !relative.is_empty() => {
                format!("{prefix}/{relative}")
            }
            Some(prefix) if !prefix.is_empty() => prefix.clone(),
            _ => relative.to_string(),
        }
    }

    /// The destination as the owner wrote it, for reports.
    pub fn url(&self) -> String {
        match &self.prefix {
            Some(prefix) if !prefix.is_empty() => format!("s3://{}/{prefix}", self.bucket),
            _ => format!("s3://{}", self.bucket),
        }
    }

    /// The URL of one object in this destination.
    pub fn object_url(&self, key: &str) -> String {
        if key.is_empty() {
            self.url()
        } else {
            format!("s3://{}/{key}", self.bucket)
        }
    }
}

/// Why an upload was refused, or why it could not run.
///
/// Every variant is decided before any byte leaves the machine, except
/// [`UploadError::Credentials`] and [`UploadError::RegionMissing`], which stop
/// the run before the first transfer for the same reason.
#[derive(Debug, Clone, PartialEq)]
pub enum UploadError {
    /// The `--to` value is not a URL at all.
    NotAUrl(String),
    /// A URL whose scheme kaseifu does not implement (only `s3` is).
    SchemeNotImplemented(String),
    /// A URL with no bucket name.
    MissingBucket(String),
    /// A key that would escape the prefix.
    BadKey(String),
    /// A path that is not there.
    PathMissing(std::path::PathBuf),
    /// Two paths of one run that land on the same key.
    DuplicateKey {
        key: String,
        first: std::path::PathBuf,
        second: std::path::PathBuf,
    },
    /// The walk could not read a directory entry.
    Io(String),
    /// No credentials through the default chain (the SDK's message, plus one
    /// line of guidance; never a secret value).
    Credentials(String),
    /// No region through `--region`, the environment or `~/.aws/config`.
    RegionMissing,
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAUrl(text) => write!(f, "expected s3://<bucket>[/<prefix>], got {text}"),
            Self::SchemeNotImplemented(scheme) => write!(
                f,
                "the {scheme} scheme is not implemented yet; only s3:// is supported"
            ),
            Self::MissingBucket(text) => {
                write!(f, "the destination names no bucket: {text}")
            }
            Self::BadKey(key) => write!(
                f,
                "refusing the key {key}: a key cannot contain a .. segment"
            ),
            Self::PathMissing(path) => {
                write!(f, "no such file or folder: {}", path.display())
            }
            Self::DuplicateKey { key, first, second } => write!(
                f,
                "two paths in this run land on the same key {key}: {} and {}; \
                 nothing was sent",
                first.display(),
                second.display()
            ),
            Self::Io(detail) => write!(f, "{detail}"),
            Self::Credentials(detail) => write!(f, "{detail}\n{}", CREDENTIALS_HINT),
            Self::RegionMissing => write!(f, "no region: {}", REGION_HINT),
        }
    }
}

impl std::error::Error for UploadError {}

/// The one line a run adds when the SDK chain found no credentials.
///
/// It names what to set, never a value: secrets are never read into this
/// process, printed, or written to a file.
pub const CREDENTIALS_HINT: &str =
    "set AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY, or AWS_PROFILE, or run `aws configure`";

/// What to do when no region resolved.
pub const REGION_HINT: &str =
    "pass --region, or set AWS_REGION or AWS_DEFAULT_REGION, or set region in ~/.aws/config";

/// Read `s3://<bucket>[/<prefix>]` into a bucket and a prefix.
///
/// The text is taken as written: the prefix is not percent-decoded and no `~`
/// is expanded, so the key is what the owner sees. Only the scheme is
/// interpreted; anything else (another provider, an https URL) is refused here,
/// before a path is read and before a client exists.
pub fn parse_destination(text: &str) -> Result<Destination, UploadError> {
    let trimmed = text.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(UploadError::NotAUrl(trimmed.to_string()));
    };
    if scheme.is_empty() {
        return Err(UploadError::NotAUrl(trimmed.to_string()));
    }
    if !scheme.eq_ignore_ascii_case("s3") {
        return Err(UploadError::SchemeNotImplemented(scheme.to_string()));
    }
    let (bucket, path) = match rest.split_once('/') {
        Some((bucket, path)) => (bucket, path),
        None => (rest, ""),
    };
    if bucket.is_empty() {
        return Err(UploadError::MissingBucket(trimmed.to_string()));
    }
    let prefix = path.trim_matches('/');
    let prefix = if prefix.is_empty() {
        None
    } else {
        reject_dot_segments(prefix)?;
        Some(prefix.to_string())
    };
    Ok(Destination {
        bucket: bucket.to_string(),
        prefix,
    })
}

/// Refuse a `.` or `..` segment anywhere in a key (a key is not a filesystem
/// path, so the only sane reading of `..` is a mistake).
pub(super) fn reject_dot_segments(text: &str) -> Result<(), UploadError> {
    if text.split('/').any(|segment| segment == "..") {
        return Err(UploadError::BadKey(text.to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_and_a_prefix_are_read_as_written() {
        let destination = parse_destination("s3://bkt/backup/2024").expect("parsed");
        assert_eq!(destination.bucket, "bkt");
        assert_eq!(destination.prefix.as_deref(), Some("backup/2024"));
        assert_eq!(destination.key_for("2024/a.png"), "backup/2024/2024/a.png");
        assert_eq!(destination.url(), "s3://bkt/backup/2024");
    }

    #[test]
    fn a_bucket_alone_puts_keys_at_the_root() {
        let destination = parse_destination("s3://bkt").expect("parsed");
        assert_eq!(destination.prefix, None);
        assert_eq!(destination.key_for("a.png"), "a.png");
        assert_eq!(destination.object_url("a.png"), "s3://bkt/a.png");
    }

    #[test]
    fn a_trailing_slash_adds_no_empty_segment() {
        let destination = parse_destination("s3://bkt/pre/").expect("parsed");
        assert_eq!(destination.prefix.as_deref(), Some("pre"));
        assert_eq!(destination.key_for("a.png"), "pre/a.png");
    }

    #[test]
    fn another_scheme_is_not_implemented() {
        assert_eq!(
            parse_destination("gs://bkt"),
            Err(UploadError::SchemeNotImplemented("gs".to_string()))
        );
        let message = parse_destination("gs://bkt").unwrap_err().to_string();
        assert!(message.contains("not implemented yet"), "{message}");
    }

    #[test]
    fn a_missing_bucket_and_a_non_url_name_the_reason() {
        assert_eq!(
            parse_destination("s3:///pre"),
            Err(UploadError::MissingBucket("s3:///pre".to_string()))
        );
        assert_eq!(
            parse_destination("/tmp/photos"),
            Err(UploadError::NotAUrl("/tmp/photos".to_string()))
        );
    }

    #[test]
    fn a_dot_segment_in_the_prefix_is_refused() {
        let error = parse_destination("s3://bkt/a/../b").unwrap_err();
        assert!(matches!(error, UploadError::BadKey(_)), "{error:?}");
    }
}
