//! Jev integration contract and the real HTTP adapter.
//!
//! `JevIntegration` is the boundary between the decision pipeline and a Jev
//! implementation:
//!
//! - `MockJevIntegration` (tests; returns configured data verbatim)
//! - `RealJevIntegration` (external Jev API over HTTP)
//!
//! The contract is deliberately domain-shaped: implementations return a
//! `JevResponse` (a selection plus probabilities). They never validate,
//! score, or touch the filesystem. The `models::decision` domain owns:
//!
//! - candidate membership validation (`DecisionContext::validate_decision`)
//! - probability validation (`validate_probabilities`)
//! - confidence/margin calculation (`confidence_and_margin`)
//! - decision construction (`JevDecision::from_selection`)

use crate::classifier::keywords::USER_KEYWORD_PREFIX;
use crate::models::candidate::CandidateOrigin;
use crate::models::decision::{DecisionCandidate, DecisionContext};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

/// Errors from the Jev boundary.
///
/// `NONE` is a *decision* ("no destination") and is never expressed as an
/// error. An error means the decision could not be obtained.
#[derive(Debug, Clone)]
pub enum JevError {
    /// No valid response was obtained (network, timeout, DNS, ...).
    TransportError(String),
    /// The API rejected our credentials (HTTP 401/403).
    Authentication(String),
    /// The API rejected the request (other HTTP 4xx).
    ApiError(String),
    /// The API failed (HTTP 5xx).
    ServerError(String),
    /// The response did not match the expected schema.
    InvalidResponse(String),
    /// The adapter is not configured (e.g. missing environment variables).
    Configuration(String),
}

impl std::fmt::Display for JevError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            JevError::TransportError(msg) => write!(f, "TransportError({msg})"),
            JevError::Authentication(msg) => write!(f, "Authentication({msg})"),
            JevError::ApiError(msg) => write!(f, "ApiError({msg})"),
            JevError::ServerError(msg) => write!(f, "ServerError({msg})"),
            JevError::InvalidResponse(msg) => write!(f, "InvalidResponse({msg})"),
            JevError::Configuration(msg) => write!(f, "Configuration({msg})"),
        }
    }
}

/// Response from a Jev implementation.
///
/// `destination_id` is an untrusted string: it is validated against the
/// offered candidates by the domain before it can become a decision.
#[derive(Debug, Clone)]
pub struct JevResponse {
    pub destination_id: Option<String>,
    pub probabilities: HashMap<String, f64>,
    #[allow(dead_code)]
    pub confidence: f64,
    #[allow(dead_code)]
    pub margin: f64,
}

impl Default for JevResponse {
    fn default() -> Self {
        Self {
            destination_id: Some("NONE".to_string()),
            probabilities: HashMap::new(),
            confidence: 0.0,
            margin: 0.0,
        }
    }
}

/// The Jev decision boundary.
pub trait JevIntegration: Send + Sync {
    /// Invoke the Jev decision service and return a decision
    fn decide(
        &self,
        context: &DecisionContext,
    ) -> Pin<Box<dyn Future<Output = Result<JevResponse, JevError>> + Send + '_>>;
}

/// Environment variable holding the TypeSafe API base URL
/// (e.g. `https://api.typesafe.ai`).
pub const JEV_API_URL_ENV: &str = "JEV_API_URL";

/// Legacy alias for [`JEV_API_URL_ENV`].
pub const JEV_ENDPOINT_ENV: &str = "JEV_API_BASE_URL";

/// Environment variable holding the Jev API key (never hard-coded).
pub const JEV_API_KEY_ENV: &str = "JEV_API_KEY";

/// Environment variable overriding the model name sent to the API.
pub const JEV_MODEL_ENV: &str = "JEV_MODEL";

/// Model alias used when `JEV_MODEL` is not set (see `GET /v1/models`).
pub const DEFAULT_JEV_MODEL: &str = "jev-latest";

/// The TypeSafe decision endpoint path.
const SYSTEMONE_PATH: &str = "/v1/systemone";

/// Name of the choice question asked in every request. The answer is read
/// back from `answers.<name>`.
const DESTINATION_QUESTION: &str = "destination";

/// Instructions sent with the choice question.
const DESTINATION_INSTRUCTIONS: &str = "Select the existing directory that best fits this file. Select NONE if none of the candidates is a good fit.";

/// Extra instruction sentence, appended only when a type-default candidate is
/// offered (issue #24).
///
/// Without it, the prior reads like a directory the index searched and found
/// nothing in, which is the wrong conclusion: it has no evidence rows because
/// it was never a search result. The note states what the candidate is and how
/// to weigh it, so a `NONE` answer and a `D<n>` answer both stay explainable
/// from the payload alone. A request with no prior keeps the bare
/// [`DESTINATION_INSTRUCTIONS`], so nothing else about the question changes.
const DESTINATION_PRIOR_NOTE: &str = " One candidate may be the operating system's standard folder for this file's type: it was offered because of the file's extension, not because the index found related files, so its empty evidence says nothing about fit. Choose it when no other candidate fits the file's subject.";

/// Description of the mandatory `NONE` choice.
const NONE_DESCRIPTION: &str = "No suitable destination among the offered candidates.";

/// Name of the choice question for the file-choice rerank task (benchmark
/// only). The answer is read back from `answers.candidate_file`.
pub const FILE_CHOICE_QUESTION: &str = "candidate_file";

/// Instructions sent with the file-choice question.
pub const FILE_CHOICE_INSTRUCTIONS: &str = "Select the candidate file that is most likely to serve the same information need as the target file. Select NONE if none of the candidates is a good fit.";

