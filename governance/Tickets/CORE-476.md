# CORE-476: E2E mínimo del camino crítico en CI

- **Tipo:** chore
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** QA Engineer

---

## Description

Agregar un smoke E2E mínimo que levante `ank-server` con un tenant de prueba y recorra login con `node_id`, apertura de conversación por WebSocket y envío de mensaje, verificando respuesta. Sin features nuevas.

## Acceptance Criteria

- [x] Script `tools/e2e_critical.py` arranca el servidor, hace bootstrap/login y envía un mensaje por WebSocket.
- [x] CI ejecuta el script en un job dedicado (build de `ank-server` + dependencias Python).
- [x] Documentado en el propio script y en este ticket.
- [x] `sync_tickets_master --report` sin discrepancias.
```