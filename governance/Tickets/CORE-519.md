# CORE-519: Router v3 Inspector API & Settings UI Panel

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Dar visibilidad total en tiempo real al funcionamiento del router desde *Ajustes → Motor*: estado de cada cuenta (`key_id`), tier detectado (`Free` / `Con Saldo` / `CLI`), cooldown activo, consumo TPM, top-3 actual por tarea y los últimos 10 failovers con su causa exacta.

## Technical Scope

- `kernel/crates/ank-http/src/routes/router_api.rs` (`GET /api/router/v3/inspector`)
- `kernel/crates/ank-core/src/router/stats.rs` (ring buffer de últimos 10 failovers)
- `shell/ui/src/components/settings/` (panel `RouterInspector.tsx`)

## Acceptance Criteria

- [x] Endpoint protegido con `CitadelAuthenticated` (`GET /api/router/v3/inspector`) devolviendo estado por `key_id`, tier detectado, `in_flight`, CLIs detectados y telemetría.
- [x] Panel compacto `RouterInspector.tsx` montado en *Ajustes → Motor*.
- [x] Sin exponer jamás API keys en claro (solo etiquetas/proveedores).
- [x] `eslint`, `tsc --noEmit` y verificación Rust en verde.
