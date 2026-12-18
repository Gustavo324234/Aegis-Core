# CORE-482: Dividir tools/agent_sandbox/sandbox.py en submódulos cohesivos

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Backend Engineer

---

## Description

Dividir `tools/agent_sandbox/sandbox.py` (~1433 líneas) en submódulos cohesivos (config, memory_store, llm_client, tool_defs, mock_executor, agent, cli) sin cambiar comportamiento ni API pública. Se retira el techo legacy de `executor.rs` y `sandbox.py` en `tools/check_file_sizes.py`.

## Acceptance Criteria

- [x] sandbox.py reducido a shim de compatibilidad + submódulos.
- [x] fmt/clippy/tests verdes.
- [x] API pública sin cambios.
- [x] gobernanza sincronizada.