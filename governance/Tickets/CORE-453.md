# CORE-453: Partición de `chal/tool_handlers.rs` (`3,514` LOC) y adelgazamiento de `chal/mod.rs` (`2,809` LOC)

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Kernel Engineer

---

## Description

Tras `CORE-405`, todos los ejecutores de herramientas quedaron concentrados en un único `impl CognitiveHAL` dentro de `kernel/crates/ank-core/src/chal/tool_handlers.rs` (`3,514` LOC), mientras `kernel/crates/ank-core/src/chal/mod.rs` conserva `2,809` LOC mezclando definiciones de tipos (`ChatMessage`, `SystemError`, `InferenceDriver`), despacho de streaming y el bucle ReAct de agentes (`execute_agent_loop`).

## Plan de Submódulos (`kernel/crates/ank-core/src/chal/`)

1. Convertir `tool_handlers.rs` en carpeta `chal/tools/`:
   - `tools/mod.rs` (~200 LOC): dispatcher principal `execute_tool_call_with_progress` hacia los submódulos por dominio.
   - `tools/personal.rs`: finanzas/gastos, recordatorios, hechos personales, `manage_people`, `manage_dashboard_panel`.
   - `tools/fs_git.rs`: filesystem sandboxed (`read_file`, `write_file`, `list_files`), ejecución controlada, `inspect_github_repo` y `github_inspect_tests`.
   - `tools/agents.rs`: `spawn_agent`, `get_agent_status`, `get_project_ledger`, `ask_user`, delegación.
   - `tools/browser.rs`: herramientas CDP del Navegador Integrado y `manage_web_watcher`.
   - `tools/channels.rs`: herramientas de WhatsApp, Telegram, Google Calendar / Gmail y `web_search`.
   - `tools/media_users.rs`: herramientas de Video Studio, plugins/módulos y `manage_users` (validando rol `owner`).
2. Adelgazar `chal/mod.rs`:
   - `types.rs`: `SystemError`, `ExecutionError`, `DriverStatus`, `Grammar`, `SyncStream`, `ImageAttachment`, `ChatMessage`, `ChatRole`, `ToolCallRecord`, `InferenceDriver`, `EmbeddingDriver`, `DummyDriver`.
   - `agent_loop.rs`: `execute_agent_loop` y helpers del bucle ReAct multi-iteración.
   - `mod.rs` (~900 LOC o menos): struct `CognitiveHAL`, registro de drivers, `route_and_execute` / `execute_with_decision` y `pub use types::*`.

## Invariantes

- **No tocar la lógica estática de `messages[0]` en `context_builder.rs`** (`CORE-408`).
- Mantener exactamente las mismas firmas públicas de `CognitiveHAL` y re-exports en `chal/mod.rs`.

## Acceptance Criteria

- [x] `chal/tool_handlers.rs` eliminado tras migrar a `chal/tools/*`; ningún archivo bajo `chal/` supera `1,200` líneas (`execution.rs` en `1,135` LOC, `mod.rs` en `530` LOC).
- [x] Entradas `kernel/crates/ank-core/src/chal/tool_handlers.rs` y `kernel/crates/ank-core/src/chal/mod.rs` eliminadas de `LEGACY_CEILINGS` en `tools/check_file_sizes.py`.
- [x] Cero regresiones de compilación o clippy en ReAct, failover, tools ni `context_builder.rs` (`messages[0]` intacto).

## Verification

- Partición aplicada: `chal/mod.rs` (`530`), `chal/types.rs` (`231`), `chal/agent_loop.rs` (`465`), `chal/stream_collector.rs` (`581`), `chal/execution.rs` (`1,135`), `chal/tools/{mod.rs (340), agents.rs (549), fs_git.rs (728), personal.rs (522), providers_modules.rs (577), channels_users.rs (634), browser_panels.rs (309)}`.
- `cargo fmt --all -- --check`: exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err`: exit `0`.
- `cargo test -p ank-core chal::`: **53 passed, 1 ignored (`espeak`), 1 failed** (`chal::tests::test_execute_command_configurable_timeout`, fallo preexistente de entorno porque el proxy HTTP del host rechaza `http://10.255.255.1/repo.git/` con HTTP `400 Direct IP access is not allowed` antes del timeout de 1s).
- `python tools/check_file_sizes.py --check`: exit `0` (`355` archivos, `22` legacy ceilings, `0` violaciones).
