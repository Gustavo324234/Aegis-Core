# CORE-465: App móvil offline-first (`expo-sqlite`): cola delta FIFO y sync incremental idempotente en `ank-http`

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Shell Engineer + Kernel Engineer
- **Depende de:** CORE-461, CORE-463

---

## Description

Actualmente `app/src/stores/chatStore.ts` persiste hasta 50 mensajes directamente en `expo-secure-store` (diseñado solo para secretos pequeños, no para historiales ni colas). Cuando el usuario pierde conectividad en 4G/5G o entra en modo avión, enviar mensajes de chat, pulsar `Aprobar`/`Descartar` en una notificación o capturar `mobile-notifications` falla silenciosamente y las acciones se pierden. Además, los reintentos de chat sobre redes inestables no tienen clave de idempotencia (`client_msg_id`), y la app carece de un endpoint de pull incremental por cursor al reconectar.

## Cambios Propuestos

- **Base local `expo-sqlite` en la app (`app/package.json`, `app/src/services/offlineDb.ts`, `app/src/stores/chatStore.ts`):**
  - Agregar `expo-sqlite` y `@react-native-community/netinfo`.
  - Migrar historial de chat y caché local de `Action Cards` desde `expo-secure-store` hacia SQLite (ejecutando migración única de mensajes existentes y limpiando `ank-chat-memory` de `SecureStore`; `SecureStore` queda reservado exclusivamente para credenciales).
  - Crear tabla `offline_outbox` FIFO (`mutation_id TEXT PRIMARY KEY`, `kind TEXT`, `payload_json TEXT`, `status TEXT`, `attempts INTEGER`, `created_at INTEGER`, `last_error TEXT`) y tabla `sync_state` (`cursor_ms`).
- **Cola delta FIFO y UX offline (`app/src/services/syncEngine.ts`, `chat.tsx`, `notificationService.ts`, `ChatBubble.tsx`):**
  - Encolar automáticamente offline o ante fallo de red los 3 flujos críticos:
    1. `chat_message` (con `client_msg_id` UUID estable por mensaje).
    2. `card_action` (`approve` / `dismiss` / `snooze`, tanto desde UI in-app como desde botones de notificación).
    3. `mobile_notification` (`AegisNotificationCaptured` de Android).
  - Mostrar banner/indicador de estado de red (`Online` / `Sin conexión · N pendientes` / `Sincronizando`) y badge por mensaje/card (`pendiente`, `sincronizando`, `reintentar`).
  - Motor de drenado automático al recuperar red (`NetInfo`), volver a foreground (`AppState`) o reconectar WebSocket: vacía `offline_outbox` en orden FIFO con backoff acotado y luego ejecuta pull delta.
- **Idempotencia y endpoint pull delta en `ank-http` (`kernel/crates/ank-http/src/ws/chat/handler.rs`, `routes/personal/`):**
  - Aceptar `client_msg_id` opcional en el payload `submit` de `/ws/chat/:tenant_id` y deduplicar reintentos recientes por `(tenant_id, client_msg_id)` en `TenantDB` / caché acotada para evitar mensajes/ejecuciones duplicadas.
  - Implementar `GET /api/personal/sync/delta?since=<epoch_ms>` bajo `CitadelAuthenticated` devolviendo en un solo round-trip: mensajes nuevos desde `since`, `Action Cards` pendientes o actualizadas desde `since` y `server_cursor_ms`.
  - Mantener la idempotencia existente de `claim_pending_proposal` en cards y `dedup_key` en `mobile-notifications`.

## Acceptance Criteria

- [x] `expo-secure-store` solo almacena credenciales; el historial de chat, caché de cards y `offline_outbox` viven en `expo-sqlite` con migración automática sin pérdida de mensajes previos.
- [x] Mensajes de chat, decisiones de `Action Cards` (UI y notificación) y `mobile-notifications` capturadas sin red se encolan en `offline_outbox` FIFO y persisten tras cerrar/reabrir la app.
- [x] Al recuperar conectividad, `syncEngine` drena la cola en orden FIFO, sincroniza deltas desde `GET /api/personal/sync/delta` y actualiza el estado visual sin intervención manual.
- [x] Reintentar un mismo `client_msg_id` en chat no duplica la respuesta ni el registro en `TenantDB`.
- [x] Tests de Rust (`ank-http`) validan idempotencia de `client_msg_id` y `GET /api/personal/sync/delta`; tests de `app/` validan orden FIFO, reintentos y dedup de `syncEngine`.

## Verification

- `cargo test -p ank-core --lib enclave::mobile_devices` → `1 passed; 0 failed` (`claim_chat_idempotency_key` + `list_proposals_since`).
- `cargo test -p ank-http --lib routes::personal` → `3 passed; 0 failed` (incluye `sync_delta::tests::test_filter_messages_since_respects_cursor_and_limit`).
- `cargo test -p ank-http --lib ws::chat` → `8 passed; 0 failed`.
- `cd app && npx tsc --noEmit && npm run lint && npm test` → exit `0` (`4 passed; 0 failed` en `tests/epic69_offline_and_url.test.mjs`).
