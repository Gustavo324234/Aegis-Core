# BRIEFING DE DESPACHO — EPIC 67: Guía de Ejecución por Sesiones para Modelos Implementadores

- **Fecha:** 2026-12-03
- **Autor:** Arquitecto IA
- **Épica:** [EPIC_67_PROACTIVE_24_7_OS_AND_INTEGRATED_BROWSER.md](../EPIC_67_PROACTIVE_24_7_OS_AND_INTEGRATED_BROWSER.md)
- **Propósito:** Dividir los `10` tickets (`CORE-440` a `CORE-449`) en **6 sesiones acotadas de contexto limpio** para que modelos programadores de menor capacidad puedan ejecutarlos sin colisiones de archivos, sin romper invariantes del kernel y pasando CI en cada corte.

---

## Reglas Globales (Pegar al inicio de cada sesión de programación)

1. **Prohibido `.unwrap()` y `.expect()` en código Rust de producción** (`clippy::unwrap_used` falla en CI).
2. **Prohibido agregar crates nuevas a `Cargo.toml` sin permiso:** usar `tokio-tungstenite` (CDP), `reqwest` (Telegram/Gmail), `aes-gcm` + `rusqlite` (SQLCipher/Vault) y `sha2` (hashes), que ya existen en `ank-core`.
3. **Prohibido mutar `messages[0]` (`System`) en `context_builder.rs`:** cualquier contexto dinámico por turno va en `dynamic_ctx` (`L705-723`) para preservar el KV-cache (`CORE-408`).
4. **Prohibido usar el nombre `"Handoff"`:** el navegador interno se llama **Navegador Integrado de Aegis** (`ank-core::browser` / `IntegratedBrowserPanel`).
5. **Antes de dar por cerrado cualquier ticket**, correr los comandos de verificación indicados en su archivo `governance/Tickets/CORE-44X.md`, cambiar su encabezado `- **Estado:** ✅ Done` y ejecutar `python tools/sync_tickets_master.py --write && python tools/sync_tickets_master.py --report`.
6. **Completar una sesión NO completa `EPIC 67`:** la épica consta de **6 sesiones (`CORE-440` a `CORE-449`)**. Al terminar una sesión, informar con claridad qué tickets quedaron cerrados y cuáles siguen pendientes.

---

## Plan de Sesiones Recomendado (6 Cortes Aislados)

### ✅ Sesión 1 — Base de Datos 24/7 y Ejecutor REST Determinístico (`CORE-440`) — COMPLETADA (`PR #399`, `e0da802`)
- **Estado:** Fusionada en `main`.
- **Nota de auditoría (2026-12-04):** Quedaron 4 ajustes puntuales de endurecimiento documentados en `CORE-440.md` que **deben aplicarse en el Paso 0 de la Sesión 2** antes de arrancar `CORE-441`.

### ⏭️ Sesión 2 (PRÓXIMA A EJECUTAR) — Hardening `CORE-440` + Corazón 24/7 (`ChronosDaemon` v2) + Telegram Nativo + Cola *"Lo que estaba por decir"* (`CORE-441` + `CORE-442`)
- **Rol:** Kernel Engineer (Rust puro: `enclave/mod.rs`, `routes/personal.rs`, `chronos/`, `telegram/`, `proactive_outbox.rs`, `context_builder.rs`, `ws/chat.rs`, `ank-server/src/main.rs`)
- **Archivos guía:** `governance/Tickets/CORE-440.md` (sección *Auditoría Post-Merge*), `governance/Tickets/CORE-441.md` y `governance/Tickets/CORE-442.md`
- **Paso 0 Obligatorio (corregir los 4 hallazgos de auditoría de `CORE-440`):**
  1. En `ank-http/src/routes/personal.rs` (`approve_proactive_card`, `L279-526`): si la ejecución tras `claim_pending_proposal` devuelve `Err(...)`, revertir `status` de `'processing'` a `'pending'` en `TenantDB` para que la tarjeta no quede bloqueada como zombi y pueda reintentarse.
  2. En `ank-core/src/enclave/mod.rs` (`get_site_credential_secret`, `L1390-1399`): validar `if nonce_bytes.len() != 12 { anyhow::bail!("Invalid site credential nonce length"); }` antes de `Nonce::from_slice(&nonce_bytes)` (Zero-Panic).
  3. En `ank-core/src/enclave/mod.rs` (`set_browser_domain_policy`, `L1276-1279`): aceptar `"ask_always" | "standard" | "trusted_non_financial"` (mapeando `"restricted" -> "ask_always"` y `"trusted" -> "trusted_non_financial"` y actualizando el assert del test si corresponde) para coincidir con el contrato de `CORE-446`/`CORE-448`.
  4. En `ank-http/src/routes/personal.rs`: permitir `preferred_channels = []` en `sanitize_channels` (`L100`, modo *"guardar todo en cola para cuando hablemos"*), aplicar `normalize_expense_category` en `approve_proactive_card` (`L327`) y usar `state.hal.http_client` con `.timeout(Duration::from_secs(15))` en `create_calendar_event` (`L497`).
