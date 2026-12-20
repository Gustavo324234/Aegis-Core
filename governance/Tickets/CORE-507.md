# CORE-507: Restore de memoria en app mobile desde backup legacy

- **Tipo:** test
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas
- **Asignado a:** App Developer

---

## Description

Verificar que la app mobile restaure la memoria de chat desde el backup legacy (SecureStore) hacia SQLite.

## Acceptance Criteria

- [ ] Existe un test que simula un backup legacy y valida su restauración en SQLite.
- [ ] La memoria restaurada queda disponible en `loadCachedMessages`.
- [ ] El backup legacy se limpia tras la restauración.
- [ ] `npm test` y `tsc --noEmit` en `app/` quedan verdes.
- [ ] Gobernanza sincronizada.
