# EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad

- **Fecha:** 2026-12-09 (rediseño definitivo: Trabajo Pre-Hecho, Bus Reactivo, *Open Loops* y *Standing Orders*)
- **Autor:** Arquitecto IA
- **Estado:** 🚧 En Curso (`3/5` Done — `CORE-468`/`CORE-469`/`CORE-470` cerrados, `CORE-471`/`CORE-472` pendientes)
- **Prerrequisito:** `EPIC 67` cerrada (`CORE-440`..`CORE-450`). De `EPIC 69` sólo se requieren los tickets ya cerrados `CORE-460`/`CORE-462`/`CORE-463`/`CORE-465` (túnel WS, push zero-knowledge y sync offline). **No** se bloquea por `CORE-466` (QA E2E) ni `CORE-467` (`node_id`).

---

## 1. Decisión Arquitectónica: De "Filtro de Alertas" a Agente Ejecutivo Anticipatorio

El motor proactivo de `EPIC 67` demostró la viabilidad de operar 24/7, pero aún se comporta de forma **reactiva y fragmentada**: cada sensor crea propuestas aisladas al instante, `ChronosDeepPrep` sólo redacta texto sin herramientas, varias tarjetas al aprobarse devuelven únicamente `{"acknowledged": true}` y `ProactiveOutboxRouter` arrastra defectos reales de entrega.

Si `EPIC 70` se limitara a puntuar y filtrar notificaciones, Aegis sería un *buen clasificador de avisos*, pero el usuario seguiría teniendo que hacer todo el trabajo. La decisión arquitectónica definitiva de `EPIC 70` es transformar a Aegis en un **Asistente Ejecutivo Anticipatorio** que **investiga en lectura, cruza contexto, pre-resuelve el problema y elige el canal menos intrusivo posible**:

```text
percibir (bus reactivo + barrido Chronos)
→ extraer entidades y compromisos abiertos / open-loops (Nivel 0 + IDLE costo 0)
→ correlacionar señales en ventana temporal
→ puntuar relevancia / confianza / urgencia / impacto / fatiga
→ pre-resolver con worker Nivel 2 Read-Only con herramientas (huecos libres, contexto L3, borradores)
→ escalar entrega en 4 modos:
    1) Radar Ambiental silencioso (sin interrumpir)
    2) Piggyback Contextual en el próximo chat afín
    3) Action Card Compuesta de 1 clic (trabajo pre-hecho listo para ejecutar)
    4) Auto-Ejecución Nivel 3 con Undo en 1 clic (sólo mutaciones locales reversibles bajo Standing Orders)
→ verificar entrega real en Outbox con reintentos drenados por Chronos
→ aprender utilidad local con pisos de seguridad
```

El objetivo **no** es mandar más notificaciones: es que cuando Aegis te interrumpa ya traiga la solución armada lista para ejecutar en un toque, y que lo rutinario/local lo resuelva en silencio con trazabilidad y botón `[Deshacer]`.

### 1.1. Alcance en cinco olas quirúrgicas

La épica se divide en cinco tickets cohesivos para entregar valor real desde el día 1 y respetar estrictamente los límites de modularidad (`tools/check_file_sizes.py`, `< 1,200` LOC por archivo):

