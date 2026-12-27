# CORE-521: Centralized tenant_id Validation & Path Traversal Defense

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Introduce a centralized strict `validate_tenant_id` helper (`^[a-zA-Z0-9_-]{1,64}$`, rejecting `.`, `..`, separators, and Windows reserved device names) and enforce it on every filesystem boundary that constructs paths from `tenant_id`. Fix path traversal bypasses in `resolve_path` (when parent directories do not yet exist) and WASI `std_fs.rs`.

## Technical Scope

- `kernel/crates/ank-core/src/enclave/pool.rs`
- `kernel/crates/ank-core/src/enclave/mod.rs`
- `kernel/crates/ank-core/src/enclave/master.rs`
- `kernel/crates/ank-core/src/chal/tools/mod.rs`
- `kernel/crates/ank-core/src/whatsapp/manager.rs`
- `kernel/crates/ank-core/src/browser/mod.rs`
- `kernel/crates/ank-core/src/scribe/mod.rs`
- `kernel/crates/ank-core/src/vcm/swap.rs`
- `kernel/crates/ank-core/src/chronos/mod.rs`
- `kernel/crates/ank-core/src/agents/persistence.rs`
- `kernel/crates/ank-core/src/agents/project.rs`
- `kernel/plugins_src/src/bin/std_fs.rs`

## Acceptance Criteria

- [x] `ank_core::enclave::validate_tenant_id` rejects empty strings, lengths > 64, invalid chars, `.`/`..`, and Windows reserved names.
- [x] Enforced in `TenantDB::open`, `quarantine_for_password_reset`, `MasterEnclave::delete_tenant`, and all listed filesystem builders.
- [x] `resolve_path` rejects `Component::ParentDir` in non-existent suffixes and canonicalizes the nearest existing ancestor.
- [x] `std_fs.rs::safe_path` rejects `ParentDir`, `RootDir`, and `Prefix` components with unit tests.
