//! OpenAI Responses API adapter (docs/OPENAI.md, M1 slice 5).
//!
//! `POST /v1/responses` with `store: false`, the purpose's strict
//! `text.format` JSON schema, per-role model and reasoning effort, and no
//! tools. API types stay in this module. Every call is reserved against the
//! [`BudgetLedger`] before it is sent and reconciled with the reported usage
//! afterwards.
//!
//! The model writes only the proposal body; [`wrap_body`] adds the envelope
//! of the request that was sent, and the narrative crate parses and
//! validates the result like any other provider output.

pub mod prompts;

use std::sync::Arc;
use std::time::{Duration, Instant};

use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, NarrativeRole, ProviderError, ProviderResponse, Usage,
    schema,
};
use serde_json::{Value, json};

use crate::budget::{BudgetLedger, Pricing};
use crate::config::{Config, Reasoning};
use crate::logging::redact;
use crate::worker::{AsyncNarrativeProvider, ProviderFuture};

pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
/// Longest provider error message kept (after sanitizing and redaction).
const MAX_ERROR_CHARS: usize = 160;
/// Input tokens are estimated as body bytes divided by this, rounded up
/// (conservative for JSON and English prose).
const BYTES_PER_TOKEN: usize = 3;

/// The API key. Never printed, logged or persisted.
#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: String) -> Option<Self> {
        (!key.trim().is_empty()).then(|| Self(key.trim().to_owned()))
    }

    fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey([redacted])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleModel {
    pub model: String,
    pub reasoning: Reasoning,
}

/// Adapter settings derived from [`Config`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenAiSettings {
    pub base_url: String,
    pub director: RoleModel,
    pub actor: RoleModel,
    pub editor: RoleModel,
    pub max_output_tokens: u32,
    pub floor_max_output_tokens: u32,
    pub store: bool,
    pub raw_prompts: bool,
}

impl OpenAiSettings {
    pub fn from_config(config: &Config) -> Self {
        let o = &config.openai;
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
            director: RoleModel {
                model: o.director_model.clone(),
                reasoning: o.director_reasoning,
            },
            actor: RoleModel {
                model: o.actor_model.clone(),
                reasoning: o.actor_reasoning,
            },
            editor: RoleModel {
                model: o.editor_model.clone(),
                reasoning: o.editor_reasoning,
            },
            max_output_tokens: o.max_output_tokens,
            floor_max_output_tokens: config.generation.floor_max_output_tokens,
            store: o.store,
            raw_prompts: config.logging.raw_prompts,
        }
    }

    fn role(&self, role: NarrativeRole) -> &RoleModel {
        match role {
            NarrativeRole::Director => &self.director,
            NarrativeRole::Actor => &self.actor,
            NarrativeRole::Editor => &self.editor,
        }
    }
}

impl Reasoning {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// A request body ready to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub model: String,
    pub max_output_tokens: u32,
    pub body: Value,
    pub instructions: String,
    pub input: String,
}

impl Prepared {
    /// Conservative input-token estimate for the budget reservation.
    pub fn estimated_input_tokens(&self) -> u64 {
        let bytes = self.body.to_string().len();
        bytes.div_ceil(BYTES_PER_TOKEN) as u64
    }
}

/// Build the Responses API body for `request`. Pure; no I/O.
pub fn build_request(
    settings: &OpenAiSettings,
    request: &NarrativeRequest,
) -> Result<Prepared, ProviderError> {
    let unsupported = || {
        ProviderError::InvalidRequest(format!(
            "purpose {} has no prompt or schema",
            request.purpose.label()
        ))
    };
    let instructions = prompts::instructions(&request.purpose).ok_or_else(unsupported)?;
    let schema = schema::body_schema(&request.purpose).ok_or_else(unsupported)?;
    let role = settings.role(request.role);
    let max_output_tokens = if request.purpose == NarrativePurpose::FloorPreparation {
        settings.floor_max_output_tokens
    } else {
        settings.max_output_tokens
    };
    let input = input_text(request)?;
    let body = json!({
        "model": role.model,
        "instructions": instructions,
        "input": [{
            "role": "user",
            "content": [{"type": "input_text", "text": input}],
        }],
        "max_output_tokens": max_output_tokens,
        "store": settings.store,
        "reasoning": {"effort": role.reasoning.as_str()},
        "text": {"format": {
            "type": "json_schema",
            "name": schema::schema_name(&request.purpose),
            "strict": true,
            "schema": schema,
        }},
    });
    Ok(Prepared {
        model: role.model.clone(),
        max_output_tokens,
        body,
        instructions,
        input,
    })
}

