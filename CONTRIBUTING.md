# Contributing to Aegis OS

Thank you for your interest in contributing. Aegis is a solo-developer project
opening up to the community — contributions of any kind are genuinely appreciated.

## Start Here in 5 Minutes

1. **Clone the repo:**
   ```bash
   git clone https://github.com/Gustavo324234/Aegis-Core.git
   cd Aegis-Core
   ```
2. **Try the assistant without compiling Rust (Python 3.10+):**
   ```bash
   python tools/agent_sandbox/sandbox.py
   ```
3. **Full build (requires Rust 1.80+, Node.js 20+, `protoc`):**
   ```bash
   make build-embed
   ```
4. **Run checks before opening a PR:**
   - Rust: `cargo fmt --all -- --check` and the Clippy command in [AGENTS.md](AGENTS.md)
   - UI: `cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run`
5. **Find a starter task:** browse [GitHub Issues labeled `good first issue`](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22) or read [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md) to orient yourself quickly.

---

## Ways to Contribute

- **Bug reports** — open a GitHub Issue with reproduction steps
- **Feature requests** — open an Issue describing the use case and expected behavior
- **Code contributions** — see the workflow below
- **Documentation** — fixes, translations, examples
- **Spreading the word** — star the repo, share it, write about it

---

## 🎯 Your First PR in 45 Minutes

You do not need to learn the whole kernel to ship a great contribution. Pick one of these approachable tracks:

1. **React / TypeScript UI (`shell/ui/`):** UI polish, keyboard shortcuts, markdown exports, translations (`i18n.ts`), and Router Inspector views. Fast check: `cd shell/ui && npx tsc --noEmit && npm run lint && npx vitest run`.
2. **Provider Presets & Catalog (`models.yaml` + `enginePresets.ts`):** Add or verify free-tier/OpenAI-compatible providers and endpoint defaults.
3. **Self-Contained Rust Modules & Tests (`kernel/crates/`):** Targeted parser/guard helpers and unit tests that compile and run in seconds.
4. **Python Sandbox (`tools/agent_sandbox/`):** Test prompts, conversational flows, and benchmark scenarios with zero Rust build required.

Browse open starter tasks directly on [GitHub Issues (`good first issue`)](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22) or read [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md).

### Contributor Workflow

1. Read **[AGENTS.md](AGENTS.md)** for zero-panic rules, security invariants, and verification commands.
2. Read **[docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md)** first to locate exact crates, routes, and UI components without broad searches.

### How the 24/7 AutoDev Branch Works (`aegis/autodev`)

Aegis can run an autonomous improvement loop continuously on a VPS using the deployment kit in `installer/` (`Dockerfile.autodev`, `docker-compose.autodev.yml`, `deploy-autodev-vps.sh`).

- Autonomous changes **never** merge or push directly to `main` / `master`.
- Each candidate change is verified (formatting, strict Clippy, targeted tests, and UI checks where relevant), cross-reviewed, and pushed to **`origin/aegis/autodev`**.
- Human maintainers inspect and promote verified batches to `main` via the GitHub compare URL:
  `https://github.com/Gustavo324234/Aegis-Core/compare/main...aegis/autodev?expand=1`

---

## ⚡ Fast Track: Test & Contribute in 60 Seconds (No Rust Build Needed!)

You do **not** need to compile Rust + Node.js just to test or improve Aegis's conversational intelligence, prompts, or personal tools. We provide an isolated Python simulator (**[Aegis Agent Sandbox](tools/agent_sandbox/README.md)**) that runs in 5 seconds with zero external dependencies:

```bash
# 1. Add a free Gemini or OpenRouter API key to .env (or use local Ollama)
# 2. Launch the interactive Personal Assistant simulator:
python tools/agent_sandbox/sandbox.py

# 3. Run the automated 5-scenario benchmark suite before submitting a PR:
python tools/agent_sandbox/sandbox.py --test
```

