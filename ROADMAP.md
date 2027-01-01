# Aegis OS — Public Roadmap

> Honest view of what is stable, in beta, experimental, and coming next.

## Stable
- **Cognitive Router v3** — multi-account key pooling, rate-limit header awareness, latency/TTFT tracking, live quality benchmarks, and mid-loop failover across 14+ cloud and local providers.
- **Single Rust binary & installers** — native builds for Linux (`x86_64`, `arm64`), macOS (`arm64`, `x86_64`), and Windows (`x86_64`) with SHA-256 verification and Docker Compose support.
- **Multi-tenant SQLCipher enclaves** — per-user encrypted storage with isolated tenants.
- **Embedded React Web UI** — unified chat interface, Router v3 Inspector, and settings.
- **Layered memory** — persistent conversation context and personal ledger.
- **`aegis` CLI** — status, logs, diagnostics, restart, and updates across Linux/macOS and Windows.

## Beta
- **Autonomous engineering pipeline** — isolated Git worktrees, build/test verification, cross-model review, and PR workflows.
- **Night Shift / AutoDev** — scheduled background missions with morning briefings and isolated branch pushes.
- **Anticipatory Radar** — proactive reminders, calendar checks, and sandboxed external signals.
- **WhatsApp & Telegram bridges** — messaging integrations for daily use.
- **MCP client** — connect external Model Context Protocol servers.
- **Chromium CDP browser** — integrated browser automation support.
- **Google Calendar** — OAuth-based agenda integration.

## Experimental (Labs)
- **Siren voice, biometrics & wake-word** — real-time audio and hands-free voice experiments.
- **Mobile app** — React Native / Expo client (`app/`).
- **Maker / Wasm plugin sandbox** — dynamic plugin authoring and execution.
- **Video Studio** — video tooling experiments.
- **NixOS distro flake** — immutable self-hosted Linux distribution (`distro/`).
- **Aegis Connect relay / Orion ID** — persistent WebSocket tunnel service.

## Next
- **First-run onboarding polish** — faster setup from fresh install to first response using free-tier keys.
- **Public beta hardening** — fix installation, login, routing, and UI issues reported by beta testers.
- **Reproducible router benchmarks** — single-command public benchmark suite with documented methodology.
- **Signed release artifacts & SBOM** — supply-chain hardening for native binaries.
- **Gradual removal of relaxed Clippy lints** — tighten static analysis across the workspace.
- **Cross-platform PR test matrix** — expand CI checks across Linux, Windows, and macOS.

## Contributing
Start with [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md), then check [GitHub Issues (`good first issue`)](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22).
