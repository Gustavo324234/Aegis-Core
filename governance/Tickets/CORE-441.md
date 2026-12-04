# CORE-441: `ChronosDaemon` v2 real en `ank-server`, *Server Tick* autónomo de recordatorios y cascada cognitiva de 3 niveles

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Actualmente existen dos brechas estructurales en el motor de fondo de Aegis:
1. `ChronosDaemon` (`kernel/crates/ank-core/src/chronos/mod.rs`) está implementado pero **no se instancia ni se inicia en `kernel/crates/ank-server/src/main.rs`**, y cuando corre en tests solo inyecta un PCB de consolidación cuya salida nadie persiste en `TenantDB`.
2. El disparo de recordatorios (`db.fire_due_reminders`) vive acoplado dentro del bucle WebSocket individual de `kernel/crates/ank-http/src/ws/chat.rs:457-482`: si el usuario cierra la pestaña del navegador, ningún recordatorio se dispara en background.

Este ticket enciende `ChronosDaemon` v2 como el corazón 24/7 de `ank-server`, desacopla el disparo de recordatorios hacia un *Server Tick* central y establece la **Cascada Cognitiva de 3 Niveles** para cuidar cuotas de APIs pagas.

## Depende de

- `CORE-440` (`MasterEnclave::list_active_24_7_tenants` y tablas `proactive_proposals`, `proactive_outbox`, `web_watchers`).

## Archivos Exactos a Modificar / Crear

1. `kernel/crates/ank-core/src/chronos/mod.rs` (y submódulos opcionales `chronos/cascade.rs`, `chronos/lookahead.rs`)
2. `kernel/crates/ank-server/src/main.rs`
3. `kernel/crates/ank-http/src/ws/chat.rs`
4. `kernel/crates/ank-core/src/router/mod.rs` (helper de enrutamiento para triaje ligero vs preparación profunda)

## Especificación Técnica Paso a Paso

### 0. Parche Pre-Vuelo de Auditoría sobre `CORE-440` (`enclave/mod.rs` + `personal.rs`)
Antes de conectar `ChronosDaemon`, resolver los 4 puntos detectados al auditar el PR `#399`:
1. En `ank-http/src/routes/personal.rs::approve_proactive_card`: si cualquier rama posterior a `claim_pending_proposal(id)` falla con `Err`, revertir `status` de `'processing'` a `'pending'` en `TenantDB` para permitir reintento del usuario.
2. En `ank-core/src/enclave/mod.rs::get_site_credential_secret`: validar `nonce_bytes.len() == 12` antes de `Nonce::from_slice(&nonce_bytes)` (evitar `panic!`).
3. En `ank-core/src/enclave/mod.rs::set_browser_domain_policy`: normalizar y persistir `"ask_always" | "standard" | "trusted_non_financial"` (aceptando `"restricted" -> "ask_always"` y `"trusted" -> "trusted_non_financial"`).
4. En `ank-http/src/routes/personal.rs`: permitir `preferred_channels = []` en `sanitize_channels` (modo solo cola diferida), aplicar `normalize_expense_category` al aprobar `log_expense` y reutilizar `state.hal.http_client` con timeout de `15s` en `create_calendar_event`.

### 1. Resolución de Tenants Activos 24/7 + Sesiones Vivas
`ChronosDaemon` recibe referencias a `MasterEnclave`, `CognitiveHAL`, `SharedScheduler`, canal `agent_event_tx` / `proactive_event_tx` y un contador diario en memoria/KV (`chronos_llm_calls_YYYY_MM_DD`) por tenant:
- En cada tick (cada `30s`), obtiene los tenants con Modo 24/7 activo desde `MasterEnclave::list_active_24_7_tenants()`, uniéndolos sin duplicados con cualquier sesión viva activa en el proceso.

### 2. *Server Tick* Central de Recordatorios (Desacoplado de `ws/chat.rs`)
- Cada `30s`, para cada tenant activo, `ChronosDaemon` ejecuta `TenantDB::fire_due_reminders(chrono::Local::now())` en `spawn_blocking`.
- Por cada recordatorio vencido:
  1. Registra la línea `⏰ Recordatorio: ...` en `chat_history.log` del tenant.
  2. Emite un evento broadcast interno del tenant (`TenantRealtimeEvent::ReminderDue(rem)`) que `ws/chat.rs` reenvía si hay pestañas abiertas.
  3. Si **no** hay receptores WebSocket activos para ese tenant (o el usuario configuró canales externos siempre activos), encola el aviso en el despachador de salida (`proactive_outbox` / `CORE-442`).
- Eliminar el llamada duplicada a `fire_due_reminders` dentro de `ws/chat.rs:457-482`, reemplazándola por la suscripción al canal `TenantRealtimeEvent` del tenant para evitar condiciones de carrera cuando hay 2 pestañas abiertas.

