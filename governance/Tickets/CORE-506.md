# CORE-506: Persistencia real en SQLite de offlineDb.ts en la app mobile

- **Tipo:** test
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas
- **Asignado a:** App Developer

---

## Description

Agregar una prueba que verifique la persistencia real en SQLite de `offlineDb.ts` en la app mobile, además de los helpers puros ya cubiertos.

## Acceptance Criteria

- [x] Existe un test E2E de persistencia SQLite en `app/tests/`.
- [x] El test usa SQLite real (no mocks) para guardar y recuperar datos.
- [x] `npm test` en `app/` queda verde.
- [x] Gobernanza sincronizada.