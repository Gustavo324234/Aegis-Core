use crate::chal::{
    ChatMessage, DriverStatus, ExecutionError, GenerateStreamResult, Grammar, InferenceDriver,
    SystemError,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::env;
use std::sync::Arc;
use std::time::Duration;

const RETRYABLE_STATUS_CODES: &[u16] = &[429, 502, 503, 504];
const MAX_RETRIES: u32 = 1;
const BASE_DELAY_MS: u64 = 500;
const STREAM_IDLE_TIMEOUT_SECS: u64 = 15;

/// Router v3 Phase 2 (CORE-514): recommended Time-to-First-Token timeout (seconds)
/// by model tier so stalled free/fallback endpoints fail fast (~8s) instead of
/// holding the user for 20-30s.
pub fn recommended_ttft_timeout_secs(model_id: &str, is_fallback: bool, is_reasoning: bool) -> u64 {
    if is_fallback || model_id.ends_with(":free") {
        8
    } else if is_reasoning {
        25
    } else {
        15
    }
}

#[derive(Clone)]
pub struct CloudProxyDriver {
    pub api_url: String,
    pub api_key: String,
    pub model_id: String,
    pub key_id: Option<String>,
    client: Arc<Client>,
    /// CORE-267: callback invocado cuando el provider devuelve 429.
    on_rate_limited: Option<Arc<dyn Fn(chrono::DateTime<chrono::Utc>) + Send + Sync>>,
    /// Router v3 Phase 1: callback for proactive `x-ratelimit-*` headers on HTTP 200.
    on_ratelimit_headers:
        Option<Arc<dyn Fn(crate::router::health::RateLimitHeaders) + Send + Sync>>,
    /// Router v3 Phase 2 (CORE-514): split TTFT request timeout (seconds).
    ttft_timeout_secs: u64,
    /// Router v3 Phase 2 (CORE-514): callback invoked ONCE on the first emitted
    /// content/tool-call token of a successful stream (never on errors).
    on_ttft_ms: Option<Arc<dyn Fn(u32) + Send + Sync>>,
}

impl std::fmt::Debug for CloudProxyDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudProxyDriver")
            .field("api_url", &self.api_url)
            .field("model_id", &self.model_id)
            .field("key_id", &self.key_id)
            .finish()
    }
}

impl CloudProxyDriver {
    pub fn new(client: Arc<Client>, api_url: String, api_key: String, model_id: String) -> Self {
        Self::new_with_callback(client, api_url, api_key, model_id, None, None)
    }

    pub fn new_with_callback(
        client: Arc<Client>,
        api_url: String,
        api_key: String,
        model_id: String,
        key_id: Option<String>,
        on_rate_limited: Option<Arc<dyn Fn(chrono::DateTime<chrono::Utc>) + Send + Sync>>,
    ) -> Self {
        let ttft_timeout_secs =
            recommended_ttft_timeout_secs(&model_id, false, is_reasoning_capable_model(&model_id));
        Self {
            client,
            api_url,
            api_key,
            model_id,
            key_id,
            on_rate_limited,
            on_ratelimit_headers: None,
            ttft_timeout_secs,
            on_ttft_ms: None,
        }
    }

    /// Attaches a proactive `x-ratelimit-*` header callback (Router v3 Phase 1).
    pub fn with_ratelimit_headers_cb(
        mut self,
        cb: Option<Arc<dyn Fn(crate::router::health::RateLimitHeaders) + Send + Sync>>,
    ) -> Self {
        self.on_ratelimit_headers = cb;
        self
    }

    /// Overrides the Time-to-First-Token timeout in seconds (Router v3 Phase 2).
    pub fn with_ttft_timeout_secs(mut self, secs: u64) -> Self {
        self.ttft_timeout_secs = secs.max(1);
        self
    }

    /// Attaches a callback receiving observed TTFT (ms) on the first emitted
    /// token of a successful stream (Router v3 Phase 2).
    pub fn with_ttft_cb(mut self, cb: Option<Arc<dyn Fn(u32) + Send + Sync>>) -> Self {
        self.on_ttft_ms = cb;
        self
    }

    pub fn from_env(client: Arc<Client>) -> Option<Self> {
        let api_url = env::var("AEGIS_CLOUD_API_URL").ok()?;
        let api_key = env::var("AEGIS_CLOUD_API_KEY").ok()?;
        let model_id = env::var("AEGIS_CLOUD_MODEL").unwrap_or_else(|_| "gpt-4o".to_string());
        Some(Self::new(client, api_url, api_key, model_id))
    }

    fn is_retryable_error(status: reqwest::StatusCode) -> bool {
        RETRYABLE_STATUS_CODES.contains(&status.as_u16())
    }

