//! Cognitive Router v3 — Phase 1: Per-Account Health Matrix, Failure Classification,
//! Proactive `x-ratelimit-*` Header Parsing, and Sliding-Window TPM Pre-Consumption.
//!
//! Strictly separates **account-scoped** failures (`429`, `402`, `401`, `limit: 0`)
//! from **infrastructure-scoped** failures (`5xx`, `TTFT timeout`), so Account A
//! running out of quota or balance never trips the provider-wide circuit breaker
//! and leaves Account B idle.

use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Effective billing/access tier detected for a single API key or CLI harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountTier {
    /// Confirmed free-only account, or downgraded after HTTP `402` / `limit: 0`.
    FreeOnly,
    /// Confirmed paid balance / credit > 0 (e.g., via OpenRouter `/api/v1/auth/key`).
    PaidWithCredit,
    /// Authenticated local CLI harness subscription (`claude`, `opencode`, `freebuff`).
    SubscriptionCli,
    /// Not yet probed; callers fall back to the static `ApiKeyEntry::is_free_tier` flag.
    #[default]
    Unknown,
}

/// Normalized failure taxonomy distinguishing account-level vs. infra-level faults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    /// Account/key hit RPM/RPD/TPM limit — rotate sibling `key_id` on same provider.
    AccountRateLimit429 { retry_after_secs: u64 },
    /// Account exhausted credits/balance (`402`) — downgrade key to `FreeOnly` and rotate.
    AccountDepleted402,
    /// Invalid or revoked API key (`401`/`403`) — isolate `key_id` for 30m.
    AccountInvalid401,
    /// Zero quota for this specific `(key_id, model_id)` (e.g. Gemini 4 on Free Tier).
    ModelQuotaZero,
    /// Model incompatibility (`400` modalities / tool-only model) — skip model globally.
    ModelIncompatible400,
    /// Upstream outage (`500`/`502`/`503`/`504`) — trip infra breaker, jump provider.
    UpstreamOutage5xx,
    /// First-token / HTTP timeout — penalize TTFT and jump provider.
    TtftTimeout,
    /// Request exceeded payload/TPM ceiling (`413`) — re-compact or pick bigger model.
    PayloadTooLarge413,
    /// Unclassified error.
    Other,
}

impl FailureClass {
    /// Classifies an upstream error string into a routing failure category.
    pub fn classify(err: &str) -> Self {
        let lc = err.to_ascii_lowercase();

        if lc.contains("limit: 0") || lc.contains("limit\": 0") || lc.contains("limit\":0") {
            return Self::ModelQuotaZero;
        }
        if lc.contains("402")
            || lc.contains("payment required")
            || lc.contains("insufficient credits")
            || lc.contains("can only afford")
            || lc.contains("prompt tokens limit exceeded")
        {
            return Self::AccountDepleted402;
        }
        if lc.contains("401")
            || lc.contains("unauthorized")
            || lc.contains("invalid api key")
            || lc.contains("api_key_invalid")
        {
            return Self::AccountInvalid401;
        }
        if lc.contains("413")
            || lc.contains("payload too large")
            || lc.contains("request too large")
            || lc.contains("tokens per minute") && lc.contains("limit")
        {
            return Self::PayloadTooLarge413;
        }
        if lc.contains("429")
            || lc.contains("rate-limit")
            || lc.contains("rate limit")
            || lc.contains("resource_exhausted")
            || lc.contains("too many requests")
        {
            let retry_after_secs = extract_retry_secs(&lc).unwrap_or(60);
            return Self::AccountRateLimit429 { retry_after_secs };
        }
        if lc.contains("timed out")
            || lc.contains("timeout")
            || lc.contains("ttft")
            || lc.contains("stream interrupted")
            || lc.contains("error decoding response body")
            || lc.contains("connection reset")
            || lc.contains("unexpected eof")
        {
            return Self::TtftTimeout;
        }
        if lc.contains("503")
            || lc.contains("502")
            || lc.contains("504")
            || lc.contains("500")
            || lc.contains("service unavailable")
            || lc.contains("overloaded")
            || lc.contains("high demand")
        {
            return Self::UpstreamOutage5xx;
        }
        if lc.contains("400")
            && (lc.contains("modalities")
                || lc.contains("toolcall model requires")
                || lc.contains("not a valid model"))
        {
            return Self::ModelIncompatible400;
        }
        Self::Other
    }

