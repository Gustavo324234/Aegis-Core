# CORE-481: Dividir video_studio/executor.rs en submodulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-core/src/video_studio/executor.rs` (~1468 líneas) en submódulos (status, config, assets, render, preset, project, tools) sin cambiar comportamiento ni API pública. Se retira el techo legacy de `key_pool.rs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] executor.rs reducido a directorio con facade + submódulos.
- [x] fmt/clippy/tests verdes.
- [x] API pública sin cambios.
- [x] gobernanza sincronizada.
