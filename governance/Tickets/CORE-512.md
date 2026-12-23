# CORE-512: Proactive x-ratelimit-* Header Parsing & Sliding-Window TPM Pre-Consumption

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Evitar errores `429` y `413` antes de que ocurran leyendo los headers `x-ratelimit-*` en cada respuesta HTTP `200 OK` (patrón de Envoy/API Gateways) y registrando consumo estimado de tokens en una ventana deslizante de 60s por `(key_id, model_id)` (patrón de One-API/New-API).

## Technical Scope

- `kernel/crates/ank-core/src/router/health.rs` (`RateLimitHeaders`, `parse_duration_secs`, `record_ratelimit_headers`, `reserve_tpm_tokens`, `tpm_used_last_minute`)
- `kernel/crates/ank-core/src/chal/drivers/cloud.rs` (`with_ratelimit_headers_cb` invoked on HTTP 200)
- `kernel/crates/ank-core/src/chal/execution.rs` (callback wiring on primary, alt-key, fallback, and dynamic fallback drivers)

## Acceptance Criteria

- [x] `RateLimitHeaders::parse_from_reqwest` parsea `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-tokens`, `x-ratelimit-reset-*` y `retry-after`.
- [x] Soft-cooldown proactivo cuando quedan `<= 1` request o `< 15%` de tokens.
- [x] Ventana deslizante TPM de 60s trackea tokens reservados por `(key_id, model_id)`.
- [x] Tests unitarios en `health::tests` y `cloud::tests` en verde.
