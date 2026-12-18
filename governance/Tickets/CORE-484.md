# CORE-484: Dividir kernel/crates/ank-core/src/router/module_runtime.rs en submódulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-core/src/router/module_runtime.rs` (~1286 líneas) en submódulos cohesivos (creator, dev, business) sin cambiar comportamiento ni API pública. Se retira el techo legacy de `module_runtime.rs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] module_runtime.rs reducido por debajo de 1200 líneas con submódulos cohesivos.
- [x] fmt/clippy/tests verdes.
- [x] API pública sin cambios.
- [x] gobernanza sincronizada.
