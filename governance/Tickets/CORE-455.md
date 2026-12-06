# CORE-455: Modularización de rutas pesadas en `ank-http` (`siren_api`, `ws/chat`, `personal`, `oauth_api`)

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Kernel Engineer

---

## Description

Cuatro módulos HTTP/WebSocket de `kernel/crates/ank-http/src/` superan las `1,200` líneas y concentran handlers de subdominios distintos en un mismo archivo. Se deben convertir en carpetas con `mod.rs` preservando intactas todas las rutas Axum, extractores `CitadelAuthenticated` y esquemas OpenAPI/DTOs.

## Plan de Submódulos (`kernel/crates/ank-http/src/`)

1. **`routes/siren_api.rs` (`1,836` LOC) → `routes/siren_api/`:**
   - `mod.rs`: `router()`, registros estáticos (`ACTIVE_WEBRTC_PEERS`, heartbeats) y helpers de enmascaramiento.
   - `config_voice.rs`: `get_siren_config`, `set_siren_config`, `get_voice_settings`, `update_voice_settings`.
   - `enrollment.rs`: enrolamiento mono/multi-muestra, `voice_gate`, `verify_speaker_test`.
   - `utterance.rs`: `process_utterance` (STT / wake-word).
   - `neural_tts.rs`: `list_siren_voices`, `list_neural_voices`, `synthesize_neural_tts`.
   - `daemon.rs`: descarga e instalador del demonio de escritorio.
   - `webrtc.rs`: `webrtc_offer_handler` y `resample_linear`.
   - `tests.rs`: tests unitarios.
2. **`ws/chat.rs` (`1,758` LOC) → `ws/chat/`:**
   - `mod.rs`: `router()`, `ws_chat_handler`, `invalidate_onboarding_cache`.
   - `handler.rs`: `handle_chat`, validación de imágenes multimodales (`validate_and_decode_image`) y atajo de agradecimientos.
   - `streaming.rs`: `stream_task_events`, `stream_with_receiver`.
   - `history_traces.rs`: `append_to_chat_history`, `append_to_agent_traces`.
   - `onboarding.rs`: extracción de nombres/estilos de onboarding y `send_local_reply`.
   - `tests.rs`: tests unitarios.
3. **`routes/personal.rs` (`1,582` LOC) → `routes/personal/`:**
   - `mod.rs`: `router()`, `people_router()` y re-export `execute_claimed_proposal`.
   - `proactive.rs`: settings proactivos, tarjetas (`approve`, `snooze`, `dismiss`) y `execute_claimed_proposal`.
   - `summary_facts.rs`: `get_chronos_events`, `get_personal_summary`, hechos, gastos, recordatorios y `consolidate_chronos`.
   - `people.rs`: CRUD `/api/people`.
   - `mobile_ingest.rs`: `ingest_mobile_notification` y deduplicación.
   - `panels.rs`: CRUD y toggle de paneles dinámicos.
   - `tests.rs`: tests unitarios.
4. **`routes/oauth_api.rs` (`1,224` LOC) → `routes/oauth_api/`:**
   - `mod.rs`: `router()` y `get_status` / `disconnect_provider`.
   - `google.rs`: flujo PKCE Google (Calendar/Gmail).
   - `spotify.rs`: flujo PKCE Spotify.
   - `tests.rs`: tests unitarios si existen o helpers compartidos.

## Acceptance Criteria

- [x] Todos los submódulos resultantes bajo `routes/siren_api/`, `ws/chat/`, `routes/personal/` y `routes/oauth_api/` quedan por debajo de `800` líneas (y todos los archivos de `kernel/crates/ank-http/src/` permanecen por debajo de `1,200` líneas; fuera del alcance de este ticket permanecen `routes/auth.rs` con `1,095` LOC y `routes/status.rs` con `1,051` LOC).
  - `routes/siren_api/`: `mod.rs` (`117`), `config_voice.rs` (`358`), `daemon.rs` (`101`), `enrollment.rs` (`299`), `neural_tts.rs` (`188`), `utterance.rs` (`205`), `webrtc.rs` (`581`), `tests.rs` (`65`).
  - `ws/chat/`: `mod.rs` (`155`), `handler.rs` (`793`), `onboarding.rs` (`393`), `streaming.rs` (`243`), `history_traces.rs` (`114`), `tests.rs` (`125`).
  - `routes/personal/`: `mod.rs` (`91`), `proactive.rs` (`674`), `summary_facts.rs` (`394`), `people.rs` (`200`), `mobile_ingest.rs` (`162`), `panels.rs` (`99`), `tests.rs` (`47`).
  - `routes/oauth_api/`: `mod.rs` (`439`), `google.rs` (`391`), `spotify.rs` (`338`), `tests.rs` (`97`).
- [x] Entradas `siren_api.rs`, `ws/chat.rs`, `personal.rs` y `oauth_api.rs` eliminadas de `LEGACY_CEILINGS` en `tools/check_file_sizes.py`.
- [x] Todas las rutas HTTP/WS y tests de integración de `ank-http` pasan sin cambios en contratos REST/WS.

## Verification

- `cargo fmt --all -- --check` → exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err` → exit `0`.
- `cargo check --workspace --tests` → exit `0`.
- `cargo test -p ank-http` → `57 passed; 0 failed` (incluyendo `routes::siren_api::tests` 3/3, `ws::chat::tests` 8/8, `routes::personal::tests` 2/2 y `routes::oauth_api::tests` 3/3).
- `python tools/check_file_sizes.py --check` → exit `0` (`386` archivos fuente verificados contra límite `1200`, `15` techos legacy restantes, `0` violaciones).
