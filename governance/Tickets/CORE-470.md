# CORE-470: Motor anticipatorio híbrido (micro-debounce reactivo + Chronos), detector de *Open Loops* y worker Nivel 2 *Read-Only* con herramientas

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer + AI Architect
- **Depende de:** CORE-469, CORE-441, CORE-444, CORE-447, CORE-462, CORE-465

---

## Description

Con el outbox endurecido (`CORE-468`) y el dominio `proactive_signals` + `Opportunity` + `composite_plan` listo (`CORE-469`), este ticket reemplaza el flujo pasivo/fragmentado actual por el **motor anticipatorio real de Aegis** (`kernel/crates/ank-core/src/chronos/anticipatory/`).

Para que el usuario sienta un cambio radical respecto a un asistente común, el motor resuelve tres problemas que un cron simple de 15 minutos no puede:
1. **Reacción rápida y correlacionada (~20–45s):** cuando entra un WhatsApp (*"¿Podés mañana a las 10?"*) o una notificación Android/Gmail, no espera 15 minutos ni dispara una alerta boba al instante: agrupa ráfagas en una ventana corta de micro-debounce y cruza entidades contra agenda/personas/gastos.
2. **Memoria de promesas y seguimientos (*Open Loops*) a costo 0 extra:** aprovecha la consolidación IDLE existente de `ChronosConsolidator` para detectar compromisos asumidos por el usuario o respuestas pendientes de terceros.
3. **Trabajo Pre-Hecho con herramientas *Read-Only* en Nivel 2:** en lugar del prompt ciego de `ChronosDeepPrep` (`cascade.rs:138`), investiga huecos libres reales en Calendar, contexto de la persona en L3/`people`, historial de gastos o snapshot web de solo lectura, y deja armado un `composite_plan` listo para aprobar en 1 clic.

## Cambios Propuestos

### 1. Enrutamiento de sensores hacia `proactive_signals` + Disparo Híbrido

- Conectar los productores existentes (`whatsapp/mod.rs::classify_inbound_whatsapp`, `mobile_ingest.rs`, `chronos/sensors.rs`, `chronos/lookahead.rs`) para que depositen señales estructuradas en `proactive_signals` y disparen `AnticipatoryWakeHandle::notify_signal(tenant_id)`.
- Nuevo submódulo `chronos/anticipatory/mod.rs` integrado dentro de `ChronosDaemon` (**sin** crear un segundo scheduler/daemon):
  - **Camino Reactivo:** escucha `tokio::sync::Notify`, aplica **micro-debounce configurable** (`25s` en producción, inyectable en tests) por tenant para coalescer ráfagas y ejecuta `run_anticipatory_cycle(tenant_id, now)`.
  - **Camino Periódico:** barrido cada `10–15 min` en `ChronosDaemon` para oportunidades basadas en el paso del tiempo (`T-45m` reuniones, *Open Loops* por vencer, *Morning Pulse* consolidado).
  - **Guardia *single-flight* por tenant** y caps estrictos por ciclo (`max_signals_scanned`, `max_opportunities_created`, `max_dispatches`).

### 2. Extractor de Compromisos y *Follow-ups* (*Open Loops*) en IDLE (`0` llamadas LLM extra)

- Extender el prompt JSON de `ChronosConsolidator::build_consolidation_pcb()` (`chronos/mod.rs:135`) y `cascade::persist_consolidated_facts()` (`chronos/cascade.rs:208`) para extraer opcionalmente `"open_loops"`:
  - `kind`: `"user_promised"` (ej. *"mañana te paso el presupuesto"*) o `"waiting_on_person"` (ej. *"quedó en confirmarme el viernes"*).
  - `person_hint`, `topic`, `due_at` (ISO/fecha estimada).
- Persistirlos en `TenantDB` y emitir señales anticipatorias cuando falten `< 4h` para `due_at` o se cumplan `48h` sin interacción entrante del contacto en `waiting_on_person`.

### 3. Correlación Nivel 0 (`0` tokens), Score Convex y Consolidación

- Agrupar señales abiertas por ventana temporal y coincidencia de entidades (`person_id`, solapamiento horario, monto/comercio similar, mismo proyecto/hilo).
- Calcular el score determinístico:
  `score = clamp01(0.35*relevancia + 0.30*confianza + 0.20*urgencia + 0.15*impacto - 0.20*fatiga)`.
