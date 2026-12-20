# CORE-505: Login E2E real contra el relay usando node_id

- **Tipo:** test
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas
- **Asignado a:** QA / DevOps

---

## Description

Prueba E2E que arranca el relay de Aegis Connect y el servidor, configura un túnel con `node_id`, y realiza un login real a través del relay usando ese `node_id`.

## Acceptance Criteria

- [x] Existe un script E2E (`tools/e2e_relay_node_id.py`) que arranca relay + servidor.
- [x] El login se realiza a través de `/u/<node_id>/api/auth/login`.
- [x] El test valida una respuesta HTTP 200 y una sesión usable.
- [x] El script se integra en CI (job `e2e-critical`).
- [x] Gobernanza sincronizada.
