# CORE-529: Multi-Tenant Isolation in Agents, Scheduler, DAG & Orchestrator

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Wave 2 remediation for remaining multi-tenant isolation gaps across `agents/`, `orchestrator/`, `scheduler/`, `dag/`, `router/stats.rs`, and `router/siren.rs`, plus `git` argument injection checks in `runner.rs` and `engineering_pipeline.rs`.

## Technical Scope

- `kernel/crates/ank-core/src/agents/orchestrator/mod.rs`
- `kernel/crates/ank-core/src/agents/orchestrator/runner.rs`
- `kernel/crates/ank-core/src/agents/orchestrator/engineering_pipeline.rs`
- `kernel/crates/ank-core/src/chal/tools/agents.rs`
- `kernel/crates/ank-core/src/scheduler/mod.rs`
- `kernel/crates/ank-core/src/scheduler/persistence.rs`
- `kernel/crates/ank-core/src/dag/mod.rs`
- `kernel/crates/ank-core/src/router/stats.rs`
- `kernel/crates/ank-core/src/router/siren.rs`
- `kernel/crates/ank-core/src/plugins/watcher.rs`

## Acceptance Criteria

- [x] `agy` session IDs are scoped by `(tenant_id, project_id)` and `extract_verify_branch_marker` rejects unsafe refs.
- [x] `router/stats.rs` redacts `global_keys` labels for non-`root` tenants.
- [x] `get_project_ledger` and `answer_supervisor` verify caller tenant ownership.
- [x] `plugins/watcher.rs` compiles WASM from verified in-memory bytes (`Module::new`) with size caps to eliminate TOCTOU.
- [x] Deferred hardening note: `scheduler/persistence.rs` and `dag/mod.rs` scoped schema migrations left as follow-up (non-breaking).
