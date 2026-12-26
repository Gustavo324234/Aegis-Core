# Aegis Core — Public Roadmap

> Sovereign AI Operating System kernel in Rust (`AGPL-3.0-only`).  
> This roadmap tracks high-level product capabilities rather than internal engineering notes.

## Stable Today
- **Rust microkernel & unified binary** (`ank-core`, `ank-http`, `ank-server`, `ank-cli`, `ank-mcp`) with zero-panic CI gates (`-D clippy::unwrap_used -D clippy::expect_used`).
- **Cognitive Router v3** with multi-account key pooling, rate-limit header awareness, latency/TTFT tracking, live quality benchmarks, and multi-iteration failover across cloud and local providers.
- **Per-tenant encrypted enclaves** (SQLCipher) with cross-tenant isolation tests.
- **Local CLI harness pool** (`claude`, `opencode`, `freebuff`, `codex`, `gemini`) with 1-click install/login, task specialization, least-in-flight balancing, and CLI-to-CLI failover.
- **End-to-end autonomous engineering pipeline** (`agents/orchestrator/engineering_pipeline.rs`) with reusable fixed Git worktree slots (`slot-0`, `slot-1`), deterministic build/test verification, cross-model adversarial review (up to 3 attempts with arena engine rotation), protected-branch guards (`main`/`master`), and official `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` attribution.
- **Runtime mechanical guards** (`chal/runtime_guards.rs`): truncated-write protection (`check_truncated_write`), argv-only shell mismatch hints (`shell_mismatch_hint`), stagnant-loop detection (`NoProgressDetector`), and cached `sccache` detection.
- **Evolutionary `ProjectLedger` v2** (`agents/project_ledger.rs`) with backwards-compatible structured `backlog`, learned `playbook_rules`, `night_shift_config`, and `morning_briefings`.
- **Anticipatory Radar** for proactive reminders, calendar checks, and sandboxed external signals.
- **Desktop/Web Shell UI** (`shell/ui`) and **Mobile App** (`app`).

## In Progress
- **Proactive `ProjectScout` & 24/7 Night Shift** (`workspace/scout.rs`, `chronos/night_shift.rs`) with Safe Hybrid merge policy (user-approved backlog items auto-merge after verification + review + CI; autonomous discoveries open verified PRs for 1-click Morning Briefing approval).
- **Automated CI repair loop** on agent-opened Pull Requests (`PrManager` polls check runs, patches failures on the existing branch, and pushes follow-up commits).
- **Chat Mission Control & Night Shift UI cards** (`MissionControlCard.tsx`, `ProjectOptionsCard.tsx`, `FollowupChips.tsx`, `NightShiftCard.tsx`).
- **Multi-project workspace selector** in chat and Settings for switching between multiple local repositories seamlessly.
- **Cross-platform CI matrix** (`ubuntu-latest`, `windows-latest`, `macos-latest`) on every Pull Request.

## Planned
- **Reproducible public router benchmarks** with a single command and published methodology.
- **Code coverage reporting & input fuzzing** over protocol frames, provider payloads, and external parsers.
- **Signed release artifacts & SBOM generation** for native binaries.
- **Gradual removal of relaxed clippy lints** (`double-must-use`, `result-large-err`).

## Contributing
Read [docs/ARCHITECTURE_MAP.md](docs/ARCHITECTURE_MAP.md) and [docs/architecture/autonomous_engineering.md](docs/architecture/autonomous_engineering.md) first to navigate the repository quickly, then open a Pull Request from a feature branch.
