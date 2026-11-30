# CORE-429: Reparar CI de UI (Node 22 y mocks deterministas de TTS neural)

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Shell Engineer + DevOps

---

## Description

El check `UI — build + lint` del PR #392 falló en `npm test`. Vitest 5 invoca `Map.groupBy` al formatear errores, pero los workflows fijaban Node 20 (sin ese método), así que el reporter crasheó y ocultó la aserción real del test de reproducción neural.

Además, `naturalVoice.test.ts` construía la respuesta HTTP con un `Response` que contenía un `Blob` de jsdom y reemplazaba el global `URL` por un objeto plano. Ese patrón depende del entorno y puede impedir que el mock de `Audio` quede listo antes de la aserción.

Los jobs `Mobile App — tsc + lint` y `Rust — fmt + clippy + test + audit` también fallaban: el lockfile de `app` estaba desincronizado (`npm ci`), y Clippy rechazaba diez hallazgos en `ank-core` (`expect_used`, `chunks_exact_to_as_chunks`, `manual_pattern_char_comparison`, `manual_range_contains`, `type_complexity` y `unnecessary_lazy_evaluations`).

## Cambios

- `.github/workflows/pr_check.yml` y `.github/workflows/publish-native.yml`: `node-version: '22'` en los tres y dos bloques `setup-node` respectivamente.
- `shell/ui/src/__tests__/naturalVoice.test.ts`:
  - Respuesta `fetch` simulada como objeto mínimo (`ok`, `status`, `blob`) para evitar `Response`/`Blob` cross-realm.
  - `URL` mockeado como subclase del constructor original, preservando `new URL()` y exponiendo `createObjectURL`/`revokeObjectURL`.
  - Mock de `Audio` usa `static instances` en vez de aliasar `this` (regla `no-this-alias` del lint).
  - `vi.waitFor` espera explícitamente a que `onended` esté disponible antes de dispararlo.
- Archivos Rust cambiados por el PR formateados con `rustfmt --edition 2021` (el check `fmt` fallaba).
- `app/package-lock.json` regenerado con `npm install --package-lock-only`; faltaban `expo-build-properties`, `query-string` y `expo-crypto`, por lo que `npm ci` del job Mobile fallaba.
- `edge_tts.rs`: el schedule SHA-256 ahora se construye en un `[u32; 64]` fijo (sin `Vec` + `try_into().expect()`) y se usan `as_chunks::<N>()` en lugar de `chunks_exact(N)`.
- `enclave/mod.rs`: `split(['/', '-', '.'])`, rangos inclusivos con `contains`, alias `PersonRow` para la tupla de la consulta y `.or(...)` en vez de `.or_else(...)` trivial.
- `ank-http/src/routes/status.rs`: `sanitize_client_field` ya no compila tres regex en `OnceLock` con `expect`; usa un escáner determinista (`redact_secrets` + `secret_token_len`) con los mismos delimitadores y longitudes. Se agregaron dos tests de redacción. No hay `#[allow]`, `panic!` ni fallback que deje pasar secretos.
- `.cargo/config.toml`: agregado `rustflags` específico para `x86_64-unknown-linux-gnu` que fuerza `--cfg curve25519_dalek_backend="serial"` (con su `--check-cfg`) para que el backend AVX-512 de `curve25519-dalek` 4.x no pueda activarse, incluso con `-C target-cpu=native`. Se respeta la configuración OpenSSL existente de Windows MSVC.
- `deny.toml`: ignore documentado de `RUSTSEC-2026-0620`, cuyo fix (`>=5.1.0`) es inalcanzable porque `ed25519-dalek 2.x` y `webrtc-dtls 0.9` fijan `^4`; el ignore va acompañado de la mitigación real anterior.

## Acceptance Criteria

- [x] Los seis checks del PR #392 pasan en GitHub.
- [x] El reporter de Vitest ya no falla con `Map.groupBy is not a function`.
- [x] Clippy ya no reporta los hallazgos de `expect_used` en `ank-core` ni en `ank-http`.
- [x] `cargo-deny` pasa con `RUSTSEC-2026-0620` mitigado y documentado.
- [x] El anti-drift de gobernanza queda alineado (`sync_tickets_master.py --report` → 261/261).
- [x] No se ejecutaron tests ni builds locales; la validación se hace en GitHub.

## Notas

- El error visible en CI tenía dos capas: el crash del reporter por Node 20 y una falla real en el test neural que estaba enmascarada.
- No se modificó `naturalVoice.ts`: el cambio es de infraestructura de CI y del mock del test.
- La refactorización de SHA-256 mantiene los mismos valores del schedule; solo cambia el contenedor (`[u32; 64]` en lugar de `Vec<u32>`).
- La redacción de secretos conserva la semántica de las tres regex originales: `setup_token=` hasta `&`, espacio, `"` o `'`; `cst_` con al menos un carácter `[A-Za-z0-9_-]`; `sk-` con al menos ocho.
- `RUSTSEC-2026-0620` no se resuelve con `cargo update`: `curve25519-dalek 5.1.0` es el único parche y rompe los requisitos `^4` de `ed25519-dalek 2.x` y `x25519-dalek 2.x`.
- Validación final en GitHub con `d648ef6`: los seis checks en ✅ y PR #392 con `mergeable: true`, `mergeable_state: clean`.
