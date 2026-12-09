# EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad

- **Fecha:** 2026-12-09
- **Autor:** Arquitecto IA
- **Estado:** 🚧 En Curso (`0/4` Done — `CORE-468`..`CORE-471` pendientes)
- **Prerrequisito:** `EPIC 67` cerrada (`CORE-440`..`CORE-450`). De `EPIC 69` sólo se requieren los tickets ya cerrados `CORE-460`/`CORE-462`/`CORE-463`/`CORE-465` (túnel WS, push zero-knowledge y sync offline). **No** se bloquea por `CORE-466` (QA E2E) ni `CORE-467` (`node_id`).

---

## 1. Decisión Arquitectónica

Aegis debe evolucionar de un sistema que crea propuestas ante eventos aislados a un motor que **anticipa necesidades útiles** correlacionando señales locales y remotas. La proactividad debe funcionar como un ciclo conservador:

```text
observar → correlacionar → predecir → evaluar confianza/impacto/fatiga
→ preparar una acción reversible → escalar si corresponde
→ ejecutar o pedir aprobación → aprender del resultado
```

El objetivo no es maximizar la cantidad de notificaciones. Es resolver una necesidad futura relevante antes de que el usuario la solicite, sin enviar PII, perder trazabilidad ni actuar fuera del permiso otorgado.

### 1.1. Alcance en cuatro olas

La épica se divide en cuatro tickets para poder entregar valor incremental y evitar un mega-ticket de varias semanas:

1. **`CORE-468` (fix, sin dependencias de features):** endurecer el `ProactiveOutboxRouter` existente. Es un bug de correctitud **en producción hoy**, por eso va primero y no se gatea detrás del motor.
2. **`CORE-469` (feat):** modelo persistente de **Oportunidad** separado de `Proposal`, máquina de estados y migración de esquema.
3. **`CORE-470` (feat):** motor de **correlación, predicción y consolidación** dentro de `ChronosDaemon`, reutilizando la cascada Nivel 0/1/2 y el `daily_llm_budget` existentes.
4. **`CORE-471` (feat):** **aprendizaje de utilidad**, métricas y rollout controlado (modo sombra + flag por tenant).

## 2. Principios Obligatorios

1. **Oportunidad separada de propuesta:** una oportunidad anticipatoria tiene vigencia, confianza, fuentes y estado propios. Una propuesta sólo puede aprobarse mientras siga vigente y pendiente.
2. **Fail-safe ante ambigüedad:** si confianza o vigencia no están demostradas, el sistema observa o prepara un borrador; no notifica ni ejecuta irreversible.
3. **Cero PII en push:** FCM y el relay sólo reciben señales opacas como `proactive_sync`, `proposal_id` y prioridad.
4. **Minimizar fatiga:** varias señales relacionadas se consolidan en una sola oportunidad, con deduplicación y presupuesto de atención por tenant.
5. **Aprobación humana para irreversibles:** pagos, borrados, envío externo de acciones sensibles y cambios que no puedan revertirse requieren confirmación explícita.
6. **Aprendizaje privado:** aceptar, rechazar, posponer o ignorar una propuesta mejora el score local sin exportar contenido privado ni PII innecesaria.
7. **Outbox verificable:** un canal externo sólo cambia el outbox a entregado tras una respuesta positiva real del canal o persistencia confirmada de una acción pendiente válida.
8. **Quiet hours fail-safe:** una configuración de horario silencioso ausente es "sin quiet hours"; una configuración **malformada** bloquea canales externos y emite advertencia estructurada. Nunca fail-open.
9. **Ciclo único y acotado:** el motor vive dentro de `ChronosDaemon` (no un segundo daemon), con guardia *single-flight* para evitar ticks solapados y caps por ciclo/tenant.
10. **Reutilizar presupuesto LLM:** toda correlación que use LLM pasa por `evaluate_signal_cascade` y `daily_llm_budget`; el Nivel 0 (Rust puro) hace la correlación barata.

## 3. Modelo de Inteligencia Anticipatoria

### 3.1. Oportunidad

Cada oportunidad persistida incluirá como mínimo:

- `tenant_id`
- `kind`, `payload`, `source_signals`
- `confidence`, `urgency`, `impact`, `relevance`, `fatigue_cost`
- `not_before`, `expires_at`
- `dedup_key`, `correlation_id`, `proposal_id`
- estado: `observing`, `predicted`, `prepared`, `approved`, `dismissed`, `snoozed`, `executed`, `failed`, `expired`

