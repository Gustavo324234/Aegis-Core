# CORE-472: Experiencia UI y Móvil "Radar de Aegis": tarjetas compuestas de 1 clic, timeline de auto-ejecuciones con `[Deshacer]` y *Standing Orders*

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Media
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Shell Engineer + Kernel Engineer
- **Depende de:** CORE-469, CORE-471, CORE-443, CORE-463

---

## Description

Toda la inteligencia anticipatoria del kernel (`CORE-468`..`CORE-471`) debe traducirse en una experiencia visual donde **se sienta inmediatamente que Aegis trabaja por adelantado sin abrumar**.

Hoy la UI web (`shell/ui`) y la bandeja móvil (`app/`) muestran únicamente tarjetas simples (`Aprobar` / `Posponer` / `Descartar`) sin diferenciar:
- **Planes Compuestos pre-resueltos** (donde el usuario quiere ver los pasos que Aegis ya preparó —p. ej. el hueco libre elegido y el borrador de WhatsApp— y poder retocar una frase antes de tocar `[Ejecutar plan]`),
- **Trabajo ya resuelto en silencio por Aegis** (auto-ejecuciones Nivel 3 con botón `[Deshacer]` en 1 toque),
- **Radar Ambiental** (fichas de preparación de reuniones próximas y compromisos *Open Loops* monitoreados sin interrumpir con popups),
- **Órdenes Permanentes (*Standing Orders*)** y el selector `anticipatory_mode` (`off | shadow | active`).

## Cambios Propuestos

### 1. Endpoint consolidado `GET /api/personal/proactive/radar` (`ank-http`)

- Exponer en una sola respuesta ligera y paginada/acotada por tenant:
  - `action_required`: oportunidades `prepared` (`active_push` / `contextual_chat`) con su `composite_plan` desglosado, `expires_at` y fuentes resumidas.
  - `resolved_by_aegis`: últimas auto-ejecuciones (`auto_executed` / `executed`) con `undo_id`, `undo_expires_at` y estado de reversibilidad.
  - `ambient_briefings`: fichas de reuniones próximas, *Open Loops* activos (`user_promised` / `waiting_on_person`) y vigilancias en observación relevante.
  - `standing_orders_summary`: cantidad de órdenes activas y si alguna fue pausada por el guardrail de `Undo`.

### 2. Web Shell (`shell/ui`): Panel "Radar de Aegis" y Tarjetas Compuestas Editables

Respetando la modularidad de `EPIC 68` (componentes cohesivos `< 500` LOC e i18n `es`/`en` completa):
- **Tarjetas de Plan Compuesto (`CompositeActionCard`):**
  - Muestra claramente el diagnóstico breve (*"Choque mañana 10:00 — hueco libre encontrado 11:30"*), la lista numerada de pasos que se ejecutarán y edición inline rápida de campos de texto (`draft_text` / horario sugerido) antes de confirmar en 1 clic (`POST /api/personal/proactive/cards/:id/approve` con `override_payload` opcional).
  - Indicador visual de vigencia (`expires_at`) y deshabilitación limpia si caduca en pantalla.
- **Sección *"Resuelto por Aegis"* con `[Deshacer]` instantáneo:**
  - Lista compacta de acciones locales reversibles ejecutadas bajo *Standing Orders* con botón `[Deshacer]` conectado a `POST /api/personal/proactive/undo/:undo_id` y actualización optimista por WebSocket.
- **Sección *"Radar Ambiental & Compromisos"*:**
  - Muestra fichas pre-reunión y *Open Loops* detectados sin disparar toasts intrusivos.
- **Ajustes Anticipatorios y *Standing Orders*:**
  - Dentro de la configuración del Asistente 24/7, agregar selector de modo (`Desactivado` / `Modo Sombra` / `Anticipatorio Activo`), sliders/controles simples de sensibilidad y lista de *Standing Orders* con toggle activar/pausar, eliminar y plantillas de 1 clic (*"Auto-registrar gastos bancarios chicos"*, *"Preparar briefing 30m antes de reuniones"*).

### 3. App Móvil (`app/`): Soporte Offline-First para `CompositeActionCard` y `[Deshacer]`

- Extender el esquema `expo-sqlite` y `syncEngine` (`CORE-465`) para hidratar `composite_plan` y entradas `resolved_by_aegis` desde `GET /api/personal/sync/delta`.
- Permitir aprobar planes compuestos y encolar `[Deshacer]` (`undo`) en la cola offline FIFO con reconciliación idempotente al reconectar.

---

## Acceptance Criteria

- [ ] `GET /api/personal/proactive/radar` devuelve `action_required`, `resolved_by_aegis`, `ambient_briefings` y `standing_orders_summary` estrictamente aislados por tenant autenticado.
- [ ] `CompositeActionCard` en `shell/ui` muestra todos los pasos pre-resueltos, permite editar el borrador antes de ejecutar en 1 clic y bloquea aprobación de tarjetas vencidas.
- [ ] La sección *"Resuelto por Aegis"* permite revertir en 1 clic una acción auto-ejecutada vía `POST /api/personal/proactive/undo/:undo_id` actualizando el estado en vivo.
- [ ] El usuario puede gestionar *Standing Orders* y cambiar `anticipatory_mode` (`off | shadow | active`) desde la UI (con textos `es`/`en`).
- [ ] La app móvil (`app/`) renderiza planes compuestos y soporta `[Deshacer]` tanto online como vía cola delta offline (`expo-sqlite`).
- [ ] Tests Vitest en `shell/ui`, tests unitarios de `syncEngine` en `app/` y `check_file_sizes.py` en verde.

---

## Verification

```bash
cargo test -p ank-http personal --lib
cd shell/ui && npx tsc --noEmit && npm run lint -- --max-warnings 0 && npm test
cd app && npm run lint && npx tsc --noEmit
python tools/check_file_sizes.py --check
python tools/sync_tickets_master.py --report
```