1. **`CORE-468` (`fix`, prioridad Crítica, sin dependencias de features):** Endurecimiento integral de `ProactiveOutboxRouter` — entrega tipada y verificable, canal propio WhatsApp (`deliver_self_notification`) sin doble propuesta espuria, `ws_live` → `delivered_ui` sin re-inyección duplicada en chat, *quiet hours* fail-safe y drenaje real de reintentos acotados desde `ChronosDaemon`.
2. **`CORE-469` (`feat`, prioridad Alta):** Dominio anticipatorio persistente en `TenantDB` — bus unificado `proactive_signals`, entidad `Opportunity` con máquina de estados auditable, ejecutor determinístico de **Planes Compuestos (`composite_plan`)** (reemplazando tarjetas mudas por acciones reales) y registro de reversibilidad `proactive_undo_log` (`POST /api/personal/proactive/undo/:id`).
3. **`CORE-470` (`feat`, prioridad Alta):** Motor híbrido `chronos::anticipatory` (**disparo reactivo con micro-debounce de 20–45s** vía `tokio::sync::Notify` + **barrido periódico de 10–15 min** con guardia *single-flight*), detector de **compromisos y *follow-ups* (*Open Loops*)** a costo `0` extra en `ChronosConsolidator` IDLE, y **`AnticipatoryPrepWorker` Nivel 2 *Read-Only*** con herramientas de consulta para entregar soluciones pre-hechas respetando `daily_llm_budget`.
4. **`CORE-471` (`feat`, prioridad Alta):** Autonomía delegada Nivel 3 (**Órdenes Permanentes / *Standing Orders*** con frontera dura de seguridad + `Undo`), escalamiento de entrega en 3 niveles (**Radar Ambiental**, **Piggyback Contextual** inteligente en `context_builder` y **Push Activo**), memoria adaptativa de utilidad, métricas sin PII y rollout controlado (`off | shadow | active`).
5. **`CORE-472` (`feat`, prioridad Media):** Experiencia UI y Móvil **"Radar de Aegis"** (`shell/ui` + `app/`) — tarjetas compuestas de 1 clic con edición rápida de borradores pre-hechos, línea de tiempo *"Resuelto por Aegis"* con `[Deshacer]` instantáneo, vista ambiental de *Open Loops*/briefings y gestión de *Standing Orders*.

---

## 2. Principios e Invariantes Obligatorias

1. **Separación Señal → Oportunidad → Plan Ejecutable → Entrega:** Los sensores nunca despachan notificaciones crudas directo al usuario (salvo recordatorios puntuales `reminder_due` del usuario). Emiten señales normalizadas en `proactive_signals` para permitir coalescencia, deduplicación y correlación.
2. *"Zero-Click Read, One-Click Write":* La investigación preparatoria de Nivel 2 tiene permiso autónomo sobre **herramientas estrictamente de solo lectura** (Calendar libre/ocupado, directorio `people`, memoria L3 `LanceSwapManager`, gastos, snapshot de navegador SSRF-safe), pero **cero herramientas de escritura o envío externo**.
3. **Frontera dura para Auto-Ejecución Nivel 3 (`REVERSIBLE_LOCAL_ACTIONS`):**
   - **Permitido auto-ejecutar** (sólo bajo *Standing Order* explícita del usuario y con entrada obligatoria en `proactive_undo_log`): mutaciones locales 100% reversibles en `TenantDB` (`log_expense`, `create_reminder`, `reschedule_reminder`, `track_open_loop`, `prepare_briefing`).
   - **Prohibido auto-ejecutar jamás** (requiere siempre aprobación humana explícita en 1 clic): envíos externos (`send_whatsapp`, `send_telegram`, correo), modificación/creación de eventos con invitados externos, `web_action` mutante, pagos, transferencias o borrados destructivos.
4. **Inmunidad ante Prompt Injection Externo:** Texto proveniente de terceros (WhatsApp entrante, cuerpo/asunto de Gmail, páginas de `web_watchers`) viaja encapsulado como dato no confiable y **nunca puede activar por sí solo una Auto-Ejecución Nivel 3** salvo que provenga de un extractor determinístico Nivel 0 con *allowlist* estricta (p. ej. paquete de app financiera verificado en Android) y dentro de los topes de la *Standing Order*.
5. **Cero PII en push, relay, logs y métricas:** FCM y `aegis-connect-relay` sólo reciben señales opacas (`proactive_sync`, `proposal_id`, `priority`). Prohibido loguear `message_text`, títulos, borradores o PII en `tracing` o métricas.
6. **Preservar KV-Cache del System Prompt (`CORE-408`):** `messages[0]` (`ChatRole::System`) en `kernel/crates/ank-core/src/chal/context_builder.rs` permanece **100% estático**. El *piggyback* conversacional contextual se inyecta exclusivamente en `dynamic_ctx`.
7. **Outbox verificable y quiet hours fail-safe:** Un canal externo sólo marca entrega tras confirmación positiva real; una configuración de horario silencioso ausente equivale a "sin quiet hours", pero una configuración **malformada** bloquea canales externos y emite advertencia estructurada (nunca *fail-open*).
8. **Ciclo único, preemptible y acotado:** Todo el motor vive dentro de `ChronosDaemon` (sin crear un segundo daemon ni un presupuesto paralelo), corre en **Prioridad `1`** (se pausa ante tráfico interactivo del usuario), usa guardia *single-flight* y consume el mismo `daily_llm_budget`.
9. **Higiene Rust y Modularidad (`EPIC 68`):** Cero `.unwrap()` / `.expect()` en producción, cero crates nuevas no auditadas (`deny.toml`) y ningún archivo por encima de `1,200` líneas (`python tools/check_file_sizes.py --check`).

