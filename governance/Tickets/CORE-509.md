# CORE-509: Medición de tiempos de compilación y ajuste de split-debuginfo

- **Tipo:** chore
- **Estado:** 🚧 In Progress
- **Prioridad:** Media
- **Épica:** Otras Características Consolidadas
- **Asignado a:** Kernel Engineer

---

## Description

Medir tiempos de compilación y ajustar `split-debuginfo` en el perfil de desarrollo para acelerar builds locales.

## Acceptance Criteria

- [ ] `Cargo.toml` configura `split-debuginfo` en `[profile.dev]`.
- [ ] El cambio no rompe `cargo build`.
- [ ] Gobernanza sincronizada.
