# CORE-488: Dividir kernel/crates/ank-cli/src/main.rs en módulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `kernel/crates/ank-cli/src/main.rs` (~1203 líneas) en módulos cohesivos (cli, grpc, service, env, update, plugins) sin cambiar comportamiento ni flags de la CLI. Se retira el último techo legacy de `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] main.rs reducido por debajo de 1200 líneas con módulos cohesivos.
- [x] Comportamiento y flags de la CLI sin cambios.
- [x] fmt/clippy/tests de ank-cli verdes.
- [x] tools/check_file_sizes.py sin techos legacy.
- [x] gobernanza sincronizada.
