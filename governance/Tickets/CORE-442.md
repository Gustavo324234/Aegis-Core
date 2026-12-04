# CORE-442: Enrutador multicanal (`Web/App`, `WhatsApp`, `Telegram` nativo) y entrega orgánica de la cola *"lo que estaba por decir"*

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer

---

## Description

Cuando Aegis trabaja 24/7 y tiene un hallazgo, recordatorio o propuesta lista, necesita un **enrutador de salida unificado** que respete los canales preferidos del usuario (**Web/App**, **WhatsApp**, **Telegram**, ambos o varios) y su horario de descanso (*Quiet Hours*). Y si el usuario **no configuró ningún canal externo** (o está en *Quiet Hours*), Aegis debe guardar lo que estaba por decir en `proactive_outbox` para mostrarlo silenciosamente al abrir la UI y **comentarlo con naturalidad la próxima vez que el usuario le hable o escriba**, marcándolo como entregado para no repetirlo.

## Depende de

- `CORE-440` (tablas `proactive_outbox`, `proactive_proposals` y preferencias en `MasterEnclave`).

## Archivos Exactos a Modificar / Crear

1. `kernel/crates/ank-core/src/telegram/mod.rs` (nuevo módulo nativo en Rust usando `reqwest`)
2. `kernel/crates/ank-core/src/proactive_outbox.rs` (nuevo enrutador de entrega multicanal)
3. `kernel/crates/ank-core/src/lib.rs` (exportar `telegram` y `proactive_outbox`)
4. `kernel/crates/ank-http/src/routes/telegram_api.rs` y `kernel/crates/ank-http/src/routes/mod.rs`
5. `kernel/crates/ank-core/src/chal/context_builder.rs` (inyección efímera en `dynamic_ctx`, líneas `705-723`)
6. `kernel/crates/ank-http/src/ws/chat.rs` y `kernel/crates/ank-core/src/whatsapp/mod.rs`

## Especificación Técnica Paso a Paso

### 1. Conector Nativo de Telegram en Rust (`ank-core/src/telegram/mod.rs`)
Sin procesos Node.js adicionales; implementado 100% en Rust con `reqwest` contra `https://api.telegram.org/bot<TOKEN>/...`:
- Configuración cifrada en `TenantDB` (KV `telegram_bot_config`: `bot_token`, `linked_chat_id: Option<i64>`, `pairing_code: Option<String>`, `enabled: bool`).
- **Vinculación segura:** `POST /api/telegram/pair-start` guarda el `bot_token` (si se provee), genera un código aleatorio de 6 dígitos (`pairing_code` válido por 10 min) e inicia el loop `getUpdates` (long-polling `timeout=25` con backoff exponencial ante errores de red). Solo cuando el usuario envía `/start <pairing_code>` al bot se vincula ese `chat_id` al tenant (ignorando cualquier mensaje de terceros `chat_id != linked_chat_id`).
- **Chat bidireccional + Botones Inline Reales:**
  - Si el usuario escribe un mensaje normal desde su `linked_chat_id` en Telegram, se enruta como turno de `ChatAgent` del tenant y se responde en Telegram.
  - Si Aegis envía una `proactive_proposal` por Telegram, adjunta `reply_markup: { inline_keyboard: [[{ text: "✅ Aprobar", callback_data: "prop_approve:<id>" }, { text: "⏰ +1h", callback_data: "prop_snooze:<id>" }, { text: "❌ Descartar", callback_data: "prop_dismiss:<id>" }]] }`.
  - Al recibir `callback_query`, ejecuta el mismo aprobador determinístico de `CORE-440` (`0` tokens de LLM) y responde `answerCallbackQuery` + edita el mensaje con `✅ Ejecutado`.