/// Maximum candidates offered to one file-choice request (approved cap).
pub const FILE_CHOICE_MAX_CANDIDATES: usize = 20;

/// Description of the mandatory `NONE` choice for the file-choice task.
const FILE_CHOICE_NONE_DESCRIPTION: &str = "No suitable candidate file.";

/// Description of one file-choice candidate (basename only, never a path).
fn describe_file_candidate(basename: &str) -> String {
    format!("File: {basename}")
}

/// HTTP adapter for the TypeSafe (`/v1/systemone`) API.
///
/// Scope: map `DecisionContext` to the API request schema, perform the HTTP
/// call, and map the API response back to `JevResponse`. Validation, scoring
/// and decision construction stay in the domain.
///
/// The base URL is injected (tests use a local mock server; production reads
/// `JEV_API_URL`), and the API key is read from `JEV_API_KEY`.
pub struct RealJevIntegration {
    endpoint: String,
    api_key: Option<String>,
    model: String,
    client: reqwest::Client,
    send_capture_time_to_jev: bool,
    send_gps_to_jev: bool,
}

/// Request timeout for the Jev API.
const JEV_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

impl RealJevIntegration {
    /// Create an adapter for the given base URL.
    ///
    /// `endpoint` is the API base URL; the decision endpoint path
    /// (`/v1/systemone`) is appended. Tests inject a local mock server URL;
    /// production uses [`RealJevIntegration::from_env`].
    pub fn new(endpoint: impl Into<String>, api_key: Option<String>) -> Self {
        let client = reqwest::Client::builder()
            .timeout(JEV_REQUEST_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            endpoint: endpoint.into(),
            api_key,
            model: DEFAULT_JEV_MODEL.to_string(),
            client,
            send_capture_time_to_jev: crate::config::defaults::DEFAULT_SEND_CAPTURE_TIME_TO_JEV,
            send_gps_to_jev: crate::config::defaults::DEFAULT_SEND_GPS_TO_JEV,
        }
    }

    /// Override the model alias sent to the API.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    /// Override image privacy gating (tests and explicit wiring).
    ///
    /// GPS stays disabled unless explicitly enabled.
    pub fn with_privacy(mut self, send_capture_time: bool, send_gps: bool) -> Self {
        self.send_capture_time_to_jev = send_capture_time;
        self.send_gps_to_jev = send_gps;
        self
    }

    /// Create an adapter from resolved configuration (preferred entry point).
    ///
    /// Resolution (CLI > env > user TOML/Keychain > defaults) happens in
    /// `crate::config`; the adapter only receives the outcome, so it never
    /// searches the environment or the working directory itself.
    pub fn from_resolved(config: &crate::config::JevConfig) -> Self {
        Self::new(
            config.endpoint.clone(),
            config.api_key.as_ref().map(|key| key.expose().to_string()),
        )
        .with_model(config.model.clone())
    }

    /// Create an adapter from resolved configuration (preferred entry point).
    ///
    /// Privacy flags come from `[metadata.privacy]`; GPS stays disabled
    /// unless the user explicitly enables it.
    pub fn from_resolved_full(resolved: &crate::config::ResolvedConfig) -> Self {
        Self::from_resolved(&resolved.jev).with_privacy(
            resolved.metadata.send_capture_time_to_jev,
            resolved.metadata.send_gps_to_jev,
        )
    }

    /// Create an adapter from the environment (`JEV_API_URL`,
    /// `JEV_API_KEY`, optional `JEV_MODEL`). Credentials are never read from
    /// source or config files.
    pub fn from_env() -> Result<Self, JevError> {
        let endpoint = std::env::var(JEV_API_URL_ENV)
            .or_else(|_| std::env::var(JEV_ENDPOINT_ENV))
            .map_err(|_| {
                JevError::Configuration(format!(
                    "{JEV_API_URL_ENV} is not set (environment or .env)"
                ))
            })?;
        let api_key = std::env::var(JEV_API_KEY_ENV).ok();
        let mut adapter = Self::new(endpoint, api_key);
        if let Ok(model) = std::env::var(JEV_MODEL_ENV) {
            adapter = adapter.with_model(model);
        }
        Ok(adapter)
    }

    /// The configured base URL (used for diagnostics).
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The configured API key presence (never the key itself).
    pub fn has_api_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// The full decision endpoint URL.
    ///
    /// `JEV_API_URL` may be configured either as the API base URL
    /// (`https://api.typesafe.ai`) or as the full endpoint
    /// (`https://api.typesafe.ai/v1/systemone`); both are accepted without
    /// duplicating the path.
    fn request_url(&self) -> String {
        systemone_url(&self.endpoint)
    }
}

/// The full `/v1/systemone` URL for one configured endpoint.
///
/// `JEV_API_URL` may be the API base URL (`https://api.typesafe.ai`) or the
/// full endpoint (`https://api.typesafe.ai/v1/systemone`); both are accepted
/// without duplicating the path. Shared with the cluster naming call, which
/// speaks to the same endpoint.
pub fn systemone_url(endpoint: &str) -> String {
    let base = endpoint.trim_end_matches('/');

    if base.ends_with("/systemone") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/systemone")
    } else {
        format!("{base}{SYSTEMONE_PATH}")
    }
}

/// File-choice answer from one `/v1/systemone` call (benchmark rerank):
/// the model's choice (a positional id, `NONE`, or `None` when absent) plus
/// the full choice distribution and the reported input tokens, if any.
#[derive(Debug, Clone, Default)]
pub struct FileChoiceAnswer {
    pub choice: Option<String>,
    pub probabilities: BTreeMap<String, f64>,
    pub input_tokens: Option<u64>,
}