    /// Returns `true` only when the failure reflects provider/endpoint infrastructure
    /// health rather than an individual account/key quota or balance limit.
    pub fn trips_provider_circuit(self) -> bool {
        matches!(self, Self::UpstreamOutage5xx | Self::TtftTimeout)
    }
}

/// Extracts an integer retry hint in seconds from messages like `"reintentá en ~16s"`
/// or `"try again in 15.86s"`.
fn extract_retry_secs(lc: &str) -> Option<u64> {
    for marker in [
        "try again in ",
        "reintentá en ~",
        "reintentar en ~",
        "retry in ",
    ] {
        if let Some(idx) = lc.find(marker) {
            let tail = &lc[idx + marker.len()..];
            let num: String = tail
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(secs) = num.parse::<f64>() {
                return Some(secs.ceil().max(1.0) as u64);
            }
        }
    }
    None
}

/// Standard rate-limit telemetry extracted from HTTP response headers (`200 OK` or `429`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RateLimitHeaders {
    pub remaining_requests: Option<u32>,
    pub limit_requests: Option<u32>,
    pub remaining_tokens: Option<u64>,
    pub limit_tokens: Option<u64>,
    pub reset_after_secs: Option<u64>,
}

impl RateLimitHeaders {
    /// Parses OpenAI/Groq/Cerebras/Mistral/GitHub-style `x-ratelimit-*` and `retry-after` headers.
    pub fn parse_from_reqwest(headers: &HeaderMap) -> Option<Self> {
        let get_str = |name: &str| -> Option<&str> { headers.get(name)?.to_str().ok() };
        let parse_u32 = |name: &str| -> Option<u32> { get_str(name)?.trim().parse::<u32>().ok() };
        let parse_u64 = |name: &str| -> Option<u64> { get_str(name)?.trim().parse::<u64>().ok() };

        let remaining_requests = parse_u32("x-ratelimit-remaining-requests");
        let limit_requests = parse_u32("x-ratelimit-limit-requests");
        let remaining_tokens = parse_u64("x-ratelimit-remaining-tokens");
        let limit_tokens = parse_u64("x-ratelimit-limit-tokens");

        let reset_req = get_str("x-ratelimit-reset-requests").and_then(parse_duration_secs);
        let reset_tok = get_str("x-ratelimit-reset-tokens").and_then(parse_duration_secs);
        let retry_after = get_str("retry-after").and_then(parse_duration_secs);
        let reset_after_secs = retry_after.or(reset_tok).or(reset_req);

        let parsed = Self {
            remaining_requests,
            limit_requests,
            remaining_tokens,
            limit_tokens,
            reset_after_secs,
        };
        if parsed.remaining_requests.is_none()
            && parsed.limit_requests.is_none()
            && parsed.remaining_tokens.is_none()
            && parsed.limit_tokens.is_none()
            && parsed.reset_after_secs.is_none()
        {
            None
        } else {
            Some(parsed)
        }
    }

    /// Returns `true` when remaining capacity is critically low and the router
    /// should proactively switch away **before** triggering an HTTP `429`.
    pub fn is_near_exhaustion(&self) -> bool {
        if let Some(rem) = self.remaining_requests {
            if rem <= 1 {
                return true;
            }
        }
        if let (Some(rem), Some(limit)) = (self.remaining_tokens, self.limit_tokens) {
            if limit > 0 && rem.saturating_mul(100) / limit < 15 {
                return true;
            }
        }
        false
    }
}

