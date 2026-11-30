# CORE-429: Reparar CI de UI (Node 22 y mocks deterministas de TTS neural)

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Shell Engineer + DevOps

---

## Description

El check `UI — build + lint` del PR #392 falló en `npm test`. Vitest 5 invoca `Map.groupBy` al formatear errores, pero los workflows fijaban Node 20 (sin ese método), así que el reporter crasheó y ocultó la aserción real del test de reproducción neural.

Además, `naturalVoice.test.ts` construía la respuesta HTTP con un `Response` que contenía un `Blob` de jsdom y reemplazaba el global `URL` por un objeto plano. Ese patrón depende del entorno y puede impedir que el mock de `Audio` quede listo antes de la aserción.

## Cambios

- `.github/workflows/pr_check.yml` y `.github/workflows/publish-native.yml`: `node-version: '22'` en los tres y dos bloques `setup-node` respectivamente.
- `shell/ui/src/__tests__/naturalVoice.test.ts`:
  - Respuesta `fetch` simulada como objeto mínimo (`ok`, `status`, `blob`) para evitar `Response`/`Blob` cross-realm.
  - `URL` mockeado como subclase del constructor original, preservando `new URL()` y exponiendo `createObjectURL`/`revokeObjectURL`.
  - Mock de `Audio` usa `static instances` en vez de aliasar `this` (regla `no-this-alias` del lint).
  - `vi.waitFor` espera explícitamente a que `onended` esté disponible antes de dispararlo.
- Archivos Rust cambiados por el PR formateados con `rustfmt --edition 2021` (el check `fmt` fallaba).
- `app/package-lock.json` regenerado con `npm install --package-lock-only`; faltaban `expo-build-properties`, `query-string` y `expo-crypto`, por lo que `npm ci` del job Mobile fallaba.

## Acceptance Criteria

- [ ] El check `UI — build + lint` pasa en GitHub para el PR #392.
- [ ] El reporter de Vitest ya no falla con `Map.groupBy is not a function`.
- [ ] El anti-drift de gobernanza queda alineado (`sync_tickets_master.py --report` → 261/261).
- [ ] No se ejecutaron tests ni builds locales; la validación se hace en GitHub.

## Notas

- El error visible en CI tenía dos capas: el crash del reporter por Node 20 y una falla real en el test neural que estaba enmascarada.
- No se modificó `naturalVoice.ts`: el cambio es de infraestructura de CI y del mock del test.
