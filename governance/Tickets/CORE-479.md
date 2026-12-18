# CORE-479: Dividir tool_registry.rs en submodulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-core/src/agents/tool_registry.rs` (~1530 líneas) en submódulos por dominio (agents, finance, memory, reminders, media, whatsapp, files, web) sin cambiar comportamiento ni API pública. Se retira el techo legacy de `whatsapp/mod.rs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] tool_registry.rs reducido a tipos + métodos públicos + tests.
- [x] Submódulos compilan con fmt/clippy/tests verdes.
- [x] API pública sin cambios.
- [x] `sync_tickets_master --report` sin discrepancias.