    /// CORE-FIX (E): parses a Gemini / Google AI Studio error body looking for
    /// the standardised `RESOURCE_EXHAUSTED` shape and lifts the structured
    /// `retryDelay` value out of `details[]`. Returns
    ///   - `Some((friendly_message, retry_delay_secs))` when it recognises the
    ///     shape (Gemini free-tier quota exhausted), or
    ///   - `None` for any other body, in which case the caller should fall
    ///     back to its generic "API Error N: <body>" formatting.
    ///
    /// Example body Gemini returns:
    /// ```json
    /// {
    ///   "error": {
    ///     "code": 429,
    ///     "status": "RESOURCE_EXHAUSTED",
    ///     "message": "You exceeded your current quota...",
    ///     "details": [
    ///       { "@type": "type.googleapis.com/google.rpc.QuotaFailure", ... },
    ///       { "@type": "type.googleapis.com/google.rpc.RetryInfo",
    ///         "retryDelay": "23s" }
    ///     ]
    ///   }
    /// }
    /// ```
    fn provider_display_name(api_url: &str) -> &'static str {
        let url_lc = api_url.to_ascii_lowercase();
        if url_lc.contains("generativelanguage.googleapis.com") {
            "Gemini"
        } else if url_lc.contains("openrouter.ai") {
            "OpenRouter"
        } else if url_lc.contains("api.groq.com") {
            "Groq"
        } else if url_lc.contains("api.openai.com") {
            "OpenAI"
        } else if url_lc.contains("api.anthropic.com") {
            "Anthropic"
        } else if url_lc.contains("api.cerebras.ai") {
            "Cerebras"
        } else if url_lc.contains("api.sambanova.ai") {
            "SambaNova"
        } else if url_lc.contains("models.github.ai") {
            "GitHub Models"
        } else if url_lc.contains("api.mistral.ai") {
            "Mistral"
        } else if url_lc.contains("api.deepseek.com") {
            "DeepSeek"
        } else {
            "el proveedor cloud"
        }
    }

    fn parse_gemini_quota_error(body: &str, api_url: &str) -> Option<(String, u64)> {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        let err = v.get("error")?;
        let status = err.get("status").and_then(|s| s.as_str()).unwrap_or("");
        let code = err.get("code").and_then(|c| c.as_u64()).unwrap_or(0);
        let is_gemini = status == "RESOURCE_EXHAUSTED"
            || api_url
                .to_ascii_lowercase()
                .contains("generativelanguage.googleapis.com");
        if !is_gemini && code != 429 {
            return None;
        }
        if status != "RESOURCE_EXHAUSTED" && code != 429 {
            return None;
        }
        let details = err.get("details").and_then(|d| d.as_array());
        let mut retry_secs: u64 = 0;
        if let Some(details) = details {
            for d in details {
                let ty = d.get("@type").and_then(|t| t.as_str()).unwrap_or("");
                if ty.ends_with("RetryInfo") {
                    if let Some(delay) = d.get("retryDelay").and_then(|s| s.as_str()) {
                        // Format is like "23s" or "1.5s". Parse leading number.
                        let trimmed = delay.trim_end_matches('s');
                        if let Ok(f) = trimmed.parse::<f64>() {
                            retry_secs = f.ceil() as u64;
                        }
                    }
                }
            }
        }
        // Sane default: if no retryDelay extracted, give the user *some* hint.
        if retry_secs == 0 {
            retry_secs = 60;
        }
        let provider_label = if is_gemini {
            "Gemini"
        } else {
            Self::provider_display_name(api_url)
        };
        let msg = if is_gemini {
            format!(
                "Se alcanzó el límite de cuota (rate-limit) de {}. Reintentá en ~{}s. \
                 (Si utilizas una clave de nivel gratuito, considera habilitar la facturación para elevar tu límite).",
                provider_label, retry_secs
            )
        } else {
            format!(
                "Se alcanzó el límite de cuota (rate-limit) de {}. Reintentá en ~{}s.",
                provider_label, retry_secs
            )
        };
        Some((msg, retry_secs))
    }

    /// Tries the known provider-specific 429 / quota error shapes. Returns
    /// `(friendly_message, retry_delay_secs)` when recognised, else `None`.
    #[cfg_attr(not(test), allow(dead_code))]
    fn parse_quota_error(body: &str) -> Option<(String, u64)> {
        Self::parse_quota_error_for_url(body, "https://generativelanguage.googleapis.com")
    }

    /// Provider-aware 429 / quota error parser that attributes rate-limit errors
    /// to the actual upstream host instead of always blaming Gemini.
    fn parse_quota_error_for_url(body: &str, api_url: &str) -> Option<(String, u64)> {
        Self::parse_gemini_quota_error(body, api_url).or_else(|| Self::parse_groq_quota_error(body))
    }

    /// CORE-FIX: parses a Groq (OpenAI-compatible) 429 rate-limit body. Groq
    /// puts a human-readable hint in `error.message`, e.g.:
    /// "Rate limit reached for model `llama-3.3-70b-versatile` ... on tokens per
    ///  minute (TPM): Limit 12000, Used 11336, Requested 3836. Please try again
    ///  in 15.86s. ...". Returns `(friendly_message, retry_delay_secs)` or
    /// `None` when it isn't a Groq rate-limit shape.
    fn parse_groq_quota_error(body: &str) -> Option<(String, u64)> {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        let err = v.get("error")?;
        let code = err.get("code").and_then(|c| c.as_str()).unwrap_or("");
        let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("");
        let is_rate_limit = code == "rate_limit_exceeded" || msg.contains("Rate limit");
        if !is_rate_limit {
            return None;
        }
        let retry_secs = Self::extract_retry_after_secs(msg).unwrap_or(60);
        let is_tpm = msg.contains("tokens per minute")
            || err.get("type").and_then(|t| t.as_str()) == Some("tokens");
        let friendly = if is_tpm {
            format!(
                "Alcanzaste el límite de tokens por minuto (TPM) del modelo. \
                 Reintentá en ~{}s. (Considera elevar el tier de tu plan si requieres mayor capacidad).",
                retry_secs
            )
        } else {
            format!(
                "Alcanzaste el límite de solicitudes (RPM) de tu plan. Reintentá en ~{}s.",
                retry_secs
            )
        };
        Some((friendly, retry_secs))
    }

    /// Extracts the (ceiled) seconds from a "try again in 15.86s" style hint.
    fn extract_retry_after_secs(msg: &str) -> Option<u64> {
        let idx = msg.find("try again in ")?;
        let after = &msg[idx + "try again in ".len()..];
        let num: String = after
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let secs = num.parse::<f64>().ok()?;
        Some(secs.ceil() as u64)
    }

    /// Invokes the rate-limit callback (if set) to mark the current key as
    /// rate-limited until `delay_secs` from now, and logs it.
    fn mark_rate_limited(&self, delay_secs: u64) {
        if let Some(cb) = &self.on_rate_limited {
            let until = chrono::Utc::now() + chrono::Duration::seconds(delay_secs as i64);
            cb(until);
            tracing::warn!(
                model = %self.model_id,
                cooldown_secs = delay_secs,
                "CORE-267: 429 recibido — key marcada como rate-limited"
            );
        }
    }

    /// CORE-FIX (B2): Anthropic supports prompt caching via a `cache_control`
    /// marker on a content block. The marker has to live INSIDE the content
    /// (not as a top-level field), which means the message's `content` field
    /// must become an array of content blocks instead of a plain string.
    /// OpenRouter forwards this faithfully for Anthropic models.
    ///
    /// We apply it to the first `system` message we find — that's where the
    /// big stable prefix lives (chat_agent.md, persona, tool definitions). A
    /// 5-minute cache hit cuts Anthropic input token cost ~90% for that prefix.
    /// CORE-439: Transforma mensajes con `images` al formato multimodal estándar
    /// OpenAI-compatible (`content: [{"type":"text",...}, {"type":"image_url",...}]`)
    /// y elimina el campo interno `images` del JSON enviado al proveedor.
    fn apply_multimodal_images(body: &mut Value, messages: &[ChatMessage]) {
        let Some(arr) = body.get_mut("messages").and_then(|m| m.as_array_mut()) else {
            return;
        };
        for (idx, msg_val) in arr.iter_mut().enumerate() {
            if let Some(obj) = msg_val.as_object_mut() {
                obj.remove("images");
                let Some(src) = messages.get(idx) else {
                    continue;
                };
                if src.images.is_empty() {
                    continue;
                }
                let mut parts: Vec<Value> = Vec::new();
                if let Some(ref text) = src.content {
                    if !text.is_empty() {
                        parts.push(serde_json::json!({
                            "type": "text",
                            "text": text,
                        }));
                    }
                }
                for img in &src.images {
                    parts.push(serde_json::json!({
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:{};base64,{}", img.mime_type, img.data_base64),
                        }
                    }));
                }
                obj.insert("content".to_string(), Value::Array(parts));
            }
        }
    }

    fn is_anthropic_compatible(api_url: &str, model_id: &str) -> bool {
        let url_lc = api_url.to_lowercase();
        if url_lc.contains("anthropic.com") {
            return true;
        }
        // OpenRouter exposes Anthropic models via the OpenAI-compatible API.
        // Detect them by the model prefix.
        url_lc.contains("openrouter.ai") && model_id.to_lowercase().contains("anthropic/")
    }

    fn apply_anthropic_prompt_caching(body: &mut serde_json::Value) {
        let Some(messages) = body.get_mut("messages").and_then(|m| m.as_array_mut()) else {
            return;
        };
        for msg in messages.iter_mut() {
            let is_system = msg.get("role").and_then(|r| r.as_str()) == Some("system");
            if !is_system {
                continue;
            }
            // Only wrap if content is currently a plain string. If something
            // else already wrote a content-block array, leave it alone.
            let plain_text = match msg.get("content").and_then(|c| c.as_str()) {
                Some(s) if !s.is_empty() => s.to_string(),
                _ => continue,
            };
            let wrapped = serde_json::json!([{
                "type": "text",
                "text": plain_text,
                "cache_control": {"type": "ephemeral"}
            }]);
            msg["content"] = wrapped;
            break; // only the first system message
        }
    }

    async fn send_with_retry(
        &self,
        request_body: serde_json::Value,
    ) -> Result<reqwest::Response, SystemError> {
        let mut last_error = None;

        for attempt in 0..=MAX_RETRIES {
            if attempt > 0 {
                let delay_ms = BASE_DELAY_MS * 2u64.pow(attempt - 1);
                tracing::warn!(
                    attempt = attempt,
                    delay_ms = delay_ms,
                    model = %self.model_id,
                    "Retrying request after error"
                );
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }

            let request = self
                .client
                .post(&self.api_url)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .json(&request_body);

            let ttft_secs = self.ttft_timeout_secs.max(10);
            let send_result =
                match tokio::time::timeout(Duration::from_secs(ttft_secs), request.send()).await {
                    Ok(res) => res,
                    Err(_) => {
                        return Err(SystemError::HardwareFailure(format!(
                            "TTFT headers timeout after {}s for {}",
                            ttft_secs, self.model_id
                        )));
                    }
                };

            match send_result {
                Ok(response) => {
                    if response.status().is_success() {
                        return Ok(response);
                    }

                    let status = response.status();
                    if Self::is_retryable_error(status) && attempt < MAX_RETRIES {
                        let text = response
                            .text()
                            .await
                            .unwrap_or_else(|_| "Unknown".to_string());
                        tracing::warn!(
                            attempt = attempt + 1,
                            status = %status,
                            "Retryable error received"
                        );
                        // CORE-FIX (E): a 429 with a parseable retry hint (Gemini
                        // quota / Groq TPM) won't clear by retrying inside the
                        // cooldown window — mark the key rate-limited and bail
                        // immediately with the friendly message instead of burning
                        // MAX_RETRIES * backoff first.
                        if status.as_u16() == 429 {
                            if let Some((msg, secs)) =
                                Self::parse_quota_error_for_url(&text, &self.api_url)
                            {
                                self.mark_rate_limited(secs);
                                return Err(SystemError::HardwareFailure(msg));
                            }
                        }
                        last_error = Some(SystemError::HardwareFailure(format!(
                            "API Error {}: {}",
                            status, text
                        )));
                        continue;
                    }

                    if status.as_u16() == 429 {
                        // CORE-FIX (E): peek at the body to honour the provider's
                        // structured retry hint (Gemini `retryDelay` / Groq "try
                        // again in Ns") instead of always using 60s. 429 is
                        // non-retryable at this point (past MAX_RETRIES) so we
                        // surface the friendly message to the user.
                        let body = response.text().await.unwrap_or_default();
                        let (delay_secs, user_msg) =
                            match Self::parse_quota_error_for_url(&body, &self.api_url) {
                                Some((msg, secs)) => (secs, Some(msg)),
                                None => (60u64, None),
                            };
                        self.mark_rate_limited(delay_secs);
                        return Err(SystemError::HardwareFailure(
                            user_msg.unwrap_or_else(|| format!("API Error {}: {}", status, body)),
                        ));
                    }

                    return Ok(response);
                }
                Err(e) => {
                    // Fail fast on HTTP timeouts so the fallback router switches model/provider
                    // immediately instead of stalling 2x timeout on the same unresponsive endpoint.
                    if !e.is_timeout() && attempt < MAX_RETRIES {
                        tracing::warn!(
                            attempt = attempt + 1,
                            error = %e,
                            "Request failed, will retry"
                        );
                        last_error = Some(SystemError::HardwareFailure(format!(
                            "Reqwest error: {}",
                            e
                        )));
                        continue;
                    }
                    last_error = Some(SystemError::HardwareFailure(format!(
                        "Reqwest error after {} retries: {}",
                        attempt, e
                    )));
                    break;
                }
            }
        }

        Err(last_error
            .unwrap_or_else(|| SystemError::HardwareFailure("Max retries exceeded".to_string())))
    }
}

