# Changelog

All notable changes to Aegis OS are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).
Versions follow [Semantic Versioning](https://semver.org/).

---

## [Unreleased]

### Added
- **EPIC 62 — Cognitive Efficiency, Adaptive Intelligence & 2026 Model Matrix** (CORE-407..411): Dynamic Tool Gating, Cache-First prompt architecture, selective personal memory, CMR v4 adaptive complexity (`Quick`/`Standard`/`DeepReasoning`), curated 2026 `models.yaml` and updated presets.
- **EPIC 63 — Hands-Free Voice Biometrics, Dynamic Wake-Word & Native Assistant** (CORE-412..417): multi-profile voice biometrics v2, dynamic wake-word, breathing-tolerant VAD, always-on desktop voice daemon, Android default assistant (`ROLE_ASSISTANT`) with continuous listening service, automatic APK builds in CI, in-app updater with SHA-256 and web QR download.
- **EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores** (CORE-434..439): end-to-end image vision pipeline, unified PKCE OAuth for Web and mobile (Spotify and Google), read-only GitHub repository inspection, mobile responsive polish, and supervisor failover fast-fail.
- **EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos** (CORE-440..450): 24/7 enclave mode, `ChronosDaemon` v2 server tick, multichannel router (Web/App, WhatsApp, Telegram), one-click Proactive Action Cards, real-time sensors (WhatsApp inbound, Google Calendar/Gmail, Morning Pulse), Android `NotificationListenerService`, integrated CDP browser with web watchers, and dynamic dashboard panels.
- **EPIC 68 — Modularización Quirúrgica y Salud del Código** (CORE-451..456): split monolithic modules across `ank-core` (enclave, tool handlers, router, orchestrator), `ank-http` (siren, chat, personal, OAuth) and `shell/ui` (settings, video studio, connected accounts, chat terminal), plus automatic file-size guard (`tools/check_file_sizes.py`).
- **EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)** (CORE-432, CORE-460..465): relay WSS v2 with WebSocket multiplexing on Hostinger VPS (Caddy + TLS), zero-knowledge FCM push wake-up, HTTPS OAuth bounce with PKCE, universal QR pairing, strict HTTPS/WSS policy with dual Remote/LAN profile, and offline-first mobile app (`expo-sqlite`, FIFO delta queue, incremental idempotent sync).
- **EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad** (CORE-468..472): persistent anticipatory domain (`proactive_signals`, `Opportunity`, executable composite plans, undo log), hybrid reactive + Chronos engine with open loops and read-only prep worker, Level 3 standing orders with tiered delivery and utility learning, "Radar de Aegis" UI in `shell/ui`, and offline radar/undo support in the Android app.
- **CORE-467 — Global node identity (`node_id`) for Aegis Connect**: optional `node_id` in `aegis_connect.json` decouples the public tunnel slug from the local Citadel tenant. The relay validates HMAC against `aegis-relay:<node_id>` and accepts `/u/<node_id>` (with or without trailing slash), QR URLs carry `https://<relay>/u/<node_id>?tenant=<local_tenant>`, OAuth `state` is prefixed with the active node id, and the mobile app stores the public URL but autocompletes the local tenant from `?tenant=`. Instances without `node_id` keep the legacy tenant fallback.
- **CORE-430 — Encrypted TenantDB snapshot & full restore**: `tools/agent_sandbox/memory_backup.py --include-tenant-db` snapshots the real SQLCipher tenant database (`memory.db` + `-wal`) byte-for-byte without decrypting it or storing session keys. The manifest records SHA-256 checksums per file and for the whole payload; `verify` and `restore` reject modified snapshots, restore replaces DB files atomically, removes stale `-shm`/`-wal`, and `--mode merge` leaves TenantDB files untouched. Unit tests run in CI.
- **CORE-473 — Security headers on served UI**: every `ank-http` UI response now includes `Content-Security-Policy`, `X-Frame-Options: DENY` and `X-Content-Type-Options: nosniff`; `Strict-Transport-Security` is emitted only for HTTPS requests (`AEGIS_TLS_CERT`, `https` scheme or `x-forwarded-proto: https`). Documented requirement: terminate TLS outside loopback in production.
- **CORE-474 — Mobile critical-flow tests & CI**: the `mobile-app` CI job now runs `npm test`; coverage includes ordered delta merge in `offlineConversation.ts`, `node_id` relay login in `urlPolicy.ts`, and TenantDB backup/restore tests in the bridges job.
- **CORE-476 — Minimal critical-path E2E**: added `tools/e2e_critical.py` and a dedicated CI job that builds `ank-server`, bootstraps/logs in with `node_id`, opens a WebSocket conversation and verifies a chat message round-trip.
- **CORE-495 — Agent loop guards**: hardened ReAct/agent loops with configurable anti-loop guards (no-progress, repeated tool/edit calls, empty final reply, max iterations), structured `__WARNING__` events in logs/telemetry, actionable max-iteration diagnostics, and focused unit tests.
- **CORE-490 — Hybrid routing policy**: explicit local/cloud policy for `HybridSmart` (local for eligible simple turns, cloud for tool-required, deep-reasoning or unhealthy local), with selection reason logging and tests.
- **CORE-491 — Local/Ollama catalog sync**: discovered local models no longer default to tool-capable/JSON-capable; metadata uses conservative defaults, cost zero for local models, and sync coverage test added.
- **CORE-493 — Inference mode UX**: added inference mode selector (LocalOnly/Hybrid/CloudOnly) to Motor AI settings with persisted selection and UI test.
- **CORE-494 — Deterministic context compaction**: added conservative token estimator and deterministic compaction that preserves key evidence, skips no-op compaction, logs metrics, and tests.
- **CORE-497 — Agent eval smoke**: added deterministic agent loop guard smoke test as CI regression coverage.
- **CORE-499 — Secret redaction hardening**: centralized `redact_secrets` helper, removed hardcoded swap master secret fallback, sanitized OAuth errors.
- **CORE-500 — Agent file ownership**: added deterministic file ownership registry and isolated worktree path helper with conflict tests.
- **CORE-501 — Docs reconciliation**: aligned protocol/architecture docs with native tool-calling, hybrid fallback and sidecars.
- **CORE-492 — Tenant BYOK**: verified tenant-isolated BYOK keys in KeyPool with isolation test.
- **CORE-504 — UI polish**: accessibility, focus, truncation titles and clear loading/error states across key screens.
- **CORE-505 — Relay node_id E2E**: added `tools/e2e_relay_node_id.py` and CI coverage for real login through the relay using `node_id`.
- **CORE-506 — Mobile SQLite persistence**: added real SQLite persistence test for `offlineDb.ts` using `node:sqlite`.
- **CORE-507 — Mobile memory restore**: verified restore of chat memory from legacy backup into SQLite.
- **CORE-508 — Chat content E2E**: added `tools/e2e_chat_content.py` validating WebSocket response content.
- **CORE-509 — Compile-time profiling**: enabled `split-debuginfo = "unpacked"` in the dev profile.
- **CORE-510 — HTTPS outside loopback**: forced HTTPS for public hosts in engine `api_url` validation, keeping HTTP only for loopback/LAN.
- **EPIC 64 — Directorio de Personas y Memoria Relacional** (CORE-420, code in main; live QA pending): unified people directory with `persons` / `person_aliases` / `person_fields`, relationship lookup, E.164 phone normalization and idempotent backfill.
- **EPIC 65 — Cierre de QA del Sandbox y App Móvil** (CORE-421..433; code in main, physical QA pending): configurable chat history window (`AEGIS_CHAT_HISTORY_LIMIT`), tool-capable fallback after HTTP 429, zero-token thanks shortcut in kernel and UI, local-only tunnel status with LAN QR, direct-distribution Android APK with actionable login errors, sandbox memory backup/restore CLI, mic auto-restart fix, and calendar/agenda view for reminders.
- **Connected Accounts — Google Calendar & Shared OAuth (`oauth_api.rs`, `google_calendar.rs`)**:
  - Per-tenant Google OAuth web endpoints (`/api/oauth/google/config`, `/api/oauth/google/start`, `/api/oauth/google/callback`, `/api/oauth/status`, `/api/oauth/tokens`, `/api/oauth/:provider`), supporting shared or custom OAuth Client IDs (e.g., Orion Creative Client ID) via encrypted `TenantDB` or `GOOGLE_OAUTH_CLIENT_ID` / `GOOGLE_CLIENT_ID`.
  - Agent tool `manage_google_calendar` supporting `status`, `list`, `create`, `update`, and `delete` with normalized local/RFC3339 timestamps and all-day events.
  - Unified `ConnectedAccountsTab` UI in Settings for Google OAuth configuration and WhatsApp QR linking.
