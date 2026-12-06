# CORE-452: Partición por dominio de `enclave/mod.rs` (`5,843` LOC → submódulos `TenantDB`)

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Kernel Engineer

---

## Description

`kernel/crates/ank-core/src/enclave/mod.rs` acumula `5,843` líneas (5 bloques `impl TenantDB`, pool SQLCipher, bóveda AES-GCM, paneles dinámicos, directorio de personas, finanzas/recordatorios, perfiles vocales y `1,240` líneas de tests). Es el archivo más grande del repositorio y el principal cuello de botella de conflictos y consumo de contexto.

Se debe dividir en submódulos cohesivos por dominio manteniendo `TenantDB` como tipo único con campos `pub(super)` (o `pub(crate)`) y re-exportando todo símbolo público desde `enclave/mod.rs` para garantizar compatibilidad 100% transparente.

## Plan de Submódulos (`kernel/crates/ank-core/src/enclave/`)

- `mod.rs` (~450 LOC): definición de `TenantDB`, `open`, `with_async`, `init_schema`, `connection()`, `write_secret_file`, declaración de submódulos y `pub use` (`PersonRecord`, `PersonResolution`, `PersonalFactUpsertOutcome`, `master::MasterEnclave`).
- `pool.rs` (~220 LOC): `PooledEntry`, `TenantDbPool`, `configured_pool_capacity`, `evict_tenant`, `evict_all`.
- `kv_oauth.rs` (~250 LOC): `record_sync_log`, `set_kv`/`get_kv`, métodos `oauth_*` y `pr_set_*` / `workspace_config_*`.
- `proactive.rs` (~480 LOC): propuestas proactivas (`create_proactive_proposal`, `claim_pending_proposal`, `release_processing_proposal`, `resolve_proposal`), outbox, `web_watchers` y políticas de dominio del navegador.
- `vault.rs` (~160 LOC): `vault_cipher`, `upsert_site_credential`, `get_site_credential_secret`, `list_site_credentials`, `delete_site_credential`.
- `panels.rs` (~330 LOC): `validate_dashboard_panel_spec`, CRUD de paneles dinámicos e hidratación (`list_hydrated_dashboard_panels`).
- `finance_reminders.rs` (~520 LOC): gastos (`add_expense`, `get_expenses`, `delete_expense`, `query_expenses_summary`, `normalize_expense_category`) y recordatorios + helpers de fecha/recurrencia.
- `personal_memory.rs` (~680 LOC): `personal_facts`, `PersonalFactUpsertOutcome`, normalización/stemming español y bloques de memoria contextual.
- `voice_workspace.rs` (~220 LOC): persona del asistente, onboarding, `enrolled_voices`, `voice_gate`, `wake_phrase`, `approved_paths`, `autonomous_projects`.
- `people.rs` (~1,080 LOC → dividir en `people.rs` + `people_parsing.rs` si supera `750` LOC): `PersonRecord`, `PersonResolution`, `resolve_person`, `upsert_person`, `build_people_directory_block`, `backfill_people_from_existing_data`.
- `tests.rs` (~1,250 LOC): `ScopedTestDataDir`, `acquire_test_lock` y suite completa bajo `#[cfg(test)]`.

## Acceptance Criteria

- [x] `enclave/mod.rs` queda por debajo de `600` líneas y ningún archivo bajo `kernel/crates/ank-core/src/enclave/` supera `1,200` líneas (máximo de producción `760` líneas en `people.rs`).
- [x] Todos los callers de `ank-core`, `ank-http` y `ank-server` compilan sin cambiar sus rutas de importación (`crate::enclave::...`).
- [x] Cero `.unwrap()` / `.expect()` nuevos en código de producción.
- [x] Entrada `kernel/crates/ank-core/src/enclave/mod.rs` eliminada de `LEGACY_CEILINGS` en `tools/check_file_sizes.py`.

## Verification

- Partición aplicada: `mod.rs` (`526`), `pool.rs` (`179`), `kv_oauth.rs` (`233`), `proactive.rs` (`460`), `vault.rs` (`117`), `panels.rs` (`315`), `voice_workspace.rs` (`231`), `finance_reminders.rs` (`757`), `personal_memory.rs` (`705`), `people_parsing.rs` (`390`), `people.rs` (`760`), `tests.rs` (`729`), `tests_proactive_people.rs` (`526`).
- `cargo fmt --all -- --check`: exit `0`.
- `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err`: exit `0`.
- `cargo test -p ank-core enclave::`: **36 passed, 0 failed, 0 ignored** (exit `0`).
- `python tools/check_file_sizes.py --check`: exit `0` (`345` archivos, `24` legacy ceilings, `0` violaciones).
