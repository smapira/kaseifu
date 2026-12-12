//! The transfer half of `kaseifu upload`: the only code in kaseifu that sends
//! file bytes off the machine (issue #68).
//!
//! Everything hard is the SDK's: SigV4 signing, retries, region and endpoint
//! resolution, streamed bodies. This module decides what kaseifu adds to that:
//!
//! - **Conditional PUT by default.** Every object is sent with
//!   `If-None-Match: *`, so an object that already exists makes that one item
//!   fail instead of being replaced. `--overwrite` is the only way to replace
//!   one, because a replaced remote object cannot be brought back by `undo`.
//! - **One `PUT` per file, no multipart.** A file over the 5 GiB single-PUT
//!   ceiling (`plan::MAX_SINGLE_PUT`) is already marked failed by the plan and
//!   never reaches this module.
//! - **Credentials come from the SDK's default chain** (`aws-config`), probed
//!   once before the first transfer so a missing key is one clear error with
//!   one line of guidance - never a secret, and never a half-finished run.
//! - **Region is resolved here only as far as it can be read without the SDK**
//!   (`--region`, then the environment), so the dry run can state it. A region
//!   that lives in the AWS configuration (a profile in `~/.aws/config`) is the
//!   SDK's to resolve at transfer time: reading that file here would repeat its
//!   profile rules and could state a region the transfer does not use.
//! - **No journal, no undo.** An upload copies: the local file stays where it
//!   is, and `undo` never deletes a remote object.

use super::UploadError;
use super::plan::{ItemState, UploadItem, UploadPlan};
use aws_sdk_s3::Client;
use aws_sdk_s3::config::ProvideCredentials;
use aws_sdk_s3::error::ProvideErrorMetadata;
use aws_sdk_s3::operation::put_object::PutObjectError;
use aws_sdk_s3::primitives::ByteStream;

/// What the caller asked for on the command line, minus the paths.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// Replace an object that already exists (`--overwrite`).
    pub overwrite: bool,
    /// The region given on the command line; the environment and
    /// `~/.aws/config` are read when it is absent.
    pub region: Option<String>,
    /// A custom endpoint (`--endpoint-url`), for tests and S3-compatible
    /// services.
    pub endpoint_url: Option<String>,
}

/// The region kaseifu can name on its own: `--region`, then `AWS_REGION`, then
/// `AWS_DEFAULT_REGION`.
///
/// Reading this never touches the network and never reads a credential, which
/// is what lets the dry run state the region it would use. A region that lives
/// only in the AWS configuration (a profile in `~/.aws/config`) is not read
/// here: the SDK resolves it when a transfer starts, with the profile rules
/// (`AWS_PROFILE`, SSO, a role) that a hand-written reader would get wrong.
pub fn resolve_region(explicit: Option<&str>) -> Option<String> {
    if let Some(value) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
        return Some(value.to_string());
    }
    for key in ["AWS_REGION", "AWS_DEFAULT_REGION"] {
        if let Some(value) = non_empty_env(key) {
            return Some(value);
        }
    }
    None
}

fn non_empty_env(key: &str) -> Option<String> {
    let value = std::env::var(key).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// What one run reached: the region the SDK resolved, and the reason the run
/// could not start at all (no region, no credentials), if it could not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunOutcome {
    /// The region the transfer used, as the SDK resolved it (the flag, the
    /// environment, or the selected profile in the AWS configuration).
    pub region: Option<String>,
    /// Why the run could not start; `None` when it ran, item failures and all.
    pub error: Option<UploadError>,
}

/// Send every planned item, recording what happened on each one.
///
/// A failed item never stops the others: one collision (or one unreadable
/// file) leaves the rest of the run intact, and the caller decides the exit
/// code from [`UploadPlan::failures`]. [`RunOutcome::error`] is the reason the
/// whole run could not start - no region, no credentials - which is decided
/// before the first byte is sent.
pub async fn upload_all(plan: &mut UploadPlan, options: &RunOptions) -> RunOutcome {
    let (client, region) =
        match build_client(options.region.as_deref(), options.endpoint_url.as_deref()).await {
            Ok(resolved) => resolved,
            Err(error) => {
                return RunOutcome {
                    region: None,
                    error: Some(error),
                };
            }
        };
    let bucket = plan.destination.bucket.clone();
    for item in plan
        .items
        .iter_mut()
        .filter(|item| item.state == ItemState::Planned)
    {
        match put_one(&client, &bucket, item, options.overwrite).await {
            Ok(etag) => {
                item.state = ItemState::Uploaded;
                item.etag = etag;
                item.error = None;
            }
            Err(error) => {
                item.state = ItemState::Failed;
                item.error = Some(error);
            }
        }
    }
    RunOutcome {
        region: Some(region),
        error: None,
    }
}

