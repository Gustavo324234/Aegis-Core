use crate::pcb::TaskType;
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Tracks per-model request counts within a sliding 60-second window (RPM)
/// and a daily window (RPD). Used by CognitiveRouter to enforce free-tier
/// rate limits proactively, before Google returns a 429.
pub struct ModelUsageTracker {
    minute_window: Arc<RwLock<HashMap<String, VecDeque<Instant>>>>,
    daily_counts: Arc<RwLock<HashMap<String, (u32, NaiveDate)>>>,
    latency_samples: Arc<RwLock<HashMap<String, VecDeque<u32>>>>,
    /// Router v3 Phase 2 (CORE-514): Time-to-First-Token samples (ms) recorded
    /// ONLY on successful streams — never on errors (Finagle/Envoy fast-failure rule).
    ttft_samples: Arc<RwLock<HashMap<String, VecDeque<u32>>>>,
    error_window: Arc<RwLock<HashMap<String, VecDeque<Instant>>>>,
    /// CORE-FIX: per-model success/failure counts since process start.
    /// Reset never — accumulated over the lifetime of the router.
    outcomes: Arc<RwLock<HashMap<String, ModelOutcomes>>>,
    /// CORE-FIX: circuit breaker — recent failures per provider (not per model).
    /// If a provider as a whole is failing, no point trying its individual models.
    provider_failures: Arc<RwLock<HashMap<String, VecDeque<Instant>>>>,
    /// CORE-FIX (D): per-model "returned 200 OK but zero content tokens" tracker.
    /// Some providers (notably ollama_cloud serving 671B models) silently return
    /// nothing instead of erroring; we treat that as an implicit failure and
    /// trip a per-model circuit so the router stops picking that model.
    empty_responses: Arc<RwLock<HashMap<String, VecDeque<Instant>>>>,
    /// CORE-FIX (F): per-model HARD-unavailable tracker. Unlike empty_responses
    /// (transient, needs 2 hits to trip), this trips the circuit on the FIRST
    /// deterministic failure: HTTP 401 (key/model not authorized) or a Gemini
    /// 429 with `limit: 0` (the model isn't on the key's tier at all). These
    /// never succeed on retry, so re-picking the same model every request just
    /// burns time and keys. One hit → skip the model for 5 minutes.
    model_unavailable: Arc<RwLock<HashMap<String, VecDeque<Instant>>>>,
    /// CORE-324: last half-open probe per provider. While a provider circuit
    /// is open but its failures have gone quiet, one candidate is allowed
    /// through as a canary every few seconds instead of blocking all traffic
    /// until the window slides.
    half_open_probes: Arc<RwLock<HashMap<String, Instant>>>,
    /// CORE-322: set whenever durable state (daily counts / outcomes) changes,
    /// consumed by the persistence loop so it only writes when needed.
    dirty: AtomicBool,
    /// Observable resilience counters (no counterfactual estimates).
    rate_limits_absorbed: AtomicU64,
    failures_absorbed: AtomicU64,
    failover_rotations: AtomicU64,
    free_turns_completed: AtomicU64,
    paid_turns_completed: AtomicU64,
    /// Explicit user feedback counters (`👍` / `👎`) for trace-driven routing.
    user_thumbs_up: AtomicU64,
    user_thumbs_down: AtomicU64,
}

/// Observable resilience metrics exposed via `/api/router/stats` and the
/// Router Inspector. Every field counts events that actually occurred.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct ResilienceMetrics {
    pub rate_limits_absorbed: u64,
    pub failures_absorbed: u64,
    pub failover_rotations: u64,
    pub free_turns_completed: u64,
    pub paid_turns_completed: u64,
    pub free_share_pct: Option<f64>,
    #[serde(default)]
    pub user_thumbs_up: u64,
    #[serde(default)]
    pub user_thumbs_down: u64,
}

/// EWMA (α = 0.3) over a sample window, oldest → newest. None when empty.
fn ewma_ms(samples: &VecDeque<u32>) -> Option<u32> {
    const ALPHA: f64 = 0.3;
    let mut ewma: Option<f64> = None;
    for &v in samples.iter() {
        ewma = Some(match ewma {
            Some(prev) => ALPHA * v as f64 + (1.0 - ALPHA) * prev,
            None => v as f64,
        });
    }
    ewma.map(|v| v.round() as u32)
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct ModelOutcomes {
    pub successes: u64,
    pub failures: u64,
}

/// CORE-322: durable subset of the tracker state. The sliding minute/error
/// windows are intentionally ephemeral, but losing the daily counters on
/// restart meant the router could blow a free tier's RPD right after boot,
/// and losing outcomes reset the observed-reliability signal to zero.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct TrackerSnapshot {
    pub daily_counts: HashMap<String, (u32, NaiveDate)>,
    pub outcomes: HashMap<String, ModelOutcomes>,
}

