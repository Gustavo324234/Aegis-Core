# Aegis Core — Architecture Map

> Concise, token-efficient navigation index for agents and contributors.  
> Read this **once** before broad searches. License: **`AGPL-3.0-only`**.

---

## 1. Monorepo Layout

| Path | Responsibility |
|---|---|
| `kernel/` | Rust workspace (`ank-core`, `ank-http`, `ank-server`, `ank-cli`, `ank-mcp`, `ank-proto`, `aegis-supervisor`, `aegis-sdk`, `aegis-connect-relay`, `plugins_src`) |
| `kernel/config/` | Agent prompts (`agents/chat_agent.md`), `benchmarks_v3.json`, `cli_harnesses.yaml` |
| `kernel/modules/` | Dynamic domain microkernel modules (`aegis-biz`, `aegis-creator`, `aegis-dev`, `aegis-video`) |
| `shell/ui/` | React + Vite + Zustand + Tailwind desktop/web UI (proxies `/api` via `VITE_AEGIS_PORT`) |
| `app/` | React Native / Expo mobile client |
| `tools/` | `whatsapp_bridge/` (Node.js Baileys `:8100`), `agent_sandbox/`, `sync_tickets_master.py` |
| `governance/` | Active `TICKETS_MASTER.md` & `Tickets/CORE-NNN.md`; historical epics, dispatches & patches archived in `governance/archive/` |
| `scripts/` | Convenience helper scripts (`Iniciar_Aegis.bat`, `run_sandbox.bat`, `run_voice_daemon.bat`, `update.bat`, `update.ps1`, `deploy.py`) |
| `docs/architecture/` | Deep design specs (`router_v3.md`, `autonomous_engineering.md`) |
| `docs/WIRING_MAP.md` | End-to-end capability wiring matrix, canonical helpers ("do not reinvent"), and loose-wire backlog |
| `docs/AEGIS_DELEGATION_PROTOCOL.md` | Standard Mission Spec template and post-execution review checklist for Aegis self-coding |
| `docs/SESSION_HANDOFF.md` | Latest branch summary, sandbox startup invariants, and next-session handoff notes |
| `AGENTS.md` | Root contract for coding agents & contributors (zero-panic clippy, tenant isolation, commit trailer, PowerShell notes) |
| `tools/audit_wiring.py` | Stdlib audit scanning Axum routes, agent tools, and WS events vs UI/prompt references |
| `tools/dispatch_to_aegis.py` | CLI helper to dispatch Mission Specs to Aegis and audit `aegis/*` branches |
| `ank-http/src/routes/status.rs` + `shell/ui/src/components/ReportBugWidget.tsx` | 1-click tester diagnostics bundle (`POST /api/system/diagnostics/report`, `GET /api/system/diagnostics/reports`) with secret redaction & optional webhook forwarding |
| `ank-http/src/routes/openai_compat.rs` | Stateless OpenAI-compatible inference gateway (`/v1/chat/completions`, `/v1/models`) authenticated via scoped virtual keys (`/api/router/v3/virtual-keys`, `scope: inference`, no tools/workspace/memory) |
| `installer/docker-compose.autodev.yml` | 24/7 VPS AutoDev deployment stack (paired with `Dockerfile.autodev` and `deploy-autodev-vps.sh`) pushing to `aegis/autodev` |

---

## 2. Kernel (`kernel/crates/`)

