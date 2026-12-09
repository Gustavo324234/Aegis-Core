# CORE-469: Dominio anticipatorio persistente: bus `proactive_signals`, `Opportunity`, planes compuestos ejecutables y `proactive_undo_log`

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer + AI Architect
- **Depende de:** CORE-468, CORE-440, CORE-441

---

## Description

Hoy el subsistema proactivo tiene tres limitaciones estructurales de datos y ejecución:
1. **No existe un bus/buffer de señales (`proactive_signals`):** los sensores (`whatsapp/mod.rs`, `mobile_ingest.rs`, `chronos/sensors.rs`, `chronos/lookahead.rs`) insertan directamente en `proactive_proposals`, impidiendo coalescencia y correlación multi-fuente antes de notificar.
2. **`proactive_proposals` mezcla oportunidad, estado y entrega** sin vigencia estricta ni auditoría formal de transiciones.
3. **Varias Action Cards son "mudas" al aprobarse (`routes/personal/proactive.rs:609-615`):** tipos como `calendar_conflict`, `pre_meeting_prep`, `gmail_anticipation` o `web_watcher_change` solo retornan `{"acknowledged": true}` y no existe soporte para **Planes Compuestos (`composite_plan`)** (p. ej. reprogramar evento + enviar aviso en 1 clic) ni un **`proactive_undo_log`** para revertir en 1 toque mutaciones locales auto-ejecutadas.

Este ticket construye el modelo de dominio completo en `TenantDB` y el ejecutor determinístico compuesto/reversible en `ank-http`, dejando las bases listas para el motor híbrido (`CORE-470`) y las *Standing Orders* (`CORE-471`).

## Cambios Propuestos

### 1. Esquema anticipatorio en `TenantDB` (submódulo dedicado `enclave/anticipatory.rs`)

Respetando la partición modular de `EPIC 68` (`< 700` LOC por submódulo):
- **`proactive_signals` (inbox unificado de sensores):**
  - `id INTEGER PRIMARY KEY AUTOINCREMENT`, `source_sensor TEXT NOT NULL`, `signal_kind TEXT NOT NULL`
  - `signal_ref TEXT NOT NULL` (ID/hash de origen; sin duplicar secretos crudos)
  - `entities_json TEXT NOT NULL DEFAULT '{}'` (`person_ids`, `datetime_refs`, `amounts`, `project_id`, `keywords`)
  - `summary_sandboxed TEXT NOT NULL`, `urgency_hint TEXT NOT NULL DEFAULT 'normal'`
  - `trusted_level0 INTEGER NOT NULL DEFAULT 0` (`1` sólo para extractores locales determinísticos con allowlist, `0` para texto externo no confiable)
  - `dedup_key TEXT NOT NULL`, `observed_at DATETIME NOT NULL`, `processed_at DATETIME`
  - Índices por `(processed_at, observed_at)` y `UNIQUE(dedup_key)`.
- **`proactive_opportunities`:**
  - `id`, `tenant_id`, `kind`, `title`, `rationale`, `payload_json`
  - `confidence REAL`, `urgency REAL`, `impact REAL`, `relevance REAL`, `fatigue_cost REAL`, `score REAL`
  - `delivery_tier TEXT NOT NULL DEFAULT 'observing'` (`observing | ambient_radar | contextual_chat | active_push | auto_execute`)
  - `not_before DATETIME`, `expires_at DATETIME`
  - `dedup_key TEXT NOT NULL`, `correlation_id TEXT`, `proposal_id INTEGER`, `undo_id INTEGER`
  - `status TEXT NOT NULL DEFAULT 'observing'`, `created_at`, `updated_at`.
- **`opportunity_signals` (join N:M):** `(opportunity_id, signal_id, source_sensor, signal_ref, weight)`.
- **`opportunity_transitions` (auditoría):** `(id, opportunity_id, from_status, to_status, reason, created_at)` + escritura espejo en `record_sync_log`.
- **`proactive_attention_budget`:** `(tenant_id, kind, day, used)` con PK compuesta.
- **`proactive_undo_log`:**
  - `id INTEGER PRIMARY KEY AUTOINCREMENT`, `opportunity_id INTEGER`, `action_kind TEXT NOT NULL`
  - `target_table TEXT NOT NULL`, `target_record_id TEXT NOT NULL`
  - `reverse_op_json TEXT NOT NULL` (p. ej. borrar gasto insertado, restaurar `remind_at` previo, borrar recordatorio creado)
  - `status TEXT NOT NULL DEFAULT 'available'` (`available | undone | expired`), `expires_at DATETIME NOT NULL`, `created_at DATETIME`.

