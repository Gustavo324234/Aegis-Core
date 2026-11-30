# CORE-419: Cuenta Owner Unificada, Bootstrap Local Cero-Token, CHAL Guard y Cierre QA Sandbox

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** Governance & Tooling
- **Asignado a:** Kernel Engineer + Shell Engineer + DevOps

---

## Description

Aplicación integral de los 10 ítems acumulados en `governance/SANDBOX_QA_BACKLOG.md` tras las pruebas en vivo del sandbox aislado:

1. **Instalación 1-clic (`installer/install.ps1`, `install.sh`, `Iniciar_Aegis.bat`):** Apertura automática del navegador tras finalizar la instalación y lanzador de usuario `Iniciar_Aegis.bat` sin privilegios de administrador ni tokens en consola.
2. **Soporte Multilenguaje Completo (`ES | EN`) y Propagación al Chat:** Autodetección, selector reactivo y traducción de vistas principales + persistencia de `ui_lang` en WebSocket y `TenantDB` para alinear el idioma de respuesta del asistente.
3. **Cuenta Principal Unificada (`Owner`) + Subusuarios + Tool `manage_users`:** El primer usuario pasa a ser `owner` (acceso completo a chat/asistente + administración de subusuarios desde `Ajustes -> Cuenta` y vía chat con `manage_users`), eliminando la fricción de doble login en uso personal sin perder multiusuario bajo demanda.
4. **Setup Local Sin Token Manual (`GET /api/auth/bootstrap-status`, `POST /api/auth/quick-personal-setup`):** Exime el `setup_token` únicamente en conexiones directas no proxied desde loopback (`127.0.0.1` / `::1`) sin `Origin` externo, manteniendo el token obligatorio para acceso remoto, proxy o túneles.
5. **Consistencia WebSocket y Logging Seguro (`ws/chat.rs`, `status.rs`):** Generación de `pid` en mensajes de onboarding y `Mutex<()>` estático en `append_client_log_entry` para líneas JSONL atómicas en `ui_client.log`.
6. **CHAL Guard — Video y Supervisores Fantasma (`chal/mod.rs`, `prompt_helpers.rs`):** Desactivación de re-síntesis en reintentos de autocorrección, verificación de módulo de video activo antes de sintetizar `video_produce_auto`, exclusión de verbos cotidianos/saludos/recordatorios en `is_technical_request` / `has_technical_context`, y eliminación de auto-síntesis ciega de `spawn_agent` cuando el asistente no delegó.
7. **Filtro de Modelos No Conversacionales (`router/discovery.rs`, `syncer.rs`):** Exclusión de modelos TTS, Whisper/audio, embeddings y guardrails (`orpheus`, `prompt-guard`, `safeguard`, `whisper`, `playai`) del catálogo conversacional.
8. **Borrado de Gastos + Failover Rápido (`enclave/mod.rs`, `routes/personal.rs`, `Dashboard.tsx`, `chal/mod.rs`):** `DELETE /api/personal/expenses/:id`, soporte `action="delete"` en `query_ledger`, botón eliminar en `Mi Espacio`, y failover inmediato entre proveedores tras stream vacío con fallback disponible.
9. **Resiliencia `GET /api/prs` sin Token GitHub (`routes/prs.rs`):** Devuelve `200 OK []` en lugar de `500 InternalError` cuando no hay token de GitHub configurado.

## Acceptance Criteria

- [x] `ank-core` y `ank-http` compilan y pasan `cargo test` con tests unitarios para `Owner`, bootstrap loopback vs proxy/cross-origin, filtro de modelos Groq y reglas de `CHAL Guard`.
- [x] `shell/ui` pasa TypeScript (`tsc --noEmit`), `vitest` y `npm run build` (`shell/ui/dist` embebido en `ank-server --features embed-ui`).
- [x] Suite QA y diagnóstico del sandbox (`launch_web_server.py --diag`, `qa_functional_suite.py`) verifican en vivo `:8090` el flujo `Owner`, borrado de gastos, `GET /api/prs`, ausencia de supervisores fantasma tras `"hola"` y cero regresiones.
