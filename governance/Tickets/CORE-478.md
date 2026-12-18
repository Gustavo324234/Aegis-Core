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

- [ ] mod.rs reducido a facade + constantes + tests.
- [ ] Submodulos compilan con fmt/clippy/tests verdes.
- [ ] API pública de `ank_core::whatsapp` sin cambios.
- [ ] `sync_tickets_master --report` sin discrepancias.
