# CORE-458 — Actualizar wasmtime 36.0.23 → 36.0.24 (RUSTSEC-2026-06xx)

**Tipo:** fix
**Prioridad:** Crítica
**Épica:** Governance & Tooling
**Estado:** ✅ Done
**Asignado a:** Kernel Engineer

---

## Problema

El job de `cargo-deny` en CI se puso en rojo para todos los PRs porque el
`Cargo.lock` de `main` fijaba `wasmtime 36.0.23`, afectado por 9 advisories
publicadas en RustSec:

- `RUSTSEC-2026-0633` — memory corruption al instanciar módulos no exportados.
- `RUSTSEC-2026-0634` — Cranelift spillslot offsets overflow.
- `RUSTSEC-2026-0637` — Cranelift jump offsets overflow.
- `RUSTSEC-2026-0638` — fuel amplification vía LICM.
- `RUSTSEC-2026-0639` — `memory.copy`/`memory.fill` sin guards Spectre.
- `RUSTSEC-2026-0640` — roots inválidos en downcasts de `OwnedRooted`.
- `RUSTSEC-2026-0642` — stack limit stale en re-entry cross-thread.
- `RUSTSEC-2026-0646` — self-instantiation de componentes con recursos.
- `RUSTSEC-2026-0648` — listas de ZST no consumen fuel.

La solución indicada por todas es `>=36.0.24, <37.0.0`.

## Solución implementada

`Cargo.toml` ya declaraba `wasmtime = "36"` / `wasmtime-wasi = "36"`, así que
fue un cambio de lock, no de código:

```bash
cargo update -p wasmtime -p wasmtime-wasi -p wasmtime-wasi-io -p wiggle
```

Actualiza 37 paquetes de la familia wasmtime/cranelift de `36.0.23` a
`36.0.24` (`cranelift-*` `0.123.23` → `0.123.24`). Sin cambios de fuentes.

## Criterios de aceptación

- [x] `cargo deny --all-features check` → `advisories ok, bans ok, licenses ok, sources ok`.
- [x] Ninguna de las 9 advisories aparece como `error[vulnerability]`.
- [x] `Cargo.lock` solo modifica la familia wasmtime/cranelift.
- [x] Run de CI en verde tras el push.

## Reconciliación (2026-12-18)

- `Cargo.lock` en `main` fija `wasmtime 36.0.24`.
- El CI de `main` y el del PR #410 pasan `cargo-deny` sin advisories de wasmtime.

## Verification

```bash
cargo deny --all-features check
git diff --stat Cargo.lock
```
