# CORE-507: Restore de memoria en app mobile desde backup legacy

- **Tipo:** test
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas
- **Asignado a:** App Developer

---

## Description

Verificar que la app mobile restaure la memoria de chat desde el backup legacy (SecureStore) hacia SQLite.

## Acceptance Criteria

- [x] Existe un test que simula un backup legacy y valida su restauración en SQLite.
- [x] La memoria restaurada queda disponible en `loadCachedMessages`.
- [x] El backup legacy se limpia tras la restauración.
- [x] `npm test` y `tsc --noEmit` en `app/` quedan verdes.
- [x] Gobernanza sincronizada.
