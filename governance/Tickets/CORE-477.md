# CORE-477: N+1 del undo de Radar y observabilidad básica

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Backend Engineer

---

## Description

Eliminar el N+1 al resolver entradas de undo del Radar consolidado y agregar logs básicos de latencia/errores sin datos sensibles.

## Acceptance Criteria

- [x] El Radar carga las entradas de undo en lote.
- [x] Logs incluyen latencia y conteos, sin tenant_id ni payload sensible.
- [x] Tests de Rust en verde.
- [x] `sync_tickets_master --report` sin discrepancias.