**Máquina de estados y transiciones legales:**

| Desde | Hacia permitidos |
|---|---|
| `observing` | `predicted`, `expired` |
| `predicted` | `prepared`, `dismissed`, `expired` |
| `prepared` | `approved`, `snoozed`, `dismissed`, `expired`, `failed` |
| `snoozed` | `prepared`, `dismissed`, `expired` |
| `approved` | `executed`, `failed` |
| `executed` | *(terminal)* |
| `dismissed` | *(terminal)* |
| `failed` | *(terminal, salvo reintento explícito configurado)* |
| `expired` | *(terminal)* |

Reglas duras:
- `expires_at <= now()` fuerza `expired` y **bloquea** `approved`/`executed`.
- `executed` sólo se alcanza tras acción reversible confirmada o aprobación humana explícita.
- Toda transición queda auditada (tabla de auditoría o `record_sync_log`) para reconciliación móvil.

### 3.2. Señales iniciales

- Calendario y choques de agenda.
- Gmail y mensajes entrantes.
- Recordatorios vencidos o próximos.
- Gastos e inconsistencias financieras.
- Vigilancias web.
- Proyectos, Git y tareas bloqueadas.
- Ubicación y contexto horario, sólo cuando estén habilitados.
- Feedback previo del usuario.

### 3.3. Score conservador (operacionalizado)

Los pesos positivos son convexos (suman `1.0`); la fatiga se resta como penalización y el resultado se recorta a `[0, 1]`:

$$
base = 0.35 \cdot relevancia + 0.30 \cdot confianza + 0.20 \cdot urgencia + 0.15 \cdot impacto
$$

$$
score = \mathrm{clamp01}(base - 0.20 \cdot fatiga)
$$

Definición operativa de cada factor (todos en `[0, 1]`), versión inicial determinística de Nivel 0:

| Factor | Cómo se calcula (inicial) | Fuente |
|---|---|---|
| `relevancia` | match de entidades/contactos/proyectos + historial de feedback del `kind` | señales + `proactive_feedback` |
| `confianza` | nº de fuentes independientes que coinciden dentro de la ventana + calidad de cada fuente | correlación |
| `urgencia` | cercanía temporal a `not_before`/`expires_at` (decaimiento) | tiempos |
| `impacto` | severidad declarada del `kind` (recordatorio vencido, conflicto, gasto, etc.) | metadata del sensor |
| `fatiga` | consumo del presupuesto de atención del tenant en la ventana | contador diario por `kind`/tenant |

Reglas:
- `score` **no reemplaza** la configuración del usuario ni permite que una prioridad alta envíe siempre una alerta.
- Umbrales configurables por tenant (`min_dispatch_score`, `min_channel_score`).
- Los umbrales sólo se ajustan en escala pequeña a partir del feedback observado y **nunca** por debajo de un piso de seguridad.
- Una señal única de alto impacto puede superar el umbral con `min_dispatch_score` más alto (ver 3.3.1), sin exigir artificialmente dos fuentes.

#### 3.3.1. Excepción de señal única crítica

La regla "correlacionar ≥ 2 señales para elevar confianza" aplica a oportunidades de rutina. Quedan exceptuadas, con umbral reforzado y evidencia documentada:

- recordatorio vencido,
- conflicto de agenda inminente,
- fallo de pago/transacción,
- vigilancia web con cambio crítico configurado.

Cada excepción debe tener un `kind` en allowlist y un tope (p. ej. máximo 1 push crítico nocturno por tenant).

### 3.4. Deduplicación y consolidación

- **Primaria (determinística y testeable):** `dedup_key` = hash estable de `(tenant_id, kind, entidades normalizadas, bucket temporal)`. Es la que exigen los tests.
- **Secundaria (opcional, detrás de flag):** similitud semántica con umbral explícito y función documentada; nunca es requisito para el AC determinista.
- **Consolidación:** varias señales de la misma necesidad producen **una** oportunidad (una tarjeta de preparación de reunión, un resumen ordenado de recordatorios vencidos, gastos similares comparados).
- **Política anti-duplicado UI↔chat:** si hay WebSocket activo y se emite la tarjeta, el ítem de outbox se marca `delivered_ui` para que `context_builder` no lo vuelva a inyectar como `[PENDIENTE POR COMENTAR]`. Queda `queued` sólo cuando no hay canal vivo.

### 3.5. Dónde vive el ciclo

El motor es un **módulo nuevo `chronos::anticipatory`** consumido por `ChronosDaemon`:

- cadencia propia (`last_anticipatory_cycle`, sugerido 10–15 min, configurable),
- guardia *single-flight* (`AtomicBool`/mutex) para que ticks de 30s solapados no dupliquen,
- Nivel 0 en Rust puro para observación/correlación barata,
- Nivel 1/2 vía `cascade::evaluate_signal_cascade` respetando `daily_llm_budget`,
- caps por ciclo: máx. señales escaneadas, máx. oportunidades creadas, máx. despachos.
- reloj inyectable (`now`) para tests deterministas.

## 4. Resiliencia del Outbox (`CORE-468`)

La revisión de `kernel/crates/ank-core/src/proactive_outbox.rs` confirma cinco defectos reales:

1. **WhatsApp pendiente = falso entregado.** `send_or_queue_message()` devuelve `Ok({"status":"confirmation_required"})` y `dispatch()` lo toma como `Ok(_)` → `delivered`. Además ese camino ya crea una segunda propuesta `send_whatsapp`, generando doble propuesta y mensaje nunca enviado.
2. **Persistencia no verificable.** El resultado de `mark_outbox_delivered()` se descarta (`let _ = ...`) y se responde `delivered_channel` aunque la escritura falle.
3. **Credenciales sin normalizar.** Se valida con `trim()` pero se devuelven `tenant`/`token` originales.
4. **Quiet hours fail-open.** Config malformada → `is_within_quiet_hours` devuelve `false` y habilita canales externos.
5. **Sin reintentos acotados.** Un fallo de canal se registra como warning y se pierde.

Endurecimientos obligatorios:

- **Resultado tipado por canal** en lugar de `Ok(Value)`:
  ```text
  enum ChannelOutcome {
      Delivered { channel: String },
      QueuedForConfirmation { pending_id: String },
      NotConfigured,
      Failed { retryable: bool, reason: String },
  }
  ```
- **Definición explícita de "entregado" por canal:**
  - `telegram`: `send_message` retorna `Ok(())`.
  - `whatsapp`: ack real del bridge; `confirmation_required` ⇒ `QueuedForConfirmation`, **nunca** `Delivered`.
  - `mobile_push`: relay responde `2xx` = *dispositivo despertado*, no leído.
  - `web/ws`: tarjeta emitida ⇒ `delivered_ui`; si no, queda `queued`.
- **Propagar `mark_outbox_delivered()`**: si la escritura falla, responder `queued`/`failed` y emitir error estructurado; agregar `mark_outbox_failed(id, reason)`.
- **Normalizar `tenant`/`token`** (`.trim().to_string()`) antes de construir cabeceras; rechazar `http://`/`ws://` para hosts públicos.
- **`QuietHoursDecision::{Active, Inactive, Invalid}`**: `Invalid` ⇒ suppress externo + warning estructurado; `Inactive` (config ausente) ⇒ sin quiet hours.
- **Reintentos acotados** por canal con backoff + jitter, idempotencia por `proposal_id`/`outbox_id`, circuit breaker y columnas nuevas `attempts`, `last_error`, `next_retry_at`.
- **No marcar éxito por reintentos parciales.**

## 5. Privacidad, Aislamiento y Observabilidad

- `payload` y `source_signals` viven cifrados en `TenantDB` (SQLCipher). `source_signals` guarda **IDs/referencias y hashes**, no contenido crudo, para limitar el radio de exposición.
- Retención: job de purga para oportunidades `expired`/`executed` antiguas (evita crecimiento sin límite).
- Métricas/logs estructurados sin `message_text`, títulos, rationale ni PII.
- Aislamiento multi-tenant: el broadcast de `realtime_tx` se filtra por `tenant_id`; tests que garanticen que un tenant nunca recibe la oportunidad de otro.

## 6. Migración y Compatibilidad

- Nuevas tablas: `proactive_opportunities`, `opportunity_signals` (join), `proactive_attention_budget` (por tenant/kind/día) y auditoría de transiciones.
- `proactive_proposals` se conserva; la oportunidad enlaza `proposal_id`. Backfill idempotente y no destructivo de propuestas existentes a oportunidades `prepared`/`observed` según corresponda.
- **No romper consumidores:** `context_builder` (`[PENDIENTE POR COMENTAR]`), UI de Action Cards y `GET /api/personal/sync/delta`. El delta debe incluir el nuevo estado de oportunidad.
- Reconciliar los estados de outbox existentes (`delivered_chat`, `delivered_ui`, `delivered_channel`) al nuevo vocabulario sin perder trazabilidad.