---

## 3. Arquitectura del Motor Anticipatorio

### 3.1. Bus Unificado de Señales (`proactive_signals`) y Disparo Híbrido

Todos los productores (webhook inbound de WhatsApp, `mobile_ingest` de Android, sync de Google Calendar/Gmail, `web_watchers`, `lookahead` de cumpleaños/recordatorios y el extractor nocturno de *Open Loops*) registran señales estructuradas en `proactive_signals`:

- `source_sensor`, `signal_kind`, `signal_ref` (ID/hash, sin duplicar secretos crudos),
- `entities_json` (`person_ids`, `timestamps`, `amounts`, `project_id`, `keywords`),
- `urgency_hint`, `dedup_key`, `observed_at`, `processed_at`.

**Doble disparador sin latencia muerta (`chronos::anticipatory`):**
1. **Camino Reactivo (Micro-Debounce 20–45s):** Cuando ingresa una señal en vivo (ej. WhatsApp *"¿Nos vemos mañana a las 10?"* o notificación de pago), el productor notifica a `ChronosDaemon` vía `tokio::sync::Notify`. El motor espera una ventana corta de coalescencia (`25s` por defecto, configurable) para agrupar ráfagas (ej. 3 mensajes seguidos de la misma persona o mail + notificación bancaria del mismo pago) y corre correlación inmediata.
2. **Camino Periódico (Barrido cada 10–15 min):** Evalúa ventanas temporales que avanzan solas (reuniones a `T-45m`, compromisos *Open Loops* próximos a vencer, recordatorios solapados, *Morning Pulse* enriquecido) y drena reintentos vencidos del outbox en cada *server tick* de 30s.

### 3.2. Detector de Compromisos y *Follow-ups* (*Open Loops*) a Costo Cero Extra

La fuente más valiosa de proactividad personal son las promesas hechas o esperadas en conversación (*"mañana te paso el presupuesto"*, *"el viernes reviso el PR"*, *"Martín quedó en confirmarme hoy"*).

- `ChronosConsolidator` (`chronos/mod.rs`) **ya se ejecuta cuando el kernel está IDLE** para extraer `personal_facts` de conversaciones recientes.
- En la **misma llamada JSON** (0 llamadas LLM adicionales), extrae `open_loops`:
  ```json
  {
    "kind": "user_promised | waiting_on_person",
    "person_hint": "Martín",
    "topic": "Enviar propuesta comercial",
    "due_at": "2026-12-10 18:00"
  }
  ```
- Al acercarse `due_at` (o cumplirse `48h` sin respuesta en `waiting_on_person`), `chronos::anticipatory` emite la señal correspondiente y prepara el borrador de seguimiento o recordatorio ejecutable.

### 3.3. Entidad `Opportunity` y Máquina de Estados

Cada oportunidad persistida en `proactive_opportunities` incluye:
- `tenant_id`, `kind`, `title`, `rationale`, `payload_json` (con `composite_plan` opcional),
- `confidence`, `urgency`, `impact`, `relevance`, `fatigue_cost`, `score`,
- `delivery_tier`: `ambient_radar` | `contextual_chat` | `active_push` | `auto_execute`,
- `not_before`, `expires_at`, `dedup_key`, `correlation_id`, `proposal_id`, `undo_id`,
- `status`: `observing`, `predicted`, `prepared`, `auto_executed`, `approved`, `dismissed`, `snoozed`, `executed`, `undone`, `failed`, `expired`.