### `ank-core/src/router/` — Cognitive Router v3 (EPIC 72)
| File | Responsibility |
|---|---|
| `mod.rs` | `CognitiveRouter`, `decide`, `decide_excluding`, `decide_excluding_providers`, `STICKY_DECISION_TTL` (240s), `health_snap` |
| `health.rs` | `AccountTier`, `FailureClass`, `RateLimitHeaders` (`x-ratelimit-*`), `KeyHealthMatrix`, 60s TPM window, `HealthSnapshot` |
| `fair_share.rs` | `FairShareTracker` — sliding-window hourly/daily budget for non-master tenants using shared global keys (BYOK & masters exempt) |
| `scoring.rs` | `compute_model_score`, `cost_band` (Band 0/1/2), `should_escalate_frugal` |
| `benchmarks.rs` | `BenchmarkFeed::load_bundled`, `score_for_task`, `bayesian_blended_quality` (`total >= 3` threshold) |
| `rate_tracker.rs` | `ModelUsageTracker`, `ttft_samples` (`record_ttft_ms`/`observed_ttft_ms`), outcomes, circuits (`checked_sub` safe on fresh Windows boot) |
| `stats.rs` | `RouterStats`, `KeyInspectorEntry`, `RouterInspectorSnapshot`, `inspector_snapshot`, dual-ID-space tracker merges |
| `syncer.rs` | `CatalogSyncer`, OpenRouter sync (non-chat filter), `probe_openrouter_key_tiers`, `fetch_remote_benchmark_feed` |
| `discovery.rs` | Provider `/models` discovery + `is_non_chat_model_id` (`lyria`, `scaledown/toolcall`, `imagen`, `-tts`, `-audio`) |
| `url_norm.rs` | `normalize_provider_id`, `bare_model_id`, `provider_default_chat_url`, `normalize_chat_api_url` |
| `key_pool/` | `pool.rs`, `types.rs` (`ApiKeyEntry`, `can_route_via_openrouter`) |
| `models.yaml` | Curated catalog (includes Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek; Gemini 4 marked `free_tier_eligible: false`) |

### `ank-core/src/chal/` — Cognitive HAL & Inference Drivers
| File | Responsibility |
|---|---|
| `mod.rs` | `CognitiveHAL`, `AgentLoopGuardConfig` (`max_iterations = 25`), `note_model_failure_for_key` |
| `execution.rs` | ReAct loop, multi-iteration `FailureClass`-aware failover, `make_ratelimit_headers_cb`, `make_ttft_cb` |
| `agent_loop.rs` | Subagent execution (`AEGIS_SUBAGENT_MAX_ITERATIONS = 30`, cooldown retries, model rotation) |
| `context_builder.rs` | Prompt assembly, tool selection (`select_chat_tool_names`), piggyback guards |
| `drivers/cloud.rs` | `CloudProxyDriver`, split `TTFT`/`stream_idle` timeouts, `x-ratelimit-*` cb, `provider_display_name`, Groq TPM truncation, Gemini tool history sanitizer |
| `drivers/cli_harness.rs` | Opt-in `CliHarnessDriver` (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) + `PATH` detection |
| `runtime_guards.rs` | Mechanical guards: `check_truncated_write`, `shell_mismatch_hint`, `NoProgressDetector`, cached `has_sccache` probe |
| `tools/channels_users.rs` | WhatsApp & user-channel tools |

### Other Core Subsystems (`ank-core/src/`)
- `agents/` — `orchestrator.rs`, `ownership.rs` (parallel file ownership registry), `instructions.rs`, `project_ledger.rs` (`ProjectLedger` v2: backlog, playbook rules, Night Shift config, Morning Briefings)
- `agents/orchestrator/engineering_pipeline.rs` — Autonomous 4-stage pipeline (`planning` → isolated worktree → execute/verify/cross-model adversarial review → PR & safe auto-merge)
- `workspace/scout.rs` — Proactive read-only `ProjectScout` feeding unapproved proposals into `ProjectLedger.backlog`
- `enclave/` — `master.rs`, `TenantDB` (SQLCipher per-tenant encryption)
- `whatsapp/manager.rs` — Node.js bridge lifecycle & logging (`<data_dir>/logs/whatsapp_bridge.log`)
- `git/bridge.rs` — Git operations, `WorktreeGuard` reusable slots (`slot-0`, `slot-1`), `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` trailer, protected-branch guards, and `manage_git_pr` agent tool
- `scheduler/` & `chronos/` — PCB scheduling, persistence, anticipatory daemon, and `chronos/night_shift.rs` (24/7 idle/overnight mission scheduler & Morning Briefings)

