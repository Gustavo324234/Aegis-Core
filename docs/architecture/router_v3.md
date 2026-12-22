# Cognitive Router v3 Architecture

> Status: **Active Design** (Phase 1 in progress)  
> Goal: Make Aegis's routing layer universal, sub-millisecond, account-aware, self-calibrating, and resilient enough to turn free/low-cost multi-provider setups into a seamless assistant experience.

```mermaid
flowchart TD
    PCB["PCB (TaskType, Complexity, NeedsTools, BudgetPolicy)"] --> SNAP["Atomic RouterSnapshot (<0.2ms, single read per store)"]

    subgraph INTEL["2-Layer Quality Intelligence"]
        FEED["Layer A: Versioned Benchmark Feed JSON (weekly GitHub Action + OpenRouter live)"]
        EMP["Layer B: Local Empirical Telemetry (TTFT, Tool-Success, Completion per model+task)"]
    end

    subgraph HEALTH["Per-Account & Infra Isolation"]
        KM["KeyHealthMatrix (key_id + model_id): 429/402/401/TPM/headers"]
        INFRA["InfraCircuitBreaker (provider + endpoint): 503/500/TTFT timeout only"]
    end

    FEED --> SNAP
    EMP --> SNAP
    KM --> SNAP
    INFRA --> SNAP

    SNAP --> SCORE["Scorer v3 (Free-First Intelligent + Peak EWMA + Cache Continuity)"]
    SCORE --> EXEC["Fast-TTFT Failover Controller (Any ReAct iteration)"]

    EXEC -->|"429 / 402 / 401 / QuotaZero"| ROTKEY["Rotate key_id (sibling account, same provider)"]
    EXEC -->|"503 / 500 / TTFT > 8s"| ROTPROV["Jump directly to ANOTHER provider"]
    EXEC -->|"413 Payload"| COMPACT["Re-compact or jump to higher-TPM/ctx model"]

    EXEC --> API["Direct API Drivers (15+ providers: Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral, DeepSeek, OpenRouter, Ollama...)"]
    EXEC --> CLI["Universal CLI Harness Driver (claude, opencode, freebuff, codex, gemini CLI)"]
```

---

## Core Design Pillars

### 1. Per-Account Isolation (`KeyHealthMatrix`) & Tier Detection
Previously, an HTTP `429` or `402` from Account A tripped `provider_failures["openrouter"]`, blocking Account B even when Account B had fresh quota or paid balance.

Router v3 strictly separates **account health** from **infrastructure health**:

| `FailureClass` | Scope Marked Unhealthy | Cooldown Policy | Next Hop |
|---|---|---|---|
| `AccountRateLimit429 { retry_after_secs }` | `(key_id, model_id)` | Provider hint or exponential (`base * 2^(n-1)`, max 15m) | Sibling `key_id` on same provider → else other provider |
| `AccountDepleted402` | `key_id` downgraded to `AccountTier::FreeOnly` | 30m for paid models | Sibling `PaidWithCredit` key → else `:free` / other provider |
| `AccountInvalid401` | `key_id` | 30m + UI alert | Sibling `key_id` → else other provider |
| `ModelQuotaZero` | `(key_id, model_id)` | 24h | Sibling `key_id` → else other model/provider |
| `ModelIncompatible400` | `model_id` globally | 24h | Different model |
| `UpstreamOutage5xx` | `InfraCircuitBreaker(provider, model)` | Exponential outlier ejection (`30s → 2m → 10m`) | **Skip sibling keys**, jump straight to another provider |
| `TtftTimeout` | `InfraCircuitBreaker(provider, model)` | Penalize TTFT EWMA + outlier ejection | **Jump straight to another provider** |
| `PayloadTooLarge413` | None (request-size issue) | N/A | Re-compact or pick higher TPM / context window |

**Background Account Tier Probing:**  
For OpenRouter keys, `CatalogSyncer` periodically calls `GET https://openrouter.ai/api/v1/auth/key` (non-blocking, 5s timeout). Keys reporting `limit_remaining > 0` or `is_free_tier == false` are classified as `AccountTier::PaidWithCredit` (which also unlocks 1,000 req/day on `:free` models instead of 50).

### 2. Sub-Millisecond Decision Engine & *Free-First Intelligent* Policy
- Candidates are scored against an immutable **snapshot** (`RouterSnapshot` + `HealthSnapshot`), eliminating hundreds of sequential `RwLock` awaits inside `decide_inner`.
- Default budget policy is **Free-First Intelligent**:
  - **Band 0 ($0):** Local Ollama (when `HybridSmart`), `:free` models, and real free tiers (Gemini Flash, Groq, Cerebras, SambaNova, Mistral Free, GitHub Models).
  - **Band 1 (Ultra-low-cost, `< $0.35/Mtok`):** DeepSeek Chat, Flash-Lite paid, GPT-4.1-mini, low-cost Qwen.
  - **Band 2 (Premium / CLI Subscriptions):** Claude Sonnet/Opus, Gemini Pro, OpenAI o3/GPT-5, and local CLI harnesses (`claude`, `opencode`, `freebuff`).
- **Escalation rule:** `Chat` stays on Band 0 unless all free accounts are exhausted/unhealthy. `Code`, `Planning`, and `DeepReasoning` turns prefer high-reliability Band 0 models and escalate cleanly to Band 1/2 when Band 0 fails quality or health checks.