- **Connected Accounts — WhatsApp Bridge, Anti-Spam & Persistent Contact Aliases**:
  - Node.js `@whiskeysockets/baileys` (`6.7.24`) sidecar (`tools/whatsapp_bridge/index.mjs`) managed by `ank_core::whatsapp::WhatsAppManager` and documented in `tools/whatsapp_bridge/README.md`.
  - Backend `/api/whatsapp/*` endpoints (`/status`, `/connect`, `/disconnect`, `/settings`, `/chats`, `/pending/:id/confirm`, `DELETE /api/whatsapp/pending/:id`).
  - Default confirmation mode (`require_confirmation = true`, 30-minute pending queue toggleable from chat or Settings) and per-tenant anti-spam rate limiter (`WhatsAppRateConfig`).
  - Encrypted tenant alias store (`KV_CONTACT_ALIASES`) exposed via `manage_whatsapp` actions `save_contact` and `list_contacts` plus `read_messages_with_aliases`.
- **Personal Assistant Experience & Antigravity SDK Integration (Epics 58–59)**:
  - Personal backend endpoints (`/api/personal/summary`, `/api/personal/facts/:id`, `/api/personal/reminders/:id`, `/api/personal/reminders/:id/complete`, `/api/personal/chronos/consolidate`, `/api/chronos/events`) backed by encrypted SQLite/SQLCipher `TenantDB`.
  - One-step onboarding (`PersonalQuickSetup`), Personal Assistant drawer (`PersonalAssistantDrawer`), avatar presets (`AssistantAvatar`), and browser neural voice selection (`naturalVoice.ts`).
  - Google Antigravity SDK delegation (`ank_core::agents::antigravity_runner`, `tools/antigravity_bridge/agy_worker.py`, `ide_hook.py`, `/api/antigravity/*`).
