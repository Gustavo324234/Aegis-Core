# CORE-511: Per-Account KeyHealthMatrix, FailureClass & OpenRouter Tier Probing

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Separar estrictamente los fallos de **cuenta** (`429`, `402`, `401`, `limit: 0`) de los fallos de **infraestructura** (`5xx`, `TTFT timeout`), para que una cuenta agotada del mismo proveedor nunca abra el circuit breaker global ni bloquee cuentas hermanas sanas. Incluye detección automática de saldo en OpenRouter (`/api/v1/auth/key`).

## Technical Scope

- `kernel/crates/ank-core/src/router/health.rs` (`AccountTier`, `FailureClass`, `KeyHealthMatrix`, `HealthSnapshot`)
- `kernel/crates/ank-core/src/router/mod.rs` (`health` field, `health_arc`, `record_classified_failure`, `health_snap` + Peak EWMA `in_flight` penalty in `decide_inner`)
- `kernel/crates/ank-core/src/router/syncer.rs` (`probe_openrouter_key_tiers`)
- `kernel/crates/ank-core/src/chal/mod.rs` & `execution.rs` (`note_model_failure_for_key`)

## Acceptance Criteria

- [x] `429` en Cuenta A solo enfría `(key_id_a, model_id)` y no bloquea Cuenta B.
- [x] `402` degrada Cuenta A a `AccountTier::FreeOnly` sin afectar Cuenta B.
- [x] `UpstreamOutage5xx` y `TtftTimeout` sí disparan circuit breaker de infraestructura.
- [x] `probe_openrouter_key_tiers` clasifica cuentas OpenRouter con saldo vs. free-only (timeout 5s, no fatal).
- [x] `cargo clippy` estricto (0 warnings) y tests unitarios de `router::health::tests` (6/6) en verde.