### 3. 2-Layer Live Quality Intelligence
- **Layer A — External Benchmark Feed (`kernel/config/benchmarks_v3.json`):**  
  Versioned JSON refreshed weekly via GitHub Action from open benchmarks + OpenRouter live metadata, cached locally and embedded as an offline fallback so Aegis stays current without recompiling.
- **Layer B — Local Empirical Telemetry:**  
  Per `(model_id, task_type)`: `ttft_ewma_ms` (first token only, never errors), `tps_ewma`, `tool_success_rate`, and Bayesian-smoothed `completion_rate = (successes + 2) / (total + 3)`.
  Effective quality blends feed and empirical data:  
  `Q_eff = (1 - w_emp) * Q_feed + w_emp * Q_emp`, where `w_emp = min(0.65, n / (n + 8))`.

### 4. Multi-Iteration Failover & Fast-TTFT Timeouts
- Failover runs in **any ReAct loop iteration** (not just `iteration == 0`), sanitizing prior tool history when hopping to strict providers (e.g. Gemini `thought_signature` constraint).
- Split timeouts: `connect = 5s`, `ttft = 8s` (`:free`/fallback) / `15s` (primary paid) / `25s` (`DeepReasoning`), `stream_idle = 15s`.

### 5. Universal Ecosystem (15+ APIs + CLI Harnesses)
- **Direct OpenAI-compatible APIs:** Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Direct (alongside Gemini, Groq, OpenRouter, Ollama, Anthropic, OpenAI, xAI, Qwen).
- **Opt-in `CliHarnessDriver`:** Uses authenticated local CLIs (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) via their documented non-interactive JSON/stream modes without reading private credentials.

### 6. Router v3 Inspector UI
Exposes live per-`key_id` tier/health/cooldown/usage, top-3 candidates per task with live TTFT, and the last 10 failover transitions with exact cause and switch latency.

---

## 7 Battle-Tested Market Patterns Integrated

1. **Proactive `x-ratelimit-*` Header Parsing** *(API Gateways / Envoy / Stripe)*  
   Read `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-tokens`, and reset hints on every `200 OK` response. Put `(key_id, model_id)` into proactive soft-cooldown when remaining requests `<= 1` or remaining tokens `< 15%`, switching **before** hitting `429`.
2. **Sliding-Window TPM Pre-Consumption** *(One-API / New-API + Netflix Adaptive Concurrency)*  
   Reserve `estimated_tokens` in a 60s window per `(key_id, model_id)` before sending HTTP requests, avoiding predictable `413`/`429 TPM` errors in `0ms`.
3. **Peak EWMA + In-Flight Load Awareness** *(Twitter Finagle / Linkerd / Envoy)*  
   Score accounts by `ttft_ewma * (in_flight + 1)` so parallel subagents fan out across accounts. **Fast-failure trap rule:** never feed error latencies (`429`/`400`/`500`) into TTFT EWMA; always pair with exponential Outlier Ejection.
4. **Weighted Channels & Auto-Disable** *(One-API / New-API)*  
   Assign priority bands, relative capacity weights, and consecutive-failure auto-disable alerts per `key_id`.
5. **Prompt-Cache Continuity Bonus** *(NotDiamond + vLLM/SGLang)*  
   Prefer keeping long multi-turn threads on the current healthy `(key_id, model_id)` for ~4–5 minutes to preserve hot KV/prompt caches (up to 90% cost savings & faster TTFT).
6. **FrugalGPT Quality-Signal Escalation** *(RouteLLM + FrugalGPT)*  
   Escalate from Band 0 → Band 1/2 automatically within the same turn on concrete quality failures: `0` content tokens, malformed tool JSON, `repeated_tool_call` guard trigger, or false tool refusal.
7. **Lock-Free Rust Snapshot Data Plane** *(Bifrost / Envoy advantage over Python LiteLLM)*  
   Keep the hot routing path purely synchronous over an immutable snapshot (`< 0.1–0.2ms` per decision).

---

## Phased Rollout Roadmap

| Phase | Scope | Key Outcome |
|---|---|---|
| **Phase 1** *(current)* | `KeyHealthMatrix`, `FailureClass`, `x-ratelimit-*` parsing, TPM sliding-window pre-consumption, OpenRouter `/api/v1/auth/key` tier probe, `HealthSnapshot` in `decide_inner`, Peak EWMA in-flight penalty | Sibling accounts never block each other; proactive cooldown before `429` |
| **Phase 2** | Multi-iteration ReAct failover, strict provider diversity on `5xx`/TTFT, split `connect`/`ttft`/`idle` timeouts, real `ttft_ewma_ms` tracking | ~8s failover instead of 30s; agents never die mid-task |
| **Phase 3** | Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Direct presets/discovery + *Free-First Intelligent* banding + Prompt-Cache continuity bonus + FrugalGPT escalation | Much larger free capacity and ultra-fast chat |
| **Phase 4** | `benchmarks_v3.json` feed + weekly GitHub Action + Bayesian empirical calibration per `(model_id, task_type)` | Always up-to-date model quality without recompiling |
| **Phase 5** | Opt-in `CliHarnessDriver` (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) + Router v3 Inspector UI | Full universality + live routing transparency |