impl ModelOutcomes {
    pub fn success_rate(&self) -> Option<f64> {
        let total = self.successes + self.failures;
        if total == 0 {
            None
        } else {
            Some(self.successes as f64 / total as f64)
        }
    }
}

impl Default for ModelUsageTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelUsageTracker {
    pub fn new() -> Self {
        Self {
            minute_window: Arc::new(RwLock::new(HashMap::new())),
            daily_counts: Arc::new(RwLock::new(HashMap::new())),
            latency_samples: Arc::new(RwLock::new(HashMap::new())),
            ttft_samples: Arc::new(RwLock::new(HashMap::new())),
            error_window: Arc::new(RwLock::new(HashMap::new())),
            outcomes: Arc::new(RwLock::new(HashMap::new())),
            provider_failures: Arc::new(RwLock::new(HashMap::new())),
            empty_responses: Arc::new(RwLock::new(HashMap::new())),
            model_unavailable: Arc::new(RwLock::new(HashMap::new())),
            half_open_probes: Arc::new(RwLock::new(HashMap::new())),
            dirty: AtomicBool::new(false),
            rate_limits_absorbed: AtomicU64::new(0),
            failures_absorbed: AtomicU64::new(0),
            failover_rotations: AtomicU64::new(0),
            free_turns_completed: AtomicU64::new(0),
            paid_turns_completed: AtomicU64::new(0),
            user_thumbs_up: AtomicU64::new(0),
            user_thumbs_down: AtomicU64::new(0),
        }
    }

