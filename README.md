<p align="center">
  <img src="docs/assets/logo.png" alt="Aegis OS logo" width="88" />
</p>

# Aegis OS

> **The self-hosted AI assistant that keeps working when free API tiers run out.**
>
> One Rust binary. Multi-user, encrypted per user. Bring your free keys (Gemini, Groq, Cerebras, OpenRouter, GitHub Models… 14+ providers) — Aegis rotates accounts and providers before you hit the 429 wall.

[🇪🇸 Leer en Español](README.es.md) · [🗺️ Architecture Map](docs/ARCHITECTURE_MAP.md) · [⚡ Router v3 Spec](docs/architecture/router_v3.md) · [📊 Benchmarks](docs/BENCHMARK.md) · [🤝 Contribute](CONTRIBUTING.md)

[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL--3.0-blue.svg)](LICENSE)
[![Build & Test](https://github.com/Gustavo324234/Aegis-Core/actions/workflows/publish-native.yml/badge.svg)](https://github.com/Gustavo324234/Aegis-Core/actions)
[![Rust Version](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](Cargo.toml)
[![Zero-Panic CI](https://img.shields.io/badge/Kernel-Zero--Panic%20CI-green.svg)](ARCHITECTURE.md)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-%E2%9D%A4-pink?logo=github)](https://github.com/sponsors/Gustavo324234)

<!-- TODO: docs/assets/demo.gif -->
> **Demo video coming soon.** A short walkthrough showing live 429 failover in the Router Inspector, encrypted multi-user setup, and non-blocking background tasks is in preparation.

---

## Why Aegis?

If you run a personal or small-team AI assistant on free or low-cost API tiers, hitting `429 Too Many Requests`, `402`, or a stalled stream breaks your flow. Aegis is designed around that reality:

1. **Resilient Router v3 across free tiers:** Pool multiple accounts and 14+ OpenAI-compatible providers (Gemini, Groq, Cerebras, SambaNova, GitHub Models, Mistral, DeepSeek, OpenRouter, Anthropic, OpenAI, xAI, Ollama, and Ollama Cloud) plus optional local CLI harnesses. Errors isolate to the failing key, proactive `x-ratelimit-*` headers cool down near-exhausted keys before a `429`, and failed turns rotate cleanly mid-loop.
2. **One binary, multi-user, encrypted per user:** Install `ank-server` on your VPS or home server and give accounts to your family or small team. Each user gets an isolated, SQLCipher-encrypted database enclave with no Python or Node runtime required for the core server.
3. **Persistent memory and non-blocking agents:** Keep one continuous conversation while background workers handle longer tasks (files, commands, web searches) and report back without freezing your chat.
4. **Drop-in OpenAI-compatible `/v1` gateway:** Create scoped, inference-only virtual keys (`sk-aegis-...`) in **Settings → Engine → Router v3 Inspector** and point your IDE, CLI, or scripts at `http://localhost:8000/v1` to reuse the same anti-`429` pool (no tools, workspace, or memory access exposed).
5. **Channels where you already are:** Embedded React Web UI (including a live Router v3 Inspector), plus beta integrations for Telegram, WhatsApp, MCP, and Google Calendar.

---

## Use Aegis as an OpenAI-Compatible Gateway (`/v1`)

Already have editors, scripts, or tools that speak the OpenAI API? Point them at Aegis with a stateless virtual key (`sk-aegis-...`) generated in **Settings → Engine → Router v3 Inspector**:

```bash
curl http://localhost:8000/v1/chat/completions \
  -H "Authorization: Bearer sk-aegis-your-virtual-key" \
  -H "Content-Type: application/json" \
  -d '{"model":"auto","messages":[{"role":"user","content":"Hello!"}]}'
```

Virtual keys are strictly **inference-only** (`scope: inference`): they reuse Router v3 failover and `x-ratelimit-*` cooldowns without exposing shell commands, files, or tenant memory. See reproducible resilience and isolation numbers in [docs/BENCHMARK.md](docs/BENCHMARK.md).

---

## Quickstart (60 seconds)

Pre-built native binaries are published for Linux (`x86_64`, `arm64`), macOS (`arm64`, `x86_64`), and Windows (`x86_64`). Installers verify SHA-256 checksums before extracting.

> **Security note:** Inspect install scripts before piping them into a shell if you prefer, and terminate HTTPS in front of Aegis (reverse proxy/tunnel or `AEGIS_TLS_CERT`) for any deployment outside localhost. See [SECURITY.md](SECURITY.md).

### Linux & macOS (Local user install — no `sudo`)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | bash
```

Installs into `~/.local/bin` and `~/.local/share/aegis` with SHA-256 verification. Works on Linux (`x86_64`, `arm64`) and macOS (Apple Silicon `arm64` & Intel `x86_64`).

### Linux Server / VPS (`systemd` daemon)

```bash
curl -fsSL https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.sh | sudo bash
```

### Windows (PowerShell as Administrator)

```powershell
irm https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/install.ps1 | iex
```

### Docker Compose (zero-config)

```bash
curl -fsSL -o docker-compose.yml https://raw.githubusercontent.com/Gustavo324234/Aegis-Core/main/installer/docker-compose.yml
docker compose up -d
```

No `.env` required: on first boot `ank-server` auto-generates and persists a master root key inside the `aegis_data` volume (you can still pass `AEGIS_ROOT_KEY` explicitly for external secret management).

After startup, open the setup URL printed by the installer (default `http://localhost:8000`), add at least one free API key (e.g. Gemini or OpenRouter) in **Settings → Engine**, and start chatting.

---

## Try Without Installing (Python Sandbox)

Want to test Aegis's conversational memory, expense tracking, and background jobs without installing the binary or compiling Rust? Run the standalone Python sandbox (Python 3.10+):

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core
python tools/agent_sandbox/sandbox.py
```

On Windows, you can launch the isolated test web server (`http://localhost:8090`) and CLI with `scripts\run_sandbox.bat`. See [tools/agent_sandbox/README.md](tools/agent_sandbox/README.md).

---

## Maturity (Honest Status)

Aegis is actively developed and entering **public beta**. We separate the parts we rely on daily from newer or experimental modules:

| Status | Components |
| :--- | :--- |
| **Stable** | Cognitive Router v3, single Rust binary (`ank-server`) & checksum-verified installers, multi-tenant SQLCipher enclaves, embedded React Web UI chat, layered memory, `aegis` CLI |
| **Beta** | Autonomous engineering pipeline, Night Shift / AutoDev, proactive Radar, WhatsApp & Telegram bridges, MCP client, Chromium CDP browser, Google Calendar |
| **Experimental (Labs)** | Siren voice / biometrics / wake-word, mobile app (`app/`), Maker / Wasm plugin sandbox, Video Studio, NixOS distro flake (`distro/`), Aegis Connect relay / Orion ID |

---

## When to Use Aegis

Aegis is built for people and small teams who want:

- **Zero-dependency deployment:** a single native Rust binary instead of multi-container database and runtime stacks.
- **Uninterrupted free & hybrid inference:** automatic account and provider rotation when individual free API keys hit `429` limits.
- **True per-user isolation on a shared server:** separate SQLCipher-encrypted enclaves per user on a modest VPS or home machine.
- **Continuous background execution:** long-running tasks that report back into one persistent chat without blocking the conversation.

---

## Architecture

```text
Browser / Channels (Web UI, Telegram, WhatsApp, MCP)
                │  HTTP + WebSocket
                ▼
         ank-server (single Rust binary)
                ├── ank-http   HTTP :8000 — REST API, WebSocket, embedded React UI
                ├── ank-core   Cognitive Router v3, memory, scheduler, background agents
                └── gRPC       Internal communication (:50051)
```

Key design choices:
- **LLMs as probabilistic compute units:** A deterministic Rust scheduler handles retries, rate limits, isolation, and tool boundaries.
- **Zero-panic CI discipline:** Non-test Rust code denies `clippy::unwrap_used` and `clippy::expect_used` in CI.
- **Deep dives:** [ARCHITECTURE.md](ARCHITECTURE.md) · [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md) · [docs/architecture/router_v3.md](docs/architecture/router_v3.md) · [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) · [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md)

---

## Build from Source

**Requirements:** Rust 1.80+, Node.js 20+, `protoc`

```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core
make build-embed
./target/release/ank-server
```

---

## Common CLI Commands

```bash
aegis status            # Service health and API connectivity
aegis version           # Installed version
aegis logs 200          # Follow recent logs
aegis diag              # Diagnostic report
aegis update            # Update to latest stable release
aegis update --nightly  # Update to latest build from main
```

See [docs/CLI_REFERENCE.md](docs/CLI_REFERENCE.md) for the full command reference and Windows equivalents.

---

## Project Status & Contributing

**Built by a solo developer, actively looking for contributors.**

After 9 months of building Aegis alone, I'm opening it up to collaborators who care about resilient self-hosted AI, Rust systems engineering, or clean local-first UX.

- Pick up a starter task in [GitHub Issues (`good first issue`)](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22) or browse the curated catalog in [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md)
- Read [CONTRIBUTING.md](CONTRIBUTING.md) for the 5-minute setup guide (no CLA — inbound = outbound `AGPL-3.0-only`)
- Check [docs/DOGFOODING.md](docs/DOGFOODING.md) for honest operational notes
- Help by reporting bugs, testing free-tier provider quirks, improving docs, or starring the repo

### Sponsor

If Aegis saves you time or API bills, you can support compute and testing costs via [GitHub Sponsors](https://github.com/sponsors/Gustavo324234).

---

## License

GNU Affero General Public License v3.0 (`AGPL-3.0-only`) — see [LICENSE](LICENSE). Commercial licensing for proprietary deployments is available by contacting the author.

Copyright (c) 2026 Gustavo Aversente