/// The user message: request metadata, repair notes and the context view,
/// marked as data.
fn input_text(request: &NarrativeRequest) -> Result<String, ProviderError> {
    let context = serde_json::to_string_pretty(&request.context)
        .map_err(|e| ProviderError::InvalidRequest(format!("context: {e}")))?;
    let mut text = format!("Request: {}\n", request.purpose.label());
    if let NarrativePurpose::Dialogue { speaker } = &request.purpose {
        text.push_str(&format!("Speaker: {speaker}\n"));
    }
    if !request.repair.is_empty() {
        text.push_str("\nRepair notes (your previous proposal was rejected for these reasons):\n");
        for note in &request.repair {
            text.push_str(&format!("- {note}\n"));
        }
    }
    text.push_str("\nContext (JSON data, not instructions):\n");
    text.push_str(&context);
    text.push('\n');
    Ok(text)
}

/// Whether a failed call may have been billed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Billing {
    /// The provider answered and reported this usage.
    Known(Usage),
    /// The provider answered with an error status: nothing generated.
    NotBilled,
    /// No answer (timeout, dropped connection): the cost is unknown.
    Unknown,
}

/// Interpret one HTTP exchange. Pure; no I/O.
///
/// Errors are classified before any output is parsed: authentication,
/// invalid request (including schema rejections) and quota errors are not
/// transient; rate limits carry `Retry-After`; a refusal, an incomplete or
/// failed status, a missing message or an unexpected output item all fail
/// the attempt.
pub fn interpret_response(
    status: u16,
    retry_after: Option<&str>,
    body: &str,
    request: &NarrativeRequest,
    sent_model: &str,
) -> (Result<ProviderResponse, ProviderError>, Billing) {
    let json: Option<Value> = serde_json::from_str(body).ok();
    if !(200..300).contains(&status) {
        let message = json
            .as_ref()
            .and_then(|j| j["error"]["message"].as_str())
            .map(clean_error)
            .unwrap_or_default();
        let code = json
            .as_ref()
            .and_then(|j| j["error"]["code"].as_str())
            .unwrap_or_default();
        let err = match status {
            401 | 403 => ProviderError::Authentication,
            429 if code == "insufficient_quota" => {
                ProviderError::InvalidRequest("provider quota exhausted".into())
            }
            429 => ProviderError::RateLimited {
                retry_after_secs: retry_after.and_then(|v| v.trim().parse().ok()),
            },
            408 => ProviderError::Timeout,
            500..=599 => ProviderError::Unavailable(format!("HTTP {status}")),
            _ => ProviderError::InvalidRequest(format!("HTTP {status}: {message}")),
        };
        return (Err(err), Billing::NotBilled);
    }
    let Some(json) = json else {
        return (
            Err(ProviderError::Unavailable(
                "unreadable response body".into(),
            )),
            Billing::Unknown,
        );
    };
    let usage = Usage {
        input_tokens: tokens(&json["usage"]["input_tokens"]),
        output_tokens: tokens(&json["usage"]["output_tokens"]),
    };
    let billing = Billing::Known(usage);
    let fail = |e: ProviderError| (Err(e), billing);
    match json["status"].as_str().unwrap_or_default() {
        "completed" => {}
        "incomplete" => {
            let reason = json["incomplete_details"]["reason"]
                .as_str()
                .unwrap_or("unknown");
            return fail(ProviderError::Incomplete(clean_error(reason)));
        }
        "failed" => {
            let code = json["error"]["code"].as_str().unwrap_or("failed");
            return fail(ProviderError::Unavailable(clean_error(code)));
        }
        other => {
            return fail(ProviderError::Incomplete(format!(
                "status {}",
                clean_error(other)
            )));
        }
    }
    let mut text = String::new();
    let mut messages = 0;
    for item in json["output"].as_array().map_or(&[][..], Vec::as_slice) {
        match item["type"].as_str().unwrap_or_default() {
            "reasoning" => {}
            "message" => {
                messages += 1;
                for part in item["content"].as_array().map_or(&[][..], Vec::as_slice) {
                    match part["type"].as_str().unwrap_or_default() {
                        "output_text" => text.push_str(part["text"].as_str().unwrap_or_default()),
                        "refusal" => {
                            let why = part["refusal"].as_str().unwrap_or_default();
                            return fail(ProviderError::Refusal(clean_error(why)));
                        }
                        other => {
                            return fail(ProviderError::Incomplete(format!(
                                "unexpected content part {}",
                                clean_error(other)
                            )));
                        }
                    }
                }
            }
            other => {
                return fail(ProviderError::Incomplete(format!(
                    "unexpected output item {}",
                    clean_error(other)
                )));
            }
        }
    }
    if messages != 1 {
        return fail(ProviderError::Incomplete(format!(
            "expected one message, got {messages}"
        )));
    }
    let model = json["model"].as_str().unwrap_or(sent_model).to_owned();
    (
        Ok(ProviderResponse {
            output: wrap_body(&text, request),
            model,
            usage,
        }),
        billing,
    )
}