/// Resolve only the model alias (process env → checkout `.env` → user
/// TOML → built-in default), mirroring the resolver's model precedence
/// without its CLI override. Reads no credential and never touches the
/// Keychain: the API key and the secret store are not consulted, so this
/// is safe for offline preflight. The live path must send the same alias.
pub fn resolve_jev_model() -> String {
    if let Ok(value) = std::env::var(JEV_MODEL_ENV) {
        return value;
    }
    if let Some(value) = crate::config::resolver::dotenv_value(JEV_MODEL_ENV) {
        return value;
    }
    let file = crate::config::loader::load_user().unwrap_or_default();
    if let Some(model) = file.jev.model {
        return model;
    }
    DEFAULT_JEV_MODEL.to_string()
}

impl RealJevIntegration {
    /// POST pre-serialized JSON bytes and parse the response envelope.
    /// Shared by the directory decision and the file-choice rerank so both
    /// speak the same endpoint, auth, timeout, and error contract. The
    /// file-choice caller passes the shared preflight bytes, so the wire
    /// body is byte-identical to what the offline hash/size measured.
    async fn post_bytes(&self, body: &[u8]) -> Result<SystemOneResponse, JevError> {
        let url = self.request_url();
        let mut http_request = self
            .client
            .post(&url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_vec());
        if let Some(api_key) = &self.api_key {
            http_request = http_request.bearer_auth(api_key);
        }

        let response = http_request
            .send()
            .await
            .map_err(|error| JevError::TransportError(error.to_string()))?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| JevError::TransportError(error.to_string()))?;

        if !status.is_success() {
            return Err(map_http_error(status.as_u16(), &body));
        }

        serde_json::from_str(&body).map_err(|error| {
            JevError::InvalidResponse(format!("{error}; body: {}", body_snippet(&body)))
        })
    }

    /// POST one request envelope and parse the response envelope (directory
    /// decision path; serializes the struct directly).
    async fn post(&self, request: &SystemOneRequest) -> Result<SystemOneResponse, JevError> {
        let body = serde_json::to_vec(request).map_err(|error| {
            JevError::InvalidResponse(format!("cannot serialize request: {error}"))
        })?;
        self.post_bytes(&body).await
    }

    /// Send one pre-serialized file-choice payload and parse the answer.
    ///
    /// The live pilot passes the reviewed preflight bytes, so the wire body is
    /// exactly what was dry-run and reviewed; nothing is rebuilt at call time.
    pub async fn decide_file_choice_payload(
        &self,
        body: &[u8],
    ) -> Result<FileChoiceAnswer, JevError> {
        let response = self.post_bytes(body).await?;
        let answer = response.answer_for(FILE_CHOICE_QUESTION).ok_or_else(|| {
            JevError::InvalidResponse(format!(
                "response is missing the '{FILE_CHOICE_QUESTION}' answer"
            ))
        })?;
        if answer.kind != "choice" {
            return Err(JevError::InvalidResponse(format!(
                "answer '{FILE_CHOICE_QUESTION}' has unexpected type '{}'",
                answer.kind
            )));
        }
        Ok(FileChoiceAnswer {
            choice: answer.choice.clone(),
            probabilities: answer
                .probabilities
                .iter()
                .map(|(id, value)| (id.clone(), *value))
                .collect(),
            input_tokens: response.input_tokens(),
        })
    }

    /// Benchmark file-choice rerank built from `context` with the configured
    /// model alias. Convenience for callers without a preflight; the live pilot
    /// uses [`RealJevIntegration::decide_file_choice_payload`] with the reviewed
    /// bytes.
    pub async fn decide_file_choice(
        &self,
        context: &DecisionContext,
    ) -> Result<FileChoiceAnswer, JevError> {
        let body = SystemOneRequest::file_choice_request_bytes(context, &self.model);
        self.decide_file_choice_payload(&body).await
    }
}

impl JevIntegration for RealJevIntegration {
    fn decide(
        &self,
        context: &DecisionContext,
    ) -> Pin<Box<dyn Future<Output = Result<JevResponse, JevError>> + Send + '_>> {
        // The request DTO owns its data, so the returned future borrows only
        // `self`; the JevIntegration contract stays unchanged.
        let request = SystemOneRequest::from_context_with_privacy(
            context,
            &self.model,
            self.send_capture_time_to_jev,
            self.send_gps_to_jev,
        );

        Box::pin(async move { self.post(&request).await?.into_jev_response() })
    }
}

// ---------------------------------------------------------------------------
// TypeSafe /v1/systemone DTOs (adapter-internal; the domain model never leaks
// into the API schema and the API schema never leaks into the domain model)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct SystemOneRequest {
    state: StateDto,
    model: String,
    /// One entry per question, keyed by question name (`destination` for
    /// the directory decision, `candidate_file` for the file-choice rerank).
    /// A map (not a fixed struct) so the live request and the offline
    /// dry-run serialize byte-identical payloads.
    questions: BTreeMap<String, ChoiceQuestionDto>,
}

impl std::fmt::Debug for SystemOneRequest {
    /// Redacted: `state.target.body` is reduced to a character count by
    /// `TargetDto`'s Debug, so dumping a request can never print document text.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SystemOneRequest")
            .field("model", &self.model)
            .field("questions", &self.questions.keys().collect::<Vec<_>>())
            .field("target", &self.state.target)
            .field("semantic_signals", &self.state.semantic_signals.len())
            .finish()
    }
}

