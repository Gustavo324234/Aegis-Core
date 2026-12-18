# CORE-477: N+1 del undo de Radar y observabilidad básica

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Backend Engineer

---

## Description

Eliminar el N+1 al resolver entradas de undo del Radar consolidado y agregar logs básicos de latencia/errores sin datos sensibles.

## Acceptance Criteria

- [ ] El Radar carga las entradas de undo en lote.
- [ ] Logs incluyen latencia y conteos, sin tenant_id ni payload sensible.
- [ ] Tests de Rust en verde.
- [ ] `sync_tickets_master --report` sin discrepancias.