#[derive(Serialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<serde_json::Value>>,
}

fn is_reasoning_capable_model(model_id: &str) -> bool {
    let lc = model_id.to_lowercase();
    [
        "reasoner",
        "-r1",
        "o1",
        "o3",
        "o4",
        "opus",
        "sonnet",
        "deepseek-v4",
        "gpt-5",
        "qwen3",
        "nemotron-3",
        "gemini-3",
        "gemini-2.5",
        "glm-5",
        "grok-4",
    ]
    .iter()
    .any(|tag| lc.contains(tag))
}

fn is_complex_user_turn(messages: &[ChatMessage]) -> bool {
    let Some(last_user) = messages
        .iter()
        .rev()
        .find(|m| matches!(m.role, crate::chal::ChatRole::User))
        .and_then(|m| m.content.as_deref())
    else {
        return false;
    };
    let complexity = crate::pcb::infer_chat_complexity(last_user);
    matches!(complexity, crate::pcb::ChatComplexity::DeepReasoning)
}

fn recommended_max_tokens(model_id: &str, messages: &[ChatMessage], has_tools: bool) -> u32 {
    let total_chars: usize = messages
        .iter()
        .filter_map(|m| m.content.as_deref())
        .map(str::len)
        .sum();
    if is_reasoning_capable_model(model_id) || is_complex_user_turn(messages) {
        if total_chars > 12_000 {
            4096
        } else {
            3072
        }
    } else if !has_tools && total_chars <= 2_000 {
        1024
    } else if total_chars <= 12_000 {
        1280
    } else {
        1536
    }
}