| Desde | Hacia permitidos |
|---|---|
| `observing` | `predicted`, `expired` |
| `predicted` | `prepared`, `auto_executed`, `dismissed`, `expired` |
| `prepared` | `approved`, `snoozed`, `dismissed`, `expired`, `failed` |
| `snoozed` | `prepared`, `dismissed`, `expired` |
| `approved` | `executed`, `failed` |
| `auto_executed` | `undone` *(dentro de ventana de undo)*, `executed` *(al consolidar)* |
| `executed`, `undone`, `dismissed`, `failed`, `expired` | *(terminales; `failed` admite reintento explícito si es transitorio)* |

Reglas duras:
- `expires_at <= now()` fuerza `expired` y **bloquea** `approved`, `auto_executed` y `executed`.
- Toda transición escribe en `opportunity_transitions` y en `record_sync_log` para sincronización delta móvil (`CORE-465`).

### 3.4. Worker Preparatorio Nivel 2 *Read-Only* y Planes Compuestos (`composite_plan`)

Cuando una oportunidad correlacionada merece preparación profunda (`deep_prep`) y hay `daily_llm_budget` disponible, `AnticipatoryPrepWorker` ejecuta un micro-bucle acotado (Prioridad `1`, máx. `3` pasos de herramientas) con un `ReadOnlyToolSet` exclusivo:

- `calendar_free_slots`: consulta huecos libres reales en Google Calendar / agenda local en las próximas 48–72h.
- `person_context_lookup`: cruza `people`, notas relacionales, últimos compromisos y alias de contacto.
- `memory_l3_search`: recupera fragmentos relevantes en `LanceSwapManager` y `personal_facts`.
- `recent_expenses_summary`: compara un gasto detectado contra el promedio/mes anterior de su categoría.
- `browser_readonly_snapshot`: abre o lee un snapshot de accesibilidad SSRF-safe sin ejecutar clicks mutantes ni envíos.

El resultado alimenta una **Action Card Ejecutable o `composite_plan`** en `routes/personal/proactive.rs`:
- *Choque de agenda o consulta por WhatsApp:* propone `composite_plan = [reschedule_calendar_event(slot_libre), send_whatsapp(borrador_respuesta)]`. Un solo clic ejecuta ambos pasos determinísticamente en Rust (`0` tokens extra al aprobar).
- *Factura/vencimiento en Gmail + gasto:* propone `composite_plan = [create_reminder(vencimiento_T-24h), log_expense(monto)]` con comparativa contra el mes previo.
- *Reunión inminente (`T-30m`):* deposita en el Radar Ambiental una ficha ejecutiva con notas de la persona, *Open Loops* pendientes con ella y botón opcional de aviso `"Entrando en 5 min"`.

### 3.5. Score Conservador y Escalamiento de Entrega en 4 Modos

$$
base = 0.35 \cdot relevancia + 0.30 \cdot confianza + 0.20 \cdot urgencia + 0.15 \cdot impacto
$$

$$
score = \mathrm{clamp01}(base - 0.20 \cdot fatiga)
$$

| Modo de Entrega | Condición por defecto (configurable por tenant) | Comportamiento UX |
|---|---|---|
| **0. Observación interna** | `score < 0.45` | Queda en `observing`; cero ruido visual ni push. |
| **1. Radar Ambiental (`ambient_radar`)** | `0.45 <= score < 0.65` | Sin push ni interrupción; visible en el panel **"Radar de Aegis"** (briefings, seguimiento pasivo). |
| **2. Piggyback Contextual (`contextual_chat`)** | `0.65 <= score < 0.80` o diferido por *Quiet Hours* | Se inyecta en `[PENDIENTE POR COMENTAR]` **sólo** si el turno del usuario no es una urgencia no relacionada y coincide en entidad/tema o es apertura casual de charla. |
| **3. Push / Tarjeta Activa (`active_push`)** | `score >= 0.80` o *allowlist* crítica single-source | Despacha Action Card pre-resuelta por WS en vivo, Telegram, WhatsApp propio o `mobile_push` zero-knowledge. |
| **4. Auto-Ejecución Nivel 3 (`auto_execute`)** | *Standing Order* activa + `kind ∈ REVERSIBLE_LOCAL_ACTIONS` | Ejecuta en silencio en `TenantDB`, crea `proactive_undo_log` y aparece en *"Resuelto por Aegis"* con botón `[Deshacer]`. |