### 2. Máquina de estados estricta de `Opportunity`

Transiciones legales verificadas en Rust con reloj inyectado `now`:
- `observing → predicted | expired`
- `predicted → prepared | auto_executed | dismissed | expired`
- `prepared → approved | snoozed | dismissed | expired | failed`
- `snoozed → prepared | dismissed | expired`
- `approved → executed | failed`
- `auto_executed → undone | executed`
- Regla dura: si `expires_at <= now`, cualquier intento de `approved`, `auto_executed` o `executed` transiciona a `expired` y devuelve error tipado.

### 3. Ejecutor determinístico de Planes Compuestos (`composite_plan`) y `Undo` (`0` tokens LLM)

En `kernel/crates/ank-http/src/routes/personal/proactive.rs` (extrayendo submódulo si supera ~500 LOC):
- Agregar acción real **`reschedule_calendar_event`** (`PATCH https://www.googleapis.com/calendar/v3/calendars/primary/events/{event_id}` con `start`/`end` nuevos usando token OAuth de `TenantDB`).
- Agregar acción **`composite_plan`**: ejecuta secuencialmente un arreglo acotado (`1..=4` pasos) de acciones determinísticas soportadas (`log_expense`, `create_reminder`, `reschedule_reminder`, `create_calendar_event`, `reschedule_calendar_event`, `send_whatsapp`, `send_telegram`), reportando el resultado por paso y abortando pasos subsiguientes si uno falla. Permite edición opcional de campos permitidos (`override_payload`, ej. ajustar texto del borrador antes de aprobar).
- Agregar endpoint **`POST /api/personal/proactive/undo/:undo_id`** que revierte en 1 clic cualquier entrada `available` y no expirada de `proactive_undo_log`, marcando la oportunidad como `undone` y registrando feedback negativo suave.

### 4. Migración, Backfill, Retención y Sync Móvil

- Backfill idempotente y no destructivo de `proactive_proposals` existentes hacia `proactive_opportunities` conservando `proposal_id`.
- Extender `GET /api/personal/sync/delta` para sincronizar `proactive_opportunities` y `proactive_undo_log` con la app móvil (`CORE-465`).
- Función acotada de purga `purge_stale_anticipatory_records(now, retention_days)` para señales procesadas, oportunidades terminales y entradas de `undo` expiradas.

---

## Acceptance Criteria

- [ ] `proactive_signals` deduplica por `dedup_key` y almacena entidades estructuradas + referencias sin filtrar secretos crudos.
- [ ] La máquina de estados de `Opportunity` rechaza transiciones ilegales, audita cada cambio en `opportunity_transitions` + `record_sync_log` y bloquea aprobación/ejecución cuando `expires_at <= now`.
- [ ] `execute_claimed_proposal` soporta `reschedule_calendar_event` y `composite_plan` (`1..=4` pasos determinísticos con `0` tokens LLM al aprobar), incluyendo edición segura del borrador al aprobar.
- [ ] `POST /api/personal/proactive/undo/:undo_id` revierte determinísticamente `log_expense`, `create_reminder` y `reschedule_reminder` dentro de su ventana de vigencia y falla limpiamente si ya fue revertido o expiró.
- [ ] Backfill idempotente verificado (correrlo 2 veces no duplica filas) y `GET /api/personal/sync/delta` compatible con clientes existentes.
- [ ] Purga de retención testeada y todos los archivos bajo el límite de `tools/check_file_sizes.py`.

---

## Verification

```bash
cargo test -p ank-core enclave --lib
cargo test -p ank-core proactive --lib
cargo test -p ank-http personal --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/check_file_sizes.py --check
python tools/sync_tickets_master.py --report
```