### 2. Enrutador `ProactiveOutboxRouter` (`proactive_outbox.rs`)
Al encolar un ítem proactivo (`priority`: `normal | high | critical`):
1. Si hay clientes WebSocket activos del tenant (`ws/chat.rs`), emite de inmediato el evento `{ "event": "proactive_card", "data": ... }` a la UI.
2. Evalúa *Quiet Hours* (`quiet_hours_start` .. `quiet_hours_end` en hora local): si está en horario de silencio y `priority != "critical"`, deja el ítem en `proactive_outbox` con `status = 'queued'` sin sonar en el teléfono.
3. Si está fuera de *Quiet Hours*, recorre `preferred_channels` del tenant:
   - `"telegram"` (si está vinculado y activo) → envía mensaje + `InlineKeyboardMarkup` si tiene `proposal_id`.
   - `"whatsapp"` (si Baileys está conectado y el usuario habilitó auto-avisos a su propio número `self_jid`) → envía mensaje compacto con atajo (`Respondé "1" o "dale" para aprobar #<id>, "2" para descartar`), interceptando respuestas rápidas exactas sin pasar por el LLM.
4. Si al menos un canal externo entregó con éxito (o el usuario lo aprobó en vivo), marca `status = 'delivered_channel'`. **Si ningún canal externo está configurado o ninguno pudo entregar y no había sesión interactiva activa, permanece en `status = 'queued'` ("lo que estaba por decir")**.

### 3. Entrega Orgánica en el Próximo Turno de Conversación (`context_builder.rs`)
- **INVARIANTE CRÍTICA (`CORE-408`):** **NO modificar `system_content` (`messages[0]`)**, para no romper el KV-cache de proveedores.
- En `kernel/crates/ank-core/src/chal/context_builder.rs` (`L705-723`), al construir `dynamic_ctx` para un turno real del usuario (`pcb.agent_id.is_none()` y no es un PCB interno de `ChronosConsolidator`):
  - Consultar hasta `3` ítems con `status = 'queued'` en `proactive_outbox` del tenant.
  - Si existen, agregar a `dynamic_ctx`:
    ```text
    [PENDIENTE POR COMENTAR AL USUARIO]
    Mientras el usuario no estaba, dejaste anotado esto para comentarle apenas hablen:
    - (#<id>) <message_text>
    Instrucción: Respondé primero a lo que el usuario acaba de pedirte y, en el mismo mensaje con total naturalidad y brevedad, comentale este aviso pendiente.
    ```
  - Una vez que el stream del turno emite tokens válidos (no vacío / sin error `429`), marcar esos `ids` como `delivered_via = "chat_turn"` (`status = 'delivered_chat'`) para que **jamás** se repitan en el turno siguiente.

## Reglas Críticas para el Implementador

- Prohibido `.unwrap()` / `.expect()`.
- En Telegram, rechazar silenciosamente cualquier `update` cuyo `from.id` / `chat.id` no coincida con `linked_chat_id` (salvo el comando exacto `/start <pairing_code>` vigente en comparación de tiempo constante).
- No marcar `proactive_outbox` como `delivered_chat` antes de confirmar que el modelo realmente respondió al turno (si el modelo dio error `429`/`503` con 0 tokens, debe conservarse `queued` para el reintento).

## Acceptance Criteria

- [ ] Si un tenant no tiene Telegram ni WhatsApp configurados, un aviso de Chronos queda `queued` en `proactive_outbox`, aparece silencioso en `GET /api/personal/proactive/cards` y en el siguiente mensaje del usuario Aegis lo menciona naturalmente una única vez (pasando a `delivered_chat`).
- [ ] `messages[0]` (`System`) en `build_messages_for_chat_with_warnings` permanece byte-por-byte idéntico con o sin ítems en `proactive_outbox` (KV-cache intacto).
- [ ] El conector de Telegram vincula por código de 6 dígitos, ignora chats ajenos y procesa `callback_query` (`prop_approve:<id>`) ejecutando la acción en `0` tokens de LLM.
- [ ] En *Quiet Hours*, avisos `normal` quedan en cola sin disparar WhatsApp/Telegram, mientras que `critical` sí se despachan.
- [ ] Tests unitarios en `ank-core` para: (a) ruteo con/sin canales y *Quiet Hours*, (b) inyección en `dynamic_ctx` sin mutar `messages[0]`, y (c) validación de `linked_chat_id` y `callback_query` de Telegram.
