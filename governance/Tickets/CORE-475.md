# CORE-475: Reducción del tiempo de compilación de Rust

- **Tipo:** chore
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Kernel Engineer

---

## Description

La compilación de tests de Rust tarda más de 20 minutos. Reducir el tiempo de compilación en dev/CI con cambios seguros (perfil dev más liviano, linker más rápido, caché) sin cambiar comportamiento ni tests.

## Acceptance Criteria

- [x] Perfil de dev reduce debuginfo (line-tables-only) y desactiva debuginfo en dependencias.
- [x] Linker `rust-lld` configurado para Linux y Windows (verificado con `cargo check`).
- [x] CI usa rust-cache existente y se beneficia del linker rápido.
- [x] `cargo fmt`, `cargo check` y `cargo test -p aegis-connect-relay` en verde.
- [x] `sync_tickets_master --report` sin discrepancias.

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
python tools/sync_tickets_master.py --report
```