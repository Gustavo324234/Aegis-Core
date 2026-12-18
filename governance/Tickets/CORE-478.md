# CORE-478: Dividir whatsapp/mod.rs en submodulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Refactor y modularidad
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-core/src/whatsapp/mod.rs` (~1578 líneas) en submódulos cohesivos (types, contacts, messaging, manager, inbound) sin cambiar comportamiento ni API pública.

## Acceptance Criteria

- [x] mod.rs reducido a facade + constantes + tests.
- [x] Submodulos compilan con fmt/clippy/tests verdes.
- [x] API pública de `ank_core::whatsapp` sin cambios.
- [x] `sync_tickets_master --report` sin discrepancias.
