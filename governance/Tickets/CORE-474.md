# CORE-474: Cobertura de tests en flujos críticos y CI de app móvil

- **Tipo:** test
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Shell Engineer + Kernel Engineer

---

## Description

El CI de la app móvil solo ejecuta `tsc` y `lint`, pero no `npm test`. Además, los flujos críticos de login contra el relay con `node_id`, carga de conversaciones offline y restauración de memoria desde backup tienen poca cobertura.

## Acceptance Criteria

- [x] El job `mobile-app` del CI ejecuta `npm test`.
- [x] El CI ejecuta los tests de backup/restore de TenantDB (`tools/agent_sandbox/test_memory_backup.py`).
- [x] Tests unitarios cubren el merge ordenado de mensajes delta en carga offline (`offlineConversation.ts`).
- [x] Tests unitarios cubren el login contra relay con `node_id` (urlPolicy).
- [x] `sync_tickets_master --report` sin discrepancias.

## Verification

```bash
npm --prefix app test
python -m unittest tools.agent_sandbox.test_memory_backup -v
python tools/sync_tickets_master.py --report
```