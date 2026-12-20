# CORE-505: Login E2E real contra el relay usando node_id

- **Tipo:** test
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas
- **Asignado a:** QA / DevOps

---

## Description

Agregar una prueba E2E que arranque el relay de Aegis Connect y el servidor, configure un túnel con `node_id`, y realice un login real a través del relay usando ese `node_id`.

## Acceptance Criteria

- [ ] Existe un script E2E (`tools/e2e_relay_node_id.py`) que arranca relay + servidor.
- [ ] El login se realiza a través de `/u/<node_id>/api/auth/login`.
- [ ] El test valida una respuesta HTTP 200 y una sesión usable.
- [ ] El script se integra en CI (job `e2e-critical` o equivalente).
- [ ] Gobernanza sincronizada.