# CORE-430: Backup y restore de la memoria del sandbox

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Media
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Sandbox Engineer + DevOps

---

## Description

El sandbox persiste toda su memoria en `tools/agent_sandbox/workspace/aegis_memory.json`
(`facts`, `ledger`, `reminders`, `chat_history`, `compacted_summary` y contadores), pero no
ofrece forma de exportarla, verificarla ni restaurarla. El único mecanismo similar es el
snapshot temporal de `qa_functional_suite.py`, pensado para limpiar artifacts de QA y no
para uso del operador.

Se necesita un sistema local de backup/restore que permita repetir experimentos, volver
a un estado conocido de la memoria y detectar copias corruptas, sin exponer chats ni
secretos (bloqueo CORE-428).

## Cambios

- `tools/agent_sandbox/memory_backup.py`: CLI stdlib con `backup`, `list`, `verify` y
  `restore`; esquema versionado, checksum SHA-256 del payload, escritura atómica,
  `restore --dry-run`, auto-backup previo y modos `replace` / `merge`.
- `chat_history` queda **fuera del backup por defecto**; se incluye solo con `--include-chat`.
- `tools/agent_sandbox/backups/` añadido al bloque CORE-428 de `.gitignore`.
- `tools/agent_sandbox/README.md`: documentación de uso y precauciones.
- `tools/agent_sandbox/test_memory_backup.py`: tests unitarios Python (sin cargo/build).

## Acceptance Criteria

- [x] `backup` crea un archivo versionado con checksum verificable y sin `chat_history` por defecto.
- [x] `list` y `verify` funcionan sin imprimir contenido sensible.
- [x] `restore --dry-run` no modifica `aegis_memory.json`.
- [x] `restore` preserva `chat_history` cuando el backup no lo incluye.
- [x] `merge` no duplica hechos/ledger/recordatorios por `id`.
- [x] Un backup modificado manualmente falla `verify`.
- [x] Los backups quedan ignorados por git y no se suben chats/tokens/DBs.
- [x] No se ejecutan `cargo test`, `cargo check` ni builds locales.
- [ ] **Extensión (memoria de la UI web):** exportar vía API (`/api/personal/summary`,
      `/api/personal/chronos/events`, `/api/chat/history`) el estado visible en `localhost:8090`,
      con el mismo esquema versionado y SHA-256 que el backup Python. (Pendiente.)
- [x] **Extensión:** incluir un snapshot cifrado de TenantDB (`server_data/`) para poder
      recuperar la memoria completa de Aegis, no solo la del simulador.
      Implementado con `--include-tenant-db`: copia `memory.db` y `memory.db-wal` de
      `server_data/users/<tenant>/` como ciphertext SQLCipher (sin descifrar ni guardar
      llaves), con SHA-256 por archivo y del payload (esquema v2).
- [x] Validar `restore --dry-run` contra un backup que contenga ambos orígenes.
      Cubierto por `test_restore_dry_run_with_both_origins_does_not_write` y
      `test_restore_full_with_tenant_db` (restore completo de JSON + TenantDB).

## Notas

- Diseñado para no requerir compilación: es Python puro sobre el mismo esquema JSON que
  `PersonalMemoryStore`.
- Los backups son datos locales sensibles: aunque por defecto no contengan chats, deben
  permanecer fuera del repositorio y compartirse solo de forma explícita.
- Validación local: `python -m unittest tools.agent_sandbox.test_memory_backup -v` → 15/15 OK.
- Anti-drift: `python tools/sync_tickets_master.py --report` → 265/265, sin discrepancias.
- Queda 🚧 In Progress hasta que el usuario lo pruebe en vivo sobre el sandbox de :8090 y
  se implemente la extensión de export vía API (primer ítem pendiente).
- **Reconciliación (2026-12-18):** snapshot cifrado de TenantDB implementado en
  `memory_backup.py` (esquema v2) con verificación SHA-256 y 8 tests nuevos (15/15).
- **Hallazgo de QA (2026-11-30):** `workspace/aegis_memory.json` está vacío (0 facts,
  0 ledger, 0 reminders) mientras la UI web muestra 19 pendientes. Esos datos viven en
  TenantDB (`server_data/`), así que la implementación actual de `memory_backup.py` cubre
  solo el simulador Python. Las extensiones de arriba son necesarias para dar por cerrada
  la ticket y para el objetivo de "llevar la memoria de Aegis a todo". El snapshot de
  TenantDB ya está cubierto con `--include-tenant-db`; queda pendiente la exportación de
  la vista de la UI vía API.