/// One conditional `PUT`: the only place a byte leaves the machine.
async fn put_one(
    client: &Client,
    bucket: &str,
    item: &UploadItem,
    overwrite: bool,
) -> Result<Option<String>, String> {
    let key = item
        .key
        .as_deref()
        .ok_or_else(|| "this item has no key".to_string())?;
    let body = ByteStream::from_path(&item.path)
        .await
        .map_err(|error| format!("cannot read {}: {error}", item.path.display()))?;
    let mut request = client.put_object().bucket(bucket).key(key).body(body);
    if let Some(content_type) = item.content_type {
        request = request.content_type(content_type);
    }
    if !overwrite {
        request = request.if_none_match("*");
    }
    match request.send().await {
        Ok(output) => Ok(output
            .e_tag()
            .map(|etag| etag.trim_matches('"').to_string())),
        Err(error) => {
            let status = error
                .raw_response()
                .map(|response| response.status().as_u16());
            // The service's own code and message when it answered as S3 does;
            // the error chain otherwise (a transport failure, for example).
            let detail = error
                .as_service_error()
                .and_then(service_text)
                .unwrap_or_else(|| error_chain(&error));
            Err(failure_message(status, detail, overwrite))
        }
    }
}

/// Build the SDK client from the AWS configuration: an explicit region when
/// one was given, the default chain for credentials, and the endpoint when one
/// was named.
///
/// The region and the credential chain are resolved once, up front, so "no
/// region" and "no credentials" are one error each rather than one identical
/// failure per file. The returned region is the one the transfer really uses.
/// Nothing here prints or stores a secret.
async fn build_client(
    explicit_region: Option<&str>,
    endpoint: Option<&str>,
) -> Result<(Client, String), UploadError> {
    let mut loader = aws_config::defaults(aws_config::BehaviorVersion::latest());
    if let Some(region) = explicit_region
        .map(str::trim)
        .filter(|region| !region.is_empty())
    {
        loader = loader.region(aws_config::Region::new(region.to_string()));
    }
    if let Some(url) = endpoint {
        loader = loader.endpoint_url(url);
    }
    let config = loader.load().await;
    let Some(region) = config.region().map(|region| region.to_string()) else {
        return Err(UploadError::RegionMissing);
    };
    if let Some(provider) = config.credentials_provider() {
        provider
            .clone()
            .provide_credentials()
            .await
            .map_err(|error| UploadError::Credentials(error.to_string()))?;
    }
    let mut builder = aws_sdk_s3::config::Builder::from(&config);
    if endpoint.is_some() {
        // A custom endpoint is reached by its own host; the bucket goes in the
        // path instead of a subdomain, which is how a local stand-in and an
        // S3-compatible service answer.
        builder = builder.force_path_style(true);
    }
    Ok((Client::from_conf(builder.build()), region))
}

/// One failed transfer, as the report states it: the reason, plus a hint when
/// the failure has one obvious next step.
fn failure_message(status: Option<u16>, detail: String, overwrite: bool) -> String {
    match (status, overwrite) {
        (Some(412), false) => {
            format!("{detail}: the object already exists; pass --overwrite to replace it")
        }
        (Some(400 | 501), false) => format!(
            "{detail}: this endpoint refused the conditional PUT (If-None-Match); \
             pass --overwrite to send it unconditionally"
        ),
        _ => detail,
    }
}

/// The service's `code: message`, which is the part a person can act on.
fn service_text(error: &PutObjectError) -> Option<String> {
    let code = error.code()?;
    match error.message() {
        Some(message) if !message.is_empty() => Some(format!("{code}: {message}")),
        _ => Some(code.to_string()),
    }
}

/// The error and its sources as one sentence, the fallback for a failure that
/// carried no service answer at all.
fn error_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![error.to_string()];
    let mut source = error.source();
    while let Some(inner) = source {
        let text = inner.to_string();
        if !text.trim().is_empty() && !parts.contains(&text) {
            parts.push(text);
        }
        source = inner.source();
    }
    let joined = parts.join(": ");
    if joined.trim().is_empty() {
        "the transfer failed".to_string()
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_explicit_region_wins() {
        assert_eq!(
            resolve_region(Some(" eu-west-1 ")),
            Some("eu-west-1".to_string())
        );
    }

    #[test]
    fn a_collision_states_the_next_step() {
        let detail = "PreconditionFailed: the pre-conditions did not hold".to_string();
        let message = failure_message(Some(412), detail, false);
        assert!(message.starts_with("PreconditionFailed"), "{message}");
        assert!(message.contains("--overwrite"), "{message}");
        // With --overwrite the same answer needs no hint: the flag is already on.
        let message = failure_message(Some(412), "PreconditionFailed".to_string(), true);
        assert!(!message.contains("pass --overwrite"), "{message}");
    }

    #[test]
    fn a_refused_conditional_put_points_at_overwrite() {
        for status in [400, 501] {
            let message = failure_message(Some(status), "NotImplemented".to_string(), false);
            assert!(message.contains("--overwrite"), "{status}: {message}");
        }
    }

    #[test]
    fn any_other_answer_is_shown_as_it_came() {
        let message = failure_message(
            Some(404),
            "NoSuchBucket: The specified bucket does not exist".to_string(),
            false,
        );
        assert_eq!(message, "NoSuchBucket: The specified bucket does not exist");
        assert!(!message.contains("--overwrite"), "{message}");
    }

    #[test]
    fn the_public_hints_name_what_to_set() {
        assert!(crate::upload::CREDENTIALS_HINT.contains("AWS_ACCESS_KEY_ID"));
        assert!(crate::upload::REGION_HINT.contains("--region"));
    }
}
