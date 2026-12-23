# CORE-513: Multi-Iteration ReAct Failover & Failure-Class-Aware Provider Diversity

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Hoy `execution.rs` solo ejecuta failover en `iteration == 0`. Si un modelo gratuito falla en la iteración 1 o 2 del bucle ReAct, toda la tarea aborta. Además, ante un `503` o timeout de infraestructura no tiene sentido rotar keys del mismo proveedor: hay que saltar directo a otro proveedor.

## Technical Scope

- `kernel/crates/ank-core/src/chal/execution.rs`
- `kernel/crates/ank-core/src/router/mod.rs` (`decide_excluding` con filtro opcional `exclude_providers`)

## Acceptance Criteria

- [x] Failover habilitado en cualquier iteración del ReAct loop preservando resultados de tools ya ejecutados.
- [x] Ante `FailureClass::AccountRateLimit429` / `AccountDepleted402` / `AccountInvalid401`: rotar `key_id` hermana primero.
- [x] Ante `FailureClass::UpstreamOutage5xx` / `TtftTimeout`: omitir keys del mismo proveedor y saltar directo a otro proveedor sano.
- [x] Saneamiento automático de historial de `tool_calls` al cambiar hacia proveedores estrictos (ej. Gemini).
- [x] Tests unitarios validando `decide_excluding_providers` salteando proveedor caído.
