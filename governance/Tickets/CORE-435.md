# CORE-435: Resiliencia de supervisores: failover en `iteration >= 1`, fast-fail 503 en Antigravity SDK y cancelación de hijos (QA-20)

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Confirmado en `server_console.log` y `agent_traces.log` (`2026-12-01T20:11:29`–`20:36:56`, `QA-20`): cuando un `ProjectSupervisor` delega trabajo real, tres fallos encadenados degradan la experiencia y dejan tareas colgadas:

1. **Timeout de 5 minutos en Antigravity SDK ante `HTTP 503` repetidos (`CORE-384`):** `agy_worker.py` recibió tres errores consecutivos `HTTP 503 UNAVAILABLE` del proveedor, pero `AntigravityRunner::dispatch_turn` esperó los 300 segundos completos antes de activar el fallback CMR (`orchestrator.rs:1571-1602`).
2. **Sin failover en `iteration >= 1` dentro de `execute_agent_loop`:** en `kernel/crates/ank-core/src/chal/mod.rs:2322`, el bloque que recorre `decision.fallback_chain` tiene la condición `Err(primary_err) if iteration == 0 && autocorrect_retries == 0`. En cuanto el supervisor ejecuta una tool en `iteration == 0` (por ejemplo `spawn_agent`) y pasa a `iteration == 1`, cualquier `429 Too Many Requests` (TPM/RPM) del modelo primario aborta el bucle inmediatamente con `Hardware Failure` sin probar ningún modelo de respaldo.
3. **Subagentes hijos huérfanos tras fallo del padre:** `AgentOrchestrator::fail_agent` (`kernel/crates/ank-core/src/agents/orchestrator.rs:1960-2015`) marca al supervisor como `Failed` y emite `SupervisorCompleted`, pero deja a todos sus subagentes hijos (`n.children`) corriendo en segundo plano hasta que expiran por `Idle timeout after 900s`.

## Cambios propuestos

1. **Failover multi-iteración en `chal/mod.rs::execute_agent_loop`:**
   - Permitir activar `decision.fallback_chain` en cualquier iteración (`autocorrect_retries == 0`, sin exigir `iteration == 0`) ante errores transitorios/cuota (`429`, `502`, `503`, `504`, timeout o stream vacío).
   - Si `decision.fallback_chain` ya se agotó en iteraciones previas, consultar nuevamente `router.decide(...)` excluyendo `tried_models` (o usando las keys que no estén en cooldown) y reconstruir `tools` con `build_agent_tools(&fb.provider)` preservando `local_messages`.
2. **Cancelación en cascada en `orchestrator.rs::fail_agent`:**
   - Cuando un nodo `Supervisor` / `ProjectSupervisor` transiciona a `Failed` (o `Cancelled`), recolectar recursivamente los IDs de sus descendientes no terminales en `AgentTree`, cancelar sus tareas/canales y marcarlos como `Failed { reason: "Parent supervisor terminated" }` emitiendo los `AgentEvent::StateChanged` correspondientes.
3. **Fast-fail ante `503 UNAVAILABLE` en `antigravity_runner.rs` / `tools/antigravity_bridge/agy_worker.py`:**
   - Detectar errores `503` / `429` / `UNAVAILABLE` repetidos en `agy_worker.py` (máx. 1 reintento corto con backoff ≤ 3s) y devolver error estructurado inmediato al proceso Rust para que `orchestrator.rs` caiga al fallback CMR en segundos en lugar de esperar 5 minutos.

## Acceptance Criteria

- [ ] Un `429` o `503` ocurrido en `iteration >= 1` de `execute_agent_loop` (después de ejecutar al menos un `tool_call`) conmuta exitosamente a un modelo con `effective_supports_tools() == true` de la cadena de respaldo y completa la tarea sin perder el contexto de `messages`.
- [ ] Si un supervisor falla definitivamente, todos sus subagentes hijos activos se cancelan de inmediato (0 subagentes huérfanos esperando `Idle timeout` de 900s).
- [ ] Cuando Antigravity SDK devuelve `503 UNAVAILABLE` persistente, el fallback CMR arranca en menos de 15 segundos (en vez de 300s).
- [ ] Tests unitarios en `ank-core` para: (a) failover en `iteration == 1` tras `tool_call`, (b) cancelación en cascada de hijos en `fail_agent`, y (c) fast-fail del runner ante error de proveedor.
- [ ] `cargo check --workspace`, `cargo test --workspace` y `cargo clippy` en verde en CI.