/// The content all questions refer to: the target file plus the semantic
/// signals sent to Jev (the domain's content signals plus availability
/// markers the adapter derives from `image_metadata`).
#[derive(Debug, Serialize)]
struct StateDto {
    target: TargetDto,
    semantic_signals: Vec<String>,
}

#[derive(Serialize)]
struct TargetDto {
    filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    extension: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    file_type: Option<String>,
    /// Body text of the target document; present only when the caller attached
    /// it (benchmark `--jev-include-body`). Candidate bodies never travel.
    /// The directory decision path always leaves this absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    /// Capture time (`YYYY-MM-DDTHH:MM:SS[ zone]`); sent only when the
    /// privacy flags allow it. Never a guessed value.
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_date: Option<String>,
    /// Camera make/model joined (`Apple iPhone`); not location-sensitive.
    #[serde(skip_serializing_if = "Option::is_none")]
    camera: Option<String>,
    /// GPS coordinates; present only when `send_gps_to_jev` is enabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<LocationDto>,
    /// Pixel dimensions, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    dimensions: Option<DimensionsDto>,
}

impl std::fmt::Debug for TargetDto {
    /// Redacted: `body` is printed as a character count, never as text.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TargetDto")
            .field("filename", &self.filename)
            .field("extension", &self.extension)
            .field("file_type", &self.file_type)
            .field(
                "body_chars",
                &self.body.as_deref().map_or(0, |body| body.chars().count()),
            )
            .field("capture_date", &self.capture_date)
            .field("camera", &self.camera)
            .field("location", &self.location)
            .field("dimensions", &self.dimensions)
            .finish()
    }
}

/// GPS coordinates inside `state.target` (v3.2; gated by privacy).
#[derive(Debug, Serialize)]
struct LocationDto {
    latitude: f64,
    longitude: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    altitude_m: Option<f64>,
}

/// Pixel dimensions inside `state.target` (v3.2).
#[derive(Debug, Serialize)]
struct DimensionsDto {
    width: u32,
    height: u32,
}

#[derive(Debug, Serialize)]
struct ChoiceQuestionDto {
    #[serde(rename = "type")]
    kind: &'static str,
    instructions: String,
    criteria: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct SystemOneResponse {
    #[serde(default)]
    answers: HashMap<String, ChoiceAnswerDto>,
    /// Token usage reported by the API (optional; kept for budget
    /// telemetry, never for decisions).
    #[serde(default)]
    usage: Option<UsageDto>,
}

/// Token usage for one `/v1/systemone` response. All fields are optional so
/// older or slimmer responses still parse; unknown fields are ignored.
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
struct UsageDto {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct ChoiceAnswerDto {
    #[serde(rename = "type")]
    kind: String,
    choice: Option<String>,
    #[serde(default)]
    probabilities: HashMap<String, f64>,
    /// API-side confidence: informational only. It is deliberately NOT copied
    /// into the domain decision (kaseifu computes its own confidence/margin).
    #[serde(default)]
    #[allow(dead_code)]
    confidence: Option<f64>,
}

impl SystemOneRequest {
    /// Build the request with explicit image privacy gating (v3.2).
    ///
    /// Mapping stays on real `/v1/systemone` fields only: image context
    /// extends the free-form `state.target` object and the
    /// `state.semantic_signals` list (content signals, user keywords with the
    /// `user: ` prefix (v112), plus availability markers derived from
    /// `image_metadata`; v0.4.1). No new top-level API fields are introduced
    /// and no Rust-side fit score is computed.
    fn from_context_with_privacy(
        context: &DecisionContext,
        model: &str,
        send_capture_time: bool,
        send_gps: bool,
    ) -> Self {
        let target = context.target();
        let image = context.image_metadata();

        let mut criteria: BTreeMap<String, String> = context
            .candidates()
            .iter()
            .map(|candidate| (candidate.id.clone(), describe_candidate(candidate)))
            .collect();
        criteria.insert("NONE".to_string(), NONE_DESCRIPTION.to_string());

        Self {
            state: StateDto {
                target: TargetDto {
                    filename: target.filename.clone(),
                    extension: target.extension.clone(),
                    file_type: target.file_type.clone(),
                    body: None,
                    capture_date: capture_date_for(image, send_capture_time),
                    camera: camera_for(image),
                    location: location_for(image, send_gps),
                    dimensions: dimensions_for(image),
                },
                semantic_signals: signals_for_jev(context, send_capture_time, send_gps),
            },
            model: model.to_string(),
            questions: BTreeMap::from([(
                DESTINATION_QUESTION.to_string(),
                ChoiceQuestionDto {
                    kind: "choice",
                    instructions: destination_instructions(context),
                    criteria,
                },
            )]),
        }
    }

