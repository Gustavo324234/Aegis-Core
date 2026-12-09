# CORE-468: Endurecimiento del outbox proactivo: entrega verificable, canal propio WhatsApp, quiet hours fail-safe y drenaje de reintentos

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer
- **Depende de:** — (bug de correctitud en producción sobre `proactive_outbox.rs`, `whatsapp/mod.rs` y `enclave/proactive.rs`; no se gatea detrás del motor anticipatorio)

---

## Description

`ProactiveOutboxRouter` (`kernel/crates/ank-core/src/proactive_outbox.rs`) tiene seis defectos de correctitud en producción que producen falsos `"delivered"`, doble propuesta espuria en WhatsApp, re-inyección duplicada en el chat y pérdida silenciosa ante fallos transitorios:

1. **WhatsApp al propio usuario (`KV_WA_SELF_JID`) bloqueado y con doble propuesta.** `dispatch()` llama a `WhatsAppManager::send_or_queue_message()` (`proactive_outbox.rs:319-323`). Como `require_confirmation` es `true` por defecto (`whatsapp/mod.rs:1077-1105`), enviarse una notificación al propio número crea una **segunda propuesta `send_whatsapp` ("Enviar WhatsApp a vos mismo")** en `whatsapp/mod.rs:1090`, no envía el mensaje y devuelve `Ok({"status":"confirmation_required"})`, que `dispatch()` interpreta como `Ok(_)` → `delivered_via = Some("whatsapp")`.
2. **Persistencia ignorada.** `let _ = db.mark_outbox_delivered(...)` (`proactive_outbox.rs:419-422`) descarta errores de escritura en `TenantDB` y responde `delivered_channel` ficticio.
3. **Duplicado WebSocket ↔ Chat (`delivered_ui` faltante).** Cuando `has_ws == true` (`proactive_outbox.rs:237-247`), se emite `proactive_card` en vivo pero si no hay canal externo (o rigen *quiet hours*) el ítem queda `status = 'queued'`. Además, `TenantDB::mark_outbox_delivered()` (`enclave/proactive.rs:289-293`) solo mapea `"ui_approve"` a `"delivered_ui"`, cayendo el resto en `"delivered_channel"`. Resultado: el usuario ve la tarjeta en pantalla y en su próximo mensaje `context_builder.rs:721` se la vuelve a inyectar como `[PENDIENTE POR COMENTAR]`.
4. **Credenciales sin normalizar y esquema inseguro en relay público.** `load_relay_wake_credentials()` valida con `.trim()` pero retorna `cfg.tenant`/`cfg.token` sin recortar (`proactive_outbox.rs:131-146`), y `derive_relay_push_wake_url()` acepta `ws://`/`http://` incluso hacia dominios públicos fuera de RFC1918/loopback.
5. **Quiet hours fail-open.** Parseo inválido en `is_within_quiet_hours()` retorna `false` (`proactive_outbox.rs:40-43`), habilitando canales externos cuando la configuración está corrupta.
6. **Sin reintentos ni drenaje periódico.** Un fallo transitorio de Telegram/WhatsApp/Relay se loguea como `warn!` y jamás se reintenta.

## Cambios Propuestos

### 1. Resultado tipado por canal y entrega real a `wa_self_jid`

- Introducir `ChannelOutcome` explícito en `proactive_outbox.rs`:
  ```rust
  pub enum ChannelOutcome {
      Delivered { channel: String },
      QueuedForConfirmation { pending_id: String },
      NotConfigured,
      Failed { retryable: bool, reason: String },
  }
  ```
- Agregar `WhatsAppManager::deliver_self_notification(&self, tenant_id: &str, session_key: &str, self_jid: &str, text: &str) -> Result<ChannelOutcome>` en `whatsapp/mod.rs`:
  - Verifica que `self_jid` coincida estrictamente con `KV_WA_SELF_JID` del tenant.
  - Entrega vía `deliver_with_rate_limit` (respetando lock y rate-limit del bridge) **sin** pasar por `require_confirmation` ni crear propuestas `send_whatsapp` secundarias.
  - Los envíos a **terceros** (`send_or_queue_message`) mantienen intacta la confirmación obligatoria; si algún flujo devuelve `confirmation_required`, se mapea a `ChannelOutcome::QueuedForConfirmation` y **nunca** a `Delivered`.

### 2. Anti-duplicado WS ↔ Chat y persistencia verificable

