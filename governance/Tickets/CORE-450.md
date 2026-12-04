# CORE-450: Endurecimiento de seguridad SSRF/file://, ejecución integral de Action Cards, poller 24/7 Telegram y multi-tab CDP

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer + Shell Engineer

---

## Description

Tras la auditoría integral post-merge de `EPIC 67` (`PR #401`, `CORE-440`..`CORE-449`), se identificaron 8 brechas de seguridad, integración funcional y estabilidad que escaparon a los tests unitarios de CI:

1. **Seguridad multi-tenant en WS del Navegador Integrado (`file://` / SSRF):** `open_and_inspect(..., as_user: true)` y `new_tab` omitían validación de esquema e IP, permitiendo cargar `file://` del host servidor o endpoints de metadata cloud (`169.254.169.254`) en el Chromium headless.
2. **Seguridad SSRF y redirecciones en `web_watchers`:** `check_due_web_watchers` consultaba la URL almacenada sin revalidar `validate_agent_navigation_url` ni controlar saltos HTTP `3xx` hacia redes internas/loopback.
3. **Ejecución incompleta de Action Cards al aprobar (`400 BadRequest`):** `execute_claimed_proposal` rechazaba `web_action` (Hard Gate del navegador), `send_telegram`, `whatsapp_inbound`, `web_watcher_change`, `gmail_anticipation`, `pre_meeting_prep` y `calendar_conflict`, y las tarjetas de agenda desde WhatsApp/Calendar carecían de campos obligatorios (`remind_at` / `reminder_id`).
4. **Poller 24/7 de Telegram sin `TelegramInboundHandler` tras reinicio:** `ank-server/src/main.rs` iniciaba pollers en el arranque con `handler = None`, dejando inactivo el chat entrante y los callbacks externos tras un reboot.
5. **Reprogramación `+1h` y despacho al `OutboxRouter` en Lookahead:** `scan_reminder_overlaps` proponía la misma hora en colisión en lugar de desplazar `+1h`, y ni `scan_upcoming_birthdays` ni `scan_reminder_overlaps` despachaban avisos por `OutboxRouter`.
6. **Zero-Panic UTF-8 en snapshots del navegador:** `String::truncate(8192)` podía causar *panic* al cortar caracteres multibyte (`á`, `ñ`, `€`, emojis).
7. **Screencast multi-pestaña en CDP:** el bucle de eventos etiquetaba los frames como `"tab-1"` y enviaba el ACK siempre a `tabs.first()` en vez de la sesión CDP correspondiente a la pestaña activa.
8. **Pulido de contexto diferido y quick-reply de WhatsApp:** excluir PCBs internos `"ChronosTriage"` y `"ChronosDeepPrep"` de la inyección de `proactive_outbox` en `context_builder.rs`, y enviar confirmación de vuelta al chat del usuario tras `QuickReplyHandled` en `whatsapp_api.rs`.

## Depende de

- `CORE-440` a `CORE-449`

## Archivos Exactos Modificados

1. `kernel/crates/ank-core/src/browser/guards.rs`
2. `kernel/crates/ank-core/src/browser/mod.rs`
3. `kernel/crates/ank-core/src/browser/snapshot.rs`
4. `kernel/crates/ank-core/src/chronos/lookahead.rs`
5. `kernel/crates/ank-core/src/chronos/mod.rs`
6. `kernel/crates/ank-core/src/chronos/sensors.rs`
7. `kernel/crates/ank-core/src/whatsapp/mod.rs`
8. `kernel/crates/ank-core/src/telegram/mod.rs`
9. `kernel/crates/ank-core/src/proactive_outbox.rs`
10. `kernel/crates/ank-core/src/chal/context_builder.rs`
11. `kernel/crates/ank-http/src/routes/personal.rs`
12. `kernel/crates/ank-http/src/routes/telegram_api.rs`
13. `kernel/crates/ank-http/src/routes/whatsapp_api.rs`
14. `kernel/crates/ank-server/src/main.rs`
15. `shell/ui/src/components/proactive/ProactiveActionCard.tsx`
16. `tools/agent_sandbox/qa_proactive_suite.py`

## Acceptance Criteria

- [x] `validate_user_navigation_url` bloquea esquemas locales (`file://`, `chrome://`, `javascript:`) y rangos SSRF/metadata incluso bajo `ControlMode::User` (permitiendo redes locales solo con `AEGIS_BROWSER_ALLOW_LOCAL_URLS=true` y nunca metadata cloud `169.254.169.254`).
- [x] `check_due_web_watchers` revalida SSRF en cada salto HTTP sin seguir redirecciones ciegas hacia IPs internas.
- [x] `POST /api/personal/proactive/:id/approve` ejecuta determinísticamente todos los tipos de tarjeta generados por sensores y navegador (`web_action`, `send_telegram`, `whatsapp_inbound`, `web_watcher_change`, `gmail_anticipation`, `pre_meeting_prep`, `calendar_conflict`, `log_expense`, `create_reminder`, `reschedule_reminder`, `send_whatsapp`, `create_calendar_event`).
- [x] Tras reiniciar `ank-server`, los tenants con modo 24/7 arrancan el poller de Telegram con `HttpTelegramHandler` activo para chat entrante y callbacks externos.
- [x] `scan_reminder_overlaps` desplaza el recordatorio en colisión `+1h` y ambos escáneres de Lookahead despachan al `OutboxRouter`.
- [x] `format_compact_snapshot` trunca en un límite UTF-8 válido (`is_char_boundary`) sin riesgo de *panic*, y el screencast CDP enruta frames/ACKs según la pestaña activa real.
