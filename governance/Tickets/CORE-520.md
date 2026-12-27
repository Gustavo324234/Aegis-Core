# CORE-520: Cross-Tenant Isolation & Global KeyPool Protection

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Eliminate cross-tenant leaks and global keypool poisoning paths identified in Phases 1–2 of the security audit:
1. Chat WS handler calling `router.add_global_key()` and `router.invalidate_all_sticky()` on API keys detected in tenant chat messages, and forwarding unmasked `effective_prompt` to external LLMs.
2. `memory_api.rs` using `Option<CitadelAuthenticated>` with fallback to `"default"`.
3. `discovery_handlers.rs` allowing non-master tenants to look up global keys (`None` scope) and combine them with caller-supplied `api_url`, while holding `router.read().await` across network I/O.
4. `providers_modules.rs` allowing non-root tenants to call `add_global_key`, `invalidate_all_sticky`, and global `update_cloud_credentials`.
5. `key_pool/pool.rs::get_openrouter_key()` scanning private tenant keys for global catalog sync.

## Technical Scope

- `kernel/crates/ank-http/src/ws/chat/handler.rs`
- `kernel/crates/ank-http/src/routes/memory_api.rs`
- `kernel/crates/ank-http/src/routes/router_api/discovery_handlers.rs`
- `kernel/crates/ank-core/src/chal/tools/providers_modules.rs`
- `kernel/crates/ank-core/src/router/key_pool/pool.rs`

## Acceptance Criteria

- [x] Chat WS never inserts tenant-detected keys into the global pool or invalidates all tenants' sticky routes, and masks detected keys in `effective_prompt`.
- [x] `memory_api` requires mandatory `CitadelAuthenticated` with input validation.
- [x] `probe_models` restricts global key lookup to `auth.is_master`, prevents overriding stored key `api_url` for non-masters, validates `api_url`, and drops the read lock before HTTP I/O.
- [x] `manage_ai_provider` restricts global pool mutation and `update_cloud_credentials` to `root`.
- [x] `get_openrouter_key()` reads only `global_keys`.