- **Infinite Chat Pagination & Visual-Only Clear (`chat_history.rs`, `ChatTerminal.tsx`)**:
  - Added `/api/chat/history` pagination (`before`, `limit`, `respect_clean`), `/api/chat/ui-state` (`clean_on_open`), and `/api/chat/visual-clear` to hide prior turns visually while keeping full persistent scrollback on demand.
- **Sandbox Web Server & Windows Update Tooling**:
  - Added `tools/agent_sandbox/launch_web_server.py` and updated `run_sandbox.bat` (`--server-only` flag supported) to run an isolated test `ank-server` on port `8090` (`AEGIS_SANDBOX_ENV`) without touching production `ProgramData` configs.
  - Added `update.bat` and `update.ps1` helpers to deploy compiled `ank-server.exe` release binaries and `shell/ui/dist` bundles on Windows.
- **Aegis Video Studio (`aegis.domain.video`) & Autopilot Production Pipeline (`video_studio/`, `video_api.rs`, `VideoStudioPanel.tsx`, [docs/VIDEO_STUDIO.md](docs/VIDEO_STUDIO.md))**:
  - Added 8-tool native microkernel module `aegis.domain.video` (`video_produce_auto`, `video_create_project`, `video_manage_scene`, `video_configure_engines`, `video_generate_assets`, `video_render_mp4`, `video_install_runtime`, `video_get_overview`) and `/api/video/*` HTTP routes with automatic portable runtime installation (FFmpeg + isolated Python venv with `edge-tts` and `Pillow`).
  - Added keyless free cloud AI backgrounds via **Pollinations AI (`pollinations_ai`, Flux)** with glass HUD title overlays (`maybe_write_hud_overlay`), **Pixabay Video & Photo API** support (`pixabay_stock` / auto-detected Pixabay keys alongside legacy `pexels_stock`), **Edge TTS HD**, **Motion Compositor 2.0 (`kinetic_card`)**, plus **Gemini Imagen/Veo/TTS**, **OpenAI**, **ElevenLabs**, and local **ComfyUI / Automatic1111 / Piper / Kokoro** endpoints.
  - Added resilient multi-stage fallback in `generate_assets_for_project` (voices degrade to `edge_tts`; visuals degrade via `pollinations_ai` before falling back to `kinetic_card`) tracked in `VideoProject.fallbacks_applied`.
  - Added host Hardware & API Capability Advisor (`probe_hardware_specs` cached 60s + `build_capability_advisor`) surfaced in both `VideoStudioPanel` and chat result cards (`ChatVideoResultCard`).