**Excepción controlada de señal única crítica:** `reminder_overdue`, `calendar_conflict_imminent`, `payment_anomaly` y `critical_web_watcher` pueden alcanzar `active_push` sin exigir 2 sensores distintos, con umbral reforzado y tope estricto (máx. `1` push crítico nocturno por tenant).

---

## 4. Resiliencia del Outbox (`CORE-468`)

La auditoría de `kernel/crates/ank-core/src/proactive_outbox.rs`, `whatsapp/mod.rs` y `enclave/proactive.rs` identificó seis defectos concretos que `CORE-468` resuelve de raíz:

1. **WhatsApp a uno mismo (`KV_WA_SELF_JID`) bloqueado y con doble propuesta:** `dispatch()` invocaba `send_or_queue_message()`, que con `require_confirmation = true` creaba una segunda propuesta `send_whatsapp` (`whatsapp/mod.rs:1090`), no enviaba nada y devolvía `Ok({"status":"confirmation_required"})`, marcado falsamente como `delivered`. **Solución:** método dedicado `WhatsAppManager::deliver_self_notification()` restringido a `to_jid == wa_self_jid` que entrega vía `deliver_with_rate_limit` sin crear segunda propuesta ni pedir confirmación para notificarse a sí mismo, más `ChannelOutcome` tipado.
2. **Persistencia ignorada (`let _ = mark_outbox_delivered`):** Propagar error real, loguear `0 rows` inesperados y añadir `mark_outbox_failed(ids, reason)`.
3. **Duplicado WebSocket ↔ Chat (`delivered_ui`):** Cuando `has_ws` emite `proactive_card`, marcar `mark_outbox_delivered(&[outbox_id], "ws_live")` y mapear `"ws_live"` → `"delivered_ui"` en `enclave/proactive.rs:289` para que `context_builder` no repita en el próximo chat lo que el usuario ya vio en pantalla.
4. **Credenciales sin recortar y esquema inseguro en relay público:** Aplicar `.trim()` a `tenant`/`token` y rechazar `http://`/`ws://` hacia hosts fuera de RFC1918/loopback.
5. **Quiet hours fail-open:** `QuietHoursDecision::{Active, Inactive, Invalid}` donde `Invalid` suprime canales externos y emite `tracing::warn!` estructurado sin PII.
6. **Reintentos huérfanos:** Columnas `attempts`, `last_error`, `next_retry_at` con backoff exponencial + jitter, circuit breaker por canal y **`ProactiveOutboxRouter::drain_due_retries(now)` invocado desde `ChronosDaemon::run_server_tick()`**.

---

## 5. Mapa de Tickets y Dependencias

| Ola | ID | Tipo | Título | Depende de | Estado |
|---|---|---|---|---|---|
| 1 | [CORE-468](./Tickets/CORE-468.md) | fix | Endurecimiento del outbox proactivo: entrega verificable, canal propio WhatsApp, quiet hours fail-safe y drenaje de reintentos | — | ✅ Done |
| 2 | [CORE-469](./Tickets/CORE-469.md) | feat | Dominio anticipatorio persistente: bus `proactive_signals`, `Opportunity`, planes compuestos ejecutables y `proactive_undo_log` | CORE-468, CORE-440, CORE-441 | ✅ Done |
| 3 | [CORE-470](./Tickets/CORE-470.md) | feat | Motor anticipatorio híbrido (micro-debounce reactivo + Chronos), detector de *Open Loops* y worker Nivel 2 *Read-Only* con herramientas | CORE-469, CORE-441, CORE-444, CORE-447, CORE-462, CORE-465 | ✅ Done |
| 4 | [CORE-471](./Tickets/CORE-471.md) | feat | Autonomía delegada (*Standing Orders* Nivel 3 con `Undo`), entrega escalonada (Ambiental / Contextual / Push) y aprendizaje de utilidad | CORE-470 | 📝 Pending |
| 5 | [CORE-472](./Tickets/CORE-472.md) | feat | Experiencia UI y Móvil "Radar de Aegis": tarjetas compuestas de 1 clic, timeline de auto-ejecuciones con `[Deshacer]` y *Standing Orders* | CORE-469, CORE-471, CORE-443, CORE-463 | 📝 Pending |

