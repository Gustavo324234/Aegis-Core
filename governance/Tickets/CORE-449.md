# CORE-449: Paneles Dinámicos declarativos creados por chat en Dashboard (unificado con `CORE-379-p5`) y suite QA E2E de EPIC 67

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Shell Engineer + Kernel Engineer

---

## Description

Hoy `shell/ui/src/components/DynamicModulePanel.tsx` solo soporta vistas estáticas `type: 'form'` definidas en archivos `module.json`. Para completar la experiencia de asistente proactivo 24/7 (y cerrar la deuda de artefactos interactivos de `CORE-379-p5`), el usuario debe poder pedir en lenguaje natural desde el chat **micro-paneles vivos en su Dashboard** (por ejemplo: *"Armame un panel para controlar mis gastos de comida vs \$250.000 de presupuesto y ver el estado de mis vigilancias web"*), renderizados mediante un **esquema JSON declarativo seguro** (sin `eval` ni HTML arbitrario) conectado a datos reales de `TenantDB`.

Además, este ticket cierra `EPIC 67` con la suite integral de regresión automatizada y actualización de documentación.

## Depende de

- `CORE-443` (`ProactiveActionCard` y endpoints proactivos).
- `CORE-448` (Navegador Integrado y `web_watchers`).

## Archivos Exactos a Modificar / Crear

1. `kernel/crates/ank-core/src/enclave/mod.rs` (tabla `dashboard_panels` + validador de esquema declarativo)
2. `kernel/crates/ank-core/src/agents/tool_registry.rs` y `kernel/crates/ank-core/src/chal/tool_handlers.rs` (`manage_dashboard_panel`)
3. `kernel/crates/ank-http/src/routes/personal.rs` (`GET/POST/PUT/DELETE /api/personal/panels`)
4. `shell/ui/src/components/panels/CustomPanelsGrid.tsx` (nuevo renderizador seguro de bloques declarativos) y `shell/ui/src/components/Dashboard.tsx`
5. `tools/agent_sandbox/qa_proactive_suite.py` (nueva suite de verificación funcional de EPIC 67)
6. `README.md`, `README.es.md` y `governance/Tickets/CORE-379-p5.md`

## Especificación Técnica Paso a Paso

### 1. Persistencia y Herramienta `manage_dashboard_panel` (`enclave/mod.rs` + `tool_handlers.rs`)
- Tabla en `TenantDB`:
  ```sql
  CREATE TABLE IF NOT EXISTS dashboard_panels (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      title TEXT NOT NULL,
      icon TEXT NOT NULL DEFAULT 'Sparkles',
      spec_json TEXT NOT NULL,
      position INTEGER NOT NULL DEFAULT 0,
      updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
  );
  ```
- **Whitelist estricta de bloques permitidos en `spec_json` (validada en Rust antes de guardar):**
  - `kpi_stat`: muestra métrica en vivo desde fuente permitida (`ledger_category_month_total`, `ledger_month_total`, `pending_reminders_count`, `active_watchers_count`, `pending_proposals_count`).
  - `budget_progress`: barra de progreso comparando gasto real de una categoría (o total mensual) contra un `limit_amount` numérico definido por el usuario, con alerta ámbar/roja al superar `80%` / `100%`.
  - `watcher_status_list`: lista compacta de `web_watchers` activos con última comprobación y resumen.
  - `upcoming_agenda`: próximos `N` recordatorios/eventos filtrables por palabra clave o categoría.
  - `checklist`: lista interactiva persistente de ítems marcables por el usuario.
- Exponer `manage_dashboard_panel` (`create | update | list | delete`) en `ChatAgent` (activado en `select_chat_tool_names` ante `panel`, `widget`, `dashboard`, `tablero`, `inicio`, `seguimiento de`).

### 2. Renderizador `CustomPanelsGrid.tsx` en `Dashboard.tsx`
- Renderiza las tarjetas personalizadas del usuario en `Dashboard.tsx` con estética glassmorphism de Aegis, botón de refresco, reordenamiento simple y botón de eliminar/editar, resolviendo las fuentes de datos contra `/api/personal/panels` (que hidrata los valores actuales de `TenantDB` en una sola consulta).

### 3. Suite de Regresión E2E de EPIC 67 (`qa_proactive_suite.py` + Tests)
Verificar de punta a punta:
1. Ciclo Modo 24/7 (encendido → lectura de fondo → apagado → purga verificada en `MasterEnclave`).
2. `web_watcher` sin cambios (`0` tokens consumidos) vs con cambio simulado (propuesta creada).
3. Cola diferida *"lo que estaba por decir"*: aviso encolado sin canales externos → entregado en el siguiente turno de chat → no repetido en el segundo turno.
4. Aprobación en 1 clic (`POST /api/personal/proactive/:id/approve`) ejecutada con `0` llamadas al LLM.
5. Creación por chat de un Panel Dinámico de presupuesto y lectura hidratada desde `GET /api/personal/panels`.

## Reglas Críticas para el Implementador

- Prohibido renderizar `dangerouslySetInnerHTML`, `<iframe srcdoc>` con scripts arbitrarios o `eval` en `CustomPanelsGrid.tsx`: solo componentes React tipados mapeados a la whitelist de bloques.
- Prohibido `.unwrap()` / `.expect()` en Rust.

## Acceptance Criteria

- [ ] Pedir por chat *"Creame un panel en mi inicio para controlar que no gaste más de \$200.000 en comida este mes"* crea el registro validado en `dashboard_panels` y lo renderiza en vivo en `Dashboard.tsx` con datos reales del Ledger.
- [ ] `spec_json` con tipos de bloque desconocidos o campos inválidos es rechazado limpiamente por el validador de Rust con mensaje descriptivo para que el agente se autocorrija.
- [ ] `qa_proactive_suite.py`, `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `npx tsc --noEmit` y Vitest en `shell/ui` pasan al 100%.