    /// Build the file-choice rerank request (benchmark only): the target
    /// carries filename/extension/type and, when the caller attached one via
    /// [`DecisionContext::with_target_body`], the target document's body. Every
    /// choice description carries only `File: <basename>`. No candidate body,
    /// full path, qrels, topic, ground truth, or semantic signal is attached.
    /// The model alias is the default; the live path applies the configured
    /// model afterwards.
    pub(crate) fn from_file_choice(context: &DecisionContext) -> Self {
        let mut criteria: BTreeMap<String, String> = context
            .candidates()
            .iter()
            .map(|candidate| {
                (
                    candidate.id.clone(),
                    describe_file_candidate(&candidate.path),
                )
            })
            .collect();
        criteria.insert("NONE".to_string(), FILE_CHOICE_NONE_DESCRIPTION.to_string());
        let target = context.target();
        Self {
            state: StateDto {
                target: TargetDto {
                    filename: target.filename.clone(),
                    extension: target.extension.clone(),
                    file_type: target.file_type.clone(),
                    body: context.target_body().map(str::to_string),
                    capture_date: None,
                    camera: None,
                    location: None,
                    dimensions: None,
                },
                semantic_signals: Vec::new(),
            },
            model: DEFAULT_JEV_MODEL.to_string(),
            questions: BTreeMap::from([(
                FILE_CHOICE_QUESTION.to_string(),
                ChoiceQuestionDto {
                    kind: "choice",
                    instructions: FILE_CHOICE_INSTRUCTIONS.to_string(),
                    criteria,
                },
            )]),
        }
    }

    /// The exact bytes sent on the wire for one file-choice request, built
    /// with the configured model alias. Shared by the live HTTP body and the
    /// offline preflight hash/size.
    pub(crate) fn file_choice_request_bytes(context: &DecisionContext, model: &str) -> Vec<u8> {
        let mut request = Self::from_file_choice(context);
        request.model = model.to_string();
        serde_json::to_vec(&request).expect("file-choice request serializes")
    }

    /// The exact bytes for one directory-decision request (`destination`
    /// question) with the given model alias, privacy flags off.
    pub(crate) fn destination_request_bytes(context: &DecisionContext, model: &str) -> Vec<u8> {
        let mut request = Self::from_context_with_privacy(context, model, false, false);
        request.model = model.to_string();
        serde_json::to_vec(&request).expect("destination request serializes")
    }
}

/// Request value for unit tests that inspect the payload shape (the body
/// appears only when the context carries one).
#[cfg(test)]
pub(crate) fn file_choice_payload_value(context: &DecisionContext) -> serde_json::Value {
    let request = SystemOneRequest::from_file_choice(context);
    serde_json::to_value(&request).expect("file-choice request serializes")
}

/// The exact wire bytes for a file-choice request with the given model alias.
pub(crate) fn file_choice_request_bytes(context: &DecisionContext, model: &str) -> Vec<u8> {
    SystemOneRequest::file_choice_request_bytes(context, model)
}

/// The exact wire bytes for one directory-decision request with the given
/// model alias (the `destination` question Jev answers by choosing a `D<n>`
/// or `NONE`).
///
/// Exposed like [`file_choice_request_bytes`] so a test can pin what the
/// classifier reads without a network call: the offered ids, their order, the
/// per-candidate description and the question instructions are all in here
/// (issue #24).
pub fn destination_request_bytes(context: &DecisionContext, model: &str) -> Vec<u8> {
    SystemOneRequest::destination_request_bytes(context, model)
}

impl SystemOneResponse {
    /// The answer for one question name (`destination` or `candidate_file`).
    /// Used by the live file-choice path (follow-up); the directory path
    /// keeps reading `answers.destination` directly.
    fn answer_for(&self, question: &str) -> Option<&ChoiceAnswerDto> {
        self.answers.get(question)
    }