/// Parses provider duration strings such as `"12s"`, `"1m30s"`, `"500ms"`, `"2h1m"`, or `"45"`.
pub fn parse_duration_secs(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Ok(plain) = s.parse::<f64>() {
        return Some(plain.ceil().max(1.0) as u64);
    }

    let mut total_ms: f64 = 0.0;
    let mut num_buf = String::new();
    let mut chars = s.chars().peekable();
    let mut matched_any = false;

    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num_buf.push(c);
            continue;
        }
        if num_buf.is_empty() {
            continue;
        }
        let val = num_buf.parse::<f64>().ok()?;
        num_buf.clear();
        matched_any = true;
        match c {
            'h' => total_ms += val * 3_600_000.0,
            'm' => {
                if chars.peek() == Some(&'s') {
                    let _ = chars.next();
                    total_ms += val;
                } else {
                    total_ms += val * 60_000.0;
                }
            }
            's' => total_ms += val * 1_000.0,
            _ => return None,
        }
    }
    if !num_buf.is_empty() {
        if let Ok(val) = num_buf.parse::<f64>() {
            total_ms += val * 1_000.0;
            matched_any = true;
        }
    }
    if matched_any && total_ms > 0.0 {
        Some((total_ms / 1000.0).ceil().max(1.0) as u64)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default)]
struct KeyHealthState {
    tiers: HashMap<String, AccountTier>,
    /// Key-scoped cooldown expiry (`401`/`402`).
    key_cooldowns: HashMap<String, Instant>,
    /// `(key_id, model_id)` cooldown expiry (`429`, `limit: 0`, proactive headers).
    key_model_cooldowns: HashMap<(String, String), Instant>,
    /// Consecutive failures per `(key_id, model_id)` for exponential outlier ejection.
    consecutive_failures: HashMap<(String, String), u32>,
    /// Sliding 60s token pre-consumption buckets per `(key_id, model_id)`.
    tpm_windows: HashMap<(String, String), VecDeque<(Instant, u64)>>,
    /// Active in-flight request count per `key_id` (Peak EWMA load awareness).
    in_flight: HashMap<String, usize>,
}

/// Immutable, lock-free snapshot consumed by `CognitiveRouter::decide_inner`.
#[derive(Debug, Clone)]
pub struct HealthSnapshot {
    now: Instant,
    tiers: HashMap<String, AccountTier>,
    key_cooldowns: HashMap<String, Instant>,
    key_model_cooldowns: HashMap<(String, String), Instant>,
    tpm_used_last_min: HashMap<(String, String), u64>,
    in_flight: HashMap<String, usize>,
}

impl HealthSnapshot {
    /// Returns `true` when neither the key itself nor the `(key_id, model_id)` pair
    /// is currently in cooldown.
    pub fn is_key_model_healthy(&self, key_id: &str, model_id: &str) -> bool {
        if let Some(until) = self.key_cooldowns.get(key_id) {
            if *until > self.now {
                return false;
            }
        }
        if let Some(until) = self
            .key_model_cooldowns
            .get(&(key_id.to_string(), model_id.to_string()))
        {
            if *until > self.now {
                return false;
            }
        }
        true
    }

    /// Returns effective tier override for `key_id`, if known.
    pub fn account_tier(&self, key_id: &str) -> AccountTier {
        self.tiers
            .get(key_id)
            .copied()
            .unwrap_or(AccountTier::Unknown)
    }

    /// Determines whether `key_id` is allowed to serve paid-only models, honoring
    /// runtime probes/downgrades (`402` → `FreeOnly`) over the static flag.
    pub fn is_key_paid_eligible(&self, key_id: &str, static_is_free_tier: bool) -> bool {
        match self.account_tier(key_id) {
            AccountTier::FreeOnly => false,
            AccountTier::PaidWithCredit | AccountTier::SubscriptionCli => true,
            AccountTier::Unknown => !static_is_free_tier,
        }
    }

    /// Number of currently active in-flight requests for `key_id`.
    pub fn in_flight(&self, key_id: &str) -> usize {
        self.in_flight.get(key_id).copied().unwrap_or(0)
    }

    /// Pre-consumed + observed tokens in the last 60s for `(key_id, model_id)`.
    pub fn tpm_used(&self, key_id: &str, model_id: &str) -> u64 {
        self.tpm_used_last_min
            .get(&(key_id.to_string(), model_id.to_string()))
            .copied()
            .unwrap_or(0)
    }
}

