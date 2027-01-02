# AGENTS.md — Aegis Core Engineering Contract

> Root rules for coding agents, autonomous workers, and human contributors working in `Aegis-Core`.

## 1. Navigate First
- Read [`docs/ARCHITECTURE_MAP.md`](docs/ARCHITECTURE_MAP.md) **before** running broad codebase or architecture searches.
- Read [`docs/WIRING_MAP.md`](docs/WIRING_MAP.md) before adding routes, tools, WS events, or cross-layer helpers so existing wiring is reused instead of duplicated.
- Follow [`docs/AEGIS_DELEGATION_PROTOCOL.md`](docs/AEGIS_DELEGATION_PROTOCOL.md) for the Architect & Reviewer workflow (we plan/evaluate; Aegis executes code in isolated worktrees).
- When adding a new crate, route, inference driver, or top-level module, add 1–2 concise lines to `docs/ARCHITECTURE_MAP.md`.
- Keep changes minimal, scoped to the task, and consistent with existing module conventions.

## 2. Zero-Panic Rust Discipline
- Non-test Rust code must not use `unwrap()` or `expect()`. Propagate errors with `?` or handle them explicitly.
- Always run formatting and strict Clippy before finishing Rust changes:
  ```powershell
  cargo fmt --all -- --check
  cargo clippy -p ank-core -p ank-http -p ank-server -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err
  ```

## 3. Security & Git Invariants
- **Tenant isolation:** Every database, workspace, and memory operation must stay strictly scoped to the tenant via SQLCipher (`TenantDB`) and `tenant_id`. Never cross-read or leak data between tenants.
- **Secrets & local state:** Never read into commits, modify recklessly, or commit `server_data/`, `.env`, `.env.autodev`, tokens, or private keys.
- **Protected branches:** Never push directly to `main` or `master`. Work on feature branches or the autonomous verification branch (`aegis/autodev`) and review changes via pull requests.
- **Commit attribution:** Append the following trailer **only** when Aegis itself autonomously authors and commits changes (do not add it to human or external tool commits):
  ```text
  Co-Authored-By: Aegis OS <aegisos@orioncrea.com>
  ```

## 4. Shell & Verification Commands

> **Windows PowerShell 5.1 note:** Chain commands with `;` and check `$LASTEXITCODE` (do **not** use bash `&&` / `||` operators).

### Rust Kernel
```powershell
cargo fmt --all -- --check
cargo clippy -p ank-core -p ank-http -p ank-server -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err

# Targeted unit & integration tests (examples)
cargo test -p ank-core --lib router::health::tests
cargo test -p ank-core --lib router::rate_tracker::tests
cargo test -p ank-core --lib router::benchmarks::tests
cargo test -p ank-core --lib router::tests
cargo test -p ank-core --lib router::tests_scoring
cargo test -p ank-core --lib chal::drivers::cloud::tests
cargo test -p ank-core --lib chal::drivers::cli_harness::tests
cargo test -p ank-core --test agent_eval_smoke
```

### Shell UI
```powershell
Set-Location shell/ui; npx tsc --noEmit; npm run lint; npx vitest run
```

### Governance Ticket Sync
```powershell
$env:PYTHONIOENCODING="utf-8"; python tools/sync_tickets_master.py --report
```
