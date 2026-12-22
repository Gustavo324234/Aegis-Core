# CORE-516: Free-First Intelligent Banding, Prompt-Cache Continuity Bonus & FrugalGPT Escalation

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Implementar en `scoring.rs` y `execution.rs` la política por defecto **Free-First Inteligente** (Banda 0 gratis, Banda 1 `< $0.35/Mtok`, Banda 2 premium/CLI), un bonus de continuidad de **Prompt Cache** (~4–5 min) inspirado en NotDiamond para hilos largos, y escalado **FrugalGPT** automático en el mismo turno ante señales concretas de mala calidad (`0 tokens`, JSON de tool roto, `repeated_tool_call`).

## Technical Scope

- `kernel/crates/ank-core/src/router/scoring.rs`
- `kernel/crates/ank-core/src/router/mod.rs`
- `kernel/crates/ank-core/src/chal/execution.rs`

## Acceptance Criteria

- [ ] `Chat` usa Banda 0 salvo agotamiento/indisponibilidad de todas las cuentas gratis.
- [ ] `Code`/`Planning`/`DeepReasoning` priorizan Banda 0 confiable y escalan a Banda 1/2 ante fallo de salud o calidad.
- [ ] Bonus de continuidad de Prompt Cache evita saltos innecesarios en hilos multi-turno sanos.
- [ ] Escalado FrugalGPT reintenta el turno en Banda 1/2 ante respuesta vacía o `repeated_tool_call`.
- [ ] Tests en `router::tests_scoring` validando bandas, cache continuity y escalado.
