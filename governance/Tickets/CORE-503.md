# CORE-503: Sincronizar CHANGELOG y documentación de la tanda PRs #410–#431

- **Tipo:** docs
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** Governance & Tooling
- **Asignado a:** Docs Engineer

---

## Description

Poner al día `CHANGELOG.md`, READMEs y documentación operativa/seguridad con todos los cambios de la tanda de PRs #410 a #431: EPIC 70, reconciliación de gobernanza, backup/restore cifrado de TenantDB (CORE-430), identidad global `node_id` (CORE-467), cabeceras de seguridad (CORE-473), CI de app móvil (CORE-474), compilación más liviana (CORE-475), E2E crítico (CORE-476), undo de Radar en lote con observabilidad (CORE-477), splits de modularización (CORE-478..488) y accesibilidad/UX de Radar (CORE-502). Mantener `governance/TICKETS_MASTER.md` sincronizado con el disco.

## Acceptance Criteria

- [x] `CHANGELOG.md` documenta EPIC 70, gobernanza y todos los cambios de los PRs #410–#431, incluido CORE-502.
- [x] READMEs (raíz es/en, app, sandbox, whatsapp bridge) actualizados con nota HTTPS fuera de loopback, backup y estructura modular nueva.
- [x] `SECURITY.md`, `ARCHITECTURE.md` y `docs/OPERATIONS_GUIDE.md` documentan TLS/cabeceras, `node_id`, backup y modularidad.
- [x] `python tools/sync_tickets_master.py --report` sin discrepancias.
- [x] No se modifican los cambios sin commitear de `CORE-490..501` ni `tools/sync_tickets_master.py`.
