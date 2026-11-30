# CORE-418: Sandbox Auto-Sync, Telemetría de Errores UI→Disco y Diagnóstico Integrado

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** Governance & Tooling
- **Asignado a:** Kernel Engineer + Shell Engineer + DevOps

---

## Description

Mejorar el flujo del sandbox aislado (`tools/agent_sandbox/launch_web_server.py` + `run_sandbox.bat`) y la observabilidad full-stack para pruebas interactivas rápidas antes de promoción:

1. Detección automática de binarios `ank-server` y bundle `shell/ui/dist` desactualizados con rebuild automático y reinicio seguro exclusivo del puerto del sandbox (`8090`, sin tocar producción `:8000`).
2. Auto-reparación de `tools/agent_sandbox/.env` (rutas canónicas `server_data`, `kernel/config/agents`, `kernel/modules`, bridges y sincronización de keys desde `.env` raíz) más comandos `--diag`, `--restart`, `--stop`, `--fresh` y `--ui`.
3. Telemetría de errores HTTP 4xx/5xx en `ank-http` y puente frontend → disco (`POST /api/system/client-log` → `{data_dir}/logs/ui_client.log`) con sanitización de secretos y rotación acotada.
4. Reducción de ruido en logs del kernel (`CMR` circuit-breaker, `Enclave` connection pool, chequeo real de API keys de entorno) y persistencia del enlace First-Time Setup con el puerto real en `{data_dir}/setup_url.txt`.

## Acceptance Criteria

- [x] `launch_web_server.py` detecta fuentes Rust/UI más nuevas que los artefactos compilados, sincroniza `tools/agent_sandbox/.env` y soporta `--diag`, `--restart`, `--stop`, `--fresh`, `--open` y `--headless` con tests unitarios en `test_launch_web_server.py`.
- [x] `ank-http` registra errores `AegisHttpError`, respuestas HTTP 4xx/5xx/lentas (sin query strings) y expone `POST /api/system/client-log` escribiendo en `ui_client.log` con redacción de tokens y tests en `status.rs`.
- [x] `shell/ui` reporta errores globales (`window.error`, `unhandledrejection`), crashes en `AegisErrorBoundary` y fallos HTTP/red en `apiClient.ts` vía `clientLogger.ts` sin interferir con Vitest.
- [x] `ank-core` y `ank-server` reducen el spam de logs y muestran el puerto real en First-Time Setup guardando `setup_url.txt`.