/// Parses OpenRouter HTTP 402 bodies like
/// `"You requested up to 4096 tokens, but can only afford 1059"` to clamp
/// `max_tokens` automatically when remaining credit still covers output tokens.
fn parse_openrouter_affordable_tokens(body: &str) -> Option<u32> {
    if body.contains("Prompt tokens limit exceeded") {
        return None;
    }
    let idx = body.find("can only afford ")?;
    let tail = &body[idx + "can only afford ".len()..];
    let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    let afforded = digits.parse::<u32>().ok()?;
    if afforded >= 320 {
        Some((afforded * 85 / 100).max(256))
    } else {
        None
    }
}

/// Only OpenRouter (402 credit-reservation checks) and Anthropic require an explicit
/// `max_tokens` ceiling. Sending a small `max_tokens` to Gemini's OpenAI-compatible
/// endpoint starves visible `delta.content` when thinking models consume the budget.
#[cfg_attr(not(test), allow(dead_code))]
fn recommended_max_tokens_for_provider(
    api_url: &str,
    messages: &[ChatMessage],
    has_tools: bool,
) -> Option<u32> {
    recommended_max_tokens_for_model(api_url, "", messages, has_tools)
}

fn recommended_max_tokens_for_model(
    api_url: &str,
    model_id: &str,
    messages: &[ChatMessage],
    has_tools: bool,
) -> Option<u32> {
    let url_lc = api_url.to_lowercase();
    if url_lc.contains("openrouter.ai") || url_lc.contains("anthropic.com") {
        Some(recommended_max_tokens(model_id, messages, has_tools))
    } else {
        None
    }
}

#[derive(Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    format_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    json_schema: Option<Value>,
}

#[derive(Deserialize)]
struct ChatCompletionChunk {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Delta {
    content: Option<String>,
    tool_calls: Option<Vec<ToolCallChunk>>,
}

#[derive(Deserialize)]
struct ToolCallChunk {
    index: u32,
    id: Option<String>,
    #[allow(dead_code)]
    #[serde(rename = "type")]
    call_type: Option<String>,
    function: Option<FunctionCallDelta>,
}

#[derive(Deserialize)]
struct FunctionCallDelta {
    name: Option<String>,
    arguments: Option<String>,
}

/// Sanitizes tool-call history for Gemini's OpenAI-compatible endpoint so
/// cross-provider failovers never fail with HTTP 400 `missing thought_signature`.
fn sanitize_gemini_tool_history(api_url: &str, messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    if !api_url
        .to_lowercase()
        .contains("generativelanguage.googleapis.com")
    {
        return messages;
    }
    messages
        .into_iter()
        .map(|mut m| {
            if let Some(tcs) = m.tool_calls.take() {
                let summary = tcs
                    .iter()
                    .map(|tc| format!("{}({})", tc.function.name, tc.function.arguments))
                    .collect::<Vec<_>>()
                    .join("; ");
                let mut text = m.content.take().unwrap_or_default();
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&format!("[Tool call ejecutado: {}]", summary));
                m.content = Some(text);
            }
            if matches!(m.role, crate::chal::ChatRole::Tool) {
                let name = m.name.take().unwrap_or_else(|| "tool".to_string());
                let body = m.content.take().unwrap_or_default();
                m.role = crate::chal::ChatRole::User;
                m.tool_call_id = None;
                m.content = Some(format!("[Resultado de tool {}: {}]", name, body));
            }
            m
        })
        .collect()
}

/// Truncates oversized `Tool` / non-system `User` message contents on valid
/// UTF-8 boundaries when deterministic compaction alone cannot bring a request
/// below Groq's strict free-tier TPM/ITPM ceiling (e.g. a single huge tool result).
fn enforce_groq_char_budget(messages: &mut [ChatMessage], max_chars: usize) {
    const SUFFIX: &str = "\n...[truncado por límite TPM de Groq]...";
    const MIN_KEEP_BYTES: usize = 256;

    let total_chars = |msgs: &[ChatMessage]| -> usize {
        msgs.iter()
            .filter_map(|m| m.content.as_deref())
            .map(str::len)
            .sum()
    };

    while total_chars(messages) > max_chars {
        let excess = total_chars(messages) - max_chars;
        // Prefer trimming the largest Tool message first, then the largest User message.
        let target_idx = messages
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                matches!(m.role, crate::chal::ChatRole::Tool)
                    && m.content.as_deref().map(str::len).unwrap_or(0)
                        > MIN_KEEP_BYTES + SUFFIX.len()
            })
            .max_by_key(|(_, m)| m.content.as_deref().map(str::len).unwrap_or(0))
            .or_else(|| {
                messages
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| {
                        matches!(m.role, crate::chal::ChatRole::User)
                            && m.content.as_deref().map(str::len).unwrap_or(0)
                                > MIN_KEEP_BYTES + SUFFIX.len()
                    })
                    .max_by_key(|(_, m)| m.content.as_deref().map(str::len).unwrap_or(0))
            })
            .map(|(idx, _)| idx);

        let Some(idx) = target_idx else {
            break;
        };

        let Some(content) = messages[idx].content.as_ref() else {
            break;
        };
        let target_len = content
            .len()
            .saturating_sub(excess + SUFFIX.len())
            .max(MIN_KEEP_BYTES);
        let cut = content
            .char_indices()
            .map(|(pos, _)| pos)
            .take_while(|&pos| pos <= target_len)
            .last()
            .unwrap_or(0);
        if cut >= content.len() {
            break;
        }
        let mut truncated = content[..cut].to_string();
        truncated.push_str(SUFFIX);
        messages[idx].content = Some(truncated);
    }
}

