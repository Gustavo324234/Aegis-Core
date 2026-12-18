# CORE-498: Contrato de capacidades de modelo/tool y cierre de fallback 429

- **Tipo:** fix
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Hacer first-class la capacidad de tool-use por modelo/proveedor en catálogo, router y serialización de tools. Completar el cierre de CORE-422: en fallback por 429, solo elegir modelos capaces cuando el turno requiere tools; si no hay candidato capaz, fallar con error explícito y accionable, nunca con una negación falsa de capacidades.

## Acceptance Criteria

- [ ] Catálogo expone `supports_tools`/capacidades equivalentes y el router las consume.
- [ ] El fallback 429 no selecciona modelos sin tools para turnos tool-dependent.
- [ ] La serialización de tools respeta capacidades del provider/modelo.
- [ ] Logs muestran modelo elegido y `supports_tools` efectivo.
- [ ] Tests cubren 429 + tool-required + fallback capaz/incapaz.
