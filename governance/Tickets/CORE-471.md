# CORE-471: Autonomía delegada (*Standing Orders* Nivel 3 con `Undo`), entrega escalonada (Ambiental / Contextual / Push) y aprendizaje de utilidad

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer + AI Architect
- **Depende de:** CORE-470

---

## Description

Para que la proactividad de Aegis sea definitiva y no canse al usuario, hace falta resolver los dos extremos de la autonomía:
1. **Evitar pedir permiso para lo trivial y reversible:** si el usuario quiere que Aegis anote gastos bancarios chicos o arme fichas antes de reuniones automáticamente, hoy no puede delegarlo mediante reglas claras (*Standing Orders*).
2. **Evitar interrumpir cuando basta con presencia ambiental o *piggyback* contextual:** hoy `context_builder.rs:721-740` inyecta a ciegas hasta 3 ítems de `queued_outbox` en cualquier turno de chat (incluso si el usuario está resolviendo una urgencia técnica que nada tiene que ver), y los umbrales de feedback en `cascade.rs:50` están hardcodeados en `0.95`/`0.70`.

Este ticket introduce **Autonomía Nivel 3 gobernada por *Standing Orders* con frontera dura de seguridad y `Undo` obligatorio**, el **enrutamiento escalonado en 3 niveles de atención**, la **memoria adaptativa de utilidad** y el rollout controlado (`off | shadow | active`).

## Cambios Propuestos

### 1. Órdenes Permanentes (*Standing Orders*) y Frontera Dura Nivel 3

- Nueva tabla `proactive_standing_orders` en `TenantDB`:
  - `id`, `name`, `trigger_kind` (ej. `log_expense`, `pre_meeting_prep`, `create_reminder`, `vip_quiet_hours_override`), `conditions_json` (ej. `{"max_amount": 50000.0, "trusted_packages": ["com.mercadopago.wallet"]}` o `{"person_ids": [3, 7]}`), `mode` (`auto_execute_with_undo` | `always_prepare` | `never`), `enabled`, `created_at`.
- Herramienta de chat `manage_standing_order` (`list | create | toggle | delete`) + endpoints REST `GET/POST/DELETE /api/personal/proactive/standing-orders` para que el usuario delegue reglas hablando naturalmente con Aegis.
- **Invariante dura de kernel (`REVERSIBLE_LOCAL_ACTIONS`):**
  - Sólo `log_expense`, `create_reminder`, `reschedule_reminder`, `track_open_loop` y `prepare_briefing` pueden auto-ejecutarse en Nivel 3, escribiendo **siempre** una entrada en `proactive_undo_log` (`CORE-469`) y transicionando la oportunidad a `auto_executed` **sin disparar push intrusivo**.
  - Acciones externas o irreversibles (`send_whatsapp`, `send_telegram`, `create_calendar_event` con terceros, `reschedule_calendar_event` con invitados, `web_action`, pagos o borrados) **rechazan Nivel 3 a nivel de compilación/enum en Rust** y quedan siempre en `prepared` requiriendo aprobación humana.
  - **Guardia anti-Prompt-Injection:** señales con `trusted_level0 == 0` (texto libre externo de Gmail, WhatsApp de terceros o web) **no pueden disparar `auto_execute_with_undo`**, degradando automáticamente a `prepared` (Action Card de 1 clic).

### 2. Escalamiento de Entrega en 3 Niveles + *Piggyback* Contextual Inteligente

