# CORE-428: Blindar `.gitignore` contra datos sensibles del sandbox y QA

- **Tipo:** chore
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** DevOps

---

## Description

El sandbox de QA escribe en disco información potencialmente sensible: chats (`chat_history.log`, `ui_client.log`), bases C-SQLCipher por tenant (`admin.db`, `scheduler_state.db`, `*.db-wal`), aliases y contactos de WhatsApp, `setup_url.txt`, `aegis_connect.json` con el relay/token, y snapshots de la suite funcional. Parte ya estaba cubierta (`tools/agent_sandbox/server_data/`, `*.log`, `users/`, `*.db*`), pero no había una defensa explícita para claves/tokens exportados, SQLite, ni reportes de QA escritos fuera de `server_data/`.

Este ticket Refuerza `.gitignore` para que ningún dato de prueba, chat ni secreto local pueda subirse accidentalmente a GitHub. No elimina ni sobrescribe datos existentes.

## Cambios

- Bloque nuevo `CORE-428` en `.gitignore`:
  - `tools/agent_sandbox/server_data/`, `logs/`, `workspace/` y `**/snapshots/` (defensa en profundidad).
  - `*.sqlite`, `*.sqlite3`, `*.sqlite-shm`, `*.sqlite-wal`.
  - `setup_url.txt`, `aegis_connect.json`, `chat_history.log`, `ui_client.log`, `*_token.txt`, `*.token`, `*.secret`, `*.pem`, `*.p12`, `*.pfx`, `*.key`.
  - `qa_report*.json`, `qa_snapshot*` y `tools/agent_sandbox/**/qa_*.json`.
- No se ignoran `tools/agent_sandbox/prompts/**` ni `scenarios.json`: son plantillas/código versionado, no datos de prueba.

## Acceptance Criteria

- [x] `git check-ignore -v` confirma que `server_data/**` (DBs, `aegis_connect.json`, APK, logs, `users/`) está ignorado.
- [x] No existen archivos sensibles trackeados: `git ls-files` no lista `.db`, `.log`, `.key`, `.pem`, `setup_url.txt` ni `aegis_connect.json`.
- [x] El anti-drift de gobernanza sigue alineado (`sync_tickets_master.py --report` → 260/260).
- [x] Verificado con `git status --short --untracked-files=all`: los únicos untracked son código, tests y tickets; no aparece ningún archivo de datos de QA.

## Notas

- El usuario pidió explícitamente esto antes de subir nada a GitHub. No se hicieron commits ni reseteos.
- Si se necesita compartir un artefacto de QA, debe exportarse a una ubicación fuera del repo o añadirse de forma explícita y revisada.