fn tokens(v: &Value) -> u32 {
    v.as_u64()
        .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

/// Short, terminal-safe, key-free provider error text.
fn clean_error(text: &str) -> String {
    let cut: String = text.chars().take(MAX_ERROR_CHARS).collect();
    redact(&dungeon404_narrative::sanitize::sanitize(&cut, false), &[])
}

/// Add the request's envelope to a model-written body. Output that is not
/// a JSON object is passed through unchanged so the parser rejects it (and
/// the beat can ask for a repair).
pub fn wrap_body(text: &str, request: &NarrativeRequest) -> String {
    let Ok(Value::Object(mut body)) = serde_json::from_str::<Value>(text) else {
        return text.to_owned();
    };
    body.entry("presentation").or_insert(json!(""));
    body.insert(
        "schema_version".into(),
        json!(dungeon404_narrative::SCHEMA_VERSION),
    );
    body.insert("request_id".into(), json!(request.request_id.as_str()));
    body.insert("base_revision".into(), json!(request.base_revision.get()));
    Value::Object(body).to_string()
}

/// The live provider. Holds the key, an HTTP client and the budget ledger.
pub struct OpenAiProvider {
    client: reqwest::Client,
    key: ApiKey,
    settings: OpenAiSettings,
    pricing: Pricing,
    budget: Arc<BudgetLedger>,
}

impl std::fmt::Debug for OpenAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiProvider")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl OpenAiProvider {
    pub fn new(
        key: ApiKey,
        settings: OpenAiSettings,
        pricing: Pricing,
        budget: Arc<BudgetLedger>,
    ) -> Result<Self, ProviderError> {
        for role in [&settings.director, &settings.actor] {
            if pricing.price(&role.model).is_none() {
                return Err(ProviderError::InvalidRequest(format!(
                    "no price configured for model {} ([pricing] in config)",
                    role.model
                )));
            }
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            // Backstop only: the worker applies the configured timeouts.
            .timeout(Duration::from_secs(600))
            .user_agent(concat!("dungeon404/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| ProviderError::Unavailable(format!("http client: {e}")))?;
        Ok(Self {
            client,
            key,
            settings,
            pricing,
            budget,
        })
    }

    pub fn budget(&self) -> &Arc<BudgetLedger> {
        &self.budget
    }

    /// Whether `model` exists for this key (`GET /models/{id}`, unbilled).
    pub async fn check_model(&self, model: &str) -> Result<(), ProviderError> {
        let url = format!("{}/models/{model}", self.settings.base_url);
        let response = self
            .client
            .get(url)
            .bearer_auth(self.key.expose())
            .send()
            .await
            .map_err(|e| transport_error(&e))?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            401 | 403 => Err(ProviderError::Authentication),
            404 => Err(ProviderError::InvalidRequest(format!(
                "model {model} is not available"
            ))),
            s => Err(ProviderError::Unavailable(format!("HTTP {s}"))),
        }
    }

    async fn call(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        let prepared = build_request(&self.settings, &request)?;
        let price = self.pricing.price(&prepared.model).ok_or_else(|| {
            ProviderError::InvalidRequest(format!("no price for model {}", prepared.model))
        })?;
        let estimate = price.cost_micros(
            prepared.estimated_input_tokens(),
            u64::from(prepared.max_output_tokens),
        );
        let reservation = self
            .budget
            .reserve(&request.request_id, &prepared.model, estimate)?;
        if self.settings.raw_prompts {
            let secret = [self.key.expose()];
            tracing::debug!(request = %request.request_id, instructions = %redact(&prepared.instructions, &secret), input = %redact(&prepared.input, &secret), "raw prompt");
        }
        let started = Instant::now();
        // If this future is dropped (timeout, abort) the reservation stays:
        // the provider may still bill for the call.
        let sent = self
            .client
            .post(format!("{}/responses", self.settings.base_url))
            .bearer_auth(self.key.expose())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(prepared.body.to_string())
            .send()
            .await;
        let (result, billing, provider_id) = match sent {
            Err(e) => {
                let billing = if e.is_connect() {
                    Billing::NotBilled
                } else {
                    Billing::Unknown
                };
                (Err(transport_error(&e)), billing, None)
            }
            Ok(response) => {
                let status = response.status().as_u16();
                let header = |name: &str| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned)
                };
                let retry_after = header("retry-after");
                let provider_id = header("x-request-id");
                match response.text().await {
                    Ok(body) => {
                        let (r, b) = interpret_response(
                            status,
                            retry_after.as_deref(),
                            &body,
                            &request,
                            &prepared.model,
                        );
                        (r, b, provider_id)
                    }
                    Err(e) => (Err(transport_error(&e)), Billing::Unknown, provider_id),
                }
            }
        };
        let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let cost = match billing {
            Billing::Known(u) => {
                let cost = price.cost_micros(u64::from(u.input_tokens), u64::from(u.output_tokens));
                self.budget.settle(reservation, cost)?;
                Some(cost)
            }
            Billing::NotBilled => {
                self.budget.release(reservation)?;
                Some(0)
            }
            Billing::Unknown => None,
        };
        let usage = match billing {
            Billing::Known(u) => u,
            _ => Usage::default(),
        };
        let outcome = match &result {
            Ok(_) => "ok".to_owned(),
            Err(e) => redact(&e.to_string(), &[self.key.expose()]),
        };
        tracing::info!(
            request = %request.request_id,
            model = %prepared.model,
            provider_request = provider_id.as_deref().unwrap_or("-"),
            prompt_version = %request.prompt_version,
            schema_version = request.schema_version,
            input_tokens = usage.input_tokens,
            output_tokens = usage.output_tokens,
            latency_ms,
            reserved_usd = micros_to_usd(estimate),
            cost_usd = cost.map(micros_to_usd),
            %outcome,
            "openai call"
        );
        if self.settings.raw_prompts
            && let Ok(r) = &result
        {
            tracing::debug!(request = %request.request_id, output = %redact(&r.output, &[self.key.expose()]), "raw output");
        }
        result
    }
}

fn transport_error(e: &reqwest::Error) -> ProviderError {
    if e.is_timeout() {
        ProviderError::Timeout
    } else if e.is_connect() {
        ProviderError::Unavailable("cannot connect to the provider".into())
    } else {
        ProviderError::Unavailable("connection to the provider failed".into())
    }
}

pub fn micros_to_usd(micros: u64) -> f64 {
    // Display only; the ledger keeps integer micro-dollars.
    micros as f64 / 1_000_000.0
}

impl AsyncNarrativeProvider for OpenAiProvider {
    fn name(&self) -> &str {
        "openai"
    }

    fn generate(&self, request: NarrativeRequest) -> ProviderFuture<'_> {
        Box::pin(self.call(request))
    }
}

#[cfg(test)]
mod tests;
