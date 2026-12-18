# CORE-499: Redacción centralizada de secretos y hardening de configuración sensible

- **Tipo:** fix
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer

---

## Description

Centralizar redacción de secretos para logs/traces/eventos y endurecer defaults sensibles. Aplicar masking a trazas de agentes, ampliar detección de tokens/keys, eliminar fallback hardcoded de secreto maestro en componentes no-test, y evitar exponer detalles crudos de proveedores OAuth al cliente.

## Acceptance Criteria

- [ ] Existe helper único de redacción usado por chat traces y agent traces.
- [ ] No se escriben API keys/tokens conocidos en logs de agente.
- [ ] El sistema no usa secretos maestros hardcoded en runtime productivo.
- [ ] Errores OAuth devueltos a UI son sanitizados y no filtran payloads sensibles.
- [ ] Tests cubren redacción de prefixes conocidos y rutas de error OAuth.