```mermaid
flowchart LR
    C468["CORE-468: Outbox Hardening + Self-WA + Retry Drain (fix)"]
    C469["CORE-469: Bus Señales + Opportunity + Composite Plan + Undo"]
    C470["CORE-470: Motor Híbrido + Open Loops + Worker Nivel 2 Read-Only"]
    C471["CORE-471: Standing Orders Nivel 3 + Escalamiento 3-Tier + Utilidad"]
    C472["CORE-472: UI/App Radar de Aegis + Cards Compuestas + Undo"]

    C440["CORE-440 Núcleo 24/7"] --> C469
    C441["CORE-441 Chronos v2"] --> C469
    C468 --> C469
    C469 --> C470
    C444["CORE-444 Sensores"] --> C470
    C447["CORE-447 Browser/Watchers"] --> C470
    C462["CORE-462 Push Zero-Knowledge"] --> C470
    C465["CORE-465 Sync Móvil Delta"] --> C470
    C470 --> C471
    C469 --> C472
    C471 --> C472
    C443["CORE-443 Action Cards UI"] --> C472
    C463["CORE-463 Bandeja Android"] --> C472
```

---

## 6. Migración, Compatibilidad y Rollout Progresivo

- **Compatibilidad total hacia atrás:** `proactive_proposals` se conserva y enlaza mediante `proposal_id`; backfill idempotente de propuestas existentes; `GET /api/personal/sync/delta` expone oportunidades, planes compuestos y entradas de `undo` sin romper clientes previos.
- **Modo `anticipatory_mode` por tenant (`off | shadow | active`):**
  1. `shadow`: corre bus de señales, correlación y scoring registrando métricas sin PII, sin auto-ejecutar ni despachar canales nuevos.
  2. `active`: habilita preparación Nivel 2 con herramientas *read-only*, Radar Ambiental, *Piggyback* contextual y *Standing Orders* configuradas por el usuario.

---

## 7. Criterios Globales de Cierre de EPIC 70

- **`CORE-468`:** Notificación WhatsApp al propio `wa_self_jid` se entrega sin crear doble propuesta `send_whatsapp`; `confirmation_required` hacia terceros jamás marca `delivered`; `ws_live` marca `delivered_ui` evitando repetición en chat; *quiet hours* malformados son *fail-safe*; `ChronosDaemon` drena `next_retry_at` con backoff e idempotencia.
- **`CORE-469`:** Sensores escriben en `proactive_signals`; máquina de estados de `Opportunity` audita transiciones y bloquea expiradas; `execute_claimed_proposal` ejecuta `composite_plan` y `reschedule_calendar_event` reales (`0` tokens al aprobar); `POST /api/personal/proactive/undo/:id` revierte mutaciones locales determinísticamente.
- **`CORE-470`:** Estímulos en tiempo real se correlacionan en `~20–45s` vía micro-debounce reactivo sin esperar 15 min; `ChronosConsolidator` extrae *Open Loops* en IDLE sin llamadas LLM extra; `AnticipatoryPrepWorker` usa sólo herramientas *read-only* bajo `daily_llm_budget` y produce propuestas pre-resueltas.
- **`CORE-471`:** *Standing Orders* auto-ejecutan únicamente `REVERSIBLE_LOCAL_ACTIONS` con `Undo` obligatorio e inmunidad frente a *prompt injection* externo; `context_builder` aplica *piggyback* contextual preservando `messages[0]` estático; aprendizaje de utilidad ajusta umbrales dentro de pisos de seguridad y emite métricas sin PII.
- **`CORE-472`:** `shell/ui` y `app/` presentan el **Radar de Aegis** (tarjetas compuestas editables en 1 clic, historial *"Resuelto por Aegis"* con `[Deshacer]` y control de *Standing Orders*) con tests unitarios y typecheck limpios.
- `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `cd shell/ui && npx tsc --noEmit && npm test`, `cd app && npx tsc --noEmit`, `python tools/check_file_sizes.py --check` y `python tools/sync_tickets_master.py --report` en verde con `0` discrepancias.
