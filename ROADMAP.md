# Aegis Core — Public Roadmap

> Sovereign AI Operating System kernel in Rust (`AGPL-3.0-only`).  
> This roadmap tracks high-level product capabilities rather than internal engineering notes.

## Stable Today
- **Rust microkernel & unified binary** (`ank-core`, `ank-http`, `ank-server`, `ank-cli`, `ank-mcp`) with zero-panic CI gates (`-D clippy::unwrap_used -D clippy::expect_used`).
- **Cognitive Router v3** with multi-account key pooling, rate-limit header awareness, latency/TTFT tracking, live quality benchmarks, and multi-iteration failover across cloud and local providers.
- **Per-tenant encrypted enclaves** (SQLCipher) with cross-tenant isolation tests.
- **Local CLI harness pool** (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) with 1-click install/login, task specialization, least-in-flight balancing, and CLI-to-CLI failover.
- **End-to-end coding & PR workflow** with zero-config Git repository auto-detection, isolated temporary Git worktrees for parallel tasks, protected-branch guards (`main`/`master`), official `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` attribution, and zero-token local `git push` / `gh pr create` fallback.
- **Anticipatory Radar** for proactive reminders, calendar checks, and sandboxed external signals.
- **Desktop/Web Shell UI** (`shell/ui`) and **Mobile App** (`app`).

## In Progress
- **Automated CI repair loop** on agent-opened Pull Requests (poll check runs, patch failures, push follow-up commit).
- **Multi-project workspace selector** in chat and Settings for switching between multiple local repositories seamlessly.
- **Cross-platform CI matrix** (`ubuntu-latest`, `windows-latest`, `macos-latest`) on every Pull Request.

## Planned
- **Reproducible public router benchmarks** with a single command and published methodology.
- **Code coverage reporting & input fuzzing** over protocol frames, provider payloads, and external parsers.
- **Signed release artifacts & SBOM generation** for native binaries.
- **Gradual removal of relaxed clippy lints** (`double-must-use`, `result-large-err`).

## Contributing
Read [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md) first to navigate the repository quickly, then open a Pull Request from a feature branch.