Clasificar cada oportunidad `prepared` según `score`, urgencia y configuración del tenant:
1. **`ambient_radar` (`0.45 <= score < min_contextual_score`):** No encola push ni interrumpe el chat; queda disponible para el panel **Radar de Aegis** (`GET /api/personal/proactive/radar`).
2. **`contextual_chat` (`min_contextual_score <= score < min_push_score` o retenida por *Quiet Hours*):**
   - Mejorar `kernel/crates/ank-core/src/chal/context_builder.rs:720-742` manteniendo **`messages[0]` (`ChatRole::System`) 100% estático (`CORE-408`)**:
   - Inyectar `[PENDIENTE POR COMENTAR AL USUARIO]` en `dynamic_ctx` **sólo** cuando: (a) el mensaje actual del usuario es una apertura/charla general no urgente, o (b) hay coincidencia de entidad/persona/proyecto con el mensaje del usuario, o (c) la prioridad es `high`/`critical`. Si el usuario hace una consulta técnica enfocada sin relación, posponer la inyección para no descarrilar la respuesta.
   - Al inyectarse efectivamente en un turno respondido, marcar `delivered_chat` para no repetirlo jamás.
3. **`active_push` (`score >= min_push_score` o excepción crítica):** Despacha por `ProactiveOutboxRouter` (`CORE-468`).

### 3. Aprendizaje de Utilidad Local, Guardrails y Métricas sin PII

- Reemplazar los umbrales fijos `0.95`/`0.70` de `confidence_threshold_for_feedback` (`chronos/cascade.rs:50`) por umbrales configurables por tenant (`min_ambient_score`, `min_contextual_score`, `min_push_score`) con **pisos duros de seguridad**.
- Registrar en `proactive_feedback` aprobaciones, descartes, snoozes, `undone` (al usar `[Deshacer]` sobre una auto-ejecución) y expiraciones ignoradas:
  - Si una *Standing Order* recibe `>= 2` `undo` consecutivos o un `kind` supera la tasa máxima de descarte en la ventana reciente, el guardrail **pausa la auto-ejecución o eleva el umbral de ese `kind`** automáticamente y deja aviso en el Radar.
- Emitir métricas estructuradas vía `tracing` con nombres de campo fijos (`evaluated`, `prepared`, `auto_executed`, `undone`, `delivered_ambient`, `delivered_contextual`, `delivered_push`, `approved`, `dismissed`, `snoozed`, `expired`) **con test automático que verifique ausencia total de PII, títulos o `message_text`**.

### 4. Rollout por Tenant (`anticipatory_mode`)

- Configuración por tenant `anticipatory_mode: "off" | "shadow" | "active"` (con migración limpia desde ajustes 24/7):
  - `off`: sólo recordatorios puntuales y outbox clásico.
  - `shadow`: ejecuta correlación y scoring registrando decisiones y métricas sin PII, pero sin despachar ni auto-ejecutar.
  - `active`: ciclo anticipatorio completo habilitado.

---

## Acceptance Criteria

- [ ] *Standing Orders* permiten crear/listar/pausar/eliminar órdenes permanentes por REST y mediante tool de chat `manage_standing_order`.
- [ ] Auto-ejecución Nivel 3 funciona **únicamente** para `REVERSIBLE_LOCAL_ACTIONS` con señales `trusted_level0 == 1`, genera siempre entrada en `proactive_undo_log` y **rechaza** cualquier intento de auto-ejecutar envíos externos o señales de texto externo no confiable (*prompt injection guard*).
- [ ] `context_builder` respeta la invariante `CORE-408` (`messages[0]` 100% estático entre turnos) y filtra el *piggyback* conversacional para no interrumpir turnos técnicos no relacionados.
- [ ] Dos `undo` seguidos sobre una *Standing Order* o alta tasa de descarte en un `kind` activan el guardrail automático degradando a confirmación manual / umbral más alto.
- [ ] Umbrales por tenant configurables con pisos de seguridad; cero valores mágicos hardcodeados sin respaldo de config.
- [ ] Métricas estructuradas cubren todo el embudo sin filtrar PII (verificado con test dedicado) y `anticipatory_mode = off | shadow | active` opera sin romper `sync/delta` ni Action Cards.

---

## Verification

```bash
cargo test -p ank-core chronos --lib
cargo test -p ank-core chal::context_builder --lib
cargo test -p ank-core proactive --lib
cargo test -p ank-http personal --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/check_file_sizes.py --check
python tools/sync_tickets_master.py --report
```
