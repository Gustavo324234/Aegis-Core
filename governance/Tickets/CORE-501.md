# CORE-501: Reconciliación de docs/prompts/tickets de orquestación y runtime

- **Tipo:** chore
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** AI Architect + Governance

---

## Description

Cerrar drift entre documentación, prompts y tickets. Alinear `PROTOCOL.md`, prompts de agentes, `ARCHITECTURE.md` y tickets en curso (incluyendo estado real de CORE-422). La documentación debe reflejar el comportamiento actual: tool-calling nativo, fallback híbrido, y binario principal con sidecars opcionales.

## Acceptance Criteria

- [x] `PROTOCOL.md` no instruye sintaxis legacy deshabilitada por prompts actuales.
- [x] `ARCHITECTURE.md` describe con precisión binario principal y sidecars/launchers.
- [x] CORE-422 y tickets relacionados reflejan estado real y criterios verificables.
- [x] `python tools/sync_tickets_master.py --report` queda en verde.
- [x] No se agregan referencias a proyectos externos.
