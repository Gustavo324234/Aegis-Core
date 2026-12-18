# CORE-480: Dividir key_pool.rs en submodulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-core/src/router/key_pool.rs` (~1474 líneas) en submódulos (types, pool) sin cambiar comportamiento ni API pública. Se retira el techo legacy de `tool_registry.rs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] key_pool.rs reducido a facade + tests.
- [x] Submódulos compilan con fmt/clippy/tests verdes.
- [x] API pública sin cambios.
- [x] `sync_tickets_master --report` sin discrepancias.
