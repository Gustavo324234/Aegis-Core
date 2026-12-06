# BRIEFING DE DESPACHO — EPIC 68: Modularización Quirúrgica y Salud del Código

- **Fecha:** 2026-12-04
- **Autor:** Arquitecto IA
- **Épica:** [EPIC_68_MODULARIZATION_AND_CODE_HEALTH.md](../EPIC_68_MODULARIZATION_AND_CODE_HEALTH.md)
- **Propósito:** Dividir los `6` tickets de refactorización (`CORE-451` a `CORE-456`) en **sesiones acotadas e independientes** para que los modelos implementadores trabajen con contexto limpio, cero colisiones de merge y verificación determinista en cada corte.

---

## Reglas Globales (Pegar al inicio de cada sesión)

1. **Refactor puro sin cambio de comportamiento:** preservar contratos públicos, rutas HTTP/WS, eventos WS, esquemas SQLCipher y claves i18n.
2. **Prohibido `.unwrap()` y `.expect()` en código Rust de producción** (`clippy::unwrap_used` falla en CI).
3. **Prohibido agregar crates nuevas en `Cargo.toml`.**
4. **Preservar KV-Cache en `context_builder.rs`:** `messages[0]` (`System`) permanece 100% estático.
5. **Actualizar `tools/check_file_sizes.py`:** al dividir un archivo de `LEGACY_CEILINGS`, quitar su entrada y confirmar `python tools/check_file_sizes.py --check` en verde.
6. **Cierre de ticket:** marcar `- **Estado:** ✅ Done` en `governance/Tickets/CORE-45X.md` y correr `python tools/sync_tickets_master.py --write && python tools/sync_tickets_master.py --report`.

---

## Plan de Sesiones (6 Cortes)

### ✅ Sesión 1 — Cierre Administrativo EPIC 66/67 y Guardián de Tamaños (`CORE-451`) — COMPLETADA
- Reconciliados `EPIC 66`, `EPIC 67`, `TICKETS_MASTER.md` y `sync_tickets_master.py`.
- Creado `tools/check_file_sizes.py` (`--check` / `--report`).

### ✅ Sesión 2 — Partición de `enclave/mod.rs` (`CORE-452`) — COMPLETADA
- **Rol:** Kernel Engineer (`kernel/crates/ank-core/src/enclave/`)
- **Resultado:** `enclave/mod.rs` (`5,843` → `526` líneas) particionado en 12 submódulos cohesivos (`pool`, `kv_oauth`, `proactive`, `vault`, `panels`, `voice_workspace`, `finance_reminders`, `personal_memory`, `people_parsing`, `people`, `tests`, `tests_proactive_people`), con `36/36` tests de `enclave::`, `cargo clippy --workspace` y `check_file_sizes.py --check` en verde.

### ✅ Sesión 3 — Partición de `chal/` (`CORE-453`) — COMPLETADA
- **Rol:** Kernel Engineer (`kernel/crates/ank-core/src/chal/`)
- **Resultado:** `chal/tool_handlers.rs` (`3,514` LOC) reemplazado por `chal/tools/*` y `chal/mod.rs` (`2,809` → `530` LOC) dividido en `types`, `agent_loop`, `stream_collector` y `execution`. `cargo fmt`, `cargo clippy --workspace` y `check_file_sizes.py --check` en verde (`53/54` tests de `chal::`, 1 fallo preexistente de proxy en `test_execute_command_configurable_timeout`).

### ✅ Sesión 4 — Limpieza de `router`, `orchestrator` y `video_studio` (`CORE-454`) — COMPLETADA
- **Rol:** Kernel Engineer + AI Architect (`kernel/crates/ank-core/src/{router,agents,video_studio,pcb.rs}`)
- **Resultado:** `router/mod.rs` (`987`), `agents/orchestrator/*` (`908/605/638`), `video_studio/providers/*` (`198/477/495/829/422`) y ciclo `pcb.rs <-> scheduler/mod.rs` resuelto moviendo `ModelPreference` a `pcb.rs`. `cargo clippy --workspace`, `router::` (`80/80`), `agents::` (`46/46`), `pcb::` (`11/11`) y `video_studio::` (`11/11` con `NO_PROXY`) en verde.

### ✅ Sesión 5 — Modularización de `ank-http` (`CORE-455`) — COMPLETADA
- **Rol:** Kernel Engineer (`kernel/crates/ank-http/src/`)
- **Resultado:** `routes/siren_api/*` (`117/358/101/299/188/205/581/65`), `ws/chat/*` (`155/793/393/243/114/125`), `routes/personal/*` (`91/674/394/200/162/99/47`) y `routes/oauth_api/*` (`439/391/338/97`), eliminando los 4 techos legacy de `tools/check_file_sizes.py`. `cargo fmt`, `cargo clippy --workspace`, `cargo check --workspace --tests`, `cargo test -p ank-http` (`57/57`) y `check_file_sizes.py --check` (`15` legacy ceilings, `0` violaciones) en verde.

### ✅ Sesión 6 — Modularización de `shell/ui` (`CORE-456`) — COMPLETADA (`EPIC 68` 100% CERRADA)
- **Rol:** Shell Engineer (`shell/ui/src/components/`)
- **Resultado:** `SettingsPanel.tsx` (`124` + `settings/*`), `VideoStudioPanel.tsx` (`666` + `video_studio/*`), `ConnectedAccountsTab.tsx` (`17` + `connected_accounts/*`) y `ChatTerminal.tsx` (`630` + `chat/*`); retirados los 4 techos legacy de `tools/check_file_sizes.py`. `npx tsc --noEmit`, `npm run lint` (`--max-warnings 0`), `npm test` (`12 files / 63 tests`), `npm run build` y `check_file_sizes.py --check` (`11` techos legacy restantes, `0` violaciones) en verde.