- **Live Tool Progress Streaming & Auto-Expanding Chat Input (`ws/chat.rs`, `ChatTerminal.tsx`, `useAegisStore.ts`, `agentEvents.ts`)**:
  - Streamed real-time `__PROGRESS__` events over `/ws/chat` as `tool_progress` frames rendered in `liveToolProgress` with a 180s active-tool watchdog extension.
  - Auto-expanded `ChatTerminal` input (`44px`–`280px` vertical resize, `max-w-5xl` stacked layout for prompts >85 chars or multiline) and widened long/video-card message bubbles (`max-w-[95%] sm:max-w-[90%]`).

### Changed
- **Reminder CRUD (`manage_reminder`)**: Extended beyond add/list/complete to support `update` and `delete`, plus normalized recurrence schedules (`none`, `daily`, `weekdays`, `weekly:...`, `monthly`).
- **UI Header Observability & Markdown Tables**: Added active provider + model display in `TelemetryDashboard` (`lastRoutingInfo`), grouped provider/model selector, and GFM Markdown table rendering (`remark-gfm`) in `ChatTerminal`.
- **Cognitive Router & Model Catalog**: Expanded catalog and model probing metadata (`models.yaml`, UI model catalog refresh/probing), prioritized stable free-tier routing options, and extended `model_unavailable` cooldown window in `rate_tracker.rs` from `300s` to `3600s`.
- **1-Click Automatic Video Studio UI (`VideoStudioPanel.tsx`)**: Made `"auto"` preset (`Automático ★`) the primary creation flow with advanced preset/engine selectors collapsed cleanly behind optional toggles.
- **CORE-475 — Lighter Rust dev builds**: `[profile.dev]` now uses `debug = "line-tables-only"` and external dependencies build with `debug = false`; Windows MSVC uses `rust-lld`, while Linux CI uses `clang` + `mold` for faster linking.
- **EPIC 68 modularization — legacy file-size ceilings closed (CORE-478..488)**: split the remaining large modules into cohesive submodules with unchanged public APIs and no legacy ceilings left in `tools/check_file_sizes.py` (521 files checked, 0 violations):
  - `ank-core`: `whatsapp/mod.rs` → `types`, `contacts`, `messaging`, `manager`, `inbound` (CORE-478); `agents/tool_registry.rs` → `tool_registry_{agents,finance,memory,reminders,media,whatsapp,files,web}.rs` (CORE-479); `router/key_pool.rs` → `router/key_pool/{mod,pool,types}.rs` (CORE-480); `video_studio/executor.rs` → `executor/{mod,status,config,assets,render,preset,project,tools}.rs` (CORE-481); `router/module_runtime.rs` → `module_runtime/{creator,dev,business}.rs` (CORE-484); `video_studio/store.rs` → `store/{state,scripts,scene_text,scenes,project,tests}.rs` (CORE-487).
  - Servers & CLI: `ank-server/src/main.rs` → `env.rs`, `windows_service.rs`, `tunnel.rs` (CORE-483); `ank-cli/src/main.rs` → `cli.rs`, `grpc.rs`, `service.rs`, `env.rs`, `update.rs`, `plugins.rs` (CORE-488).
  - Frontend & tools: `SirenConfigTab.tsx` → `components/siren/{SirenActivationCard,SirenVoiceCard,SirenAdvancedCloudCard}.tsx` + `constants.ts` / `types.ts` (CORE-485); `tools/agent_sandbox/sandbox.py` → compatibility shim + `config.py`, `memory_store.py`, `llm_client.py`, `tool_defs.py`, `mock_executor.py`, `agent.py`, `cli.py` (CORE-482); `tools/whatsapp_bridge/index.mjs` → thin entrypoint + `lib/{config,deps,directory,inbound,server,session,utils}.mjs` (CORE-486).
