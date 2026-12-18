# CORE-487: Dividir kernel/crates/ank-core/src/video_studio/store.rs en submódulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-core/src/video_studio/store.rs` (~1210 líneas) en submódulos cohesivos bajo `video_studio/store/` (state, scripts, scene_text, scenes, project, tests) manteniendo la fachada y la API pública de `store`. Se retira el techo legacy de `store.rs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] store.rs reducido a fachada con submódulos cohesivos.
- [x] fmt/clippy/tests de ank-core verdes.
- [x] API pública sin cambios.
- [x] gobernanza sincronizada.
