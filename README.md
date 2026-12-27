# Aegis OS — Self-Hosted AI Operating System & Autonomous Personal Assistant

> **A private, zero-panic Rust cognitive kernel that unifies 14+ LLM providers, multi-account failover, local models, encrypted memory, and non-blocking multi-agent orchestration inside one single binary.**
>
> 🌐 **[🇪🇸 Leer en Español](README.es.md)** · **[🗺️ Architecture Map](docs/ARCHITECTURE_MAP.md)** · **[⚡ Router v3 Spec](docs/architecture/router_v3.md)** · **[🛠️ Autonomous Engineering](docs/architecture/autonomous_engineering.md)** · **[🧪 Try the Brain in 30s (`agent_sandbox`)](tools/agent_sandbox/README.md)** · **[🤝 Contribute](CONTRIBUTING.md)**

[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL--3.0-blue.svg)](LICENSE)
[![Build & Test](https://github.com/Gustavo324234/Aegis-Core/actions/workflows/publish-native.yml/badge.svg)](https://github.com/Gustavo324234/Aegis-Core/actions)
[![Rust Version](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](Cargo.toml)
[![Architecture: Zero--Panic](https://img.shields.io/badge/Kernel-Zero--Panic-green.svg)](ARCHITECTURE.md)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-%E2%9D%A4-pink?logo=github)](https://github.com/sponsors/Gustavo324234)

---

## Why Aegis OS?

Most open-source AI assistants are fragile Python wrappers glued to a single LLM API key. The moment a rate limit hits or a task needs parallel execution, they stall, lose context, or leak data.

**Aegis OS** is engineered like an operating system in **Rust** (`ank-server`). You interact through **one infinite encrypted conversation** while the deterministic kernel schedules models, isolates accounts, runs autonomous background workers, and protects your data locally via **Citadel SQLCipher enclaves**.

| Core Pillar | What It Solves in Production | Key Engineering Highlights |
| :--- | :--- | :--- |
| **🧠 Cognitive Router v3** | Free/low-cost APIs hit `429`, `402`, or stall mid-task — and multi-account keys normally block each other. | **14+ OpenAI-compat providers** (Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral, DeepSeek, OpenRouter, Anthropic, OpenAI, xAI, Ollama, Ollama Cloud) + **opt-in local CLI harnesses** (`claude`, `opencode`, `freebuff`, `codex`, `gemini`). Per-account `KeyHealthMatrix`, proactive `x-ratelimit-*` cooldowns, 60s TPM window, `8s` Fast-TTFT multi-iteration failover, and live benchmark + Bayesian calibration. |
| **⚖️ Hybrid Local / Cloud Inference** | Teams need privacy-first local models when offline or sensitive, and cloud frontier power when needed. | Explicit `LocalOnly`, `Hybrid`, and `CloudOnly` modes persisted end-to-end, Free-First Intelligent banding (Band 0 free → Band 1 ultra-low-cost → Band 2 frontier/CLI), deterministic context compaction, and anti-loop guards. |
| **🛡️ Zero-Panic Rust Kernel & Citadel Privacy** | Personal and developer data (keys, finances, repos, messages) cannot sit in plaintext or crash on panics. | Single native binary (`ank-server`) with `clippy::unwrap_used` and `clippy::expect_used` denied at CI, per-tenant SQLCipher encrypted enclaves, auth/owner-gated MCP routes, TLS private-key hardening (`chmod 600`), and centralized secret redaction. |
| **⚡ Autonomous Engineering Pipeline** | Single-thread chat loops freeze while coding, auditing repos, or running shell commands — and unchecked edits break builds. | 4-stage `engineering_pipeline.rs` (`planning` → isolated reusable Git worktrees `slot-0`/`slot-1` → execute/verify/cross-model adversarial review → PR & safe auto-merge), mechanical runtime guards (`check_truncated_write`, `shell_mismatch_hint`, `NoProgressDetector`, `sccache` detection), evolutionary `ProjectLedger` v2, and `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` attribution. |
| **📚 Infinite Memory & 24/7 Proactive Engine** | Stateless threads forget preferences, commitments, and ongoing projects. | Layered L1/L2/L3 (LanceDB) memory, semantic personal ledger, `Chronos` idle consolidation & Night Shift governance (`MorningBriefing`), and non-intrusive Radar proactive action cards. |
| **🌐 Omnichannel & Extensible** | Assistants locked inside one web tab are hard to use daily. | Embedded React UI + **Router v3 Inspector**, Aegis Connect WSS relay + mobile app, WhatsApp (Baileys) & native Telegram bot, Siren Voice, Integrated Chromium CDP Browser, MCP client, and Wasm plugin SDK. |

---

## ⚡ Try the Aegis Brain in 30 Seconds (Zero Rust Build Required)

Want to test Aegis's conversational memory, semantic expense tracking, and background workers right now—or contribute prompt/tool improvements without compiling Rust? Run the standalone **Agent Sandbox** (requires only Python 3.10+):

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core

# Configure a free Gemini or OpenRouter API key in .env (or use --provider ollama)
python tools/agent_sandbox/sandbox.py

# Or run the automated 5-scenario Personal Assistant verification suite:
python tools/agent_sandbox/sandbox.py --test

# On Windows, launch both the isolated test web server (http://localhost:8090) and CLI:
run_sandbox.bat   # Use run_sandbox.bat --server-only to launch only the test server
```

See [tools/agent_sandbox/README.md](tools/agent_sandbox/README.md) for all interactive commands (`/memoria`, `/gastos`, `/chronos`, `/jobs`).

> **Memory backup note:** `python tools/agent_sandbox/memory_backup.py backup` creates a versioned, SHA-256-verified backup of sandbox memory (`--include-tenant-db` adds an encrypted SQLCipher tenant DB snapshot; never commit backups). See [Memory backup & restore](tools/agent_sandbox/README.md#-memory-backup--restore-core-430).

---

## 🎬 System Showcase & Execution Flow

```
[ User in Single Infinite Chat ]
       │
       ├──> "Add $10,000 from the supermarket"
       │         └──> [ Instant Personal Tool: log_expense_or_entry ]
       │              └──> Infers category "comida" ──> Updates Ledger ($10,000)
       │
       └──> "Build & test a Python expense report script in the background"
                 │
                 ▼
        ┌─────────────────┐
        │   Aegis Chat    │ (Main Conversational Conductor — Never Blocks)
        └────────┬────────┘
                 │  (Spawns Non-Blocking Background Worker)
                 ▼
     ┌───────────────────────┐
     │ Background Specialist │ (Worker Process)
     └───────────┬───────────┘
                 │
       ┌─────────┼─────────┐
       ▼         ▼         ▼
  [ Filesystem ] [ Terminal ] [ Web Search ]
       │         │         │
       └─────────┼─────────┘
                 ▼
  🔔 Live Notification injected back into Infinite Chat
```

**Core engineering pillars:**

- **LLMs as ALUs** — language models are probabilistic compute units under a deterministic scheduler, not oracles
- **Zero-Panic kernel** — written in Rust with `clippy::unwrap_used` denied at CI level
- **Citadel Protocol** — Zero-Trust multi-tenant authentication and SQLCipher encryption at every layer
- **One binary** — `ank-server` serves the HTTP API, WebSocket streams, and the React UI with no external runtime
- **Aegis Connect** — secure, persistent WebSocket tunnels mapping your local instance to a permanent URL via Orion ID

---

## Architecture

```
Browser / Mobile App
        │  HTTP + WebSocket
        ▼
 ank-server  (single Rust binary)
        │
        ├── ank-http    HTTP :8000  — REST API, WebSocket, embedded React UI
        ├── ank-core    Cognitive engine — scheduler, VCM, agents, DAG, plugins
        └── gRPC :50051 — internal communication, multi-node federation
```

### Cognitive Execution Loop

The diagram below illustrates how client interactions flow deterministically through the HTTP/WebSocket gateway, the cognitive scheduler (`ank-core`), the multi-tenant encrypted database enclave (Citadel SQLCipher), and external LLM inference providers:

```mermaid
sequenceDiagram
    autonumber
    participant User as User / Client UI
    participant Server as ank-http (Axum :8000)
    participant Core as ank-core (CognitiveHAL)
    participant Orch as AgentOrchestrator
    participant Enclave as Citadel Enclave (SQLCipher)
    participant LLM as Provider / LLM (CMR)

    User->>Server: HTTP Request / WS Frame
    Server->>Core: Authenticate & Authorize (Citadel Token)
    Core->>Enclave: Load Session Context & Memory Layers (L1/L2/L3)
    Enclave-->>Core: Return Tenant Context & Memory Vectors
    Core->>Orch: Spawn / Resume Agent Task Tree
    Orch->>LLM: Ingest System Prompt & Dispatch Tool Call
    LLM-->>Orch: Tool Call Execution / Response Stream
    Orch->>Core: Run Kernel Syscall (FS/Git/Terminal/DB)
    Core->>Server: Push Live Event Stream via WebSocket
    Server-->>User: Render Streamed Output in UI
    Orch->>Enclave: Persist Project Ledger & Conversation State
```

The system is multi-tenant: each tenant gets an isolated cognitive environment with its own memory layers (L1/L2/L3), agent tree, and encrypted data store (SQLCipher).

See [ARCHITECTURE.md](ARCHITECTURE.md) for full detail.

---

## Quick Install

> [!IMPORTANT]
> **Secure On-boarding & Cryptographic Hygiene**:
> The `install.sh` and `install.ps1` scripts automatically verify the cryptographic SHA256 checksums of all native binaries and compressed UI assets before extraction.
> If you prefer to inspect and audit the scripts before executing them (strongly recommended for production and secure environments):
> 
> * **Linux/macOS:**
>   ```bash
>   curl -fsSL -o install.sh https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh
>   less install.sh # Inspect script contents
>   sudo bash install.sh
>   ```
> * **Windows (PowerShell as Admin):**
>   ```powershell
>   Invoke-WebRequest -Uri https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 -OutFile install.ps1
>   Get-Content install.ps1 # Inspect script contents
>   PowerShell -ExecutionPolicy Bypass -File .\install.ps1
>   ```

Aegis ships pre-built native binaries for all major platforms. No compilation required.

> [!IMPORTANT]
> **HTTPS outside loopback:** In production, terminate TLS in front of Aegis — directly with `AEGIS_TLS_CERT` or through a reverse proxy/tunnel that sets `x-forwarded-proto: https`. The plain HTTP listener is intended for loopback/LAN development only. UI responses include CSP, `X-Frame-Options: DENY` and `X-Content-Type-Options: nosniff`; HSTS is emitted only on HTTPS requests. See [SECURITY.md](SECURITY.md#transport-security--security-headers).

### Linux (Ubuntu 22.04+ / Debian 12+)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

The installer guides you through:
1. **Installation mode** — Native (recommended) or Docker
2. **Inference profile** — Cloud (API keys), Local (Ollama), or Hybrid
3. **Hardware tier** — Laptop/VPS, Workstation, or SRE-grade server

After install, Aegis starts automatically and prints your setup URL:

```
################################################################
#          AEGIS OS — INSTALLATION COMPLETE                    #
################################################################

  Remote Access (HTTPS): https://your-tunnel.trycloudflare.com
  Local Setup URL:        http://192.168.1.x:8000?setup_token=...

  Token expires in 30 minutes.
  To regenerate: sudo aegis token
################################################################
```

### macOS (Apple Silicon & Intel)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

The same `install.sh` detects the platform and downloads the correct binary (`macos-arm64` or `macos-x86_64`).

### Windows (x86_64)

Run PowerShell **as Administrator**:

```powershell
irm https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 | iex
```

Aegis installs as a Windows Service (`AegisOS`) and starts automatically. The installer
also adds the `aegis` CLI to your `PATH` (open a new terminal), so the same commands from
the Linux CLI work — `aegis status`, `aegis logs`, `aegis diag`, `aegis update`. Standard
PowerShell service commands work too:

```powershell
Start-Service AegisOS
Stop-Service AegisOS
Restart-Service AegisOS
Get-Service AegisOS
```

### Docker Compose (1-Click Containerized Mode)

If you prefer running Aegis in an isolated container without installing host system packages:

```bash
curl -fsSL -o docker-compose.yml https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/docker-compose.yml
docker compose up -d
```

Aegis will spin up on `http://localhost:8000` with isolated data persistence in the `aegis_data` volume.

---

## Platform Support

Pre-built binaries are published for every commit to `main` (nightly) and every tagged release:

| Platform | Architecture | Binary |
|---|---|---|
| Linux | x86_64 | `ank-server-linux-x86_64.tar.gz` |
| Linux | ARM64 | `ank-server-linux-arm64.tar.gz` |
| macOS | Apple Silicon (ARM64) | `ank-server-macos-arm64.zip` |
| macOS | Intel (x86_64) | `ank-server-macos-x86_64.zip` |
| Windows | x86_64 | `ank-server-windows-x86_64.zip` |

All releases are available at [github.com/Gustavo324234/Aegis-Core/releases](https://github.com/Gustavo324234/Aegis-Core/releases).

---

## Aegis CLI

After installation, the `aegis` command is available system-wide on **Linux/macOS and Windows**.

> **Windows:** the installer deploys `aegis.ps1` plus an `aegis.cmd` wrapper and adds them to the system `PATH` (open a new terminal after installing). PowerShell service commands remain available as an alternative — see [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) for the full equivalents table.

### Status & Info

```bash
aegis status          # Service health and API connectivity
aegis version         # Installed version
aegis logs            # Follow live logs (last 100 lines)
aegis logs 200        # Follow last 200 lines
aegis diag            # Deep SRE diagnostic report
```

### Service Control

```bash
aegis start           # Start the service
aegis stop            # Stop the service
aegis restart         # Restart the service
aegis token           # Print setup URL with fresh token
aegis tunnel          # Manually start Cloudflare Tunnel
```

### Updates

```bash
aegis update           # Update to latest stable release (default)
aegis update --nightly # Update to latest nightly build from main
```

See [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) for full command reference and Windows equivalents.

---

## Build from Source

**Requirements:** Rust 1.80+, Node.js 20+, `protoc`

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core

# Full build: UI + embedded binary
make build-embed

# Run
./target/release/ank-server
```

Build options:

| Command | Output | Notes |
|---|---|---|
| `make build` | Binary + separate UI assets | Set `UI_DIST_PATH=shell/ui/dist` at runtime |
| `make build-embed` | Single self-contained binary | No external files needed |
| `./build.sh` | Same as `make build` | Shell script alternative |

---

## Repository Structure

```
aegis-core/
├── kernel/          Rust kernel
│   ├── crates/      Modular Rust architecture:
│   │   ├── ank-server       Main binary entrypoint (Axum + gRPC)
│   │   ├── ank-core         Cognitive engine — scheduler, VCM, agents, DAG
│   │   ├── ank-http         HTTP/WebSocket server (Axum) with embedded React UI
│   │   ├── ank-cli          Administrative CLI
│   │   ├── ank-mcp          Model Context Protocol client
│   │   ├── aegis-supervisor Rust-based process manager
│   │   ├── aegis-sdk        Wasm plugin SDK
│   │   ├── aegis-connect-relay  Aegis Connect relay — persistent WebSocket tunnels
│   │   └── ank-proto        Protobuf contracts & generated Rust code
│   └── proto/       Protobuf contracts (gRPC & Siren audio protocol)
├── shell/ui/        Web interface — React 18 / Vite / TypeScript / Tailwind
├── tools/
│   ├── agent_sandbox/      Python simulator, backup/restore CLI (memory_backup.py) & isolated web launcher (:8090)
│   ├── whatsapp_bridge/    Node.js Baileys sidecar — thin index.mjs + cohesive lib/ modules
│   └── antigravity_bridge/ Python SDK worker & IDE hooks for Antigravity agent delegation
├── app/             Mobile client — React Native / Expo (Satellite and Cloud modes)
├── installer/       Deployment — install.sh, install.ps1, aegis CLI, systemd service
├── docs/            ARCHITECTURE_MAP.md, architecture/{router_v3,autonomous_engineering}.md, guides & benchmarks
├── governance/      Tickets (TICKETS_MASTER.md), active epics, architecture docs
├── run_sandbox.bat  Windows sandbox launcher (test web server + interactive CLI)
└── distro/          NixOS immutable Linux distribution flake
```

---

## Completed Milestones & Active Roadmap

We believe in absolute engineering honesty. The core cognitive kernel, single-binary architecture, and Citadel protocol are fully validated and production-ready. Cutting-edge extensions (like real-time WebRTC voice streaming and the mobile app client) are currently active, functional experimental R&D layers to prevent technical bloat.

| Epic / Core Component | Description | Maturity / Status |
|---|---|---|
| Epic 32 | Unification — single Rust binary | `[Core / Stable]` ✅ Done |
| Epic 42 | Realignment — auth, OAuth, model router | `[Core / Stable]` ✅ Done |
| Epic 43 | Hierarchical Multi-Agent Orchestration | `[Core / Stable]` ✅ Done |
| Epic 44 | Developer Workspace (terminal, file browser, Git, PR manager) | `[Core / Stable]` ✅ Done |
| Epic 45 | Cognitive Agent Architecture | `[Core / Stable]` ✅ Done |
| Epic 47 | Agent Protocol v2 (Tool Use paradigm replacing text parsing) | `[Core / Stable]` ✅ Done |
| Epic 48 | Shell Observability (Dashboard real-time widgets & service tab) | `[Core / Stable]` ✅ Done |
| Epic 49 | Cognitive Loop (Multi-agent ReAct loop & memory layers) | `[Core / Stable]` ✅ Done |
| Epic 50 | Agent Inbox (Direct User-Supervisor thread exchanges) | `[Core / Stable]` ✅ Done |
| Epic 51 | Model Intelligence (Ollama Cloud, CMR v2 context scoring) | `[Core / Stable]` ✅ Done |
| Epic 53 | Stabilization (Real LLM agent loop, observability dashboard, SRE fixes) | `[Core / Stable]` ✅ Done |
| Epic 54 | Aegis Connect (Persistent WebSocket tunneling mapped to Orion ID) | `[Core / Stable]` ✅ Done |
| CORE-150 | Sandbox scripting (Maker Capability - autonomous JS sandbox) | `[Core / Stable]` ✅ Done |
| CORE-151 | Project context integration (Git/VCM active context tracking) | `[Core / Stable]` ✅ Done |
| Epic 46 | Public Launch (docs, community, open source health) | `[Core / Stable]` ✅ Done |
| Epic 58 | **Personal Assistant Experience, Zero-Friction UX & Community Onboarding** | `[Core / Stable]` ✅ Done ([EPIC 58](governance/EPIC_58_PERSONAL_ASSISTANT_UX_AND_COMMUNITY.md)) |
| Epic 59 | **Antigravity SDK Delegation, Bidirectional IDE Bridge & Voice/Identity Studio** | `[Core / Stable]` ✅ Done ([EPIC 59](governance/EPIC_59_ANTIGRAVITY_SDK_AND_VOICE_IDENTITY.md)) |
| Epic 60 | **Real-World Channels (WhatsApp & Google Calendar), Chat UX & ReAct Resilience** | `[Core / Stable]` ✅ Done ([EPIC 60](governance/EPIC_60_REAL_WORLD_CHANNELS_OAUTH_AND_RESILIENCE.md)) |
| Epic 61 | **Sandbox Promotion, Security Hardening & SRE Maturation** | `[Core / Stable]` ✅ Done ([EPIC 61](governance/EPIC_61_SANDBOX_PROMOTION_AND_SRE.md)) |
| Epic 62 | **Cognitive Efficiency (-60%–75% Tokens), CMR v4 & 2026 Model Matrix** | `[Core / Stable]` ✅ Done ([EPIC 62](governance/EPIC_62_COGNITIVE_EFFICIENCY_AND_MODELS_2026.md)) |
| Epic 63 | **Hands-Free Voice Biometrics (56-dim), Breath-Aware VAD & Native Android/PC Assistant** | `[Core / Stable]` ✅ Done ([EPIC 63](governance/EPIC_63_VOICE_BIOMETRICS_WAKEWORD_AND_NATIVE_ASSISTANT.md)) |
| Epic 68 | **Surgical Modularization & Code Health** (all legacy file-size ceilings removed) | `[Core / Stable]` ✅ Done ([EPIC 68](governance/EPIC_68_MODULARIZATION_AND_CODE_HEALTH.md)) |
| Epic 69 | **Aegis Away From Home** (public WSS relay + `node_id` + offline-first mobile app) | `[Core / Stable]` ✅ Done ([EPIC 69](governance/EPIC_69_AEGIS_AWAY_FROM_HOME.md)) |
| Epic 70 | **Anticipatory Intelligence, Outbox Resilience & Utility Learning** (Radar de Aegis) | `[Core / Stable]` ✅ Done ([EPIC 70](governance/EPIC_70_ANTICIPATORY_PROACTIVITY_AND_OUTBOX_RESILIENCE.md)) |
| Epic 71 | **Hybrid Local/Cloud Inference, Deterministic Compaction & Smoke Eval Suite** | `[Core / Stable]` ✅ Done (`12/12`, `agent_eval_smoke`) |
| Epic 72 | **Cognitive Router v3** — Multi-Account Isolation, Fast-TTFT Failover, Live Benchmarks, Universal Providers & CLI Harnesses | `[Core / Stable]` ✅ Done ([EPIC 72](governance/EPIC_72_COGNITIVE_ROUTER_V3.md) · [Spec](docs/architecture/router_v3.md)) |
| Epic 52 | Voice Quality (Siren WebRTC stream stabilization & mic-mute feedback) | `[Experimental / R&D]` 🧪 Active R&D |
| Epic 55 | Mobile App (Satellite and Cloud modes with Orion ID & Web integration) | `[Experimental / R&D]` 🧪 Active R&D |

---

### Known Limitations & Active R&D Boundaries

To maintain engineering honesty, we clearly distinguish between our battle-tested deterministic core and experimental R&D features:

* **Core & Kernel Engine (`ank-server`, `ank-core`, `ank-http`)**: Fully stable, tested with unit/integration suites, and enforced Zero-Panic in production.
* **Siren Voice Protocol (`Epic 52`)**: Real-time WebRTC audio streaming is functional but considered `[Experimental]`. Audio quality and latency depend heavily on client browser WebSockets/WebRTC codecs and local STT/TTS engine availability.
* **Mobile Client (`Epic 55` / `app/`)**: The React Native Expo client supports Orion ID authentication and workspace web redirection, but native background sync remains `[Experimental]`.
* **Maker Capability (`CORE-150`)**: Script sandbox execution operates in a restricted environment, but advanced multi-threading within custom WASM plugins is an evolving R&D module.

---

## Roadmap

- [ ] `distro/` — minimal immutable self-hosted Linux distribution
- [ ] Cognitive Loop performance optimization and local vector database scaling (LanceDB L3)

---

## Contributing

Aegis is open source and welcomes contributions.

Read [CONTRIBUTING.md](CONTRIBUTING.md) to get started. All contributions — code, docs, translations, bug reports — are valued.

The project uses a ticket-driven workflow. Check [governance/TICKETS_MASTER.md](governance/TICKETS_MASTER.md) for open work.

---

## Supporting the Project

Aegis is built and maintained by a solo developer. If it's useful to you, consider supporting its development:

- ⭐ **Star the repo** — helps with visibility
- 🐛 **Report bugs** — open an issue
- 💬 **Spread the word** — share with people building AI systems
- ❤️ **Sponsor** — [github.com/sponsors/Gustavo324234](https://github.com/sponsors/Gustavo324234)

Sponsorships go directly toward development infrastructure: compute, API costs, and tooling.

---

## Cognitive Router v3 & Live Quality Intelligence (`EPIC 72`)

Aegis routes every turn using **account-isolated health tracking**, **proactive rate-limit header awareness**, **split Fast-TTFT timeouts**, and **two-layer quality scoring** (versioned benchmark feed + local Bayesian empirical outcomes), cutting wasted retries and keeping free/low-cost multi-provider setups fast and resilient.

### Key Router v3 Capabilities
1. **Per-Account `KeyHealthMatrix` & Failure Classification:** `429`, `402`, `401`, and `limit: 0` isolate strictly to the failing `key_id` (or `(key_id, model_id)`), never blocking healthy sibling accounts on the same provider. Infrastructure faults (`5xx` / `TTFT timeout`) skip sibling keys and jump directly to another provider.
2. **Proactive `x-ratelimit-*` & 60s TPM Pre-Consumption:** Parses remaining request/token headers on `200 OK` responses to cool down near-exhausted keys **before** hitting `429`, plus a sliding 60s token bucket to prevent predictable `413` bursts.
3. **Multi-Iteration Failover & Split Timeouts:** Recovers cleanly in **any ReAct loop iteration** with `8s` TTFT timeout for `:free`/fallback endpoints, `15s` standard, `25s` reasoning, and `15s` stream-idle guard — measuring `ttft_ewma_ms` exclusively on successful streams.
4. **Universal Provider Matrix & Local CLI Harnesses:** Native OpenAI-compat support for **Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Direct, OpenRouter, Anthropic, OpenAI, xAI, Ollama, and Ollama Cloud** — plus opt-in `CliHarnessDriver` (`claude`, `opencode`, `freebuff`, `codex`, `gemini` CLI) and live visibility in **Settings → Engine → Router v3 Inspector** (`GET /api/router/v3/inspector`).
5. **Two-Layer Live Benchmarks (`kernel/config/benchmarks_v3.json`):** Refreshed weekly via `.github/workflows/update_benchmarks.yml` and blended with local Bayesian empirical outcomes once `total >= 3`.

See [docs/architecture/router_v3.md](docs/architecture/router_v3.md), [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md), and [docs/BENCHMARKS_PINCHBENCH.md](docs/BENCHMARKS_PINCHBENCH.md) for full details.

For real-world operational notes and SRE resilience experiences, see [docs/DOGFOODING.md](docs/DOGFOODING.md).

---

## Philosophy

Aegis is built on a few firm beliefs:

**LLMs are ALUs, not oracles.** A language model is a probabilistic compute unit that transforms tokens. The system's intelligence comes from the deterministic layer that orchestrates those transforms — the scheduler, the memory hierarchy, the agent tree. The model is a tool, not the mind.

**Kernel-level cognition.** AI workloads should be managed the same way an OS manages processes: scheduling, isolation, resource limits, inter-process communication. Not as a library call, as a kernel service.

**One binary.** Operational complexity is a form of technical debt. A system that runs as a single executable, with no Python runtime, no Node daemon, no Docker required, is a system that can actually be maintained.

---

## License

GNU Affero General Public License v3.0 (`AGPL-3.0-only`) — see [LICENSE](LICENSE). Commercial licensing for proprietary/closed-source deployments is available by contacting the author.

Copyright (c) 2026 Gustavo Aversente
