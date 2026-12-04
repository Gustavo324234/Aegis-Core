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
5. **Antes de dar por cerrado cualquier ticket**, correr los comandos de verificación indicados en su archivo `governance/Tickets/CORE-44X.md` y actualizar `python tools/sync_tickets_master.py --write`.

---

## Plan de Sesiones Recomendado (6 Cortes Aislados)

### Sesión 1 — Base de Datos 24/7 y Ejecutor REST Determinístico (`CORE-440`)
- **Rol:** Kernel Engineer (Rust puro: `master.rs`, `enclave/mod.rs`, `routes/personal.rs`)
- **Archivo guía:** `governance/Tickets/CORE-440.md`
- **Por qué va sola primero:** Crea las tablas SQLite/SQLCipher y structs compartidos por las Sesiones 2, 3, 4 y 5. Cero cambios de UI.
- **Verificación de salida:** `cargo test -p ank-core -p ank-http` + `cargo clippy --workspace -- -D warnings`.

### Sesión 2 — Corazón 24/7 (`ChronosDaemon` v2) + Telegram Nativo + Cola *"Lo que estaba por decir"* (`CORE-441` + `CORE-442`)
- **Rol:** Kernel Engineer (Rust puro: `chronos/`, `telegram/`, `proactive_outbox.rs`, `context_builder.rs`, `ws/chat.rs`, `ank-server/src/main.rs`)
- **Archivos guía:** `governance/Tickets/CORE-441.md` y `governance/Tickets/CORE-442.md`
- **Entregable clave:** `ChronosDaemon` encendido en `ank-server`, recordatorios desacoplados del WebSocket, cascada de 3 niveles (`0-token` → `Free/Local` → `Potente`), bot de Telegram con `InlineKeyboardMarkup` y entrega orgánica en `dynamic_ctx` cuando no hay canal externo.
- **Verificación de salida:** `cargo test --workspace` + `cargo clippy --workspace -- -D warnings`.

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

### Sesión 6 — UI *Split-Screen* del Navegador + Paneles Dinámicos por Chat + Suite QA E2E (`CORE-448` + `CORE-449`)
- **Rol:** Shell Engineer + Kernel Engineer (`shell/ui/src/components/browser/`, `CustomPanelsGrid.tsx`, `Dashboard.tsx`, `manage_dashboard_panel`, `tools/agent_sandbox/qa_proactive_suite.py`)
- **Archivos guía:** `governance/Tickets/CORE-448.md` y `governance/Tickets/CORE-449.md`
- **Cierre de épica:** Correr `qa_proactive_suite.py`, suite completa Rust + Vitest y `python tools/sync_tickets_master.py --write && python tools/sync_tickets_master.py --report`.
