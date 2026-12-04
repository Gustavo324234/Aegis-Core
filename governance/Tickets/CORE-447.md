# CORE-447: `BrowserSpecialist`, snapshots compactos de accesibilidad (`[ref=N]`) y vigilancias web 24/7 (`manage_web_watcher`)

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Con el motor `BrowserManager` (`CORE-446`) listo, los agentes de Aegis (`ChatAgent`, `Supervisor` y un nuevo rol especializado `BrowserSpecialist`) necesitan herramientas ergonómicas de bajo consumo de tokens para inspeccionar y operar páginas reales, además de una herramienta `manage_web_watcher` para registrar vigilancias continuas 24/7 (*"avisame si salen turnos en esta página o si baja de precio"*).

## Depende de

- `CORE-441` (`ChronosDaemon` v2 ejecutando `web_watchers`).
- `CORE-446` (`ank-core::browser::BrowserManager`).

## Archivos Exactos a Modificar

1. `kernel/crates/ank-core/src/browser/snapshot.rs` (nuevo serializador compacto de árbol de accesibilidad / DOM interactivo con referencias `[ref=N]`)
2. `kernel/crates/ank-core/src/agents/node.rs` y `kernel/crates/ank-core/src/agents/orchestrator.rs`
3. `kernel/crates/ank-core/src/agents/tool_registry.rs`
4. `kernel/crates/ank-core/src/chal/tool_handlers.rs` y `kernel/crates/ank-core/src/chal/context_builder.rs`
5. `kernel/config/agents/chat_agent.md`

## Especificación Técnica Paso a Paso

### 1. Snapshot Compacto con Referencias `[ref=N]` (`browser/snapshot.rs`)
Enviar HTML crudo al LLM desperdicia decenas de miles de tokens. Implementar un extractor ligero vía CDP (`Accessibility.getFullAXTree` / script corto de solo lectura en `Runtime.evaluate`) que devuelva un mapa compacto de hasta `4000` caracteres:
- Encabezado con `URL`, `Title` y estado (`Ready | WaitingUserTakeover`).
- Elementos interactivos visibles numerados secuencialmente: `[ref=1] button "Buscar vuelos"`, `[ref=2] textbox "Origen" value="Buenos Aires"`, `[ref=3] link "Ver detalle ($120.000)"`, más resumen de texto visible principal truncado con limpieza de scripts/SVGs.
- Si el modelo activo tiene `supports_vision == true` (`CORE-438`), permitir `include_screenshot: true` opcional cuando el layout visual sea indispensable.

### 2. Herramientas en `ToolRegistry` (`tool_registry.rs` + `tool_handlers.rs`)
Definir e implementar:
1. `browser_open_and_inspect`: `{ url, wait_ms? }` → abre o navega en la pestaña activa del tenant y devuelve el snapshot compacto `[ref=N]`.
2. `browser_interact`: `{ action: "click" | "type" | "press" | "scroll" | "back" | "select_tab", ref_id?, text?, key? }` → verifica que `control_mode == Agent` (si el usuario tiene el control tomado devuelve mensaje claro pidiendo esperar), pasa por `guards::check_hard_gate` (`CORE-446`) y devuelve el nuevo snapshot actualizado.
3. `browser_fill_saved_login`: `{ domain }` → invoca `BrowserManager::fill_saved_credential` (`CORE-446`).
4. `manage_web_watcher`: `{ action: "create" | "list" | "pause" | "resume" | "delete", id?, name?, url?, instruction?, interval_minutes? }` → administra vigilancias 24/7 en `TenantDB::web_watchers` (con intervalo mínimo `15` min para evitar abuso) y conecta `ChronosDaemon` (`CORE-441`) para que las páginas dinámicas (SPA) usen `BrowserManager` al calcular su snapshot/hash Nivel 0.

### 3. Gating Dinámico de Herramientas e Instrucciones (`context_builder.rs` + `chat_agent.md`)
- En `select_chat_tool_names` (`context_builder.rs:10`): habilitar las herramientas del navegador y `manage_web_watcher` cuando el prompt mencione URLs (`http://`, `https://`, `.com`, `.ar`), verbos de navegación/trámites (`abrí la página`, `entrá a`, `fijate en la web`, `buscame turnos`, `compará precios`, `vigilá`, `monitoreá`, `navegador`).
- En `kernel/config/agents/chat_agent.md`: documentar en lenguaje natural cuándo usar búsqueda rápida (`web_search`) frente al **Navegador Integrado** (sitios interactivos, sesiones iniciadas, comparación real en páginas o vigilancias 24/7) sin exponer nunca identificadores `snake_case` al usuario.

## Reglas Críticas para el Implementador

- Prohibido `.unwrap()` / `.expect()`.
- Respetar un tope duro de tamaño en la respuesta de `browser_open_and_inspect` (`<= 8 KB` de texto) para no desbordar la ventana de contexto de modelos pequeños o gratuitos.

## Acceptance Criteria

- [ ] El serializador `snapshot.rs` asigna referencias estables `[ref=N]` a botones, inputs y links visibles, truncando páginas extensas por debajo de `8 KB`.
- [ ] Si el usuario activó *Tomar control*, `browser_interact` no pisa los clics del usuario y devuelve un estado informativo limpio.
- [ ] `manage_web_watcher(action="create")` persiste la vigilancia en `TenantDB` con validación anti-SSRF sobre `url` e `interval_minutes >= 15`.
- [ ] Tests unitarios para `snapshot.rs`, `select_chat_tool_names` con intenciones de navegación/vigilancia y CRUD de `manage_web_watcher`.