### 3. Cascada Cognitiva de 3 Niveles en `ChronosDaemon`
Para cada señal candidata (tick periódico de anticipación cada 4 horas, cambio en `web_watchers`, o evento entrante encolado):
- **Nivel 0 — Reglas Determinísticas en Rust (`0` tokens):**
  - *Cumpleaños próximos (`CORE-420`):* escanea la tabla `people` / `personal_facts` buscando cumpleaños dentro de los próximos `3` días que aún no tengan propuesta creada este año.
  - *Choques de agenda:* detecta solapamientos exactos de hora entre `reminders` pendientes del día siguiente.
  - *Diff de `web_watchers` vencidos:* si `now - last_checked_at >= interval_minutes`, descarga texto visible de `url` (vía HTTP ligero o `BrowserManager` cuando `CORE-446` esté activo), normaliza espacios/timestamps dinámicos y calcula `SHA-256`. Si `hash == last_content_hash`, actualiza `last_checked_at` y **termina con `0` tokens consumidos**.
- **Nivel 1 — Triaje Económico (`LocalOnly` o modelo `:free` / Flash):**
  - Verifica primero que `calls_today < daily_llm_budget` y que `proactive_feedback` no haya silenciado esa categoría por rechazos repetidos (`dismissed_count >= 5 && approved_count == 0` eleva umbral de confianza a `0.95`).
  - Solicita al router el modelo elegible más liviano/gratuito disponible (`ModelPreference::LocalOnly` si hay Ollama activo, o modelo con `free_tier_eligible == true`) con salida JSON corta `{ "action": "ignore" | "simple_card" | "deep_prep", "confidence": 0.0..1.0, "summary": "..." }`.
- **Nivel 2 — Preparación Resolutiva (Prioridad `1` en `CognitiveScheduler`):**
  - Solo si Nivel 1 devuelve `"deep_prep"` con `confidence >= threshold` y queda presupuesto diario, despacha una tarea de prioridad `1` (cede ante cualquier mensaje en vivo del usuario) usando el modelo conversacional/herramientas principal (`HybridSmart`) para investigar opciones, redactar borradores concretos y guardar el resultado en `proactive_proposals` + `proactive_outbox`.

### 4. Cierre del Bucle de Consolidación Nocturna (`ChronosConsolidator`)
- Cuando el sistema está `IDLE` y vence el `cooldown` de consolidación, ejecutar la extracción de hechos sobre las últimas 40 líneas nuevas de `chat_history.log` del tenant (guardando en KV `chronos_last_consolidated_hash` para **no re-consolidar la misma charla si no hubo mensajes nuevos**) y persistir los hechos resultantes en `TenantDB` con `source = "chronos"`.

### 5. Arranque Limpio en `ank-server/src/main.rs`
- Instanciar y lanzar `ChronosDaemon::start(...)` en `ank-server/src/main.rs` junto con el receptor `shutdown_tx.subscribe()` para apagado ordenado en `CORE-403`.

## Reglas Críticas para el Implementador

- Prohibido `.unwrap()` / `.expect()`.
- Si `chat_history.log` o un `web_watcher` no cambió desde la última pasada (mismo hash SHA-256), `ChronosDaemon` **no debe emitir ni una sola llamada HTTP a proveedores de IA**.
- Respetar estrictamente `daily_llm_budget` por tenant para evitar consumos inesperados 24/7.

## Acceptance Criteria

- [ ] Los 4 ajustes de endurecimiento de `CORE-440` (rollback `'processing'` → `'pending'` con test de fallo, validación de longitud de nonce `== 12`, políticas `ask_always`/`trusted_non_financial` y soporte de `preferred_channels = []`) están aplicados y cubiertos por tests.
- [ ] `ChronosDaemon` arranca automáticamente con `ank-server` y se detiene limpiamente al recibir señal de `shutdown_tx`.
- [ ] Un recordatorio vencido se dispara puntualmente aunque haya `0` clientes WebSocket conectados y no se duplica si hay `2` pestañas WebSocket abiertas del mismo tenant.
- [ ] Un `web_watcher` o `chat_history.log` sin cambios respecto a su último hash consume exactamente `0` llamadas al `CognitiveRouter`.
- [ ] Al superar `daily_llm_budget`, Nivel 1 y Nivel 2 se omiten hasta el día siguiente registrando un `info!` limpio sin fallar.
- [ ] Tests unitarios para: (a) dedup por hash en Nivel 0, (b) respeto de `daily_llm_budget`, (c) no duplicación de `fire_due_reminders` con múltiples suscriptores, y (d) persistencia real de hechos consolidados en `TenantDB`.
