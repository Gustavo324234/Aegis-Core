# CORE-530: Prompt Injection Mitigations, Rate-Limiting & Cryptographic Hygiene

- **Tipo:** security
- **Estado:** 📥 Todo
- **Prioridad:** Media
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Wave 2 remediation for medium-severity security findings: indirect prompt injection delimiters/validation, gRPC `AuthRateLimiter` integration, stronger password hashing in `manage_users` (Argon2id), AES-256-GCM AAD in `vault.rs`, `zeroize` on keys, bounded log/body reads, and non-fail-open checks in `standing_orders` and `whatsapp/messaging`.

## Technical Scope

- `kernel/crates/ank-server/src/server.rs`
- `kernel/crates/ank-core/src/chal/tools/channels_users.rs`
- `kernel/crates/ank-core/src/enclave/vault.rs`
- `kernel/crates/ank-core/src/enclave/mod.rs`
- `kernel/crates/ank-core/src/chronos/anticipatory/standing_orders.rs`
- `kernel/crates/ank-core/src/whatsapp/messaging.rs`
- `kernel/crates/ank-core/src/whatsapp/inbound.rs`
- `kernel/crates/ank-http/src/routes/personal/summary_facts.rs`
- `kernel/crates/ank-http/src/routes/personal/proactive_exec.rs`
- `kernel/crates/ank-http/src/routes/personal/proactive.rs`
- `kernel/crates/ank-http/src/routes/personal/proactive_undo.rs`

## Acceptance Criteria

- [ ] gRPC server applies `AuthRateLimiter` on auth/bootstrap calls.
- [ ] `manage_users` migrates password hashing to Argon2id with per-user salt.
- [ ] `vault.rs` binds `tenant_id:domain` as AES-256-GCM AAD and zeroizes plaintext.
- [ ] `standing_orders::conditions_match` and `whatsapp/messaging::load_send_log` fail closed.
- [ ] `proactive_exec.rs` validates/encodes `event_id` in Google Calendar URLs.
