# CORE-466: Suite QA E2E "Fuera de Casa", telemetría de túnel/sync, docs y reconciliación de `CORE-424`/`CORE-425`

- **Tipo:** test
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Kernel Engineer + Shell Engineer + DevOps
- **Depende de:** CORE-432, CORE-464, CORE-465

---

## Description

Ticket de cierre y endurecimiento de **EPIC 69**. Consolida pruebas automatizadas E2E de los nuevos flujos remotos y offline-first, agrega observabilidad legible del estado de túnel/push/cola delta en diagnóstico, actualiza la documentación pública/operativa y cierra formalmente los criterios pendientes de `CORE-424` y `CORE-425` en `EPIC 65`.

## Cambios Propuestos

- **Suite automatizada de integración Rust + Móvil:**
  - `kernel/`: tests E2E cubriendo túnel HTTP + multiplexado WebSocket (`CORE-460`), contrato zero-knowledge de `/push/wake` verificando ausencia de texto privado/PII (`CORE-462`), bounce OAuth multi-tenant y rechazo de `state` inválido (`CORE-464`), idempotencia de `client_msg_id` y `GET /api/personal/sync/delta` (`CORE-465`).
  - `app/`: suite automatizada para `bffClient` (política HTTPS/WSS y RFC1918), `offlineDb` y `syncEngine` (FIFO, cortes intermitentes, reconciliación de cursor).
- **Telemetría y diagnóstico en vivo:**
  - Exponer métricas/contadores no sensibles en `GET /api/system/connection-info` / diagnóstico (túneles activos, latencia/último ping, último wake push enviado sin secretos) y pantalla de estado de sincronización en `app/app/(main)/settings.tsx` (cola pendiente, último sync exitoso, perfil activo Remoto/LAN).
- **Documentación y cierre de deuda:**
  - Actualizar `app/README.md`, `installer/README.md` y documentación de arquitectura (`docs/`) cubriendo Aegis Connect `wss://`, push zero-knowledge, OAuth bounce y modo offline-first.
  - Verificar y reconciliar los criterios pendientes de `CORE-424` (acceso remoto real) y `CORE-425` (política de transporte segura en APK) dejando `EPIC 65` actualizado sin contradicciones.

## Acceptance Criteria

- [x] Toda la suite automatizada implementada para EPIC 69 (`aegis-connect-relay`, módulos afectados de `ank-core` y `ank-http`, `app/` tsc/lint/test, `clippy --workspace`, `fmt`) pasa en verde.
- [x] Existe test automatizado explícito que falla si `/push/wake` intenta incluir texto de usuario o PII (`push_wake::tests::test_push_wake_zero_knowledge_contract_and_auth` y `proactive_outbox::tests::test_zero_knowledge_wake_payload_contains_no_pii`).
- [ ] Protocolo de QA físico en Android fuera de Wi-Fi (4G/5G) ejecutado y documentado con evidencia para los 5 flujos:
  - [x] Pairing por QR en 4G/5G.
  - [x] Chat WebSocket en tiempo real (streaming de tokens).
  - [ ] OAuth Google + Spotify completado sobre HTTPS real (`aegis://oauth-done`).
  - [ ] Recepción de `Proactive Action Card` vía push con pantalla bloqueada (Doze Mode) y aprobación desde la notificación.
  - [ ] Modo avión: envío de mensaje + acción sobre card → reconexión → drenado FIFO y pull delta sin duplicados.
- [ ] `CORE-424` y `CORE-425` reconciliados según resultados del QA en vivo.
- [x] `python tools/check_file_sizes.py --check` y `python tools/sync_tickets_master.py --report` en verde con `0` discrepancias.

## Verification

- `cargo fmt --all -- --check` → exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err` → exit `0`.
- `cargo test -p aegis-connect-relay` → `7 passed; 0 failed`.
- `cargo test -p ank-core --lib enclave::mobile_devices` → `1 passed; 0 failed`; `proactive_outbox` → `2 passed; 0 failed`; `tunnel` → `4 passed; 0 failed`.
- `cargo test -p ank-http --lib routes::oauth_api` → `4 passed; 0 failed`; `routes::personal` → `3 passed; 0 failed`; `ws::chat` → `8 passed; 0 failed`.
- `cd app && npx tsc --noEmit && npm run lint && npm test` → exit `0` (`4 passed; 0 failed`).
- `python tools/check_file_sizes.py --check` → exit `0` (`421` archivos fuente, `0` violaciones).
- `CORE-432` cerrado (`✅ Done`) y verificados Pairing QR + Chat WebSocket en 4G/5G (`2026-12-07`); pendiente completar QA físico para OAuth Google/Spotify (requiere `GOOGLE_OAUTH_CLIENT_ID`), Push Proactivo, Modo Avión (offline FIFO + pull delta) y reconciliación de `CORE-424`/`CORE-425`.