    /// Record an observed failure absorbed by the router (distinguishing HTTP 429).
    pub fn record_classified_failure_metric(&self, is_rate_limit: bool) {
        if is_rate_limit {
            self.rate_limits_absorbed.fetch_add(1, Ordering::Relaxed);
        } else {
            self.failures_absorbed.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record a completed failover rotation to an alternate key/model/provider.
    pub fn record_failover_rotation(&self) {
        self.failover_rotations.fetch_add(1, Ordering::Relaxed);
    }

    /// Record a completed turn broken down by free/local vs paid routing.
    pub fn record_turn_completed(&self, is_free_or_local: bool) {
        if is_free_or_local {
            self.free_turns_completed.fetch_add(1, Ordering::Relaxed);
        } else {
            self.paid_turns_completed.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Record explicit user feedback (`👍` / `👎`) for a `(model, task)` pair.
    /// Thumbs-down penalizes only that model in the 5-minute scoring window and
    /// task outcomes without tripping the provider-wide circuit breaker.
    pub async fn record_user_feedback(&self, model_id: &str, task: TaskType, helpful: bool) {
        if helpful {
            self.user_thumbs_up.fetch_add(1, Ordering::Relaxed);
            self.record_success_for_task(model_id, task).await;
        } else {
            self.user_thumbs_down.fetch_add(1, Ordering::Relaxed);
            self.record_model_failure_for_task(model_id, task).await;
        }
    }

    /// Return snapshot of observable resilience metrics.
    pub fn resilience_metrics(&self) -> ResilienceMetrics {
        let free = self.free_turns_completed.load(Ordering::Relaxed);
        let paid = self.paid_turns_completed.load(Ordering::Relaxed);
        let total = free + paid;
        let free_share_pct = if total == 0 {
            None
        } else {
            Some(((free as f64 / total as f64) * 1000.0).round() / 10.0)
        };
        ResilienceMetrics {
            rate_limits_absorbed: self.rate_limits_absorbed.load(Ordering::Relaxed),
            failures_absorbed: self.failures_absorbed.load(Ordering::Relaxed),
            failover_rotations: self.failover_rotations.load(Ordering::Relaxed),
            free_turns_completed: free,
            paid_turns_completed: paid,
            free_share_pct,
            user_thumbs_up: self.user_thumbs_up.load(Ordering::Relaxed),
            user_thumbs_down: self.user_thumbs_down.load(Ordering::Relaxed),
        }
    }

    // ─── CORE-322: persistence of durable state ──────────────────────────

    /// Whether durable state changed since the last `take_dirty()`. Clears
    /// the flag — the persistence loop calls this once per tick.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::Relaxed)
    }

    /// Serializable copy of the durable state (daily counters + outcomes).
    pub async fn snapshot(&self) -> TrackerSnapshot {
        TrackerSnapshot {
            daily_counts: self.daily_counts.read().await.clone(),
            outcomes: self.outcomes.read().await.clone(),
        }
    }

    /// Restore a snapshot at boot. Daily counters are only honoured for
    /// today's date (a snapshot from yesterday must not throttle today);
    /// outcomes are merged additively so a restore never loses in-memory
    /// counts recorded before it ran.
    pub async fn restore(&self, snap: TrackerSnapshot) {
        let today = Local::now().date_naive();
        {
            let mut map = self.daily_counts.write().await;
            for (model, (count, date)) in snap.daily_counts {
                if date == today {
                    let entry = map.entry(model).or_insert((0, today));
                    if entry.1 == today {
                        entry.0 += count;
                    } else {
                        *entry = (count, today);
                    }
                }
            }
        }
        {
            let mut map = self.outcomes.write().await;
            for (model, o) in snap.outcomes {
                let entry = map.entry(model).or_default();
                entry.successes += o.successes;
                entry.failures += o.failures;
            }
        }
    }

    /// Call this when a routing decision is made for a model with a free-tier key.
    pub async fn record_request(&self, model_id: &str) {
        let now = Instant::now();
        let today = Local::now().date_naive();

        {
            let mut map = self.minute_window.write().await;
            let queue = map.entry(model_id.to_string()).or_default();
            let cutoff = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
            while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
                queue.pop_front();
            }
            queue.push_back(now);
        }

        {
            let mut map = self.daily_counts.write().await;
            let entry = map.entry(model_id.to_string()).or_insert((0, today));
            if entry.1 != today {
                *entry = (1, today);
            } else {
                entry.0 += 1;
            }
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    async fn requests_last_minute(&self, model_id: &str) -> u32 {
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
        let mut map = self.minute_window.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
            queue.pop_front();
        }
        queue.len() as u32
    }

    async fn requests_today(&self, model_id: &str) -> u32 {
        let today = Local::now().date_naive();
        let map = self.daily_counts.read().await;
        match map.get(model_id) {
            Some((count, date)) if *date == today => *count,
            _ => 0,
        }
    }

    /// Returns a capacity factor in [0.0, 1.0]:
    /// - 1.0 → no usage or no configured limits
    /// - 0.0 → fully exhausted (requests >= limit)
    /// - intermediate → approaching limit; router penalises the score proportionally
    ///
    /// Only meaningful for free-tier keys — callers that hold a paid key should ignore this.
    pub async fn capacity_factor(
        &self,
        model_id: &str,
        free_tier_rpm: Option<u32>,
        free_tier_rpd: Option<u32>,
    ) -> f64 {
        let mut factor = 1.0_f64;

        if let Some(rpm) = free_tier_rpm {
            if rpm > 0 {
                let used = self.requests_last_minute(model_id).await as f64;
                factor = factor.min((1.0 - used / rpm as f64).max(0.0));
            }
        }

        if let Some(rpd) = free_tier_rpd {
            if rpd > 0 {
                let used = self.requests_today(model_id).await as f64;
                factor = factor.min((1.0 - used / rpd as f64).max(0.0));
            }
        }

        factor
    }

    /// Registers the observed round-trip latency (ms) after a completed request.
    pub async fn record_latency(&self, model_id: &str, latency_ms: u32) {
        let mut map = self.latency_samples.write().await;
        let samples = map.entry(model_id.to_string()).or_default();
        if samples.len() >= 20 {
            samples.pop_front();
        }
        samples.push_back(latency_ms);
    }

    /// Registers observed Time-to-First-Token (ms) for a **successful** stream.
    /// Zero values are ignored so synthetic failures never poison Peak EWMA.
    pub async fn record_ttft_ms(&self, model_id: &str, ttft_ms: u32) {
        if ttft_ms == 0 {
            return;
        }
        let mut map = self.ttft_samples.write().await;
        let samples = map.entry(model_id.to_string()).or_default();
        if samples.len() >= 20 {
            samples.pop_front();
        }
        samples.push_back(ttft_ms);
    }

    /// Returns the EWMA Time-to-First-Token estimate (ms), or None if no samples exist.
    pub async fn observed_ttft_ms(&self, model_id: &str) -> Option<u32> {
        let map = self.ttft_samples.read().await;
        ewma_ms(map.get(model_id)?)
    }

    /// Records a provider error to temporarily penalise the model in scoring.
    pub async fn record_error(&self, model_id: &str) {
        let now = Instant::now();
        let mut map = self.error_window.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        let cutoff = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
            queue.pop_front();
        }
        queue.push_back(now);
    }

    /// Returns the observed latency estimate, or None if no samples exist yet.
    /// CORE-324: EWMA (α = 0.3, newest weighted highest) instead of a plain
    /// mean — reacts to a degrading provider within a few samples while a
    /// single outlier only nudges the estimate.
    pub async fn observed_latency_ms(&self, model_id: &str) -> Option<u32> {
        let map = self.latency_samples.read().await;
        ewma_ms(map.get(model_id)?)
    }

    /// Returns the number of errors recorded in the last 5 minutes.
    pub async fn recent_errors(&self, model_id: &str) -> u32 {
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        let mut map = self.error_window.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
            queue.pop_front();
        }
        queue.len() as u32
    }

    // ─── CORE-FIX: D2 — per-model success/failure outcome tracking ───────

    /// Increment the success counter for a model.
    pub async fn record_success(&self, model_id: &str) {
        let mut map = self.outcomes.write().await;
        map.entry(model_id.to_string()).or_default().successes += 1;
        self.dirty.store(true, Ordering::Relaxed);
    }

    // ─── CORE-328: task-aware outcomes ───────────────────────────────────
    //
    // The reliability signal (CORE-320) was global per model, but a model
    // can be rock-solid at Chat while consistently failing tool-heavy Code
    // turns. Recording a second outcome entry under a composite key lets
    // the scorer prefer the task-specific signal when it has enough
    // samples. Composite entries live in the same `outcomes` map, so they
    // persist through TrackerSnapshot (CORE-322) and show up in /stats
    // with a self-describing key.

    /// Composite outcomes key for a (model, task) pair.
    pub fn task_outcome_key(model_id: &str, task: TaskType) -> String {
        format!("{}::task::{:?}", model_id, task)
    }

    /// Success for both the global and the (model, task) outcome entries.
    pub async fn record_success_for_task(&self, model_id: &str, task: TaskType) {
        {
            let mut map = self.outcomes.write().await;
            map.entry(model_id.to_string()).or_default().successes += 1;
            map.entry(Self::task_outcome_key(model_id, task))
                .or_default()
                .successes += 1;
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Failure for both the global and the (model, task) outcome entries —
    /// delegates to `record_failure` for the scoring window and provider
    /// circuit, then tallies the composite entry.
    pub async fn record_failure_for_task(&self, model_id: &str, provider: &str, task: TaskType) {
        self.record_failure(model_id, provider).await;
        let mut map = self.outcomes.write().await;
        map.entry(Self::task_outcome_key(model_id, task))
            .or_default()
            .failures += 1;
    }

    /// Model-scoped failure (e.g. 402 credits / 404 deprecated model / empty
    /// stream on a single model): feeds the per-model error window and task
    /// outcomes WITHOUT tripping the provider-wide circuit breaker so sibling
    /// models on the same provider (like OpenRouter `:free`) stay available.
    pub async fn record_model_failure_for_task(&self, model_id: &str, task: TaskType) {
        self.record_error(model_id).await;
        {
            let mut map = self.outcomes.write().await;
            map.entry(model_id.to_string()).or_default().failures += 1;
            map.entry(Self::task_outcome_key(model_id, task))
                .or_default()
                .failures += 1;
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Increment the failure counter for a model and tally a provider-level
    /// failure for the circuit breaker.
    pub async fn record_failure(&self, model_id: &str, provider: &str) {
        // A failure is also a scoring signal: feed the per-model error window so
        // CognitiveRouter::compute_score deprioritises a model that just failed
        // for the next 5 minutes. Without this the `error_penalty` term was dead
        // — nothing fed the window — so a rate-limited model (e.g. groq's 12k-TPM
        // free tier, which a single agent turn blows past) kept winning the top
        // score and 429-ing again on every fresh turn instead of yielding to a
        // sibling with headroom.
        self.record_error(model_id).await;
        {
            let mut map = self.outcomes.write().await;
            map.entry(model_id.to_string()).or_default().failures += 1;
        }
        self.dirty.store(true, Ordering::Relaxed);
        // Also count this against the provider — feeds the circuit breaker.
        let now = Instant::now();
        let mut pf = self.provider_failures.write().await;
        let queue = pf.entry(provider.to_string()).or_default();
        // Keep last 5 minutes (300s) of failures to track exponential backoff.
        let cutoff = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
            queue.pop_front();
        }
        queue.push_back(now);
    }

    /// Snapshot of outcomes for a model. None if no requests recorded yet.
    pub async fn outcomes_for(&self, model_id: &str) -> Option<ModelOutcomes> {
        self.outcomes.read().await.get(model_id).copied()
    }

    /// Full snapshot of all model outcomes — for /stats or telemetry endpoints.
    pub async fn all_outcomes(&self) -> HashMap<String, ModelOutcomes> {
        self.outcomes.read().await.clone()
    }

    /// CORE-322: observed latency estimate per model (same EWMA the scorer
    /// uses) — for /stats.
    pub async fn all_observed_latencies(&self) -> HashMap<String, u32> {
        let map = self.latency_samples.read().await;
        map.iter()
            .filter_map(|(model, samples)| ewma_ms(samples).map(|v| (model.clone(), v)))
            .collect()
    }

    /// CORE-322: providers whose circuit is currently open, with the seconds
    /// remaining until it closes — for /stats and UI countdowns.
    pub async fn open_provider_circuits(&self) -> HashMap<String, u64> {
        let providers: Vec<String> = {
            let pf = self.provider_failures.read().await;
            pf.keys().cloned().collect()
        };
        let mut open = HashMap::new();
        for provider in providers {
            if self.is_provider_circuit_open(&provider).await {
                let secs = self
                    .provider_cooldown_remaining_secs(&provider)
                    .await
                    .unwrap_or(0);
                open.insert(provider, secs);
            }
        }
        open
    }

    /// CORE-322: models whose per-model circuit is currently open, with the
    /// seconds remaining until the empty-response window closes (0 when the
    /// circuit is held open by a hard-unavailable event instead).
    pub async fn open_model_circuits(&self) -> HashMap<String, u64> {
        let models: HashSet<String> = {
            let empty = self.empty_responses.read().await;
            let unavail = self.model_unavailable.read().await;
            empty.keys().chain(unavail.keys()).cloned().collect()
        };
        let mut open = HashMap::new();
        for model in models {
            if self.is_model_circuit_open(&model).await {
                let secs = self
                    .model_cooldown_remaining_secs(&model)
                    .await
                    .unwrap_or(0);
                open.insert(model, secs);
            }
        }
        open
    }

    // ─── CORE-FIX: B3 — circuit breaker per provider ─────────────────────

    /// Number of failures recorded for `provider` in the dynamic window.
    pub async fn provider_failures_recent(&self, provider: &str) -> u32 {
        let now = Instant::now();
        let mut map = self.provider_failures.write().await;
        let queue = map.entry(provider.to_string()).or_default();

        // Clean up everything older than 5 minutes (300s)
        let max_cutoff = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        while queue.front().map(|t| *t < max_cutoff).unwrap_or(false) {
            queue.pop_front();
        }

        // Determine dynamic window based on total failures in the last 5 minutes
        let total_recent = queue.len();
        let window = if total_recent < 5 {
            Duration::from_secs(30)
        } else if total_recent < 10 {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(300)
        };

        // Count failures within the dynamic window
        let cutoff = now - window;
        queue.iter().filter(|&&t| t >= cutoff).count() as u32
    }

    /// Circuit is "open" (i.e. skip this provider) if it has accumulated
    /// 3 or more failures in the last 30 seconds. Closes automatically
    /// once the window slides past.
    pub async fn is_provider_circuit_open(&self, provider: &str) -> bool {
        self.provider_failures_recent(provider).await >= 3
    }

    /// CORE-324: half-open canary. While the circuit is open, once the
    /// provider has been quiet for ≥ 15s, allow ONE candidate through every
    /// 10s as a probe instead of blocking all traffic until the window
    /// slides. A failing probe refreshes the failure window (the next probe
    /// waits another 15s); a successful one lets the circuit age out
    /// naturally with traffic already flowing.
    pub async fn provider_circuit_allows_probe(&self, provider: &str) -> bool {
        let newest_failure = {
            let pf = self.provider_failures.read().await;
            pf.get(provider).and_then(|q| q.back().copied())
        };
        let Some(newest) = newest_failure else {
            return false;
        };
        if newest.elapsed() < Duration::from_secs(15) {
            return false;
        }
        let mut probes = self.half_open_probes.write().await;
        let now = Instant::now();
        match probes.get(provider) {
            Some(last) if now.duration_since(*last) < Duration::from_secs(10) => false,
            _ => {
                probes.insert(provider.to_string(), now);
                true
            }
        }
    }

    /// Returns the number of seconds until this provider's circuit closes
    /// (i.e. its oldest failure in active window slides out), or None if
    /// the circuit is currently closed (provider is OK to try).
    ///
    /// The UI uses this to render "retry in Ns" countdowns instead of just
    /// showing the user a generic "all models exhausted" error.
    pub async fn provider_cooldown_remaining_secs(&self, provider: &str) -> Option<u64> {
        let pf = self.provider_failures.read().await;
        let queue = pf.get(provider)?;
        if queue.is_empty() {
            return None;
        }

        let total_recent = queue.len();
        let window = if total_recent < 5 {
            Duration::from_secs(30)
        } else if total_recent < 10 {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(300)
        };

        // Find the oldest failure that is within the active window
        let now = Instant::now();
        let cutoff = now - window;
        let oldest = queue.iter().filter(|&&t| t >= cutoff).copied().next()?;

        let age = now.duration_since(oldest);
        if age >= window {
            None
        } else {
            Some((window - age).as_secs().max(1))
        }
    }

    // ─── CORE-FIX (D): per-model "silent failure" circuit ────────────────
    //
    // Some providers (ollama_cloud is the worst offender at the moment)
    // happily reply HTTP 200 with an empty content stream when their
    // model is overloaded, mis-configured, or doesn't actually exist.
    // The chal layer treats that as an implicit failure and walks the
    // fallback chain — but if we let the router keep picking that same
    // model on the next request, every chat starts with a stuttered
    // fallback. These methods give us a per-model circuit breaker
    // independent of the provider-level one.

    /// Record that a model returned 200 OK with zero content tokens.
    /// Kept in a 5-minute sliding window.
    pub async fn record_empty_response(&self, model_id: &str) {
        let now = Instant::now();
        let mut map = self.empty_responses.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        let cutoff = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
            queue.pop_front();
        }
        queue.push_back(now);
    }

    /// Number of empty-response events for this model in the last 5 minutes.
    pub async fn empty_responses_recent(&self, model_id: &str) -> u32 {
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(300)).unwrap_or(now);
        let mut map = self.empty_responses.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
            queue.pop_front();
        }
        queue.len() as u32
    }

    /// CORE-FIX (F): record a deterministic, non-retryable failure for a model
    /// (HTTP 401, or a Gemini 429 with `limit: 0`). Trips the model circuit on
    /// the FIRST occurrence — kept in a 1-hour sliding window so deprecated or
    /// quota-zero models aren't re-picked constantly.
    pub async fn record_model_unavailable(&self, model_id: &str) {
        let now = Instant::now();
        let mut map = self.model_unavailable.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        // On freshly booted Windows machines (< 1h uptime), `checked_sub` returns None;
        // no event can be older than the window in that case, so skip pruning.
        if let Some(cutoff) = now.checked_sub(Duration::from_secs(3600)) {
            while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
                queue.pop_front();
            }
        }
        queue.push_back(now);
    }

