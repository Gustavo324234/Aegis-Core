# CORE-433: Vista de calendario / agenda para recordatorios

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Media
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Shell Engineer + Product Owner

---

## Description

Los recordatorios del asistente se muestran hoy como una lista plana
(“Recordatorios (19 pendientes)”) y, en “Vista inteligente”, como agrupaciones sueltas
de hora y día. Eso dificulta responder preguntas humanas básicas como “¿qué días tengo
cosas programadas?” o “¿qué hay el jueves?” sin leer todas las filas.

La información ya existe y no requiere un backend nuevo: cada recordatorio tiene
`description`, `remind_at` normalizable a `YYYY-MM-DD HH:MM`, `recurrence` y `status`,
y los endpoints `/api/personal/summary` y `/api/personal/chronos/events` ya entregan
los datos y la urgencia calculada.

## Cambios propuestos (requieren rebuild de UI)

- `Dashboard.tsx`: toggle **Mes / Agenda** dentro de “Vista inteligente”.
  - **Mes**: grilla de 7 columnas con hasta 3 chips por día y “+N más”.
  - **Agenda**: lista cronológica agrupada por día con filtros “Hoy / Próximos 7 días / Todas”.
  - Colores por `urgency` (alta cuando faltan ≤ 120 minutos) y badge de `recurrence`.
  - Expansión de recordatorios recurrentes para que aparezcan en cada día correspondiente.
  - Click en un día abre el detalle con el botón “Completar” existente
    (`handleCompleteReminder`).
- `PersonalAssistantDrawer.tsx`: conservar la lista actual como vista alterna / detalle,
  sin quitar funcionalidad.
- i18n: claves nuevas para los controles Mes/Agenda, filtros y estados vacíos.

## Acceptance Criteria

- [ ] La vista Mensual muestra los días con recordatorios y permite navegar entre meses.
- [ ] La vista Agenda agrupa por día y respeta los filtros Hoy / 7 días / Todas.
- [ ] Los recordatorios recurrentes aparecen en todas las fechas aplicables.
- [ ] El color/urgencia coincide con `/api/personal/chronos/events`.
- [ ] Completar un recordatorio desde el calendario actualiza la lista y el contador.
- [ ] No se rompe la vista de lista existente ni el drawer del asistente.
- [ ] Validación en GitHub; no se ejecutan builds ni tests locales de Rust/UI.

## Notas

- Es una capa de presentación sobre datos existentes; no se propone migrar el esquema de
  recordatorios en esta ticket.
- CORE-430 cubre hoy la memoria del simulador Python; la memoria que ve la UI web vive en
  TenantDB (`server_data/`) y su respaldo se trata por separado en esa misma ticket.
- CORE-424 (relay `wss://`) y CORE-426 (Firewall/UAC) son independientes y siguen pendientes.
- Numeración corregida el 2026-12-01: CORE-432 está reservado para el relay público de
  Aegis Connect (decisión de scope 2026-11-30), por lo que esta ticket pasó de 432 a 433.