### `ank-http/src/routes/` & `ank-server/`
- `router_api.rs` — `/api/router/{keys/*,models,sync,status,stats,v3/inspector,v3/feedback,inference-mode,modules/*}` (includes user thumbs-up/down feedback → `ModelUsageTracker::record_user_feedback` and `aegis doctor [--json]`)
- `auth.rs` + `citadel.rs` — `HttpOnly; SameSite=Strict` session cookies (`GET /api/auth/session`) & CSWSH `Origin` validation on WebSocket upgrades
- `workspace.rs` — `/api/workspace/skills` read-only index & owner-gated `POST` saver (`.aegis/skills/<slug>/SKILL.md`)
- `ank-cli/src/stdio_rpc.rs` — JSON-RPC 2.0 `stdio` adapter (`aegis stdio-rpc`) backed by `/v1` inference gateway
- `mcp_api.rs` — Auth/owner-gated MCP server registration & tool routes (`SEC-01`)
- `music_api.rs` — Spotify search/related (`limit=10`)
- `system_config_api.rs` — TLS key handling (`chmod 600`, `SEC-04`)
- `ank-http/src/routes/personal/daily_hub.rs` — Personal Daily Hub API endpoints aggregating daily summary, tasks, and quick actions
- `ank-server/src/main.rs` — Unified HTTP + gRPC server, `.env` global key seeding

---

## 3. Shell UI (`shell/ui/src/`)

| File | Responsibility |
|---|---|
| `constants/enginePresets.ts` | Provider presets (`openai`, `anthropic`, `groq`, `deepseek`, `grok`, `openrouter`, `ollama`, `ollama_cloud`, `gemini`, `cerebras`, `sambanova`, `github_models`, `mistral`, `custom`) |
| `components/settings/MotorAiTab.tsx` | Engine settings tab (mounts `InferenceModeSelector` & `RouterInspector`) |
| `components/settings/InferenceModeSelector.tsx` | `LocalOnly` / `Hybrid` / `CloudOnly` selector (`GET/PUT /api/router/inference-mode`) |
| `components/settings/RouterInspector.tsx` | Router v3 Inspector UI (`GET /api/router/v3/inspector`) |
| `components/settings/WorkspaceGitHubCard.tsx` | UI for configuring tenant `project_root`, `github_repo`, and encrypted `github_token` |
| `components/chat/MissionControlCard.tsx` | Live `MissionProgress` stage/attempt card for autonomous engineering runs |
| `components/chat/ProjectOptionsCard.tsx` | Project selector and quick workspace action card in chat |
| `components/chat/FollowupChips.tsx` | Contextual 1-click follow-up action chips rendered below assistant responses |
| `components/proactive/NightShiftCard.tsx` | Night Shift window, mission budget, and Morning Briefing approval UI |
| `components/proactive/DailyCommandBar.tsx` | Proactive Daily Command Bar widget for quick daily hub actions |
| `components/MusicPlayer.tsx` | Playback, shuffle, seek, mute, Spotify embed dedupe |
| `store/slices/chatSlice.ts` | Chat WS state & `[CONTEXT: ...]` history sanitizer |

---

## 4. Verification & Governance Cheatsheet

```powershell
# Rust formatting & strict CI clippy (no unwrap/expect in non-test code)
cargo fmt --all -- --check
cargo clippy -p ank-core -p ank-http -p ank-server -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err

# Fast targeted tests
cargo test -p ank-core --lib router::health::tests
cargo test -p ank-core --lib router::rate_tracker::tests
cargo test -p ank-core --lib router::benchmarks::tests
cargo test -p ank-core --lib router::tests
cargo test -p ank-core --lib router::tests_scoring
cargo test -p ank-core --lib chal::drivers::cloud::tests
cargo test -p ank-core --lib chal::drivers::cli_harness::tests
cargo test -p ank-core --test agent_eval_smoke

# Shell UI checks
Set-Location shell/ui; npx tsc --noEmit; npm run lint

# Governance ticket sync check (must report 0 discrepancies)
$env:PYTHONIOENCODING="utf-8"; python tools/sync_tickets_master.py --report
```

> **Windows PowerShell 5.1 note:** use `;` and check `$LASTEXITCODE` (not `&&`/`||`).  
> **Keep this map short:** update 1–2 lines only when adding a new crate, route, driver, or top-level module.
