# CORE-510: Manejo de HTTPS fuera de loopback

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Media
- **Épica:** Otras Características Consolidadas
- **Asignado a:** Kernel Engineer

---

## Description

Forzar HTTPS para hosts públicos fuera de loopback en la validación de `api_url`, manteniendo HTTP solo para loopback/LAN.

## Acceptance Criteria

- [ ] `validate_engine_api_url` rechaza HTTP en hosts públicos incluso para master admin.
- [ ] HTTP sigue permitido para loopback/LAN.
- [ ] Tests actualizados.
- [ ] Gobernanza sincronizada.