Once a prompt or tool flow passes 100% in `tools/agent_sandbox/`, it can be ported directly into `kernel/config/agents/` and `kernel/crates/ank-core/`.

---

## 🌟 Finding `Good First Issues` & Open Work

1. Browse [GitHub Issues labeled `good first issue`](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22) or [`help wanted`](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22help+wanted%22).
2. Read [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md) for curated 45-minute starter tasks with exact file paths and test commands.
3. Check [governance/TICKETS_MASTER.md](governance/TICKETS_MASTER.md) for broader roadmap context and active epics.

---

## Licensing & Independence

- **No CLA required:** Contributions are submitted under the same license as the repository (`AGPL-3.0-only`, inbound = outbound). You retain copyright to your work.
- **100% standalone:** Aegis OS runs independently on localhost, Docker, or any reverse proxy (Caddy, Nginx, Tailscale) with no mandatory external cloud account.

---

## Before You Start

1. Read [AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md).
2. Pick an open issue from [GitHub Issues (`good first issue`)](https://github.com/Gustavo324234/Aegis-Core/issues?q=is%3Aopen+label%3A%22good+first+issue%22) or [docs/GOOD_FIRST_ISSUES.md](docs/GOOD_FIRST_ISSUES.md).
3. If your change maps to an open ticket, mention its `CORE-XXX` ID in your PR.
4. If you're building something new, open an Issue first so we can discuss scope.

---

## Development Setup

**Requirements:**
- Rust 1.80+
- Node.js 20+
- Linux (Ubuntu 22.04+ / Debian 12+) recommended for full testing (Windows/macOS are supported for local development)

### 1. Full Build (Embedded UI)
To compile a single production-ready binary with the web UI fully embedded (via Axum asset routing):
```bash
git clone https://github.com/Gustavo324234/Aegis-Core.git
cd Aegis-Core

# Build UI and embed it in the kernel binary
make build-embed

# Run the server
./target/release/ank-server
```
The web interface will be available at `http://localhost:8000`.

### 2. Isolated Backend Compilation
If you are only editing Rust kernel files and do not want to rebuild the React frontend every time, you can compile just the backend crates in isolation:
```bash
# Compile the main server binary without UI embedding
cargo build -p ank-server

# Run the server directly
cargo run -p ank-server
```

### 3. Development Mode (Hot-Reload / Split Dev)
To run both backend and frontend concurrently in development mode (avoiding constant rebuilds):
1. Start the React frontend dev server:
   ```bash
   cd shell/ui
   npm ci
   npm run dev
   ```
2. In another terminal, point the kernel to your built web assets via the `UI_DIST_PATH` env variable and run:
   * **Linux/macOS:**
     ```bash
     export UI_DIST_PATH=$(pwd)/shell/ui/dist
     cargo run -p ank-server
     ```
   * **Windows (PowerShell):**
     ```powershell
     $env:UI_DIST_PATH="$(Get-Location)\shell\ui\dist"
     cargo run -p ank-server
     ```

---

## Multi-Tenant & Local Test Simulation

Aegis OS uses a secure multi-tenant architecture enforced by the **Citadel Protocol**. Every cognitive cycle, agent loop, database record, and command execution is strictly bound to a `tenant_id`.

### Simulating Tenants via API Headers
To simulate requests from different tenants in your local test environment, pass the Citadel authentication and isolation headers in your HTTP/WebSocket requests:
- `x-aegis-tenant-id`: The unique identifier for the tenant (e.g., `tenant_test_123`).
- `x-aegis-session-key`: The cryptographic session key generated upon tenant linkage.

### Simulating Tenants via Administrative CLI
The administrative CLI (`ank-cli`) is the easiest way to test and verify multi-tenant isolation locally:
1. Build the CLI:
   ```bash
   cargo build -p ank-cli
   ```
2. Execute commands on behalf of a specific tenant using the `--tenant-id` global flag (or by setting the `AEGIS_TENANT_ID` environment variable):
   ```bash
   # Send a chat message on behalf of user_alpha
   ./target/debug/ank-cli --tenant-id user_alpha chat send "Evaluate current system status"
   
   # Send a message on behalf of user_beta to test complete database and file isolation
   ./target/debug/ank-cli --tenant-id user_beta chat send "List active files"
   ```
Workspaces and project databases are automatically provisioned and isolated at `users/<tenant_id>/workspace` in the data directory.

---

## Commit Convention

Aegis uses [Conventional Commits](https://www.conventionalcommits.org/):

```
<type>(<scope>): <description>

Types:  fix | feat | chore | docs | refactor | test
Scope:  the affected crate or module (ank-core, ank-http, shell, installer, governance)

Examples:
  fix(ank-http): correct passphrase hashing in authenticate_tenant
  feat(ank-core): add context budget per AgentNode
  docs(installer): update CLI command reference
  chore(ci): add arm64 native runner
```

The release pipeline reads commit types to generate version bumps:
- `fix:` → patch
- `feat:` → minor
- `chore:` → no bump

Human contributors commit normally under their own Git identity — no special `Co-Authored-By` trailer is required. (The `Co-Authored-By: Aegis OS` trailer is appended automatically only when Aegis's autonomous Git bridge authors a commit.)

---

## Branch Naming

```
fix/<short-description>         fix/auth-passphrase-hash
feat/<short-description>        feat/maker-capability
docs/<short-description>        docs/cli-reference
chore/<short-description>       chore/ci-arm64
```

---

## Pull Request Checklist

Before opening a PR, verify:

- [ ] `cargo fmt --all` passes
- [ ] `cargo clippy --workspace` passes with no warnings
- [ ] `cargo build --release` succeeds
- [ ] Commit messages follow Conventional Commits format
- [ ] PR description explains what changed and why

CI runs format → audit → clippy → test automatically on every PR.

---

## Code Standards

- **Zero-Panic policy** — `unwrap()` and `expect()` are denied at CI level via `clippy::unwrap_used`. Use `?` propagation and proper error handling.
- **Multi-tenant safety** — every data access must be scoped to a `tenant_id`. Never mix tenant data.
- **No runtime dependencies** — the kernel binary must remain dependency-free at runtime. No Python, no Node, no external services required for basic operation.
- **Citadel Protocol** — authentication and authorization must be enforced at every HTTP handler.

---

## Project Structure

| Directory | Language | Description |
|---|---|---|
| `kernel/crates/ank-server/` | Rust | Main binary entrypoint (Axum + gRPC) |
| `kernel/crates/ank-core/` | Rust | Cognitive engine — scheduler, VCM, agents, DAG |
| `kernel/crates/ank-http/` | Rust | HTTP/WebSocket server (Axum) with embedded React UI |
| `kernel/crates/ank-cli/` | Rust | Administrative CLI |
| `kernel/crates/ank-mcp/` | Rust | Model Context Protocol client |
| `kernel/crates/ank-proto/` | Rust | Protobuf contracts & generated Rust code |
| `kernel/crates/aegis-supervisor/` | Rust | Process manager |
| `kernel/crates/aegis-sdk/` | Rust | Wasm plugin SDK |
| `shell/ui/` | TypeScript/React | Web interface |
| `tools/agent_sandbox/` | Python | Zero-dependency Personal Assistant simulator & automated benchmark harness |
| `app/` | TypeScript/React Native | Mobile client |
| `installer/` | Bash/PowerShell | Deployment scripts and multiplatform installer |
| `governance/` | Markdown | Tickets, active epics, architecture, codex |

---

## Language

Code, comments, and PR descriptions should be in **English**.

Issue discussions and commit messages can be in English or Spanish — both are fine.

---

## Code of Conduct

Be respectful. Critique ideas, not people. Constructive feedback is always welcome.
If something feels off, open an issue or reach out directly.

---

## Questions?

Open a GitHub Issue with the `question` label. There are no stupid questions.
