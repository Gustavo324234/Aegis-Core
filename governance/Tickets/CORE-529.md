# CORE-529: Multi-Tenant Isolation in Agents, Scheduler, DAG & Orchestrator

- **Tipo:** security
- **Estado:** 📥 Todo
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

- [ ] `project_roots` and `agy` session IDs are scoped by `(tenant_id, project_id)`.
- [ ] `scheduler/persistence.rs` scopes `process_control_blocks` by `tenant_id`.
- [ ] `dag/mod.rs` requires `(graph_id, node_id)` and propagates `tenant_id`.
- [ ] `get_project_ledger` and `answer_supervisor` verify `node.tenant_id == caller_tenant_id`.
- [ ] `plugins/watcher.rs` compiles WASM from verified in-memory bytes (`Module::new`) to eliminate TOCTOU.