- En `enclave/proactive.rs:289`, extender `mark_outbox_delivered` para que `"ui_approve" | "ws_live"` escriban `status = 'delivered_ui'`.
- Cuando `has_ws` emite `proactive_card` en `dispatch()` y no se despacha canal externo adicional, persistir `mark_outbox_delivered(&[outbox_id], "ws_live")` (y verificar `rows > 0`) para que `list_queued_outbox` no lo re-inyecte en `context_builder`.
- Propagar el `Result` de `mark_outbox_delivered()`; si falla o afecta `0` filas inesperadamente, emitir `tracing::error!` estructurado (sin PII) y devolver estado coherente (`queued`/`failed`).
- Agregar `TenantDB::mark_outbox_failed(&self, id: i64, reason: &str, next_retry_at: Option<&str>)`.

### 3. Credenciales normalizadas y HTTPS estricto en hosts públicos

- Retornar `tenant.trim().to_string()` y `token.trim().to_string()` en `load_relay_wake_credentials()`.
- En `derive_relay_push_wake_url()`, rechazar `http://` y `ws://` salvo para `localhost`, `127.0.0.1`, `::1` o rangos privados RFC1918 (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`).

### 4. Quiet hours fail-safe con reloj inyectable

- Reemplazar `is_within_quiet_hours(...) -> bool` por `evaluate_quiet_hours(now_hhmm: &str, start: Option<&str>, end: Option<&str>) -> QuietHoursDecision`:
  - `Inactive`: configuración ausente/vacía = sin quiet hours.
  - `Active`: dentro de `[start, end)`.
  - `Invalid`: formato corrupto ⇒ **suprime canales externos** y emite `tracing::warn!` estructurado sin PII.
- Inyectar `now: DateTime<Local>` en `dispatch_at(...)` (manteniendo wrapper `dispatch(...)` con `Local::now()`) para tests deterministas.

### 5. Reintentos acotados + drenaje real desde `ChronosDaemon`

- Migración idempotente en `proactive_outbox`: columnas `attempts INTEGER NOT NULL DEFAULT 0`, `last_error TEXT`, `next_retry_at DATETIME`, `card_payload_json TEXT`.
- Backoff exponencial con jitter determinista/acotado (`max_attempts = 4`), idempotencia por `outbox_id` y circuit breaker en memoria por `(tenant_id, channel)` ante fallos consecutivos.
- Implementar `ProactiveOutboxRouter::drain_due_retries(&self, tenant_id: &str, session_key: &str, now: DateTime<Utc>) -> Result<usize>` e invocarlo en `ChronosDaemon::run_server_tick()` (`chronos/mod.rs:184`) para cada tenant activo.

---

## Acceptance Criteria

- [ ] Notificar por WhatsApp al propio `KV_WA_SELF_JID` entrega el mensaje sin crear una segunda propuesta `send_whatsapp`, mientras que envíos a terceros siguen exigiendo confirmación y `confirmation_required` jamás marca `delivered`.
- [ ] `mark_outbox_delivered()` se propaga y verifica; un fallo de persistencia nunca devuelve `delivered_channel` ficticio.
- [ ] Emitir `proactive_card` con WebSocket activo marca `delivered_ui` (`via = "ws_live"`) y evita que `context_builder` lo repita en el próximo turno de chat.
- [ ] Credenciales del relay salen con `.trim()` y `derive_relay_push_wake_url()` rechaza `http://`/`ws://` en hosts públicos no RFC1918.
- [ ] Quiet hours ausentes ⇒ `Inactive`; quiet hours malformados ⇒ `Invalid` (suprime canales externos + `tracing::warn!` sin PII).
- [ ] Fallos `retryable` programan `next_retry_at` con backoff + tope de intentos y `ChronosDaemon::run_server_tick()` los drena efectivamente respetando circuit breaker e idempotencia.
- [ ] Migración de columnas de `proactive_outbox` idempotente y no destructiva.
- [ ] Cero `.unwrap()` / `.expect()` en producción y archivos dentro del límite de `tools/check_file_sizes.py`.

---

## Verification

```bash
cargo test -p ank-core proactive_outbox --lib
cargo test -p ank-core whatsapp --lib
cargo test -p ank-core chronos --lib
cargo test -p ank-http --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/check_file_sizes.py --check
python tools/sync_tickets_master.py --report
```