    /// Whether this model had a hard-unavailable event in the last hour.
    pub async fn model_unavailable_recent(&self, model_id: &str) -> bool {
        let now = Instant::now();
        let mut map = self.model_unavailable.write().await;
        let queue = map.entry(model_id.to_string()).or_default();
        if let Some(cutoff) = now.checked_sub(Duration::from_secs(3600)) {
            while queue.front().map(|t| *t < cutoff).unwrap_or(false) {
                queue.pop_front();
            }
        }
        !queue.is_empty()
    }

    /// Circuit is "open" (i.e. skip this model in routing) when EITHER:
    /// - it returned an empty stream twice within the last 5 minutes
    ///   (transient/soft failure), OR
    /// - it had ONE hard-unavailable event (401 / 403 / 404 deprecated / tier-0 quota) in the last
    ///   1 hour (deterministic failure — no point retrying).
    ///
    /// The circuit auto-closes as those events age out of the window.
    pub async fn is_model_circuit_open(&self, model_id: &str) -> bool {
        if self.model_unavailable_recent(model_id).await {
            return true;
        }
        self.empty_responses_recent(model_id).await >= 2
    }

    /// Seconds remaining until this model's circuit closes (when both the
    /// `model_unavailable` and `empty_responses` windows have aged
    /// past their open thresholds). `None` when the circuit is currently closed.
    pub async fn model_cooldown_remaining_secs(&self, model_id: &str) -> Option<u64> {
        let now = Instant::now();
        let window = Duration::from_secs(300);
        let cutoff = now.checked_sub(window).unwrap_or(now);
        let mut max_remaining: Option<u64> = None;

        // 1. Check empty_responses (circuit stays open while >= 2 events in window;
        //    closes once the second-newest event slides past 300s).
        {
            let map = self.empty_responses.read().await;
            if let Some(queue) = map.get(model_id) {
                let active: Vec<Instant> = queue.iter().copied().filter(|&t| t >= cutoff).collect();
                if active.len() >= 2 {
                    let closing_event = active[active.len() - 2];
                    let age = now.duration_since(closing_event);
                    if age < window {
                        let rem = (window - age).as_secs().max(1);
                        max_remaining = Some(max_remaining.map_or(rem, |cur| cur.max(rem)));
                    }
                }
            }
        }

        // 2. Check model_unavailable (CORE-362: circuit stays open while >= 1 event
        //    in 1h window; closes once the newest event slides past 3600s).
        {
            let unavail_window = Duration::from_secs(3600);
            let unavail_cutoff = now.checked_sub(unavail_window).unwrap_or(now);
            let map = self.model_unavailable.read().await;
            if let Some(queue) = map.get(model_id) {
                if let Some(&newest) = queue.iter().rfind(|&&t| t >= unavail_cutoff) {
                    let age = now.duration_since(newest);
                    if age < unavail_window {
                        let rem = (unavail_window - age).as_secs().max(1);
                        max_remaining = Some(max_remaining.map_or(rem, |cur| cur.max(rem)));
                    }
                }
            }
        }

        max_remaining
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn model_unavailable_reports_non_zero_cooldown() {
        let t = ModelUsageTracker::new();
        assert!(t
            .model_cooldown_remaining_secs("claude-sonnet-4-6")
            .await
            .is_none());
        t.record_model_unavailable("claude-sonnet-4-6").await;
        assert!(t.is_model_circuit_open("claude-sonnet-4-6").await);
        let secs = t
            .model_cooldown_remaining_secs("claude-sonnet-4-6")
            .await
            .expect("hard-unavailable model circuit must report remaining cooldown");
        assert!((1..=3600).contains(&secs));
        let open = t.open_model_circuits().await;
        assert!(
            open.get("claude-sonnet-4-6").copied().unwrap_or(0) >= 1,
            "open_model_circuits must expose non-zero cooldown for unavailable model"
        );
    }

    #[tokio::test]
    async fn record_failure_feeds_error_window_for_scoring() {
        // The error_penalty in compute_score reads recent_errors(); failures must
        // populate that window or a rate-limited model never gets deprioritised.
        let t = ModelUsageTracker::new();
        assert_eq!(t.recent_errors("groq/llama").await, 0);
        t.record_failure("groq/llama", "groq").await;
        t.record_failure("groq/llama", "groq").await;
        assert_eq!(
            t.recent_errors("groq/llama").await,
            2,
            "failures must feed recent_errors so compute_score penalises a flaky model"
        );
        // A different, healthy model is unaffected.
        assert_eq!(t.recent_errors("gpt-oss:120b").await, 0);
    }

    #[tokio::test]
    async fn record_failure_still_trips_provider_circuit() {
        // Feeding the error window must not break the existing 3-in-30s circuit.
        let t = ModelUsageTracker::new();
        for _ in 0..3 {
            t.record_failure("m", "ollama_cloud").await;
        }
        assert!(t.is_provider_circuit_open("ollama_cloud").await);
    }

    /// CORE-324: EWMA must weight recent samples — a latency spike at the end
    /// of the window moves the estimate well above the old samples, and a
    /// single early outlier barely registers once newer samples arrive.
    #[tokio::test]
    async fn observed_latency_is_recency_weighted() {
        let t = ModelUsageTracker::new();
        for _ in 0..10 {
            t.record_latency("m", 500).await;
        }
        let stable = t.observed_latency_ms("m").await.unwrap();
        assert_eq!(stable, 500);

        // Provider degrades: two slow samples land.
        t.record_latency("m", 5000).await;
        t.record_latency("m", 5000).await;
        let degraded = t.observed_latency_ms("m").await.unwrap();
        assert!(
            degraded > 2500,
            "EWMA must react to recent degradation (got {})",
            degraded
        );
    }

    /// CORE-324: the half-open probe must stay CLOSED while failures are
    /// fresh (< 15s) and when the provider has no failure history at all.
    #[tokio::test]
    async fn half_open_probe_blocked_while_failures_fresh() {
        let t = ModelUsageTracker::new();
        assert!(
            !t.provider_circuit_allows_probe("groq").await,
            "no failure history → nothing to probe"
        );
        for _ in 0..3 {
            t.record_failure("m", "groq").await;
        }
        assert!(t.is_provider_circuit_open("groq").await);
        assert!(
            !t.provider_circuit_allows_probe("groq").await,
            "failures seconds old → probe must wait out the quiet period"
        );
    }

    /// CORE-328: task-aware outcomes must tally BOTH the global and the
    /// composite (model, task) entries, and both must survive a
    /// snapshot/restore roundtrip (they share the persisted outcomes map).
    #[tokio::test]
    async fn task_outcomes_tally_global_and_composite() {
        let t = ModelUsageTracker::new();
        t.record_success_for_task("m", TaskType::Chat).await;
        t.record_success_for_task("m", TaskType::Chat).await;
        t.record_failure_for_task("m", "prov", TaskType::Code).await;

        let global = t.outcomes_for("m").await.unwrap();
        assert_eq!(global.successes, 2);
        assert_eq!(global.failures, 1, "record_failure feeds the global entry");

        let chat = t
            .outcomes_for(&ModelUsageTracker::task_outcome_key("m", TaskType::Chat))
            .await
            .unwrap();
        assert_eq!((chat.successes, chat.failures), (2, 0));

        let code = t
            .outcomes_for(&ModelUsageTracker::task_outcome_key("m", TaskType::Code))
            .await
            .unwrap();
        assert_eq!((code.successes, code.failures), (0, 1));

        // Composite entries persist through the CORE-322 snapshot.
        let restored = ModelUsageTracker::new();
        restored.restore(t.snapshot().await).await;
        assert!(restored
            .outcomes_for(&ModelUsageTracker::task_outcome_key("m", TaskType::Code))
            .await
            .is_some());
    }

    /// CORE-322: durable state must round-trip through snapshot/restore —
    /// today's RPD counters and the outcome tallies survive, stale-dated
    /// counters are dropped, and the dirty flag tracks mutations.
    #[tokio::test]
    async fn snapshot_restore_roundtrip() {
        let t = ModelUsageTracker::new();
        assert!(!t.take_dirty(), "fresh tracker must not be dirty");

        t.record_request("gemini-2.5-flash").await;
        t.record_request("gemini-2.5-flash").await;
        t.record_success("gemini-2.5-flash").await;
        t.record_failure("groq/llama", "groq").await;
        assert!(t.take_dirty(), "mutations must mark the tracker dirty");
        assert!(!t.take_dirty(), "take_dirty must clear the flag");

        let mut snap = t.snapshot().await;
        // Inject a stale-dated counter — must be dropped on restore.
        snap.daily_counts.insert(
            "stale-model".to_string(),
            (99, Local::now().date_naive() - chrono::Duration::days(1)),
        );

        let restored = ModelUsageTracker::new();
        restored.restore(snap).await;

        // RPD: 2 of 4 used → capacity 0.5 for today's model, stale one untouched.
        assert_eq!(
            restored
                .capacity_factor("gemini-2.5-flash", None, Some(4))
                .await,
            0.5
        );
        assert_eq!(
            restored
                .capacity_factor("stale-model", None, Some(100))
                .await,
            1.0,
            "yesterday's counter must not throttle today"
        );
        let outcomes = restored.outcomes_for("groq/llama").await.unwrap();
        assert_eq!(outcomes.failures, 1);
        assert_eq!(
            restored
                .outcomes_for("gemini-2.5-flash")
                .await
                .unwrap()
                .successes,
            1
        );
    }

    #[tokio::test]
    async fn model_scoped_failure_does_not_open_provider_circuit() {
        let t = ModelUsageTracker::new();
        for _ in 0..5 {
            t.record_model_failure_for_task("openrouter/auto", TaskType::Chat)
                .await;
        }
        assert!(
            !t.is_provider_circuit_open("openrouter").await,
            "model-level failures must not blacklist sibling models on the same provider"
        );
        let outcomes = t.outcomes_for("openrouter/auto").await.unwrap();
        assert_eq!(outcomes.failures, 5);
        assert_eq!(t.recent_errors("openrouter/auto").await, 5);
    }

    #[tokio::test]
    async fn ttft_ewma_tracks_first_token_latency_independently() {
        let t = ModelUsageTracker::new();
        assert_eq!(t.observed_ttft_ms("cerebras/llama").await, None);
        t.record_ttft_ms("cerebras/llama", 0).await;
        assert_eq!(
            t.observed_ttft_ms("cerebras/llama").await,
            None,
            "zero-ms samples must be ignored"
        );
        t.record_ttft_ms("cerebras/llama", 200).await;
        t.record_ttft_ms("cerebras/llama", 300).await;
        let ttft = t.observed_ttft_ms("cerebras/llama").await.unwrap();
        assert!((200..=300).contains(&ttft), "unexpected TTFT EWMA: {ttft}");
        assert_eq!(t.observed_latency_ms("cerebras/llama").await, None);
    }

    #[test]
    fn resilience_metrics_tracks_observable_counters() {
        let t = ModelUsageTracker::new();
        assert_eq!(t.resilience_metrics().free_share_pct, None);

        t.record_classified_failure_metric(true);
        t.record_classified_failure_metric(true);
        t.record_classified_failure_metric(false);
        t.record_failover_rotation();
        t.record_turn_completed(true);
        t.record_turn_completed(true);
        t.record_turn_completed(true);
        t.record_turn_completed(false);

        let m = t.resilience_metrics();
        assert_eq!(m.rate_limits_absorbed, 2);
        assert_eq!(m.failures_absorbed, 1);
        assert_eq!(m.failover_rotations, 1);
        assert_eq!(m.free_turns_completed, 3);
        assert_eq!(m.paid_turns_completed, 1);
        assert_eq!(m.free_share_pct, Some(75.0));
    }

    #[tokio::test]
    async fn user_feedback_updates_outcomes_error_window_and_metrics() {
        let t = ModelUsageTracker::new();
        t.record_user_feedback("groq/llama-test", TaskType::Code, true)
            .await;
        t.record_user_feedback("groq/llama-test", TaskType::Code, false)
            .await;

        let m = t.resilience_metrics();
        assert_eq!(m.user_thumbs_up, 1);
        assert_eq!(m.user_thumbs_down, 1);
        let o = t
            .outcomes_for("groq/llama-test")
            .await
            .expect("outcomes recorded");
        assert_eq!(o.successes, 1);
        assert_eq!(o.failures, 1);
        assert_eq!(t.recent_errors("groq/llama-test").await, 1);
        assert!(
            !t.is_provider_circuit_open("groq").await,
            "thumbs-down must not open provider-wide circuit"
        );
    }
}