/// Extracts one complete `\n`-terminated SSE line from a raw byte buffer,
/// keeping trailing incomplete multi-byte UTF-8 sequences intact until the
/// next TCP chunk finishes them.
pub(crate) fn decode_next_sse_line_from_buf(buffer: &mut Vec<u8>) -> Option<String> {
    let idx = buffer.iter().position(|&b| b == b'\n')?;
    let raw_line: Vec<u8> = buffer.drain(..=idx).collect();
    Some(String::from_utf8_lossy(&raw_line).trim().to_string())
}

#[async_trait]
impl InferenceDriver for CloudProxyDriver {
    async fn generate_stream(
        &self,
        messages: Vec<ChatMessage>,
        grammar: Option<Grammar>,
        tools: Option<Vec<serde_json::Value>>,
    ) -> GenerateStreamResult {
        let is_local = is_local_network(&self.api_url);
        let sanitize_forced = env::var("AEGIS_CLOUD_SANITIZE_CONTEXT")
            .map(|v| v == "true")
            .unwrap_or(false);
        let should_sanitize = !is_local || sanitize_forced;

        let mut processed_messages = if should_sanitize {
            messages
                .into_iter()
                .map(|mut m| {
                    if let Some(content) = m.content.take() {
                        m.content =
                            Some(crate::chal::autocorrect::sanitize_prompt_content(&content));
                    }
                    m
                })
                .collect()
        } else {
            messages
        };

        // QA-BATCH-09: Gemini 2.5/3.5 rejects unsigned functionCall parts during
        // cross-provider failover with HTTP 400 `missing thought_signature`.
        processed_messages = sanitize_gemini_tool_history(&self.api_url, processed_messages);

        // QA-BATCH-02 / QA-BATCH-14: Groq free-tier enforces tight TPM/ITPM ceilings (7k-8k).
        // Subtract tool-schema overhead and trim oversized trailing tool outputs so 413 does not fire.
        if self.api_url.to_lowercase().contains("api.groq.com") {
            let tools_tokens = tools
                .as_ref()
                .and_then(|t| serde_json::to_string(t).ok())
                .map(|s| s.len() / 4)
                .unwrap_or(0);
            let msg_budget = 5_500usize.saturating_sub(tools_tokens).max(1_800);
            let _ =
                crate::chal::compact_context_deterministically(&mut processed_messages, msg_budget);
            enforce_groq_char_budget(&mut processed_messages, msg_budget * 4);
        }

        let max_tokens = recommended_max_tokens_for_model(
            &self.api_url,
            &self.model_id,
            &processed_messages,
            tools.is_some(),
        );
        let has_images = processed_messages.iter().any(|m| !m.images.is_empty());
        let messages_for_images = if has_images {
            Some(processed_messages.clone())
        } else {
            None
        };
        let mut request_body = ChatCompletionRequest {
            model: self.model_id.clone(),
            messages: processed_messages,
            stream: true,
            max_tokens,
            response_format: None,
            tool_choice: if tools.is_some() {
                Some(serde_json::json!("auto"))
            } else {
                None
            },
            tools,
        };

        if let Some(Grammar::JsonSchema(schema)) = grammar {
            request_body.response_format = Some(ResponseFormat {
                format_type: "json_schema".to_string(),
                json_schema: Some(schema),
            });
        }

        // Serialize once so we can post-process for provider-specific extensions
        // (Anthropic prompt caching today; future: Gemini system_instruction, etc.).
        let mut body_json = serde_json::to_value(&request_body).map_err(|e| {
            SystemError::HardwareFailure(format!("Failed to serialize request body: {}", e))
        })?;

        if let Some(ref msgs) = messages_for_images {
            Self::apply_multimodal_images(&mut body_json, msgs);
        }

        if Self::is_anthropic_compatible(&self.api_url, &self.model_id) {
            Self::apply_anthropic_prompt_caching(&mut body_json);
            tracing::debug!(
                model = %self.model_id,
                "CORE-FIX (B2): applied anthropic cache_control to system message"
            );
        }

        let started_at = std::time::Instant::now();
        let mut response = self.send_with_retry(body_json.clone()).await?;

        if response.status() == reqwest::StatusCode::PAYMENT_REQUIRED
            && self.api_url.to_ascii_lowercase().contains("openrouter.ai")
        {
            let body_402 = response.text().await.unwrap_or_default();
            if let Some(clamped) = parse_openrouter_affordable_tokens(&body_402) {
                tracing::info!(
                    model = %self.model_id,
                    clamped_max_tokens = clamped,
                    "OpenRouter 402 credit cap: clamping max_tokens and retrying request"
                );
                body_json["max_tokens"] = serde_json::json!(clamped);
                response = self.send_with_retry(body_json).await?;
            } else {
                tracing::error!(status = "402 Payment Required", body = %body_402, "Cloud API returned error status");
                return Err(SystemError::HardwareFailure(format!(
                    "Cloud API Error 402 Payment Required: {}",
                    body_402
                )));
            }
        }

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            tracing::error!(status = %status, body = %text, "Cloud API returned error status");
            return Err(SystemError::HardwareFailure(format!(
                "Cloud API Error {}: {}",
                status, text
            )));
        }

        if let Some(ref cb) = self.on_ratelimit_headers {
            if let Some(rl) =
                crate::router::health::RateLimitHeaders::parse_from_reqwest(response.headers())
            {
                cb(rl);
            }
        }

        let stream = response.bytes_stream();
        // Tool call accumulator: maps index -> (id, name, arguments_buffer)
        let tool_calls_acc: std::collections::HashMap<u32, (String, String, String)> =
            std::collections::HashMap::new();
        let pending_tokens = std::collections::VecDeque::<String>::new();
        let ttft_cb = self.on_ttft_ms.clone();
        let state = (
            stream,
            Vec::<u8>::new(),
            tool_calls_acc,
            pending_tokens,
            started_at,
            false,
            ttft_cb,
        );