/// Thread-safe per-account health matrix for Cognitive Router v3.
#[derive(Debug, Clone, Default)]
pub struct KeyHealthMatrix {
    inner: Arc<RwLock<KeyHealthState>>,
}

impl KeyHealthMatrix {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a classified failure. Returns `true` ONLY when the failure should
    /// also increment the provider-wide infrastructure circuit breaker.
    pub async fn record_failure(
        &self,
        key_id: Option<&str>,
        _provider: &str,
        model_id: &str,
        class: FailureClass,
    ) -> bool {
        let now = Instant::now();
        if let Some(kid) = key_id {
            let mut state = self.inner.write().await;
            let pair = (kid.to_string(), model_id.to_string());
            let consec = state.consecutive_failures.entry(pair.clone()).or_insert(0);
            *consec = consec.saturating_add(1);
            let streak = *consec;

            match class {
                FailureClass::AccountRateLimit429 { retry_after_secs } => {
                    let mult = 1u64
                        .checked_shl(streak.saturating_sub(1).min(4))
                        .unwrap_or(16);
                    let secs = retry_after_secs.saturating_mul(mult).min(900);
                    let until = now + Duration::from_secs(secs);
                    state.key_model_cooldowns.insert(pair, until);
                }
                FailureClass::AccountDepleted402 => {
                    state.tiers.insert(kid.to_string(), AccountTier::FreeOnly);
                }
                FailureClass::AccountInvalid401 => {
                    state
                        .key_cooldowns
                        .insert(kid.to_string(), now + Duration::from_secs(1800));
                }
                FailureClass::ModelQuotaZero => {
                    state
                        .key_model_cooldowns
                        .insert(pair, now + Duration::from_secs(86_400));
                }
                FailureClass::ModelIncompatible400 => {
                    state
                        .key_model_cooldowns
                        .insert(pair, now + Duration::from_secs(3600));
                }
                FailureClass::UpstreamOutage5xx | FailureClass::TtftTimeout => {
                    let mult = 1u64
                        .checked_shl(streak.saturating_sub(1).min(4))
                        .unwrap_or(16);
                    let secs = 180u64.saturating_mul(mult).min(1800);
                    state
                        .key_model_cooldowns
                        .insert(pair, now + Duration::from_secs(secs));
                }
                FailureClass::PayloadTooLarge413 | FailureClass::Other => {}
            }
        }
        class.trips_provider_circuit()
    }

    /// Resets the consecutive failure counter for `(key_id, model_id)` after a success.
    pub async fn record_success(&self, key_id: Option<&str>, model_id: &str) {
        if let Some(kid) = key_id {
            let mut state = self.inner.write().await;
            let pair = (kid.to_string(), model_id.to_string());
            state.consecutive_failures.remove(&pair);
            state.key_model_cooldowns.remove(&pair);
        }
    }

    /// Feeds proactive `x-ratelimit-*` headers from an upstream response into the
    /// health matrix so near-exhausted accounts cool down **before** returning `429`.
    pub async fn record_ratelimit_headers(
        &self,
        key_id: &str,
        model_id: &str,
        headers: &RateLimitHeaders,
    ) {
        if !headers.is_near_exhaustion() {
            return;
        }
        let cooldown_secs = headers.reset_after_secs.unwrap_or(15).clamp(2, 300);
        let until = Instant::now() + Duration::from_secs(cooldown_secs);
        let mut state = self.inner.write().await;
        state
            .key_model_cooldowns
            .insert((key_id.to_string(), model_id.to_string()), until);
    }

    /// Sets the detected tier for an API key (e.g. from OpenRouter `/api/v1/auth/key`).
    pub async fn set_account_tier(&self, key_id: &str, tier: AccountTier) {
        let mut state = self.inner.write().await;
        state.tiers.insert(key_id.to_string(), tier);
    }