- **Entregable clave (`CORE-441` + `CORE-442`):** `ChronosDaemon` encendido en `ank-server`, recordatorios desacoplados del WebSocket, cascada de 3 niveles (`0-token` → `Free/Local` → `Potente`), bot de Telegram con `InlineKeyboardMarkup` y entrega orgánica en `dynamic_ctx` cuando no hay canal externo.
- **Verificación de salida:** `cargo test --workspace` + `cargo clippy --workspace -- -D warnings` + marcar `CORE-441.md` y `CORE-442.md` como `✅ Done` + `python tools/sync_tickets_master.py --write`.

### Sesión 3 — UI de *Action Cards* 1-Clic y Ajustes 24/7 / Telegram (`CORE-443`)
- **Rol:** Shell Engineer (TypeScript/React: `shell/ui/` + `app/` paridad ligera)
- **Archivo guía:** `governance/Tickets/CORE-443.md`
- **Por qué no colisiona:** Solo consume las rutas REST y eventos WS ya cerrados en Sesiones 1 y 2.
- **Verificación de salida:** `cd shell/ui && npx tsc --noEmit && npm test`.

### Sesión 4 — Sensores en Tiempo Real: WhatsApp Inbound, Gmail/Calendar Sync, *Morning Pulse* y Notificaciones Android (`CORE-444` + `CORE-445`)
- **Rol:** Kernel Engineer + Mobile/Shell Engineer (`tools/whatsapp_bridge/index.mjs`, `ank-core/chronos/sensors.rs`, `oauth_api.rs`, `app/plugins/withAegisAssistant.js`, `app/src/services/notificationService.ts`)
- **Archivos guía:** `governance/Tickets/CORE-444.md` y `governance/Tickets/CORE-445.md`
- **Nota:** `CORE-444` (backend/Node) y `CORE-445` (Android/Expo) pueden incluso correrse en dos agentes en paralelo porque solo comparten una ruta nueva en `personal.rs`.

### Sesión 5 — Motor del Navegador Integrado CDP + `BrowserSpecialist` + `web_watchers` (`CORE-446` + `CORE-447`)
- **Rol:** Kernel Engineer (Rust puro: `ank-core/src/browser/`, `ank-http/src/ws/browser.rs`, `tool_registry.rs`, `tool_handlers.rs`, `chat_agent.md`)
- **Archivos guía:** `governance/Tickets/CORE-446.md` y `governance/Tickets/CORE-447.md`
- **Entregable clave:** Chromium real por tenant vía CDP sobre `tokio-tungstenite`, bloqueo SSRF, *Hard Gate* antes de pagos, pausa en 2FA/CAPTCHA, inyección ciega de credenciales y snapshots `[ref=N]` de `<= 8 KB`.
- **Verificación de salida:** `cargo test --workspace` + `cargo clippy --workspace -- -D warnings`.

### ✅ Sesión 6 — UI *Split-Screen* del Navegador + Paneles Dinámicos por Chat + Suite QA E2E (`CORE-448` + `CORE-449`) — COMPLETADA (`PR #401`, `218fc00`)
- **Rol:** Shell Engineer + Kernel Engineer (`shell/ui/src/components/browser/`, `CustomPanelsGrid.tsx`, `Dashboard.tsx`, `manage_dashboard_panel`, `tools/agent_sandbox/qa_proactive_suite.py`)
- **Archivos guía:** `governance/Tickets/CORE-448.md` y `governance/Tickets/CORE-449.md`
- **Cierre de épica:** Correr `qa_proactive_suite.py`, suite completa Rust + Vitest y `python tools/sync_tickets_master.py --write && python tools/sync_tickets_master.py --report`.

### ✅ Sesión 7 — Auditoría Integral Post-Merge y Hardening de Seguridad/Integración (`CORE-450`)
- **Rol:** Kernel Engineer + Shell Engineer
- **Archivo guía:** `governance/Tickets/CORE-450.md`
- **Alcance cerrado:** Bloqueo de `file://` y SSRF en navegación manual/watchers con control manual de redirecciones HTTP, soporte completo de aprobación en 1 clic para todos los `kind` de *Action Cards* (incluido Hard Gate `web_action`, `send_telegram`, `whatsapp_inbound`, `calendar_conflict` y tarjetas informativas), inyección de `HttpTelegramHandler` en el arranque 24/7 de `ank-server`, desplazamiento real `+1h` y despacho a `OutboxRouter` en Lookahead, truncado seguro UTF-8 en snapshots CDP y enrutamiento multi-pestaña real del screencast.