        let parsed_stream = futures_util::stream::unfold(
            state,
            |(
                mut stream,
                mut buffer,
                mut tool_calls_acc,
                mut pending_tokens,
                started_at,
                mut ttft_recorded,
                ttft_cb,
            )| async move {
                loop {
                    // 1. Prioritize any pending tokens in the queue
                    if let Some(token) = pending_tokens.pop_front() {
                        if !ttft_recorded {
                            ttft_recorded = true;
                            if let Some(ref cb) = ttft_cb {
                                let ms =
                                    started_at.elapsed().as_millis().min(u32::MAX as u128) as u32;
                                cb(ms);
                            }
                        }
                        return Some((
                            Ok(token),
                            (
                                stream,
                                buffer,
                                tool_calls_acc,
                                pending_tokens,
                                started_at,
                                ttft_recorded,
                                ttft_cb,
                            ),
                        ));
                    }

                    // Yield any complete lines we already have in buffer
                    while let Some(line) = decode_next_sse_line_from_buf(&mut buffer) {
                        if let Some(data) = line.strip_prefix("data: ") {
                            if data == "[DONE]" {
                                // Stream ended — emit any accumulated tool calls
                                if !tool_calls_acc.is_empty() {
                                    let mut calls: Vec<(u32, (String, String, String))> =
                                        tool_calls_acc.drain().collect();
                                    calls.sort_by_key(|(idx, _)| *idx);
                                    for (_, (id, name, arguments)) in calls {
                                        let tool_call_json = serde_json::json!({
                                            "id": id,
                                            "name": name,
                                            "arguments": serde_json::from_str::<serde_json::Value>(&arguments)
                                                .unwrap_or(serde_json::Value::String(arguments.clone())),
                                        });
                                        let token = format!("__TOOL_CALL__{}", tool_call_json);
                                        pending_tokens.push_back(token);
                                    }
                                }
                                continue;
                            }
                            if let Ok(parsed) = serde_json::from_str::<ChatCompletionChunk>(data) {
                                if let Some(choice) = parsed.choices.first() {
                                    // Accumulate tool_calls chunks
                                    if let Some(tc_chunks) = &choice.delta.tool_calls {
                                        for tc in tc_chunks {
                                            let entry = tool_calls_acc
                                                .entry(tc.index)
                                                .or_insert_with(|| {
                                                    (String::new(), String::new(), String::new())
                                                });
                                            if let Some(id) = &tc.id {
                                                entry.0 = id.clone();
                                            }
                                            if let Some(func) = &tc.function {
                                                if let Some(name) = &func.name {
                                                    entry.1 = name.clone();
                                                }
                                                if let Some(args) = &func.arguments {
                                                    entry.2.push_str(args);
                                                }
                                            }
                                        }
                                    }

                                    // Emit finish_reason == "tool_calls" accumulated results
                                    if choice.finish_reason.as_deref() == Some("tool_calls")
                                        && !tool_calls_acc.is_empty()
                                    {
                                        let mut calls: Vec<(u32, (String, String, String))> =
                                            tool_calls_acc.drain().collect();
                                        calls.sort_by_key(|(idx, _)| *idx);
                                        for (_, (id, name, arguments)) in calls {
                                            let tool_call_json = serde_json::json!({
                                                "id": id,
                                                "name": name,
                                                "arguments": serde_json::from_str::<serde_json::Value>(&arguments)
                                                    .unwrap_or(serde_json::Value::String(arguments.clone())),
                                            });
                                            let token = format!("__TOOL_CALL__{}", tool_call_json);
                                            pending_tokens.push_back(token);
                                        }
                                    }

                                    // Emit regular content tokens
                                    if let Some(content) = &choice.delta.content {
                                        if !content.is_empty() {
                                            if !ttft_recorded {
                                                ttft_recorded = true;
                                                if let Some(ref cb) = ttft_cb {
                                                    let ms = started_at
                                                        .elapsed()
                                                        .as_millis()
                                                        .min(u32::MAX as u128)
                                                        as u32;
                                                    cb(ms);
                                                }
                                            }
                                            return Some((
                                                Ok(content.clone()),
                                                (
                                                    stream,
                                                    buffer,
                                                    tool_calls_acc,
                                                    pending_tokens,
                                                    started_at,
                                                    ttft_recorded,
                                                    ttft_cb,
                                                ),
                                            ));
                                        }
                                    }
                                }
                            } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(data)
                            {
                                if let Some(err) = val.get("error") {
                                    let msg =
                                        err.get("message").and_then(|m| m.as_str()).unwrap_or(data);
                                    return Some((
                                        Err(ExecutionError::Interrupted(format!(
                                            "Stream API Error: {}",
                                            msg
                                        ))),
                                        (
                                            stream,
                                            buffer,
                                            tool_calls_acc,
                                            pending_tokens,
                                            started_at,
                                            ttft_recorded,
                                            ttft_cb,
                                        ),
                                    ));
                                }
                            }
                        }
                    }

                    // Need more data from the network (guarded by stream_idle_timeout)
                    let next_chunk = tokio::time::timeout(
                        Duration::from_secs(STREAM_IDLE_TIMEOUT_SECS),
                        stream.next(),
                    )
                    .await;
                    match next_chunk {
                        Err(_) => {
                            return Some((
                                Err(ExecutionError::Interrupted(format!(
                                    "Stream idle timeout after {}s",
                                    STREAM_IDLE_TIMEOUT_SECS
                                ))),
                                (
                                    stream,
                                    buffer,
                                    tool_calls_acc,
                                    pending_tokens,
                                    started_at,
                                    ttft_recorded,
                                    ttft_cb,
                                ),
                            ));
                        }
                        Ok(Some(Ok(chunk))) => {
                            buffer.extend_from_slice(&chunk);
                        }
                        Ok(Some(Err(e))) => {
                            return Some((
                                Err(ExecutionError::Interrupted(e.to_string())),
                                (
                                    stream,
                                    buffer,
                                    tool_calls_acc,
                                    pending_tokens,
                                    started_at,
                                    ttft_recorded,
                                    ttft_cb,
                                ),
                            ));
                        }
                        Ok(None) => {
                            // Stream ended — emit any remaining tool calls
                            if !tool_calls_acc.is_empty() {
                                let mut calls: Vec<(u32, (String, String, String))> =
                                    tool_calls_acc.drain().collect();
                                calls.sort_by_key(|(idx, _)| *idx);
                                for (_, (id, name, arguments)) in calls {
                                    let tool_call_json = serde_json::json!({
                                        "id": id,
                                        "name": name,
                                        "arguments": serde_json::from_str::<serde_json::Value>(&arguments)
                                            .unwrap_or(serde_json::Value::String(arguments.clone())),
                                    });
                                    let token = format!("__TOOL_CALL__{}", tool_call_json);
                                    pending_tokens.push_back(token);
                                }
                            }
                            // If we just pushed tokens, we need another iteration to yield them
                            if !pending_tokens.is_empty() {
                                continue;
                            }
                            return None; // Stream ended
                        }
                    }
                }
            },
        );

        Ok(Box::pin(crate::chal::SyncStream(parsed_stream)))
    }

    async fn get_health_status(&self) -> DriverStatus {
        DriverStatus {
            is_ready: true,
            vram_usage_bytes: 0,
            active_models: vec![self.model_id.clone()],
        }
    }

    async fn load_model(&mut self, model_id: &str) -> Result<(), SystemError> {
        self.model_id = model_id.to_string();
        Ok(())
    }
}

