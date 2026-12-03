# CORE-436: Inspección read-only de repositorios GitHub sin `git clone` intrusivo y límite de `role` en `spawn_agent` (QA-19)

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Confirmado en `chat_history.log`, `agent_traces.log` y `server_console.log` (`QA-19`): cuando el usuario pidió *"revisa este proyecto y dame tu opinión: https://github.com/Gustavo324234/Aegis-Core"*, ocurrieron dos comportamientos indeseados:

1. **Clonado completo no solicitado:** el `ProjectSupervisor` ordenó ejecutar `git clone` del repositorio completo dentro de `users/tavo/workspace/aegis-core`, descargando todo el árbol en disco cuando el usuario solo pidió revisar/opinar sobre el repositorio remoto.
2. ** Abuso del campo `role` en `spawn_agent`:** el supervisor pasó las instrucciones completas de 4 pasos (~800 caracteres) dentro del parámetro `role` de `spawn_agent`, contaminando los logs (`[Clone and fully explore the GitHub repository...]`), `agent_traces.log` y el widget de árbol de agentes en la UI.

## Cambios propuestos

1. **Herramienta / Syscall liviana `inspect_github_repo` (read-only HTTP):**
   - Exponer una tool determinista y sin efectos en disco para `ChatAgent` y supervisores (`inspect_github_repo(repo_url_or_slug, paths?: Vec<String>)`) en `ank-core/src/chal/tool_registry.rs` + `tool_handlers.rs`:
     - Consulta vía HTTPS (con timeout corto y usando `GITHUB_TOKEN` / credencial del tenant si existe) los metadatos del repo (`GET /repos/{owner}/{repo}`), el árbol truncado (`GET /repos/{owner}/{repo}/git/trees/{default_branch}?recursive=1`, máx. ~300 rutas relevantes), el `README` y archivos puntuales pedidos (`Cargo.toml`, `package.json`, `pyproject.toml`, etc.).
     - Permite que `ChatAgent` (o un subagente de análisis) responda revisiones arquitectónicas de repositorios públicos/accesibles en pocos segundos y con **cero escrituras en el workspace**.
2. **Guardarraíl contra `git clone` no autorizado:**
   - Actualizar `kernel/config/agents/chat_agent.md` y los prompts de `ProjectSupervisor` / `Specialist` en `orchestrator.rs`:
     - Ante pedidos de *"revisá"*, *"analizá"*, *"qué opinás de este repo"* o *"de qué trata este link de GitHub"*, usar siempre `inspect_github_repo` (read-only).
     - Prohibir `git clone` salvo que el usuario pida explícitamente clonar, descargar, modificar código o ejecutar builds/tests locales del repositorio.
3. **Sanitización y separación de `role` vs `task` en `spawn_agent`:**
   - En `tool_handlers.rs` y `orchestrator.rs`, validar el parámetro `role` / `name` al crear subagentes:
     - Si `role` supera 64 caracteres o contiene saltos de línea/instrucciones largas y `task`/`scope` está vacío o genérico, extraer un título corto (`<= 48` chars, ej. `"GitHub Repo Analyst"`) para `role` y mover automáticamente el texto completo al `task_description`/`scope` del subagente.

## Acceptance Criteria

- [ ] Pedir *"revisá este proyecto de GitHub y dame tu opinión: `<url>`"* devuelve un análisis estructurado usando la API/raw HTTP de GitHub sin ejecutar `git clone` ni crear carpetas en `users/<tenant>/workspace/`.
- [ ] Si el usuario pide explícitamente *"cloná este repo en mi workspace"*, el flujo de clonado con supervisor sigue funcionando normalmente.
- [ ] Ningún subagente registra en `AgentNode.role`, `agent_traces.log` ni en `AgentTreeWidget` etiquetas de rol mayores a 64 caracteres.
- [ ] Tests unitarios para el parser de URLs `owner/repo`, truncado seguro del árbol GitHub y normalización de `role` largo en `spawn_agent`.
- [ ] `cargo check --workspace`, `cargo test --workspace` y `cargo clippy` en verde en CI.