- **CORE-502 — Radar de Aegis accessibility & UX polish (`shell/ui`)**: separated the refresh control from the expand button, added `aria-label`/`title`, `aria-expanded`/`aria-controls`, `aria-busy`, decorative `aria-hidden` icons, `role="switch"` for standing orders, visible `:focus-visible` outlines (global and on plan step editors), higher contrast state text, `title` tooltips on truncated text, and clear loading/empty/error states with retry (`role="status"` / `role="alert"`) plus i18n keys in Spanish and English.
- **Governance reconciliation (PR #412)**: updated `TICKETS_MASTER.md`, ticket states and this changelog for EPIC 62–70 before the modularization and QA batch.

### Fixed
- **CORE-498 — Model/tool capability contract and 429 fallback closure**: added `ModelCapabilities` / `ModelEntry::capabilities()` with effective `supports_tools` (catalog + runtime probe). Tool-dependent turns (tools active in chat, or any subagent turn) now route only to tool-capable models, reject incapable `model_override`s and fail with an explicit actionable error when no capable candidate exists, including after a 429 excludes the primary. Fallback chains and all failover loops skip text-only models. Tool serialization is gated by capability (`ToolRegistry::serialize_tools_for_model` / `agent_tools_for_model`) so text-only models never receive tool schemas; routing/fallback logs include effective `supports_tools` and `tools_sent`. Tests cover catalog contract, tool-required rejection, 429 capable/incapable fallback and serializer gating.
- **CORE-496 — Unified safe command executor (no shell interpolation)**: added `ank_core::executor::command` with argv allowlist, shell-operator/metacharacter rejection, `..` blocking, workspace-confined cwd, real timeout with child kill, UTF-8-safe 8KB output truncation and safe builtins (`echo`/`pwd`/`ls`/`cat`/`head`/`tail`). `execute_command`, `TerminalExecutor` and `Syscall::Exec` now use this single path; privileged `apt-get`/`sudo` auto-install was removed from the agent loop. Tool description and specialist prompt now match the real 300s (`AEGIS_COMMAND_TIMEOUT`) timeout and 8KB truncation; tests cover allowlist, metacharacters, timeout and truncation.
- **CORE-477 — Radar undo N+1 removed + observability**: the Radar endpoint now loads undo entries in one batch (`get_undo_entries`) instead of one query per opportunity, and logs `latency_ms` plus section counts on success (and error context on failure) without tenant ids or payloads.
- **ReAct Multi-Provider Failover & Empty Stream Recovery (`chal/mod.rs`, `router/mod.rs`)**:
  - Added `CognitiveRouter::decide_excluding` bypassing sticky model cache to cycle up to 3 provider/model hops across primary request errors, mid-stream failures, and post-tool empty completions (`stream_was_empty`), plus provider-aware tool re-serialization in `execute_agent_loop`.
  - Added `StreamTextSanitizer`, cross-iteration paragraph separators, and tightened `is_status_query` matching so conversational confirmations (such as `"ya está conectado"`) no longer misfire as agent-status shortcuts.
- **Video Request Routing, History Recovery & Supervisor Failure Reporting (`chal/mod.rs`, `router/modules.rs`, `orchestrator.rs`)**:
  - Prevented `is_video_production_request` and `is_video_advisory_or_followup_query` prompts from being misclassified into `spawn_agent(role="project_supervisor")` by `is_technical_request` / `CHAL Guard`.
  - Fixed `if recovered` empty-stream failover exit in `execute_with_decision` so text-only video promises from fallback models still flow through `CHAL Guard` (`resolve_video_request_prompt` + `video_produce_auto`), and handled mid-stream interruptions and short follow-up nudges cleanly.
  - Fixed `VideoScene` flexible parsing (`parse_flexible_scenes`, `#[serde(default)]` on `id`/`order`/`title`), LLM storyboard `fallback_chain` retries, and `split_text_to_scenes` (`extract_structured_scenes_from_prompt` + `strip_video_command_boilerplate`) so explicit numbered or parenthesized scenes produce clean narration without reading meta-instructions aloud.
  - Emitted `AgentEvent::Spawned`, `AgentEvent::StateChanged("Failed: ...")`, and `AgentEvent::SupervisorCompleted` error notifications from `orchestrator.rs` so background task failures surface visibly in chat.
- **SSE Multi-Byte UTF-8 Streaming (`chal/drivers/cloud.rs`)**: Switched cloud driver SSE line reading from lossy chunk-level UTF-8 decoding to byte-buffered `decode_next_sse_line_from_buf` over `Vec<u8>` so split multi-byte characters are preserved intact.
- **WhatsApp Contact Directory & History Ordering (`tools/whatsapp_bridge/index.mjs`)**:
  - Merged and deduplicated `@lid` vs `@s.whatsapp.net` entries by extracted digits (`buildMergedDirectory`), added accent/punctuation-insensitive matching across `name`/`verifiedName`/`notify`, exposed `GET /contacts`, raised caps (`MAX_CHATS = 300`, `MAX_CONTACTS = 2000`), and preserved timestamps in `messaging-history.set`.

### Planned
- Satellite & Cloud Mobile App completion (`app/` client)
- Minimal immutable self-hosted Linux distribution (`distro/`)
- Performance optimization and local vector database scaling (LanceDB L3)

---

## [1.1.0] — 2026-05-26

### Added
- **Epic 51: Model Intelligence** — Integrated PinchBench, Ollama Cloud support, real-time CMR v2 context scoring, and symmetric local-first routing.
- **Epic 52: Voice Quality** — Stabilized Siren audio streaming protocol, transitioned WebSocket to WebRTC/WebTransport channels, and added hardware-level mic-mute feedback loops during TTS.
- **Epic 53: Stabilization** — Realized ReAct LLM execution in `run_agent_loop`, integrated administrative service management, and created real-time Dashboard observability widgets (Kanban, API costs) with true multi-tenant database isolation.
- **Epic 54: Aegis Connect** — Implemented persistent secure WebSocket tunnels linked to Orion ID accounts, replacing ephemeral/random Cloudflare Quick Tunnels.
- **CORE-150: Sandbox Scripting** — Created Maker Capability for autonomous runtime JS sandboxing inside secure enclaves.
- **CORE-151: Project Context Integration** — Integrated active project file state, Git branch tracking, and VCM (Virtual Context Manager) deep context scoring.

---

## [1.0.0] — 2026-04-28

### Summary
First public release of Aegis Core — the unified monorepo replacing the legacy
multi-repo architecture (Aegis-ANK + Aegis-Shell + Aegis-Installer).

### Added
- **Single Rust binary** (`ank-server`) — HTTP API, WebSocket, and embedded React UI in one executable with no runtime dependencies (Epic 32)
- **Citadel Protocol** — Zero-Trust multi-tenant authentication at every layer
- **Virtual Context Manager (VCM)** — L1/L2/L3 memory hierarchy per tenant
- **Cognitive Model Router (CMR)** — dynamic model selection and optimization (Epic 42)
- **Hierarchical Multi-Agent Orchestration** — AgentTree, AgentOrchestrator, ProjectRegistry, SYS_AGENT_SPAWN syscall (Epic 43)
- **Developer Workspace** — integrated terminal, file browser, Git operations, GitHub PR manager with CI polling (Epic 44)
- **Cognitive Agent Architecture** — per-agent context budgets, instruction loading, state persistence, WebSocket agent event stream (Epic 45)
- **Cloudflare Tunnel integration** — automatic HTTPS remote access without port forwarding
- **Unified installer** — `install.sh` with native (systemd) and Docker modes, interactive setup, multi-arch (x86_64 + arm64)
- **Aegis CLI** — `aegis status/version/logs/diag/start/stop/restart/token/update`
- **Mobile app** — React Native / Expo client (in progress)
- **Plugin system** — Wasm-based plugin loading
- **Siren Protocol** — VAD + STT + TTS audio pipeline
- **MCP client** — Model Context Protocol integration

### Architecture
- Replaced Python BFF translation layer with direct Axum HTTP server
- SQLCipher encrypted data store per tenant
- DAG compiler for cognitive process scheduling
- gRPC :50051 for external CLI and multi-node federation

### Epics completed
- Epic 32: Unification (single binary)
- Epic 42: Realignment (auth, OAuth, model router, technical debt)
- Epic 43: Hierarchical Multi-Agent Orchestration
- Epic 44: Developer Workspace
- Epic 45: Cognitive Agent Architecture
- Epic 46: Public Launch (docs, community, open source health)

---

*Older development history predates this changelog and is available in git log.*
