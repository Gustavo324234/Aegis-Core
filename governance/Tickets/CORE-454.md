# CORE-454: Limpieza de `router/mod.rs`, `agents/orchestrator.rs`, `video_studio/providers.rs` y ruptura de ciclos con `pcb.rs`

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Descomponer los tres archivos monolíticos restantes en `ank-core` (>2,100 líneas) y reducir los ciclos de importación internos detectados en el grafo arquitectónico (`pcb.rs <-> scheduler/mod.rs <-> agents/orchestrator.rs <-> router/mod.rs`):

1. **`kernel/crates/ank-core/src/router/mod.rs` (`2,689` LOC):**
   - Mover `normalize_url_tests` y `tests` (~1,340 líneas) a `router/tests.rs`.
   - Extraer `normalize_chat_api_url` / `normalize_provider_id` / helpers de URL a `router/url_norm.rs`, dejando `router/mod.rs` bajo `1,100` líneas.
2. **`kernel/crates/ank-core/src/agents/orchestrator.rs` (`2,126` LOC):**
   - Convertir en directorio `agents/orchestrator/` con:
     - `mod.rs`: struct `AgentOrchestrator`, estado del árbol, registro y dispatch principal.
     - `lifecycle.rs`: `fail_agent`, cancelación en cascada de hijos y limpieza de timeouts.
     - `runner.rs`: `run_agent_loop`, integración con `AntigravityRunner` y síntesis de reportes hijos.
     - `tests.rs`: tests unitarios aislados.
3. **`kernel/crates/ank-core/src/video_studio/providers.rs` (`2,371` LOC):**
   - Convertir en directorio `video_studio/providers/` con:
     - `mod.rs`: cliente HTTP, despacho común y utilidades compartidas.
     - `storyboard.rs`: `generate_storyboard_with_llm` y parseo de escenas.
     - `visual.rs`: proveedores visuales (Pixabay/stock, generación visual).
     - `voice.rs`: `edge_voice_prosody`, síntesis de voz y subtítulos por escena.
     - `tests.rs`: suite de pruebas de proveedores.
4. **Ruptura de ciclos con `pcb.rs`:**
   - Extraer tipos compartidos puros (o traits de ejecución) donde `pcb.rs` no necesite importar de vuelta a `scheduler::mod` / `swarm::client`, reduciendo dependencias circulares en `ank-core`.

## Acceptance Criteria

- [x] `router/mod.rs`, `agents/orchestrator/*` y `video_studio/providers/*` tienen todos archivos `< 1,200` líneas (máximo `987` líneas en `router/mod.rs`).
- [x] Entradas correspondientes (`router/mod.rs`, `video_studio/providers.rs`, `agents/orchestrator.rs`) eliminadas de `LEGACY_CEILINGS` en `tools/check_file_sizes.py`.
- [x] Ciclos bidireccionales `pcb.rs <-> scheduler/mod.rs` y `orchestrator <-> scheduler` eliminados moviendo `ModelPreference` a `pcb.rs` con re-export `pub use crate::pcb::ModelPreference;` en `scheduler/mod.rs`.

## Verification

- Partición aplicada:
  - `router/`: `mod.rs` (`987`), `stats.rs` (`230`), `url_norm.rs` (`149`), `tests.rs` (`669`), `tests_scoring.rs` (`684`).
  - `agents/orchestrator/`: `mod.rs` (`908`), `lifecycle.rs` (`605`), `runner.rs` (`638`).
  - `video_studio/providers/`: `mod.rs` (`198`), `voice.rs` (`477`), `visual.rs` (`495`), `visual_backends.rs` (`829`), `storyboard.rs` (`422`).
- `cargo fmt --all -- --check`: exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err`: exit `0`.
- `cargo test -p ank-core router::`: **80 passed, 0 failed** (exit `0`).
- `cargo test -p ank-core agents::`: **46 passed, 0 failed** (exit `0`).
- `cargo test -p ank-core pcb::`: **11 passed, 0 failed** (exit `0`).
- `NO_PROXY=127.0.0.1,localhost cargo test -p ank-core video_studio::`: **11 passed, 0 failed, 1 ignored** (exit `0`; sin `NO_PROXY`, `test_local_ai_a1111_contract_mock_server` intercepta el proxy HTTP del host en `127.0.0.1`).
- `python tools/check_file_sizes.py --check`: exit `0` (`19` legacy ceilings restantes, `0` violaciones).