- `dedup_key` primario determinístico: SHA-256 de `(tenant_id, opportunity_kind, entidades_normalizadas, bucket_temporal)`.
- Consolidar múltiples señales de una misma necesidad en **una sola `Opportunity`** (ej. cascada de recordatorios vencidos → un único plan de reprogramación; mail de factura + notificación de débito → una sola conciliación; varios eventos superpuestos → una sola tarjeta con propuesta de reacomodo).
- Soportar la *allowlist* documentada de señal única crítica (`reminder_overdue`, `calendar_conflict_imminent`, `payment_anomaly`, `critical_web_watcher`) con umbral reforzado y tope nocturno (`máx. 1` push crítico por noche/tenant).

### 4. `AnticipatoryPrepWorker` (Nivel 2 con `ReadOnlyToolSet` bajo `daily_llm_budget`)

- Cuando una oportunidad requiere resolución (`deep_prep`), reemplazar el prompt sin herramientas de `cascade.rs:138` por un worker acotado de **Prioridad `1`** (preemptible por el usuario, máx. `3` iteraciones de herramientas, consumiendo `try_consume_daily_llm_budget`):
- **Herramientas permitidas (estrictamente *Read-Only*, cero mutaciones/envíos):**
  1. `calendar_free_slots`: devuelve los próximos huecos libres reales (48–72h) cruzando Google Calendar + recordatorios locales.
  2. `person_context_lookup`: devuelve relación, notas, alias JID/mail y *Open Loops* activos de la persona involucrada.
  3. `memory_l3_search`: consulta semántica de solo lectura en `LanceSwapManager` + `personal_facts`.
  4. `recent_expenses_summary`: compara monto/categoría contra últimos 30/60 días en `TenantDB`.
  5. `browser_readonly_snapshot`: lectura SSRF-safe de página vigilada sin clicks mutantes ni *form submit*.
- El worker devuelve JSON validado que se traduce a una propuesta ejecutable (`create_reminder`, `reschedule_calendar_event`, `send_whatsapp` en borrador o `composite_plan`), nunca texto decorativo vacío cuando existe acción concreta.
- **Nota de modularidad (`check_file_sizes.py`):** definir `ReadOnlyToolSet` en `chronos/anticipatory/readonly_tools.rs` (y extraer helpers si se toca `agents/tool_registry.rs`, que ya está al tope de líneas) para mantener `check_file_sizes.py --check` en verde.

---

## Acceptance Criteria

- [ ] Una señal entrante en `proactive_signals` despierta el camino reactivo con micro-debounce y se correlaciona sin esperar al barrido de 15 minutos; ráfagas del mismo remitente/evento en la ventana se coalescen en una sola oportunidad.
- [ ] `ChronosConsolidator` extrae `open_loops` (`user_promised` / `waiting_on_person`) en la misma pasada IDLE sin llamadas LLM adicionales y el motor genera oportunidades de preparación/seguimiento al acercarse `due_at`.
- [ ] `AnticipatoryPrepWorker` tiene acceso únicamente al `ReadOnlyToolSet` (test que verifica ausencia total de herramientas de escritura/envío/borrado en su registro) y produce `composite_plan` ejecutable (ej. hueco libre real + borrador de respuesta ante choque de agenda).
- [ ] Todo consumo LLM respeta `daily_llm_budget`; si el presupuesto diario llega a `0`, el Nivel 0 determinístico sigue funcionando sin fallar.
- [ ] Idempotencia garantizada: ejecutar el mismo ciclo dos veces con reloj inyectado `now` no duplica oportunidades (`dedup_key`) y la guardia *single-flight* evita ejecuciones concurrentes por tenant.
- [ ] Test explícito de aislamiento multi-tenant: señales, contexto L3 y eventos `realtime_tx` del Tenant A jamás se cruzan con el Tenant B.
- [ ] Cero `.unwrap()` / `.expect()` en producción y todos los módulos bajo el límite de `tools/check_file_sizes.py`.

---

## Verification

```bash
cargo test -p ank-core chronos --lib
cargo test -p ank-core proactive --lib
cargo test -p ank-http personal --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/check_file_sizes.py --check
python tools/sync_tickets_master.py --report
```
