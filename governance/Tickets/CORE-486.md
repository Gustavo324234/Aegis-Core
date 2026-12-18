# CORE-486: Dividir tools/whatsapp_bridge/index.mjs en módulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `tools/whatsapp_bridge/index.mjs` (~1221 líneas) en módulos cohesivos bajo `tools/whatsapp_bridge/lib/` (config, utils, deps, inbound, directory, session, server) sin cambiar comportamiento ni el contrato HTTP del bridge. Se retira el techo legacy de `tools/whatsapp_bridge/index.mjs` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] index.mjs reducido a entrypoint delgado con módulos cohesivos.
- [x] Sintaxis verificada en todos los módulos.
- [x] Contrato HTTP y comportamiento sin cambios.
- [x] gobernanza sincronizada.