    /// Reported input tokens, when the API returned usage. Used by the live
    /// file-choice path for budget telemetry (follow-up).
    fn input_tokens(&self) -> Option<u64> {
        self.usage.as_ref().and_then(|usage| usage.input_tokens)
    }
}

/// Description of when a candidate applies (the API's `criteria` values).
/// Uses only data the domain already provides.
///
/// A prior is described by what makes it a candidate - the file's type - rather
/// than by a related-file count it can never have (issue #24). The alternative
/// spelling, `0 related file(s)`, reads as "the index looked here and found
/// nothing", which is exactly the conclusion a standard folder must not invite.
fn describe_candidate(candidate: &DecisionCandidate) -> String {
    let mut description = match candidate.origin {
        CandidateOrigin::Prior => format!(
            "Directory: {} — standard folder for this file's type, offered from the file's extension rather than from the index",
            candidate.path
        ),
        CandidateOrigin::Spotlight => format!(
            "Directory: {} — {} related file(s)",
            candidate.path, candidate.evidence_count
        ),
    };
    if !candidate.reasons.is_empty() {
        description.push_str(&format!("; evidence: {}", candidate.reasons.join("; ")));
    }
    description
}

/// Instructions for the directory question: the base sentence, plus the
/// type-default note when (and only when) the offered set contains a prior.
fn destination_instructions(context: &DecisionContext) -> String {
    let has_prior = context
        .candidates()
        .iter()
        .any(|candidate| candidate.origin == CandidateOrigin::Prior);
    if has_prior {
        format!("{DESTINATION_INSTRUCTIONS}{DESTINATION_PRIOR_NOTE}")
    } else {
        DESTINATION_INSTRUCTIONS.to_string()
    }
}

/// Capture date for `state.target` (v3.2; gated by privacy).
fn capture_date_for(
    image: Option<&crate::models::file_context::ImageMetadata>,
    send_capture_time: bool,
) -> Option<String> {
    if !send_capture_time {
        return None;
    }
    image?
        .capture_time
        .as_ref()
        .map(|capture| match &capture.timezone {
            Some(zone) => format!("{} {}", capture.value, zone),
            None => capture.value.clone(),
        })
}

/// Camera summary for `state.target` (v3.2; not location-sensitive).
fn camera_for(image: Option<&crate::models::file_context::ImageMetadata>) -> Option<String> {
    let camera = &image?.camera;
    match (&camera.make, &camera.model) {
        (Some(make), Some(model)) if make != model => Some(format!("{make} {model}")),
        (Some(make), _) => Some(make.clone()),
        (None, Some(model)) => Some(model.clone()),
        (None, None) => None,
    }
}

/// GPS coordinates for `state.target` (v3.2; sent only when enabled).
fn location_for(
    image: Option<&crate::models::file_context::ImageMetadata>,
    send_gps: bool,
) -> Option<LocationDto> {
    if !send_gps {
        return None;
    }
    let location = image?.location.as_ref()?;
    Some(LocationDto {
        latitude: location.latitude,
        longitude: location.longitude,
        altitude_m: location.altitude_m,
    })
}

/// Pixel dimensions for `state.target` (v3.2).
fn dimensions_for(
    image: Option<&crate::models::file_context::ImageMetadata>,
) -> Option<DimensionsDto> {
    let dims = image?.dimensions.as_ref()?;
    Some(DimensionsDto {
        width: dims.width,
        height: dims.height,
    })
}

/// Semantic signals sent to Jev: the domain's content signals plus the image
/// availability markers derived here from `image_metadata`.
///
/// `image_metadata` is the single source for markers: stale marker strings in
/// the incoming list are dropped, and every emitted marker is backed by a
/// present field. A withheld field leaves no trace: neither its value nor an
/// "available" marker is forwarded when its flag is off.
///
/// User keywords (`--keywords`, v112) are appended between the two: they are
/// prefixed `user: ` so origin stays visible, they ride the existing list
/// instead of a new request field, and they deliberately bypass the marker
/// filter above (a keyword must never be silently dropped because it reads
/// like a marker). With no keywords the list is byte-identical to before.
fn signals_for_jev(
    context: &DecisionContext,
    send_capture_time: bool,
    send_gps: bool,
) -> Vec<String> {
    let mut signals: Vec<String> = context
        .semantic_signals()
        .iter()
        .filter(|signal| !is_availability_marker(signal))
        .cloned()
        .collect();
    signals.extend(
        context
            .user_keywords()
            .iter()
            .map(|keyword| format!("{USER_KEYWORD_PREFIX}{keyword}")),
    );
    signals.extend(image_availability_signals(
        context.image_metadata(),
        send_capture_time,
        send_gps,
    ));
    signals
}

/// True for the three image availability markers (v3.2 wording).
fn is_availability_marker(signal: &str) -> bool {
    matches!(
        signal,
        "M:Capture date available" | "M:GPS available" | "M:Camera available"
    )
}

/// Availability markers for `state.semantic_signals`, in the v3.2 wording and
/// order (capture, GPS, camera; previously appended by `normalize`).
///
/// Capture/GPS are privacy-gated; camera presence is not location-sensitive.
/// Availability only: no coordinates or timestamps are derived from the
/// metadata here (the values themselves ride in `state.target`).
fn image_availability_signals(
    image: Option<&crate::models::file_context::ImageMetadata>,
    send_capture_time: bool,
    send_gps: bool,
) -> Vec<String> {
    let Some(meta) = image else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if send_capture_time && meta.has_capture_time() {
        out.push("M:Capture date available".to_string());
    }
    if send_gps && meta.has_location() {
        out.push("M:GPS available".to_string());
    }
    if meta.camera.model.is_some() || meta.camera.make.is_some() {
        out.push("M:Camera available".to_string());
    }
    out
}

impl SystemOneResponse {
    fn into_jev_response(self) -> Result<JevResponse, JevError> {
        let answer = self.answers.get(DESTINATION_QUESTION).ok_or_else(|| {
            JevError::InvalidResponse(format!(
                "response is missing the '{DESTINATION_QUESTION}' answer"
            ))
        })?;

        if answer.kind != "choice" {
            return Err(JevError::InvalidResponse(format!(
                "answer '{DESTINATION_QUESTION}' has unexpected type '{}'",
                answer.kind
            )));
        }

        let destination_id = answer.choice.clone().ok_or_else(|| {
            JevError::InvalidResponse(format!(
                "answer '{DESTINATION_QUESTION}' is missing 'choice'"
            ))
        })?;

        // The selection is passed through verbatim; candidate membership is
        // validated by the domain, never by the adapter.
        Ok(JevResponse {
            destination_id: Some(destination_id),
            probabilities: answer.probabilities.clone(),
            confidence: 0.0,
            margin: 0.0,
        })
    }
}

/// Map an HTTP failure to the contract error type. A failed decision is
/// always an `Err`; it is never converted into a `NONE` decision.
fn map_http_error(status: u16, body: &str) -> JevError {
    let detail = format!("HTTP {status}: {}", body_snippet(body));

    match status {
        401 | 403 => JevError::Authentication(detail),
        400..=499 => JevError::ApiError(detail),
        500..=599 => JevError::ServerError(detail),
        _ => JevError::ApiError(detail),
    }
}

fn body_snippet(body: &str) -> String {
    body.chars().take(200).collect()
}

/// File-choice adapter tests: compact shape, opt-in target body, redaction,
/// determinism, unchanged directory mode, and usage parsing.
#[cfg(test)]
mod file_choice_tests {
    use super::*;
    use serde_json::json;

    fn file_choice_context() -> DecisionContext {
        DecisionContext::from_file_choice(
            "DOC-0001.txt".to_string(),
            Some("txt".to_string()),
            Some("text/plain".to_string()),
            &["DOC-0002.txt".to_string(), "DOC-0003.txt".to_string()],
        )
    }

