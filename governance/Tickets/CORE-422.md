# CORE-422: Fallback con capacidad de herramientas tras HTTP 429 (QA-2)

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Tras un 429 del proveedor principal, el router elige `openai/gpt-oss-120b` como fallback. Ese modelo es conversacional pero el scoring/catálogo no lo marca con capacidad de tool-use para el turno actual, así que el Chat Agent no invoca `manage_whatsapp(send_message)` y responde que no tiene acceso o permisos.

## Fix propuesto

- Asegurar que `router/catalog.rs` y `router/models.yaml` expongan `supports_tools` para los modelos del chain de fallback.
- En `router/scoring.rs`, dar bonus de selección a modelos con tool-use cuando el PCB del turno contiene herramientas (`tool_registry` activo).
- Si ningún fallback soporta herramientas, conservar las definiciones en el prompt y reintentar con el siguiente candidato en vez de responder una limitación inexistente.
- No degradar la detección de 429 ni la rotación de keys de CORE-267/CORE-362.

**Estado del código (verificación final en GitHub Actions por decisión del usuario):** `router/mod.rs`, `scoring.rs`, `catalog.rs`, `syncer.rs`, `rate_tracker.rs` y `chal/mod.rs` con el fix tool-use tras 429: `needs_tools` usa el mismo selector del CHAL, `effective_supports_tools()` prioriza modelos capaces, el sync no degrada capabilities nativas, y las 10 restas `Instant::now() - Duration` se cambiaron por `checked_sub(...).unwrap_or(now)` (panic con uptime corto). `cargo check -p ank-core` OK y `router::` 80/80 en la última corrida local. El fallo accesorio de `tool_registry` (14 → 15 tools por `manage_people`) también quedó corregido.

## Acceptance Criteria

- [ ] Con el proveedor principal en 429, un pedido de envío de WhatsApp invoca la herramienta y devuelve `confirmation_required`.
- [ ] El modelo elegido en el fallback queda registrado en logs con `supports_tools=true`.
- [ ] `cargo check --workspace` y `cargo test --workspace` en verde.
- [ ] Verificado en vivo en el sandbox con el caso de QA-2.

> Nota (EPIC 71): la cobertura automatizada del contrato `supports_tools` y fallback 429 está verificada por `CORE-498` y `kernel/crates/ank-core/tests/agent_eval_smoke.rs`. Se mantiene `🚧 In Progress` únicamente hasta completar la verificación en vivo QA-2 en sandbox.