    /// Returns the detected tier for `key_id`, or `AccountTier::Unknown`.
    pub async fn account_tier(&self, key_id: &str) -> AccountTier {
        let state = self.inner.read().await;
        state
            .tiers
            .get(key_id)
            .copied()
            .unwrap_or(AccountTier::Unknown)
    }

    /// Reserves `tokens` in the sliding 60-second TPM bucket for `(key_id, model_id)`.
    pub async fn reserve_tpm_tokens(&self, key_id: &str, model_id: &str, tokens: u64) {
        if tokens == 0 {
            return;
        }
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
        let mut state = self.inner.write().await;
        let q = state
            .tpm_windows
            .entry((key_id.to_string(), model_id.to_string()))
            .or_default();
        while q.front().is_some_and(|(t, _)| *t < cutoff) {
            q.pop_front();
        }
        q.push_back((now, tokens));
    }

    /// Returns total tokens consumed/reserved in the last 60s for `(key_id, model_id)`.
    pub async fn tpm_used_last_minute(&self, key_id: &str, model_id: &str) -> u64 {
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
        let state = self.inner.read().await;
        state
            .tpm_windows
            .get(&(key_id.to_string(), model_id.to_string()))
            .map(|q| {
                q.iter()
                    .filter(|(t, _)| *t >= cutoff)
                    .map(|(_, tok)| *tok)
                    .sum()
            })
            .unwrap_or(0)
    }

    pub async fn inc_in_flight(&self, key_id: &str) {
        let mut state = self.inner.write().await;
        *state.in_flight.entry(key_id.to_string()).or_insert(0) += 1;
    }