impl CloudProxyDriver {
    pub fn current_key_id(&self) -> Option<&str> {
        self.key_id.as_deref()
    }

    pub fn swap_api_key(
        &mut self,
        api_key: String,
        key_id: Option<String>,
        on_rate_limited: Option<Arc<dyn Fn(chrono::DateTime<chrono::Utc>) + Send + Sync>>,
    ) {
        self.api_key = api_key;
        self.key_id = key_id;
        self.on_rate_limited = on_rate_limited;
    }
}

pub fn is_local_network(api_url: &str) -> bool {
    let lower = api_url.to_lowercase();
    if lower.contains("localhost") || lower.contains("127.0.0.1") || lower.contains("[::1]") {
        return true;
    }
    if let Ok(parsed) = reqwest::Url::parse(api_url) {
        if let Some(host) = parsed.host_str() {
            let host_lower = host.to_lowercase();
            if host_lower == "localhost" || host_lower == "127.0.0.1" || host_lower == "::1" {
                return true;
            }
            if let Ok(ip) = host.parse::<std::net::IpAddr>() {
                match ip {
                    std::net::IpAddr::V4(ipv4) => {
                        let octets = ipv4.octets();
                        if ipv4.is_loopback()
                            || octets[0] == 10
                            || (octets[0] == 172 && octets[1] >= 16 && octets[1] <= 31)
                            || (octets[0] == 192 && octets[1] == 168)
                        {
                            return true;
                        }
                    }
                    std::net::IpAddr::V6(ipv6) => {
                        if ipv6.is_loopback() {
                            return true;
                        }
                    }
                }
            }
        }
    }
    if lower.contains("://192.168.") || lower.contains("://10.") {
        return true;
    }
    for i in 16..=31 {
        if lower.contains(&format!("://172.{}.", i)) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_gemini_quota_error_extracts_retry_delay() {
        let body = r#"{
            "error": {
                "code": 429,
                "status": "RESOURCE_EXHAUSTED",
                "message": "Quota exceeded",
                "details": [
                    {"@type": "type.googleapis.com/google.rpc.QuotaFailure"},
                    {"@type": "type.googleapis.com/google.rpc.RetryInfo",
                     "retryDelay": "23s"}
                ]
            }
        }"#;
        let (msg, secs) = CloudProxyDriver::parse_gemini_quota_error(
            body,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        )
        .expect("should recognise Gemini quota shape");
        assert_eq!(secs, 23);
        assert!(msg.contains("Gemini"));
        assert!(msg.contains("23"));
    }

    #[test]
    fn parse_gemini_quota_error_defaults_when_no_retry_info() {
        let body = r#"{
            "error": { "code": 429, "status": "RESOURCE_EXHAUSTED",
                       "message": "quota exhausted" }
        }"#;
        let (_, secs) = CloudProxyDriver::parse_gemini_quota_error(
            body,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        )
        .expect("recognised by status alone");
        assert_eq!(secs, 60);
    }

    #[test]
    fn parse_gemini_quota_error_returns_none_for_unrelated_body() {
        assert!(CloudProxyDriver::parse_gemini_quota_error(
            "not json",
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        )
        .is_none());
        assert!(CloudProxyDriver::parse_gemini_quota_error(
            r#"{"error":{"code":401,"status":"UNAUTHENTICATED"}}"#,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        )
        .is_none());
    }

    #[test]
    fn parse_gemini_quota_error_handles_fractional_seconds() {
        let body = r#"{
            "error": {
                "code": 429, "status": "RESOURCE_EXHAUSTED",
                "details": [
                    {"@type": "type.googleapis.com/google.rpc.RetryInfo",
                     "retryDelay": "1.7s"}
                ]
            }
        }"#;
        let (_, secs) = CloudProxyDriver::parse_gemini_quota_error(
            body,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        )
        .unwrap();
        assert_eq!(secs, 2); // ceil(1.7) = 2
    }

    #[test]
    fn parse_groq_quota_error_extracts_tpm_retry() {
        // The exact shape from the smoke test (TPM limit on llama-3.3-70b).
        let body = r#"{"error":{"message":"Rate limit reached for model `llama-3.3-70b-versatile` in organization `org_x` service tier `on_demand` on tokens per minute (TPM): Limit 12000, Used 11336, Requested 3836. Please try again in 15.86s. Need more tokens?","type":"tokens","code":"rate_limit_exceeded"}}"#;
        let (msg, secs) = CloudProxyDriver::parse_groq_quota_error(body)
            .expect("should recognise Groq TPM rate-limit");
        assert_eq!(secs, 16); // ceil(15.86)
        assert!(msg.contains("tokens por minuto"));
    }

    #[test]
    fn parse_groq_quota_error_none_for_other_body() {
        assert!(CloudProxyDriver::parse_groq_quota_error("not json").is_none());
        assert!(CloudProxyDriver::parse_groq_quota_error(
            r#"{"error":{"message":"invalid api key","code":"invalid_api_key"}}"#
        )
        .is_none());
    }

    #[test]
    fn parse_quota_error_dispatches_to_both_providers() {
        let gemini = r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"23s"}]}}"#;
        assert_eq!(CloudProxyDriver::parse_quota_error(gemini).unwrap().1, 23);
        let groq = r#"{"error":{"message":"Rate limit reached ... Please try again in 2.1s.","type":"tokens","code":"rate_limit_exceeded"}}"#;
        assert_eq!(CloudProxyDriver::parse_quota_error(groq).unwrap().1, 3);
    }

    #[test]
    fn extract_retry_after_secs_parses_hint() {
        assert_eq!(
            CloudProxyDriver::extract_retry_after_secs("Please try again in 15.86s. ok"),
            Some(16)
        );
        assert_eq!(
            CloudProxyDriver::extract_retry_after_secs("no hint here"),
            None
        );
    }

    #[test]
    fn test_is_local_network() {
        assert!(is_local_network(
            "http://localhost:11434/v1/chat/completions"
        ));
        assert!(is_local_network("https://127.0.0.1/v1"));
        assert!(is_local_network("http://[::1]:11434"));
        assert!(is_local_network("http://192.168.1.50:8000/v1"));
        assert!(is_local_network("http://10.0.0.5:11434"));
        assert!(is_local_network("https://172.20.15.4:8080/v1"));

        assert!(!is_local_network("https://api.openai.com/v1"));
        assert!(!is_local_network("https://openrouter.ai/api/v1"));
        assert!(!is_local_network(
            "https://generativelanguage.googleapis.com"
        ));
    }

    #[test]
    fn recommended_max_tokens_caps_openrouter_only() {
        use crate::chal::ChatRole;
        let msgs = vec![ChatMessage {
            role: ChatRole::User,
            content: Some("hola".into()),
            ..Default::default()
        }];
        assert_eq!(
            recommended_max_tokens_for_provider(
                "https://openrouter.ai/api/v1/chat/completions",
                &msgs,
                false
            ),
            Some(1024)
        );
        assert_eq!(
            recommended_max_tokens_for_provider(
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
                &msgs,
                true
            ),
            None
        );
        assert_eq!(
            recommended_max_tokens_for_provider(
                "https://api.groq.com/openai/v1/chat/completions",
                &msgs,
                false
            ),
            None
        );
        assert_eq!(
            parse_openrouter_affordable_tokens(
                "You requested up to 4096 tokens, but can only afford 1059. To increase..."
            ),
            Some(900)
        );
        assert_eq!(
            parse_openrouter_affordable_tokens(
                "Prompt tokens limit exceeded: 8554 > 5374. You requested up to 4096 tokens, but can only afford 1059."
            ),
            None
        );
    }

    #[test]
    fn decode_sse_lines_preserves_split_multibyte_utf8_chunks() {
        let mut buf: Vec<u8> = Vec::new();
        let line1 = "data: {\"choices\":[{\"delta\":{\"content\":\"¡Hola, mi señora! 🤔💛\"}}]}\n";
        let bytes = line1.as_bytes();
        // Split right in the middle of multi-byte UTF-8 sequence (ñ / 🤔 / 💛)
        let split_at = bytes
            .iter()
            .position(|&b| b >= 0xF0)
            .expect("emoji byte present")
            + 2;

        buf.extend_from_slice(&bytes[..split_at]);
        assert!(decode_next_sse_line_from_buf(&mut buf).is_none());

        buf.extend_from_slice(&bytes[split_at..]);
        let decoded = decode_next_sse_line_from_buf(&mut buf).expect("complete SSE line");
        assert!(decoded.contains("¡Hola, mi señora! 🤔💛"));
        assert!(buf.is_empty());
    }

    #[test]
    fn sanitize_gemini_tool_history_converts_only_for_gemini() {
        let msgs = vec![
            ChatMessage {
                role: crate::chal::ChatRole::Assistant,
                content: None,
                tool_calls: Some(vec![crate::chal::ToolCallRecord {
                    id: "call_1".to_string(),
                    type_: "function".to_string(),
                    function: crate::chal::FunctionCallRecord {
                        name: "list_files".to_string(),
                        arguments: "{}".to_string(),
                    },
                }]),
                ..Default::default()
            },
            ChatMessage {
                role: crate::chal::ChatRole::Tool,
                name: Some("list_files".to_string()),
                tool_call_id: Some("call_1".to_string()),
                content: Some("Cargo.toml".to_string()),
                ..Default::default()
            },
        ];

        let untouched =
            sanitize_gemini_tool_history("https://api.groq.com/openai/v1", msgs.clone());
        assert!(untouched[0].tool_calls.is_some());
        assert!(matches!(untouched[1].role, crate::chal::ChatRole::Tool));

        let sanitized = sanitize_gemini_tool_history(
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            msgs,
        );
        assert!(sanitized[0].tool_calls.is_none());
        assert!(sanitized[0]
            .content
            .as_deref()
            .unwrap_or_default()
            .contains("list_files"));
        assert!(matches!(sanitized[1].role, crate::chal::ChatRole::User));
        assert!(sanitized[1].tool_call_id.is_none());
    }

    #[test]
    fn parse_quota_error_for_url_attributes_openrouter_429_correctly() {
        let openrouter_body = r#"{"error":{"message":"Rate limit exceeded","code":429}}"#;
        let (msg, secs) = CloudProxyDriver::parse_quota_error_for_url(
            openrouter_body,
            "https://openrouter.ai/api/v1/chat/completions",
        )
        .expect("should parse OpenRouter 429");
        assert!(msg.contains("OpenRouter"), "got: {msg}");
        assert!(!msg.contains("Gemini"), "got: {msg}");
        assert_eq!(secs, 60);
    }

    #[test]
    fn enforce_groq_char_budget_truncates_utf8_tool_output_safely() {
        let big_tool_output = "áéíóúñ🤖".repeat(2500);
        assert!(big_tool_output.len() > 25_000);
        let mut msgs = vec![
            ChatMessage {
                role: crate::chal::ChatRole::System,
                content: Some("system prompt".to_string()),
                ..Default::default()
            },
            ChatMessage {
                role: crate::chal::ChatRole::Tool,
                name: Some("inspect_github_repo".to_string()),
                content: Some(big_tool_output),
                ..Default::default()
            },
        ];

        enforce_groq_char_budget(&mut msgs, 8_000);
        let total: usize = msgs
            .iter()
            .filter_map(|m| m.content.as_deref())
            .map(str::len)
            .sum();
        assert!(total <= 8_000, "total chars after truncation: {total}");
        assert_eq!(msgs[0].content.as_deref(), Some("system prompt"));
        assert!(msgs[1]
            .content
            .as_deref()
            .unwrap_or_default()
            .contains("[truncado por límite TPM de Groq]"));
    }

    #[test]
    fn ratelimit_headers_parser_reads_groq_style_headers() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "x-ratelimit-limit-tokens",
            reqwest::header::HeaderValue::from_static("7000"),
        );
        headers.insert(
            "x-ratelimit-remaining-tokens",
            reqwest::header::HeaderValue::from_static("800"),
        );
        headers.insert(
            "x-ratelimit-reset-tokens",
            reqwest::header::HeaderValue::from_static("9s"),
        );
        let parsed = crate::router::health::RateLimitHeaders::parse_from_reqwest(&headers)
            .expect("should parse Groq headers");
        assert!(parsed.is_near_exhaustion());
        assert_eq!(parsed.reset_after_secs, Some(9));
    }

    #[test]
    fn recommended_ttft_timeout_secs_tiers_models_correctly() {
        assert_eq!(
            recommended_ttft_timeout_secs("nvidia/nemotron:free", false, false),
            8
        );
        assert_eq!(
            recommended_ttft_timeout_secs("gemini-3.5-flash", true, false),
            8
        );
        assert_eq!(
            recommended_ttft_timeout_secs("deepseek-reasoner", false, true),
            25
        );
        assert_eq!(
            recommended_ttft_timeout_secs("gemini-3.5-flash", false, false),
            15
        );
    }
}
