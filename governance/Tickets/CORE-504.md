# CORE-504: Pulido visual y de accesibilidad general de la UI de Aegis en shell/ui

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Frontend Engineer

---

## Description

Revisar las pantallas de `shell/ui` (fuera del Radar) y corregir problemas concretos de accesibilidad y pulido visual sin rediseño grande ni cambios de comportamiento de datos: consistencia de espaciados, tipografía y tamaños, hover y foco visibles, contraste de estados, textos truncados con `title`, estados de carga, vacío y error claros, alineación y comportamiento en ventanas angostas.

## Acceptance Criteria

- [x] Controles con nombre accesible y foco visible.
- [x] Textos truncados con atributo `title`.
- [x] Estados de carga, vacío y error claros.
- [x] Contraste de estados mejorado.
- [x] Tests de UI ajustados y `npm test`, `npm run build`, `npm run lint` verdes.
- [x] Gobernanza sincronizada.