    pub async fn dec_in_flight(&self, key_id: &str) {
        let mut state = self.inner.write().await;
        if let Some(count) = state.in_flight.get_mut(key_id) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                state.in_flight.remove(key_id);
            }
        }
    }

    /// Takes a single point-in-time snapshot under one read lock for lock-free scoring.
    pub async fn snapshot(&self) -> HealthSnapshot {
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
        let state = self.inner.read().await;
        let tpm_used_last_min = state
            .tpm_windows
            .iter()
            .filter_map(|(k, q)| {
                let sum: u64 = q
                    .iter()
                    .filter(|(t, _)| *t >= cutoff)
                    .map(|(_, tok)| *tok)
                    .sum();
                if sum > 0 {
                    Some((k.clone(), sum))
                } else {
                    None
                }
            })
            .collect();

        HealthSnapshot {
            now,
            tiers: state.tiers.clone(),
            key_cooldowns: state.key_cooldowns.clone(),
            key_model_cooldowns: state.key_model_cooldowns.clone(),
            tpm_used_last_min,
            in_flight: state.in_flight.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[tokio::test]
    async fn account_a_429_does_not_block_account_b() {
        let matrix = KeyHealthMatrix::new();
        let trip = matrix
            .record_failure(
                Some("key-a"),
                "openrouter",
                "nvidia/nemotron:free",
                FailureClass::AccountRateLimit429 {
                    retry_after_secs: 60,
                },
            )
            .await;
        assert!(!trip, "429 must not trip provider-wide circuit breaker");

        let snap = matrix.snapshot().await;
        assert!(!snap.is_key_model_healthy("key-a", "nvidia/nemotron:free"));
        assert!(snap.is_key_model_healthy("key-b", "nvidia/nemotron:free"));
    }

    #[tokio::test]
    async fn account_a_402_downgrades_to_free_only_without_affecting_account_b() {
        let matrix = KeyHealthMatrix::new();
        matrix
            .set_account_tier("key-a", AccountTier::PaidWithCredit)
            .await;
        matrix
            .set_account_tier("key-b", AccountTier::PaidWithCredit)
            .await;

        let trip = matrix
            .record_failure(
                Some("key-a"),
                "openrouter",
                "anthropic/claude-sonnet-4-6",
                FailureClass::AccountDepleted402,
            )
            .await;
        assert!(!trip, "402 must not trip provider-wide circuit breaker");

        let snap = matrix.snapshot().await;
        assert_eq!(snap.account_tier("key-a"), AccountTier::FreeOnly);
        assert!(!snap.is_key_paid_eligible("key-a", false));
        assert_eq!(snap.account_tier("key-b"), AccountTier::PaidWithCredit);
        assert!(snap.is_key_paid_eligible("key-b", true));
    }

    #[tokio::test]
    async fn proactive_ratelimit_headers_trigger_soft_cooldown_before_429() {
        let matrix = KeyHealthMatrix::new();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-ratelimit-remaining-requests",
            HeaderValue::from_static("1"),
        );
        headers.insert(
            "x-ratelimit-reset-requests",
            HeaderValue::from_static("12s"),
        );
        let parsed = RateLimitHeaders::parse_from_reqwest(&headers).expect("headers parsed");
        assert!(parsed.is_near_exhaustion());
        assert_eq!(parsed.reset_after_secs, Some(12));

        matrix
            .record_ratelimit_headers("groq-1", "qwen/qwen3.8-27b", &parsed)
            .await;
        let snap = matrix.snapshot().await;
        assert!(!snap.is_key_model_healthy("groq-1", "qwen/qwen3.8-27b"));
        assert!(snap.is_key_model_healthy("groq-2", "qwen/qwen3.8-27b"));
    }

    #[tokio::test]
    async fn tpm_sliding_window_tracks_preconsumption() {
        let matrix = KeyHealthMatrix::new();
        matrix
            .reserve_tpm_tokens("groq-1", "qwen/qwen3.8-27b", 3_000)
            .await;
        matrix
            .reserve_tpm_tokens("groq-1", "qwen/qwen3.8-27b", 2_500)
            .await;
        assert_eq!(
            matrix
                .tpm_used_last_minute("groq-1", "qwen/qwen3.8-27b")
                .await,
            5_500
        );
        assert_eq!(
            matrix
                .tpm_used_last_minute("groq-2", "qwen/qwen3.8-27b")
                .await,
            0
        );
    }

    #[test]
    fn failure_class_distinguishes_account_vs_infra_errors() {
        assert!(matches!(
            FailureClass::classify("Cloud API Error 429 Too Many Requests: try again in 15.2s"),
            FailureClass::AccountRateLimit429 {
                retry_after_secs: 16
            }
        ));
        assert_eq!(
            FailureClass::classify("429 RESOURCE_EXHAUSTED limit: 0"),
            FailureClass::ModelQuotaZero
        );
        assert_eq!(
            FailureClass::classify("402 Payment Required: can only afford 100"),
            FailureClass::AccountDepleted402
        );
        assert_eq!(
            FailureClass::classify("401 Unauthorized: invalid api key"),
            FailureClass::AccountInvalid401
        );
        assert!(!FailureClass::AccountDepleted402.trips_provider_circuit());
        assert!(FailureClass::UpstreamOutage5xx.trips_provider_circuit());
        assert!(FailureClass::TtftTimeout.trips_provider_circuit());
    }

    #[test]
    fn parse_duration_secs_handles_groq_and_standard_formats() {
        assert_eq!(parse_duration_secs("12s"), Some(12));
        assert_eq!(parse_duration_secs("500ms"), Some(1));
        assert_eq!(parse_duration_secs("1m30s"), Some(90));
        assert_eq!(parse_duration_secs("2m5.2s"), Some(126));
        assert_eq!(parse_duration_secs("45"), Some(45));
        assert_eq!(parse_duration_secs(""), None);
    }

    #[tokio::test]
    async fn stream_interrupted_ejects_flaky_model_on_key() {
        let err = "Hardware Failure: Stream Interrupted: error decoding response body";
        let class = FailureClass::classify(err);
        assert_eq!(class, FailureClass::TtftTimeout);

        let matrix = KeyHealthMatrix::new();
        matrix
            .record_failure(
                Some("or-1"),
                "openrouter",
                "nvidia/nemotron-3.5-lightning:free",
                class,
            )
            .await;
        let snap = matrix.snapshot().await;
        assert!(!snap.is_key_model_healthy("or-1", "nvidia/nemotron-3.5-lightning:free"));
        assert!(snap.is_key_model_healthy("or-1", "openai/gpt-oss-20b"));
    }
}
