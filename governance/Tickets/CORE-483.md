# CORE-483: Dividir kernel/crates/ank-server/src/main.rs en submódulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-server/src/main.rs` (~1420 líneas) en submódulos cohesivos (env, windows_service, tunnel) sin cambiar comportamiento ni flags. Se retira el techo legacy de `ank-server/src/main.rs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] main.rs reducido por debajo de 1200 líneas con submódulos cohesivos.
- [x] fmt/clippy/tests verdes.
- [x] API pública sin cambios.
- [x] gobernanza sincronizada.
