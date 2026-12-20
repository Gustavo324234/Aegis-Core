# CORE-506: Persistencia real en SQLite de offlineDb.ts en la app mobile

- **Tipo:** test
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas
- **Asignado a:** App Developer

---

## Description

Agregar una prueba que verifique la persistencia real en SQLite de `offlineDb.ts` en la app mobile, además de los helpers puros ya cubiertos.

## Acceptance Criteria

- [ ] Existe un test E2E de persistencia SQLite en `app/tests/`.
- [ ] El test usa SQLite real (no mocks) para guardar y recuperar datos.
- [ ] `npm test` en `app/` queda verde.
- [ ] Gobernanza sincronizada.