    #[test]
    fn file_choice_request_has_the_approved_compact_shape() {
        let value = file_choice_payload_value(&file_choice_context());
        let expected = json!({
            "model": "jev-latest",
            "state": {
                "target": {
                    "filename": "DOC-0001.txt",
                    "extension": "txt",
                    "type": "text/plain"
                },
                "semantic_signals": []
            },
            "questions": {
                "candidate_file": {
                    "type": "choice",
                    "instructions": FILE_CHOICE_INSTRUCTIONS,
                    "criteria": {
                        "C01": "File: DOC-0002.txt",
                        "C02": "File: DOC-0003.txt",
                        "NONE": "No suitable candidate file."
                    }
                }
            }
        });
        assert_eq!(value, expected);
    }

    #[test]
    fn file_choice_payload_is_deterministic() {
        let first = serde_json::to_string(&file_choice_payload_value(&file_choice_context()))
            .expect("serialize");
        let second = serde_json::to_string(&file_choice_payload_value(&file_choice_context()))
            .expect("serialize");
        assert_eq!(first, second);
    }

    #[test]
    fn file_choice_payload_carries_no_body_paths_or_signals() {
        let context = DecisionContext::from_file_choice(
            "target.txt".to_string(),
            Some("txt".to_string()),
            Some("text/plain".to_string()),
            &["cand-one.txt".to_string()],
        );
        let value = file_choice_payload_value(&context);
        let text = serde_json::to_string(&value).expect("serialize");
        assert!(text.contains("File: cand-one.txt"));
        assert_eq!(
            value["state"]["semantic_signals"],
            serde_json::json!([]),
            "no semantic signals on the wire: {text}"
        );
        for (_, description) in value["questions"]["candidate_file"]["criteria"]
            .as_object()
            .expect("criteria object")
        {
            let description = description.as_str().unwrap_or_default();
            assert!(
                !description.contains('/') && !description.contains('\\'),
                "basename only: {description}"
            );
        }
        let target = &value["state"]["target"];
        let mut keys: Vec<&str> = target
            .as_object()
            .expect("target object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["extension", "filename", "type"]);
    }

    #[test]
    fn file_choice_body_is_opt_in_and_target_only() {
        let base = DecisionContext::from_file_choice(
            "target.txt".to_string(),
            Some("txt".to_string()),
            Some("text/plain".to_string()),
            &["cand-one.txt".to_string()],
        );
        assert!(
            file_choice_payload_value(&base)["state"]["target"]
                .get("body")
                .is_none(),
            "no body unless the caller attaches one"
        );
        let value = file_choice_payload_value(
            &base.with_target_body(Some("alpha target body".to_string())),
        );
        assert_eq!(value["state"]["target"]["body"], json!("alpha target body"));
        let text = serde_json::to_string(&value).expect("serialize");
        assert_eq!(
            text.matches("alpha target body").count(),
            1,
            "the target body appears exactly once: {text}"
        );
        assert!(text.contains("File: cand-one.txt"));
        assert_eq!(value["state"]["semantic_signals"], json!([]));
    }

    #[test]
    fn directory_request_ignores_an_attached_target_body() {
        let context = DecisionContext::from_candidates(vec!["D1".to_string()])
            .with_target_body(Some("product path must not send this".to_string()));
        let request =
            SystemOneRequest::from_context_with_privacy(&context, DEFAULT_JEV_MODEL, false, false);
        let value = serde_json::to_value(&request).expect("serialize");
        assert!(
            value["state"]["target"].get("body").is_none(),
            "the directory decision path never sends a body: {value}"
        );
    }

    #[test]
    fn request_debug_never_prints_the_body() {
        let context = DecisionContext::from_file_choice(
            "target.txt".to_string(),
            Some("txt".to_string()),
            Some("text/plain".to_string()),
            &["cand-one.txt".to_string()],
        )
        .with_target_body(Some("SECRET-BODY-TEXT".to_string()));
        let request = SystemOneRequest::from_file_choice(&context);
        for debug in [
            format!("{request:?}"),
            format!("{:?}", request.state),
            format!("{:?}", request.state.target),
        ] {
            assert!(!debug.contains("SECRET-BODY-TEXT"), "body leaked: {debug}");
            assert!(debug.contains("body_chars"), "redacted marker: {debug}");
        }
        assert!(
            format!("{request:?}").contains("target.txt"),
            "the redacted Debug still identifies the request"
        );
    }

    #[test]
    fn directory_request_shape_is_unchanged() {
        let context = DecisionContext::from_candidates(vec!["D1".to_string()]);
        let request =
            SystemOneRequest::from_context_with_privacy(&context, DEFAULT_JEV_MODEL, false, false);
        let value = serde_json::to_value(&request).expect("serialize");
        assert_eq!(value["questions"]["destination"]["type"], json!("choice"));
        assert_eq!(
            value["questions"]["destination"]["instructions"],
            json!(DESTINATION_INSTRUCTIONS)
        );
        assert!(
            value["questions"]["destination"]["criteria"]["D1"]
                .as_str()
                .unwrap_or_default()
                .starts_with("Directory: "),
            "directory descriptions keep the Directory prefix"
        );
        assert!(
            value
                .get("questions")
                .expect("questions")
                .get("candidate_file")
                .is_none()
        );
    }

    #[test]
    fn model_override_resolves_without_credentials() {
        // Process env wins; no Keychain or key value is consulted.
        // SAFETY: the process-wide env is mutated only for this lookup and
        // restored immediately; no other test reads JEV_MODEL_ENV.
        let previous = std::env::var(JEV_MODEL_ENV).ok();
        unsafe {
            std::env::set_var(JEV_MODEL_ENV, "env-model-test");
        }
        assert_eq!(resolve_jev_model(), "env-model-test");
        unsafe {
            match previous {
                Some(value) => std::env::set_var(JEV_MODEL_ENV, value),
                None => std::env::remove_var(JEV_MODEL_ENV),
            }
        }
        // The fallback chain (checkout `.env`, user TOML, built-in
        // default) always yields a non-empty alias.
        assert!(!resolve_jev_model().trim().is_empty());
    }

    /// Captured request bodies from the mock server, in arrival order.
    type Captured = std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>;

    /// One-shot `/v1/systemone` mock server: base URL, captured request
    /// bodies, and the server thread.
    fn mock_systemone(reply: &'static str) -> (String, Captured, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        let address = listener.local_addr().expect("mock address");
        let captured: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let logged = Arc::clone(&captured);
        let handle = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut data = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                if let Some(header_end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&data[..header_end]).to_string();
                    let length: usize = headers
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    let body_start = header_end + 4;
                    while data.len() < body_start + length {
                        match stream.read(&mut buffer) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => data.extend_from_slice(&buffer[..n]),
                        }
                    }
                    logged
                        .lock()
                        .expect("request log")
                        .push(data[body_start..body_start + length].to_vec());
                    break;
                }
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => data.extend_from_slice(&buffer[..n]),
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        (format!("http://{address}"), captured, handle)
    }

