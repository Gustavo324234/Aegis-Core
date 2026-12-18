# CORE-501: Reconciliación de docs/prompts/tickets de orquestación y runtime

- **Tipo:** chore
- **Estado:** 📥 Todo
- **Prioridad:** Media
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** AI Architect + Governance

---

## Description

Cerrar drift entre documentación, prompts y tickets. Alinear `PROTOCOL.md`, prompts de agentes, `ARCHITECTURE.md` y tickets en curso (incluyendo estado real de CORE-422). La documentación debe reflejar el comportamiento actual: tool-calling nativo, fallback híbrido, y binario principal con sidecars opcionales.

## Acceptance Criteria

- [ ] `PROTOCOL.md` no instruye sintaxis legacy deshabilitada por prompts actuales.
- [ ] `ARCHITECTURE.md` describe con precisión binario principal y sidecars/launchers.
- [ ] CORE-422 y tickets relacionados reflejan estado real y criterios verificables.
- [ ] `python tools/sync_tickets_master.py --report` queda en verde.
- [ ] No se agregan referencias a proyectos externos.
