# CORE-462: Canal push 24/7 zero-knowledge (`mobile_push`): `TenantDB`, `ProactiveOutboxRouter` y `/push/wake` FCM en el relay

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Kernel Engineer
- **Depende de:** CORE-460

---

## Description

Cuando el usuario está fuera de casa con el teléfono bloqueado (Android Doze Mode), el WebSocket del chat no permanece abierto y `ProactiveOutboxRouter` (`kernel/crates/ank-core/src/proactive_outbox.rs`) hoy solo intenta entregar a WebSocket activo, Telegram o WhatsApp (`SUPPORTED_PROACTIVE_CHANNELS = &["web", "whatsapp", "telegram"]`).

Para entregar `Proactive Action Cards` en tiempo real sin exponer datos privados a servidores de terceros (Google FCM) y sin obligar a cada usuario self-hosted a crear un proyecto Firebase propio, se implementa un canal `mobile_push` **zero-knowledge**: `ank-server` envía únicamente una señal opaca de wake-up al endpoint `/push/wake` del relay, y el relay despacha la notificación data-only vía FCM HTTP v1 hacia el dispositivo.

## Cambios Propuestos

- **Registro de dispositivos en `TenantDB` (`kernel/crates/ank-core/src/enclave/proactive.rs` o submódulo dedicado):**
  - Crear tabla `mobile_push_devices` (`device_id TEXT PRIMARY KEY`, `platform TEXT`, `push_token TEXT`, `app_version TEXT`, `updated_at INTEGER`, `revoked_at INTEGER`) dentro de SQLCipher por tenant.
  - Métodos `upsert_mobile_push_device`, `list_active_mobile_push_tokens`, `revoke_mobile_push_device`.
- **API de registro en `ank-http` (`kernel/crates/ank-http/src/routes/personal/proactive.rs`):**
  - Añadir `"mobile_push"` a `SUPPORTED_PROACTIVE_CHANNELS`.
  - Exponer `POST /api/personal/devices/push-token` y `DELETE /api/personal/devices/push-token/:device_id` protegidos por `CitadelAuthenticated`.
- **Despacho zero-knowledge en `ProactiveOutboxRouter` (`kernel/crates/ank-core/src/proactive_outbox.rs`):**
  - Actualizar `decide_dispatch_plan` para incluir `"mobile_push"` respetando Quiet Hours (solo prioridad `"critical"` salta Quiet Hours).
  - Enviar `POST <relay_http_base>/push/wake` autenticado con `Authorization: Bearer <tunnel_token>` y `x-citadel-tenant: <tenant>`, transportando únicamente `{ "device_tokens": [...], "event": "proactive_sync", "proposal_id": <id>, "priority": "<prio>" }`.
  - Garantizar por contrato y test que **nunca** se envía `message_text`, `card_payload`, nombres de personas ni ningún texto privado en la llamada `/push/wake`.
  - Si FCM reporta token inválido (`UNREGISTERED`), revocar el `push_token` localmente en `TenantDB`.
- **Endpoint `/push/wake` FCM HTTP v1 en `aegis-connect-relay` (`kernel/crates/aegis-connect-relay/src/`):**
  - Validar autenticación HMAC/token del tenant (reutilizando `verify_token_against_config` + tenant slug binding), aplicar rate-limit por tenant y validar que el cuerpo solo contenga campos permitidos de wake-up (rechazando payloads arbitrarios o sobredimensionados).
  - Integrar cliente FCM HTTP v1 (OAuth2 Service Account desde `AEGIS_FCM_SERVICE_ACCOUNT_JSON` / archivo); si FCM no está configurado en el relay, devolver `503` claro sin romper el resto del relay.

## Acceptance Criteria

- [x] `TenantDB` persiste y revoca `mobile_push_devices` aislado por tenant en SQLCipher.
- [x] `POST /api/personal/devices/push-token` y `DELETE /api/personal/devices/push-token/:device_id` funcionan bajo `CitadelAuthenticated`.
- [x] `ProactiveOutboxRouter` despacha a `mobile_push` respetando Quiet Hours y prioridad `critical`, y revoca tokens inválidos.
- [x] El payload enviado a `/push/wake` y FCM es estrictamente opaco (`event`, `proposal_id`, `priority`): **cero** contenido de chat, resúmenes o PII.
- [x] `aegis-connect-relay` autentica `/push/wake` por tenant/HMAC, aplica rate-limit y despacha mensajes data-only FCM HTTP v1 cuando las credenciales están configuradas.
- [x] Tests unitarios y de integración en `ank-core`, `ank-http` y `aegis-connect-relay` pasan sin `unwrap()`/`expect()`.

## Verification

- `cargo fmt --all -- --check` → exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err` → exit `0`.
- `cargo test -p aegis-connect-relay` → `7 passed; 0 failed` (incluye `push_wake::tests::test_push_wake_zero_knowledge_contract_and_auth`).
- `cargo test -p ank-core --lib enclave::mobile_devices` → `1 passed; 0 failed`.
- `cargo test -p ank-core --lib proactive_outbox` → `2 passed; 0 failed`.