## 7. Rollout Progresivo

1. **Sombra (dry-run):** el ciclo registra oportunidades y decisiones pero **no despacha**; se comparan contra el comportamiento actual.
2. **Flag por tenant `anticipatory_enabled` (default off).** Activar primero en tenants de prueba.
3. **Catálogo de acciones reversibles permitidas** explícito; lo irreversible siempre pide aprobación.
4. Métricas de guardrail antes de ampliar cobertura de `kind`s.

## 8. Non-goals

- No agrega sensores nuevos (usa los de EPIC 67/69).
- No reemplaza ni ignora los canales ni la configuración del usuario.
- No ejecuta automáticamente acciones irreversibles.
- No introduce crates de terceros no auditadas.
- No sustituye `ChronosDaemon` con un segundo planificador.
- No expone contenido privado/PII en push, relay, logs o métricas.

## 9. Mapa de Tickets

| Ola | ID | Tipo | Título | Depende de | Estado |
|---|---|---|---|---|---|
| 1 | [CORE-468](./Tickets/CORE-468.md) | fix | Endurecimiento del outbox proactivo: entrega verificable, quiet hours fail-safe y reintentos acotados | — | 📝 Pending |
| 2 | [CORE-469](./Tickets/CORE-469.md) | feat | Modelo persistente de oportunidad anticipatoria, máquina de estados y migración de esquema | CORE-468, CORE-440, CORE-441 | 📝 Pending |
| 3 | [CORE-470](./Tickets/CORE-470.md) | feat | Motor de correlación, predicción y consolidación dentro de `ChronosDaemon` | CORE-469, CORE-441, CORE-443, CORE-444, CORE-462, CORE-465 | 📝 Pending |
| 4 | [CORE-471](./Tickets/CORE-471.md) | feat | Aprendizaje de utilidad, métricas y rollout controlado (modo sombra + flag por tenant) | CORE-470 | 📝 Pending |

```mermaid
flowchart LR
    C468["CORE-468: Outbox hardening (fix)"]
    C469["CORE-469: Oportunidad + estado + migración"]
    C470["CORE-470: Motor de correlación en Chronos"]
    C471["CORE-471: Aprendizaje de utilidad + métricas"]

    C440["CORE-440 Núcleo 24/7"] --> C469
    C441["CORE-441 Chronos v2"] --> C469
    C468 --> C469
    C469 --> C470
    C441 --> C470
    C443["CORE-443 Action Cards UI"] --> C470
    C444["CORE-444 Sensores"] --> C470
    C462["CORE-462 Push zero-knowledge"] --> C470
    C465["CORE-465 Sync móvil"] --> C470
    C470 --> C471
```

## 10. Relación con Epics Previos

- **EPIC 67:** aporta modo 24/7, Chronos, outbox, canales, sensores y Action Cards sobre los cuales opera EPIC 70.
- **EPIC 69:** aporta push móvil zero-knowledge, túnel remoto y cola offline; sólo sus tickets ya cerrados son prerrequisito. `CORE-466`/`CORE-467` no bloquean.
- **CORE-468** es un fix independiente y de máxima prioridad: corrige defectos vivos de entrega sin esperar al motor.

## 11. Criterios Globales de Cierre

- **`CORE-468`:** WhatsApp `confirmation_required` deja el outbox `queued`; fallos de `mark_outbox_delivered()` producen estado visible; credenciales recortadas; quiet hours inválidos fail-safe con warning; reintentos acotados con idempotencia; tests unitarios e integración verdes.
- **`CORE-469`:** existe oportunidad persistente separada de `Proposal`, con vigencia y máquina de estados trazable; backfill idempotente; consumidores sin romperse.
- **`CORE-470`:** el ciclo (Nivel 0) correlaciona señales, deduplica por `dedup_key`, consolida y respeta caps + `daily_llm_budget`; tick repetido no duplica; aislamiento multi-tenant verificado.
- **`CORE-471`:** aceptación/descarte/snooze ajustan umbrales dentro de pisos de seguridad; métricas sin PII; flag por tenant y modo sombra operativos.
- Un `kind` crítico single-source documentado puede elevarse sin dos fuentes.
- Ninguna oportunidad caducada se aprueba o entrega después de `expires_at`.
- Tarjeta WS y notificación externa no duplican la misma oportunidad.
- `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace -- -D warnings` y `python tools/sync_tickets_master.py --report` pasan con cero discrepancias.