    fn current_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    #[test]
    fn live_file_choice_sends_only_the_compact_shape() {
        let body = r#"{"model":"jev-latest","answers":{"candidate_file":{"type":"choice","choice":"C02","probabilities":{"C01":0.2,"C02":0.7,"NONE":0.1}}},"usage":{"input_tokens":966,"output_tokens":0}}"#;
        let (base, captured, handle) = mock_systemone(body);
        let adapter =
            RealJevIntegration::new(base, Some("test-key".to_string())).with_model("jev-1.14.0");
        let answer = current_runtime()
            .block_on(adapter.decide_file_choice(&file_choice_context()))
            .expect("answer");
        handle.join().expect("server finished");
        assert_eq!(answer.choice.as_deref(), Some("C02"));
        assert_eq!(answer.probabilities.get("C02").copied().unwrap_or(0.0), 0.7);
        assert_eq!(answer.input_tokens, Some(966));
        let sent = captured.lock().expect("request log");
        assert_eq!(sent.len(), 1);
        // The wire body is byte-identical to the shared preflight bytes
        // built with the configured (non-default) model alias.
        let expected =
            SystemOneRequest::file_choice_request_bytes(&file_choice_context(), "jev-1.14.0");
        assert_eq!(
            sent[0], expected,
            "wire body must equal the preflight bytes"
        );
        let value: serde_json::Value = serde_json::from_slice(&sent[0]).expect("request is JSON");
        assert_eq!(value["model"], json!("jev-1.14.0"));
        assert_eq!(
            value["questions"]["candidate_file"]["criteria"]["C01"],
            json!("File: DOC-0002.txt")
        );
        assert_eq!(
            value["state"]["semantic_signals"],
            json!([]),
            "no signals on the wire"
        );
        assert!(
            !sent[0].windows(8).any(|w| w == b"test-key"),
            "the credential travels in the auth header, never the body"
        );
        assert!(
            value["state"]["target"].get("body").is_none(),
            "the default request sends no body"
        );
        assert!(
            !sent[0].windows(5).any(|w| w == b"qrels"),
            "no qrels on the wire"
        );
    }

    #[test]
    fn live_file_choice_sends_provided_payload_bytes_verbatim() {
        let reply = r#"{"answers":{"candidate_file":{"type":"choice","choice":"C01","probabilities":{"C01":1.0}}}}"#;
        let (base, captured, handle) = mock_systemone(reply);
        // Deliberately non-canonical JSON: the reviewed bytes must travel
        // exactly as reviewed, never re-serialized.
        let reviewed = br#"{ "model" : "jev-1.14.0", "state" : { "target" : { "filename" : "t.txt", "body" : "alpha" } } }"#.to_vec();
        let adapter = RealJevIntegration::new(base, Some("test-key".to_string()))
            .with_model("a-different-model-is-irrelevant");
        let answer = current_runtime()
            .block_on(adapter.decide_file_choice_payload(&reviewed))
            .expect("answer");
        handle.join().expect("server finished");
        assert_eq!(answer.choice.as_deref(), Some("C01"));
        assert_eq!(
            *captured.lock().expect("request log"),
            vec![reviewed],
            "the adapter posts the reviewed bytes verbatim"
        );
    }

    #[test]
    fn response_usage_parses_with_and_without_usage() {
        let with: SystemOneResponse = serde_json::from_str(
            r#"{"answers": {"candidate_file": {"type": "choice", "choice": "C01", "probabilities": {"C01": 0.7, "NONE": 0.3}}}, "model": "jev-1.14.0", "usage": {"input_tokens": 966, "output_tokens": 0}}"#,
        )
        .expect("parse with usage");
        assert_eq!(with.input_tokens(), Some(966));
        assert_eq!(
            with.answer_for("candidate_file")
                .expect("answer")
                .choice
                .as_deref(),
            Some("C01")
        );
        let without: SystemOneResponse = serde_json::from_str(
            r#"{"answers": {"destination": {"type": "choice", "choice": "NONE", "probabilities": {"NONE": 1.0}}}}"#,
        )
        .expect("parse without usage");
        assert_eq!(without.input_tokens(), None);
        assert!(without.answer_for("candidate_file").is_none());
    }
}
