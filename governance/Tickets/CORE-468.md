# CORE-468: Endurecimiento del outbox proactivo: entrega verificable, quiet hours fail-safe y reintentos acotados

- **Tipo:** fix
- **Estado:** 📝 Pending
- **Prioridad:** Crítica
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer
- **Depende de:** — (bug de correctitud sobre `proactive_outbox.rs`; no se gatea detrás del motor anticipatorio)

---

## Description

`ProactiveOutboxRouter` (`kernel/crates/ank-core/src/proactive_outbox.rs`) tiene defectos de correctitud que hoy producen falsos "entregado" y entrega degradada en producción. La revisión de código confirma cinco condiciones:

1. **WhatsApp pendiente tratado como entrega.** `send_or_queue_message()` devuelve `Ok(json!({"status":"confirmation_required"}))` (`whatsapp/mod.rs:1105`) y `dispatch()` lo captura con `Ok(_)` → `delivered_via = whatsapp` (`proactive_outbox.rs:323`). Ese mismo camino ya crea una segunda propuesta `send_whatsapp` (`whatsapp/mod.rs:1090`), resultando en doble propuesta y mensaje nunca enviado.
2. **Persistencia no verificable.** El resultado de `mark_outbox_delivered()` se descarta (`let _ = ...`, `proactive_outbox.rs:419`) y se responde `delivered_channel` aunque la escritura cifrada falle.
3. **Credenciales sin normalizar.** `load_relay_wake_credentials()` valida con `cfg.token.trim().is_empty()` pero devuelve `cfg.token`/`cfg.tenant` originales (`proactive_outbox.rs:131-133`, `145-146`); espacios accidentales rompen la autenticación.
4. **Quiet hours fail-open.** Parseo inválido de `is_within_quiet_hours()` hace `return false` (`proactive_outbox.rs:40-43`), habilitando canales externos ante configuración rota.
5. **Sin reintentos ni backoff.** Un fallo de canal se registra como warning y se pierde; nunca se reintenta de forma acotada.

Este ticket corrige únicamente el outbox. El modelo de Oportunidad (`CORE-469`), el motor de correlación (`CORE-470`) y el aprendizaje de utilidad (`CORE-471`) se construyen encima, pero **no bloquean** este fix.

## Cambios Propuestos

### 1. Resultado tipado por canal

Reemplazar el parsing de `Value` en `dispatch()` por un enum explícito:

```text
enum ChannelOutcome {
    Delivered { channel: String },
    QueuedForConfirmation { pending_id: String },
    NotConfigured,
    Failed { retryable: bool, reason: String },
}
```

`delivered_via` sólo se asigna ante `Delivered`. `QueuedForConfirmation` deja el outbox en `queued` y registra el `pending_id` para trazabilidad.

### 2. Definición explícita de "entregado" por canal

- `telegram`: `send_message` retorna `Ok(())`.
- `whatsapp`: ack real del bridge; `confirmation_required` ⇒ `QueuedForConfirmation`, **nunca** `Delivered`.
- `mobile_push`: relay responde `2xx` = dispositivo despertado (no leído); no equivale a acción completada.
- `web/ws`: tarjeta emitida ⇒ `delivered_ui`; si no hay canal vivo, queda `queued`.

### 3. Persistencia verificable

- Propagar el `Result` de `mark_outbox_delivered()`; si falla, responder `queued`/`failed` y emitir `tracing::error!` estructurado.
- Agregar `mark_outbox_failed(&self, ids: &[i64], reason: &str)`.
- Tratar `mark_outbox_delivered` que retorna `0` para un `outbox_id` conocido como señal (race o bug) y loguearlo.

### 4. Credenciales normalizadas

- Devolver `cfg.tenant.trim().to_string()` y `cfg.token.trim().to_string()`.
- Rechazar `http://`/`ws://` para hosts públicos (coherente con la invariante HTTPS/WSS de EPIC 69).

### 5. Quiet hours fail-safe

Introducir `QuietHoursDecision::{Active, Inactive, Invalid}`:

- `Inactive`: configuración ausente = sin quiet hours.
- `Active`: dentro del rango.
- `Invalid`: parseo inválido ⇒ **suppress canales externos** + advertencia estructurada (`tracing::warn!` con campos fijos, sin PII).

`decide_dispatch_plan()` debe consumir `QuietHoursDecision` en lugar de un `bool`.

### 6. Reintentos acotados e idempotencia

- Columnas nuevas en `proactive_outbox`: `attempts INTEGER NOT NULL DEFAULT 0`, `last_error TEXT`, `next_retry_at DATETIME`.
- Reintentos por canal con backoff exponencial + jitter y tope de intentos.
- Idempotencia por `proposal_id`/`outbox_id` para no duplicar envíos.
- Circuit breaker por canal con fallos consecutivos.
- Un reintento parcial **nunca** marca `delivered`.

### 7. Anti-duplicado WS ↔ chat

- Si hay WebSocket activo y se emite `proactive_card`, marcar el ítem como `delivered_ui` para que `context_builder` no lo vuelva a inyectar como `[PENDIENTE POR COMENTAR]`.

### 8. Testabilidad

- Inyectar `now` (reloj) en quiet hours y reintentos en lugar de `chrono::Local::now()` inline (`proactive_outbox.rs:257`).

---

## Acceptance Criteria

- [ ] WhatsApp `confirmation_required` deja el outbox en `queued` (o `QueuedForConfirmation`) y **no** lo marca entregado.
- [ ] `mark_outbox_delivered()` se propaga: un fallo de persistencia produce `queued`/`failed` visible y trazable, nunca `delivered_channel` ficticio.
- [ ] `mark_outbox_failed()` persiste el error sin borrar el ítem.
- [ ] Credenciales de relay se recortan antes de construir cabeceras; `http://`/`ws://` se rechazan para hosts públicos.
- [ ] Quiet hours ausente = sin quiet hours; quiet hours malformado = suppress externo + warning estructurado (fail-safe).
- [ ] Reintentos acotados con backoff + jitter, idempotencia por `proposal_id`/`outbox_id` y circuit breaker; un fallo no marca entregado.
- [ ] Tarjeta emitida por WebSocket marca `delivered_ui` y no se re-inyecta en el siguiente turno de chat.
- [ ] Tests unitarios cubren quiet hours válido/ausente/inválido, trimming de credenciales y decisión de canal.
- [ ] Tests de integración cubren WhatsApp pendiente, envío exitoso, fallo de canal y fallo de persistencia.
- [ ] Migración de esquema no destructiva e idempotente para las columnas de reintento.
- [ ] Cero `.unwrap()` / `.expect()` nuevos en producción.

---

## Verification

```bash
cargo test -p ank-core proactive_outbox::tests --lib
cargo test -p ank-core --lib proactive
cargo test -p ank-core --lib agents::
cargo test -p ank-http --lib
cargo test -p ank-server --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/sync_tickets_master.py --report
```
