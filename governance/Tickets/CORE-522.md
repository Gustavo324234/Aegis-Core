# CORE-522: Command Injection, Subprocess Env Isolation & Zero-Panic Fixes

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Eliminate command/argument injection risks in Windows batch CLI harnesses and `espeak-ng`, isolate subprocess environments with `.env_clear()` and env key filtering, and resolve all verified runtime panic risks (unvalidated AES-GCM nonce slice, UTF-8 slicing bugs, `unwrap()` in production, and rate-limiter underflow).

## Technical Scope

- `kernel/crates/ank-core/src/chal/drivers/cli_harness.rs`
- `kernel/crates/ank-core/src/executor/command.rs`
- `kernel/crates/ank-mcp/src/stdio.rs`
- `kernel/crates/ank-core/src/chal/drivers/siren/espeak.rs`
- `kernel/crates/ank-core/src/router/key_pool/pool.rs`
- `kernel/crates/ank-core/src/enclave/people_parsing.rs`
- `kernel/crates/ank-http/src/ws/chat/onboarding.rs`
- `kernel/crates/ank-http/src/routes/antigravity_bridge.rs`
- `kernel/crates/ank-http/src/rate_limiter.rs`
- `kernel/crates/ank-core/src/chal/autocorrect.rs`
- `kernel/crates/ank-core/src/swarm/mod.rs`
- `kernel/crates/ank-core/src/video_studio/store/scenes.rs`
- `kernel/crates/ank-core/src/video_studio/providers/storyboard.rs`
- `kernel/crates/ank-core/src/chronos/lookahead.rs`
- `kernel/crates/ank-core/src/chronos/anticipatory/readonly_tools.rs`

## Acceptance Criteria

- [x] Windows `.cmd`/`.bat` CLI harness invocations do not pass untrusted prompts via `cmd.arg(prompt)` (passed via stdin or resolved JS entrypoint).
- [x] `executor/command.rs` applies `.env_clear()` with a safe host allowlist and filters dangerous env keys.
- [x] `ank-mcp/src/stdio.rs` filters dangerous dynamic-loader/interpreter keys in `cmd.envs(...)`.
- [x] `espeak.rs` validates `voice` and inserts `--` before text.
- [x] `Nonce::from_slice` checks `len() == 12`, `autocorrect.rs` has zero `unwrap()`, `rate_limiter.rs` rejects `0` and uses `saturating_sub`, and all UTF-8 slicing sites are panic-safe with regression tests.
