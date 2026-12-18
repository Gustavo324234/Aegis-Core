# CORE-502: Pulido de UX y accesibilidad del Radar en shell/ui

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Frontend Engineer

---

## Description

Revisar el Radar de `shell/ui` (panel, tarjetas, acciones posponer/deshacer y configuración) y corregir problemas concretos de accesibilidad y UX sin rediseño visual grande ni cambios de comportamiento de datos: controles con nombre accesible, iconos decorativos ocultos, foco visible y navegación por teclado, contraste de estados, textos truncados con `title` y estados de carga/vacío/error claros.

## Acceptance Criteria

- [x] Botones e iconos del Radar con nombres accesibles y sin controles interactivos anidados.
- [x] Foco visible global y en campos editables del plan compuesto.
- [x] Contraste mejorado en textos de estado y estados de error con `role="alert"`.
- [x] Textos truncados con atributo `title`.
- [x] Estados de carga, vacío y error claros en panel, órdenes y configuración.
- [x] Tests de UI ajustados y `npm test`, `npm run build`, `npm run lint` verdes.
- [x] gobernanza sincronizada.
