# Aegis Core — TICKETS MASTER

## 🚀 Epics

| ID | Título | Estado | Progreso |
|---|---|---|---|
| EPIC 41 | UX & Onboarding | ✅ Completa | 100% |
| EPIC 42 | Vision Realignment & Autonomy | ✅ Completa | 100% |
| EPIC 43 | Hierarchical Multi-Agent Orchestration | ✅ Completa | 100% |
| EPIC 44 | Developer Workspace | ✅ Completa | 100% |
| EPIC 45 | Cognitive Agent Architecture (CAA) | ✅ Completa | 100% |
| EPIC 46 | Public Launch | ✅ Completa | 100% — v0.2.0 Public Beta publicada el 2026-06-12 (release + topics + og:image + sponsors) |
| EPIC 47 | Agent Protocol v2: Tool Use | ✅ Completa | 100% |
| EPIC 48 | Shell Observability | ✅ Completa | 100% |
| EPIC 49 | Cognitive Loop: Memory layers & latency | ✅ Completa | 100% |
| EPIC 50 | Agent Inbox: Direct User-Supervisor exchanges | ✅ Completa | 100% |
| EPIC 51 | Model Intelligence: PinchBench + Ollama Cloud + CMR v2 | ✅ Completa | 100% |
| EPIC 52 | Voice Quality | ✅ Completa | 100% |
| EPIC 53 | Stabilization: Agent Loop, Observability & Infrastructure | ✅ Completa | 100% |
| EPIC 54 | Aegis Connect: Persistent WebSocket Tunneling | ✅ Completa | 100% |
| EPIC 55 | Mobile App (Orion ID & Web Redirection) | ✅ Completa | 100% |
| EPIC 56 | Public MVP / Thesis Validation | ✅ Completa | 100% |
| EPIC 57 | Linux Distro & Native Hardware Integration | ✅ Completa | 100% |
| EPIC 58 | Personal Assistant Experience, Zero-Friction UX & Community Onboarding | ✅ Completa | 100% |
| EPIC 59 | Antigravity SDK Delegation, Bidirectional IDE Bridge & Natural Voice/Identity Studio | ✅ Completa | 100% |
| EPIC 60 | Real-World Channels (WhatsApp & Google Calendar), Chat UX & ReAct Resilience | ✅ Completa | 100% |
| EPIC 61 | Sandbox Promotion, Security Hardening & SRE Maturation | ✅ Completa | 100% (14/14) |
| EPIC 62 | Cognitive Efficiency, Adaptive Intelligence & 2026 Model Matrix | ✅ Completa | 100% (5/5) |
| EPIC 63 | Hands-Free Voice Biometrics, Dynamic Wake-Word & Native Assistant | ✅ Completa | 100% (6/6) |
| EPIC 64 | Directorio de Personas y Memoria Relacional | 🚧 En Curso | 0% (0/1 Done — código en main PR #392, pendiente QA en vivo) |
| EPIC 65 | Cierre de QA del Sandbox y App Móvil | 🚧 En Curso | 43% (6/14 Done — código en main PRs #392/#395, CORE-424 cerrado; pendiente QA celular/UAC) |
| EPIC 66 | Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores | ✅ Completa | 100% (6/6 — PR #397) |
| EPIC 67 | Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos | ✅ Completa | 100% (11/11 — PRs #399, #401, #403) |
| EPIC 68 | Modularización Quirúrgica y Salud del Código | ✅ Completa | 100% (7/7 Done) |
| EPIC 69 | Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First) | 🚧 En Curso | 89% (8/9) |
| EPIC 70 | Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad | ✅ Completa | 100% (5/5 Done — PR #410) |
| EPIC 71 | Inferencia Local/Híbrida y Modo Gratuito sin Publicidad | ✅ Done | 100% (12/12 Done — CORE-490, CORE-491, CORE-492, CORE-493, CORE-494, CORE-495, CORE-496, CORE-497, CORE-498, CORE-499, CORE-500, CORE-501) |
| EPIC 72 | Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence | ✅ Completa | 100% (9/9 Done — CORE-511..519) |
| EPIC 73 | Comprehensive Security Hardening & Code Audit Remediation | ✅ Completa | 100% (12/12 Done — CORE-520..531) |

## EPIC 49 — Cognitive Loop

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-259 | feat | CloudProxyDriver: historial de mensajes Vec<ChatMessage> en lugar de String | ✅ Done | Crítica | Kernel Engineer |
| CORE-260 | feat | PCB: historial de mensajes + SessionHistoryCache | ✅ Done | Crítica | Kernel Engineer |
| CORE-261 | feat | CognitiveHAL: bucle ReAct interno — tool call → resultado → LLM | ✅ Done | Crítica | Kernel Engineer |
| CORE-262 | feat | AgentOrchestrator: inferencia LLM real en run_agent_loop | ✅ Done | Crítica | Kernel Engineer |
| CORE-263 | feat | Comunicación Bottom-Up: herramienta ask_user + estado WaitingUser | ✅ Done | Alta | Kernel Engineer |
| CORE-264 | fix | Dispatch automático al ProjectSupervisor tras spawn_agent del Chat Agent | ✅ Done | Crítica | Kernel Engineer |
| CORE-267 | fix | mark_rate_limited al recibir 429 en CloudProxyDriver | ✅ Done | Alta | Kernel Engineer |
| CORE-268 | feat | Kernel: emitir `AgentEvent` por WebSocket al tenant | ✅ Done | Crítica | Kernel Engineer |
| CORE-269 | feat | Shell: `AgentInbox` store + `AgentBadge` en nav | ✅ Done | Crítica | Shell Engineer |
| CORE-270 | feat | Shell: ruta `/chat/agent/:agent_id` + componente `AgentThread` | ✅ Done | Alta | Shell Engineer |
| CORE-271 | feat | Kernel: endpoint `AgentDirectMessage` para respuesta directa al supervisor | ✅ Done | Alta | Kernel Engineer |
| CORE-272 | feat | Kernel: herramienta `get_project_ledger` para el chat_agent | ✅ Done | Media | Kernel Engineer |
| CORE-273 | feat | ProjectLedger: registro de avance persistente por proyecto | ✅ Done | Alta | Kernel Engineer |
| CORE-274 | feat | WebSocket: evento `agent_event` en el protocolo existente | ✅ Done | Crítica — prerrequisito de CORE-268 | Kernel Engineer + Shell Engineer |
| CORE-275 | feat | Specialist: tools de filesystem (`read_file`, `write_file`, `list_files`) | ✅ Done | Crítica — desbloquea trabajo real de specialists | Kernel Engineer |
| CORE-276 | feat | Specialist: aprobación de paths externos por el usuario | ✅ Done | Alta | Kernel Engineer |
| CORE-277 | feat | Specialist: tool `web_search` | ✅ Done | Alta | Kernel Engineer |
| CORE-278 | feat + fix | Shell: TTS en modo texto + simplificar configuración de voz | ✅ Done | Alta | Shell Engineer |
| CORE-279 | fix | Kernel: WebSocket keepalive (ping cada 30s) | ✅ Done | Crítica | Kernel Engineer |
| CORE-280 | feat | Installer: Caddy HTTPS automático | ✅ Done | Alta | Kernel Engineer (modificación del installer) |
| CORE-282 | fix | chat_agent.md: eliminar instrucciones de token parser legacy | ✅ Done | Crítica | Kernel Engineer |
| CORE-283 | fix | chat_agent: honestidad cuando el supervisor no retorna datos | ✅ Done | Alta | Kernel Engineer (modificación de chat_agent.md) |
| CORE-284 | fix | Shell: botón de reply al supervisor — fix envío | ✅ Done | Alta | Shell Engineer |
| CORE-285 | feat | Installer: configuración obligatoria de modelo antes de arrancar | ✅ Done | Crítica | Kernel Engineer (installer) |
| CORE-287 | fix | Kernel: fix project_id usa scope en lugar de nombre | ✅ Done | Alta | Kernel Engineer |
| CORE-288 | fix | Kernel: fix síntesis de reportes hijos (loop infinito potencial) | ✅ Done | Alta | Kernel Engineer |
| CORE-289 | feat | Kernel: herramienta `get_agent_status` para el chat_agent | ✅ Done | Alta | Kernel Engineer |
| CORE-297 | fix | chat_agent.md: flujo automático de proyectos y delegación | ✅ Done | Crítica | Arquitecto IA |
| CORE-349 | fix | Encrypt L3 Swap Fragments in SQLCipher and Fix Vector Dimension Initialization | ✅ Done | Crítica | Kernel Engineer |
| CORE-352 | perf | Optimize VCM Git & Governance Context Assembly with Native `git2` and TTL Cache | ✅ Done | Alta | Kernel Engineer |

## EPIC 51 — Model Intelligence

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-290 | chore | `tools/update_models.py`: Script de sincronización de modelos y scores | ✅ Done | Alta | Arquitecto IA |
| CORE-291 | chore | `models.yaml`: Actualizar scores y costos con datos reales | ✅ Done | Alta | Arquitecto IA |
| CORE-292 | feat | Kernel: provider `ollama_cloud` — URL remota + allowlist SSRF | ✅ Done | Alta | Kernel Engineer |
| CORE-293 | feat | `models.yaml`: Agregar modelos Ollama Cloud | ✅ Done | Media | Arquitecto IA |
| CORE-294 | feat | Shell: CatalogViewer — columna Benchmark y badge Ollama Cloud | ✅ Done | Alta | Shell Engineer |
| CORE-296 | feat | Installer: puerto HTTP configurable + soporte entorno multi-servicio | ✅ Done | Crítica | DevOps Engineer |
| CORE-298 | feat | Kernel: CatalogSyncer actualiza modelos free de OpenRouter al registrar key | ✅ Done | Alta | Kernel Engineer |
| CORE-299 | feat | Kernel: soporte de `model_override` en WebSocket chat | ✅ Done | Crítica | Kernel Engineer |
| CORE-300 | feat | Shell: selector de modelo en el chat | ✅ Done | Crítica | Shell Engineer |
| CORE-301 | feat | CMR v2: scoring contextual + latencia real + fix peso fantasma | ✅ Done | Alta | Kernel Engineer |
| CORE-305 | feat | Kernel: Arquitectura de Ruteo Cognitivo Asimétrico (Local-First) | ✅ Done | Alta | Arquitecto IA + Kernel Engineer |
| CORE-319 | fix | Kernel: CMR Router hardening — sticky cache, señales del tracker y catálogo | ✅ Done | Crítica | Kernel Engineer |
| CORE-320 | feat | Kernel: CMR Scoring v3 — confiabilidad observada, tool-use degradado y pooling multi-key | ✅ Done | Alta | Kernel Engineer |
| CORE-322 | feat | Kernel: persistencia del ModelUsageTracker y endpoint /api/router/stats | ✅ Done | Alta | Kernel Engineer |
| CORE-323 | chore | Catálogo: curaduría de models.yaml (modelos retirados y IDs corregidos) | ✅ Done | Media | Arquitecto IA |
| CORE-324 | feat | Kernel: CMR scoring v3.1 — EWMA de latencia, half-open breaker y costo ponderado por tarea | ✅ Done | Media | Kernel Engineer |
| CORE-327 | feat | Kernel: conversation_id en el PCB + sticky cache por conversación | ✅ Done | Media | Kernel Engineer |
| CORE-328 | feat | Kernel: confiabilidad task-aware — outcomes por (modelo, tarea) | ✅ Done | Media | Kernel Engineer |
| CORE-331 | feat | Shell: Native Training Engine UI & Progress Stream | ✅ Done | Alta | UI/Shell Engineer + AI Architect |
| CORE-348 | fix | Update Gemini Catalog with Official 3.5/3.6 Flash Production IDs | ✅ Done | Alta | Kernel Engineer |

## EPIC 52 — Voice Quality

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-295 | fix | Voice: fix voz metálica (Mock fallback) + key admin como fallback TTS | ✅ Done | Crítica |  |
| CORE-295-p2 | fix | Shell: preservar stt_provider al guardar config de voz | ✅ Done | Alta | UI Engineer |
| CORE-302 | fix | Shell: mutear micrófono durante reproducción TTS (feedback loop) | ✅ Done | Crítica | Shell Engineer |
| CORE-304 | feat | Voice: Migrar Siren Protocol de WebSockets a WebRTC/WebTransport | ✅ Done | Alta | Kernel Engineer + Shell Engineer |

## EPIC 53 — Stabilization: Agent Loop, Observability & Infrastructure

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-213 | fix | Kernel: loguear error en key_pool.load() | ✅ Done | Media | Kernel Engineer |
| CORE-224 | chore | Limpiar directorios temporales | ✅ Done | Baja | Tavo |
| CORE-225 | chore | License field en Cargo.toml → MIT | ✅ Done | Alta | Kernel Engineer |
| CORE-245 | feat | Admin: toggle habilitar/deshabilitar provider sin eliminarlo | ✅ Done | Alta | Shell Engineer |
| CORE-246 | feat | Tenant: visualización de modelos disponibles por provider en tab Motor | ✅ Done | Alta | Shell Engineer |
| CORE-247 | feat | Historial de chat persistente: cargar al conectar y unificar entre IP y Cloudflare | ✅ Done | Crítica | Kernel + Shell |
| CORE-248 | feat | Chat: indicador de estado enriquecido (modelo, provider, error amigable) | ✅ Done | Crítica | Shell Engineer |
| CORE-249 | feat | Dashboard: reemplazar MOCK_TICKETS con Kanban real del tenant | ✅ Done | Alta | Shell Engineer |
| CORE-250 | feat | Dashboard: FinancialWidget con datos reales (API Cost) | ✅ Done | Media | Shell Engineer |
| CORE-251 | feat | Dashboard: Chronos widget honesto (sin eventos ficticios) | ✅ Done | Media | Shell Engineer |
| CORE-252 | feat | Dashboard: header con nombre real del tenant y estado del sistema real | ✅ Done | Alta | Shell Engineer |
| CORE-253 | fix | Kernel: SYS_CALL_PLUGIN con plugin no encontrado debe devolver error legible al usuario | ✅ Done | Crítica | Kernel Engineer |
| CORE-255 | fix | Installer: registro robusto del servicio Windows + opción de reparación | ✅ Done | Crítica | DevOps Engineer |
| CORE-256 | feat | Admin: panel de gestión del servicio del sistema (start/stop/restart/status) | ✅ Done | Alta | Shell + Kernel |
| CORE-257 | fix | Kernel: Tunnel Manager no debe reintentar si cloudflared no está instalado | ✅ Done | Media | Kernel Engineer |
| CORE-258 | feat | CLI: soporte multiplataforma (Windows + Linux) en ank-cli | ✅ Done | Alta | Kernel Engineer |
| CORE-265 | fix | ank-server: leer aegis.env antes de buscar variables de entorno | ✅ Done | Crítica | Kernel Engineer |
| CORE-266 | fix | ank-server: Windows Service Control Manager handshake | ✅ Done | Crítica | Kernel Engineer |
| CORE-281 | fix | Kernel: deduplicación de supervisores + project_name en system prompt | ✅ Done | Alta | Kernel Engineer |
| CORE-286 | fix | Kernel: timeout en run_agent_loop + cleanup de tasks zombies | ✅ Done | Alta | Kernel Engineer |
| CORE-303 | feat | Kernel: Defensive Cognitive Loops & Boundary Autocorrection | ✅ Done | Crítica | Kernel Engineer |
| CORE-306 | chore | Project: Consolidar Estabilización del Kernel y Congelamiento de Características Secundarias | ✅ Done | Alta | Tavo |
| CORE-314 | fix | Kernel/Shell: Deshabilitación de proveedores en KeyPool/UI no persiste | ✅ Done | Alta | Tavo + Kernel Engineer + Shell Engineer |
| CORE-315 | feat | Kernel/Shell: Exportar/importar configuración de llaves cifrada con contraseña | ✅ Done | Media | Kernel Engineer + UI Engineer |
| CORE-316 | fix | postcss >= 8.5.10 en shell/ui para mitigar XSS (GHSA-qx2v-qp2m-jg93) | ✅ Done | Alta | UI Engineer |
| CORE-317 | chore | Clippy fixes: simplificar lógicas booleanas, mut innecesarios y rangos | ✅ Done | Alta | Kernel Engineer |
| CORE-318 | chore | UX fixes: skeletons de telemetría y accesibilidad ARIA en DynamicModulePanel | ✅ Done | Alta | UI Engineer |
| CORE-321 | chore | App/Android: deshabilitar el file-watcher nativo de Gradle (crashes JVM en Windows) | ✅ Done | Alta | DevOps Engineer |
| CORE-325 | chore | Kernel: deduplicar el feed de señales del fallback walk en chal/mod.rs | ✅ Done | Media | Kernel Engineer |
| CORE-326 | fix | Kernel: handshake SCM oportunista para ImagePath legacy sin --service | ✅ Done | Alta | Kernel Engineer |
| CORE-329 | fix | Installer: self-update atómico, canal stable funcional y versión de producto | ✅ Done | Crítica | DevOps Engineer |
| CORE-330 | feat | Kernel/Shell: Clear logs and history via UI button | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-346 | fix | Purge Physical Tenant Directory & L3 Swap on Delete | ✅ Done | Crítica | Kernel Engineer |
| CORE-347 | fix | Clear Local Messages State on Tenant Delete and User Authentication | ✅ Done | Alta | Shell Engineer |
| CORE-350 | fix | Enforce Tenant Isolation, Secret Redaction, and Tool Use v2 in Fine-Tuning Dataset | ✅ Done | Crítica | Kernel Engineer |
| CORE-353 | perf | gRPC Channel Pool for Microkernel Domain Modules | ✅ Done | Alta | Kernel Engineer |
| CORE-354 | feat | Real Ollama Modelfile Export and Model Registration in TrainingManager | ✅ Done | Alta | Kernel Engineer |

## EPIC 54 — Aegis Connect: Persistent WebSocket Tunneling

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-307 | feat | Relay server WebSocket tunnel protocol | ✅ Done | Alta | DevOps / Infra |
| CORE-308 | feat | Client agent integration & heartbeat | ✅ Done | Alta | Kernel Engineer |
| CORE-309 | feat | Shell: Connect status widget & Orion ID linking | ✅ Done | Alta | Shell Engineer |

## Otras Características Consolidadas

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-148 | fix | Fix: System prompt — conversación natural, sin respuestas robóticas | ✅ Done | Alta | Kernel Engineer |
| CORE-149 | feat | Feat: Neuronal Memory (L3) & Semantic Retrieval | ✅ Done | Crítica | Kernel Engineer |
| CORE-150 | feat | Feat: Sandbox de Scripts (Maker Capability) | ✅ Done | Alta | Kernel Engineer |
| CORE-151 | feat | Feat: Integración de Contexto de Proyecto (Git/VCM) | ✅ Done | Alta | Kernel Engineer |
| CORE-152 | feat | Feat: Plugins de Dominios (Ledger & Chronos) | ✅ Done | Media | Kernel Engineer |
| CORE-153 | feat | Feat: Dashboard Dinámico & Kanban UI | ✅ Done | Alta | UI Engineer |
| CORE-154 | feat | Feat: Orquestación de Sub-Agentes Especializados | ✅ Done | Baja | Kernel Engineer |
| CORE-155 | feat | feat: AgentNode, AgentRole y AgentState — Tipos Base del Sistema Multiagente | ✅ Done | Crítica | Kernel Engineer |
| CORE-156 | feat | feat: AgentTree — Estructura en Memoria y Operaciones | ✅ Done | Crítica | Kernel Engineer |
| CORE-157 | feat | feat: AgentMessage — Protocolo de Comunicación Inter-Agente | ✅ Done | Crítica | Kernel Engineer |
| CORE-158 | feat | feat: AgentOrchestrator — Ciclo de Vida y Coordinación | ✅ Done | Crítica | Kernel Engineer |
| CORE-159 | feat | feat: ProjectRegistry — Gestión de Proyectos y Supervisores Raíz | ✅ Done | Alta | Kernel Engineer |
| CORE-160 | feat | feat: PCB Extension — Campo agent_id en ProcessControlBlock | ✅ Done | Alta | Kernel Engineer |
| CORE-161 | feat | feat: DagNode Extension — Campo agent_id en DagNode | ✅ Done | Alta | Kernel Engineer |
| CORE-162 | feat | feat: SYS_AGENT_SPAWN — Spawn Dinámico de Agentes desde Syscall | ✅ Done | Alta | Kernel Engineer |
| CORE-163 | feat | feat: HTTP Routes /api/agents/* — Árbol de Agentes y Estado | ✅ Done | Media | Kernel Engineer |
| CORE-164 | feat | feat: AgentTreeView + AgentCard — Visualización del Árbol en Shell | ✅ Done | Media | Shell Engineer |
| CORE-165 | feat | feat: Model-per-Agent — Integración CMR con TaskType por AgentNode | ✅ Done | Alta | Kernel Engineer |
| CORE-166 | feat | feat: Agent Tree Widget — Visualización del Árbol de Agentes en Dashboard del Tenant | ✅ Done | Alta | Shell Engineer |
| CORE-167 | feat | feat: workspace_config — Tabla SQLCipher y Endpoint de Configuración | ✅ Done | Crítica (fundacional de la épica) | Kernel Engineer |
| CORE-168 | feat | feat: TerminalExecutor — Ejecución de Comandos con Streaming | ✅ Done | Crítica | Kernel Engineer |
| CORE-169 | feat | feat: SYS_EXEC — Syscall de Terminal para Agentes | ✅ Done | Alta | Kernel Engineer |
| CORE-170 | feat | feat: FileSystemBridge — Endpoints /api/fs/tree y /api/fs/file | ✅ Done | Alta | Kernel Engineer |
| CORE-171 | feat | feat: GitHubBridge — Identidad del Bot, Branch, Commit, Push y PR | ✅ Done | Crítica | Kernel Engineer |
| CORE-172 | feat | feat: SYS_GIT_* — Syscalls Git para Agentes | ✅ Done | Alta | Kernel Engineer |
| CORE-173 | feat | feat: PR Manager — Ciclo de Vida de PRs con Polling de CI | ✅ Done | Crítica | Kernel Engineer |
| CORE-174 | feat | feat: Auto-fix CI — Proceso Cognitivo Disparado por Fallo de CI | ✅ Done | Alta | Kernel Engineer |
| CORE-175 | feat | feat: Eventos WebSocket — terminal_output, pr_update, pr_merged, git_push, ci_fix_attempt | ✅ Done | Crítica | Kernel Engineer |
| CORE-176 | feat | feat: TerminalPanel — UI de Terminal en Dashboard del Tenant | ✅ Done | Alta | Shell Engineer |
| CORE-177 | feat | feat: CodeViewer — Árbol de Archivos y Contenido en Dashboard | ✅ Done | Alta | Shell Engineer |
| CORE-178 | feat | feat: GitTimeline — Branches, Commits y Estado de CI en Dashboard | ✅ Done | Alta | Shell Engineer |
| CORE-179 | feat | feat: PRManager UI — Lista de PRs con Controles Auto/Manual | ✅ Done | Alta | Shell Engineer |
| CORE-180 | feat | feat: WorkspaceSettings — Configuración de Token, Repo y Opciones | ✅ Done | Alta | Shell Engineer |
| CORE-181 | fix | fix: MakerExecutor — Boa Engine context sin top-level return ni CommonJS | ✅ Done | Alta | Kernel Engineer |
| CORE-182 | fix | fix: TTS ausente en modo local — invocar voiceService.speak en WebSocket onDone | ✅ Done | Alta | Shell Engineer |
| CORE-183 | feat | feat: Input Mode Selector — Texto / Audio / Conversación en shell web | ✅ Done | Alta | Shell Engineer |
| CORE-184 | fix | fix: modo conversación — sirenWs persistente + TTS loop sin botón | ✅ Done | Crítica | Shell Engineer |
| CORE-185 | feat | feat: TTS pipeline en WebSocket Siren — sintetizar respuesta y enviar chunks al frontend | ✅ Done | Crítica | Kernel Engineer |
| CORE-186 | feat | feat: TTS engine local con espeak-ng — sintetizar voz sin API key | ✅ Done | Crítica | Kernel Engineer |
| CORE-187 | feat | feat: Wake Word Detection — activación por voz "Aegis" sin botón | ✅ Done | Media | Kernel Engineer (backend) + Shell Engineer (frontend) |
| CORE-188 | fix | fix: Onboarding extrae nombre completo literal en lugar de solo el nombre | ✅ Done | Alta | Kernel Engineer |
| CORE-189 | fix | fix: Enclave se reinicializa cada 126 segundos — session keep-alive abre conexión SQLCipher innecesariamente | ✅ Done | Alta | Kernel Engineer |
| CORE-202 | feat | feat: AgentActivityPanel — indicador colapsable en ChatTerminal | ✅ Done | Alta | Shell Engineer |
| CORE-203 | feat | feat: AgentTreeView + ProjectList — panel en Dashboard | ✅ Done | Media | Shell Engineer |
| CORE-204 | feat | feat: useAegisStore — agentTree state + connectAgentStream | ✅ Done | Alta | Shell Engineer |
| CORE-209 | fix | fix(ank-http): montar /ws/agents y agregar GET /api/agents/projects en router | ✅ Done | Crítica | Kernel Engineer |
| CORE-210 | fix | fix(chat_agent): declarar ausencia de contexto cuando no hay proyecto activo | ✅ Done | Alta | Kernel Engineer |
| CORE-211 | fix | fix(shell): manejo graceful de errores en fetchActiveProjects y connectAgentStream | ✅ Done | Alta | Shell Engineer |
| CORE-212 | fix | fix(shell): provider gemini en KeyManager y visibilidad de modelos en CatalogViewer | ✅ Done | Crítica | Shell Engineer |
| CORE-226 | fix | fix(ank-core): Chat Agent usa SYSTEM_PROMPT_MASTER genérico en lugar de chat_agent.md | ✅ Done | Crítica | Kernel Engineer |
| CORE-227 | fix | fix(ank-core): SPAWN_INSTRUCTIONS usa sintaxis obsoleta — divergencia con parser | ✅ Done | Crítica | Kernel Engineer |
| CORE-228 | fix | fix(ank-server): SyscallExecutor se crea sin AgentOrchestrator — SYS_AGENT_SPAWN siempre falla | ✅ Done | Crítica | Kernel Engineer |
| CORE-229 | fix | fix(installer): agents config no se despliega en producción | ✅ Done | Alta | DevOps Engineer |
| CORE-230 | fix | fix(shell): Dashboard crashea al montar y dispara AegisErrorBoundary ("Session Error") | ✅ Done | Crítica | Shell Engineer |
| CORE-231 | fix | fix(shell): Micrófono falla silenciosamente en HTTP — falta feedback al usuario | ✅ Done | Crítica | Shell Engineer |
| CORE-232 | fix | fix(shell): IP vs Cloudflare producen chats separados — misma sesión, contexto diferente | ✅ Done | Alta | Shell Engineer |
| CORE-233 | feat (refactor UX) | feat(shell+kernel): Settings del tenant — simplificar y unificar configuración | ✅ Done | Alta | Shell Engineer |
| CORE-234 | feat | feat(ank-core): AgentOrchestrator — migrar de token parsing a tool use dispatch | ✅ Done | Alta | Kernel Engineer |
| CORE-235 | feat | feat(ank-core): SyscallExecutor — mapear tool call results a AgentMessage internos | ✅ Done | Alta | Kernel Engineer |
| CORE-236 | feat | feat(ank-core): ToolRegistry — definición de herramientas + schema por proveedor | ✅ Done | Alta | Kernel Engineer |
| CORE-237 | feat | feat(ank-core): Ollama fallback — detección de tool use support + modo degradado | ✅ Done | Alta | Kernel Engineer |
| CORE-238 | feat | docs: Agent files + PROTOCOL.md — reescritura post tool use | ✅ Done | Alta | Kernel Engineer |
| CORE-239 | fix | fix(ank-core): CognitiveRouter — model_id con prefijo provoca 404 en APIs directas (Groq, Anthropic, etc.) | ✅ Done | Crítica | Kernel Engineer |
| CORE-240 | feat | fix(ank-core): conectar ToolRegistry → CloudProxyDriver → API request | ✅ Done | Alta | Kernel Engineer |
| CORE-241 | feat | fix(ank-core): filtrar __TOOL_CALL__ del output antes de enviarlo al frontend | ✅ Done | Alta | Kernel Engineer |
| CORE-242 | fix | fix(ank-core): eliminar MAKER_INSTRUCTIONS del prompt del Chat Agent | ✅ Done | Alta | Kernel Engineer |
| CORE-243 | feat | fix(ank-core): SyscallExecutor permite spawn desde Chat Agent (PCB sin agent_id) | ✅ Done | Alta | Kernel Engineer |
| CORE-244 | fix | HAL Runner: enviar StatusUpdate al event_broker en el path de error | ✅ Done | Crítica | Kernel Engineer |
| CORE-342 | feat | Modularización de NixOS Flake & Configuración de Entrega Dual (Server vs. Kiosk) | ✅ Done | Alta | DevOps Engineer |
| CORE-343 | feat | Kernel Syscall & Tool: Telemetría de Hardware Nativa (`SYS_HW_TELEMETRY`) | ✅ Done | Alta | Kernel Engineer |
| CORE-344 | feat | Kernel Syscall & Tool: Control de Audio PipeWire (`SYS_AUDIO_CONTROL`) | ✅ Done | Alta | Kernel Engineer |
| CORE-345 | docs | Guía de Compilación de Imagen ISO de NixOS y Despliegue Bare-Metal | ✅ Done | Alta | DevOps Engineer |
| CORE-351 | fix | Create Missing `profile-server.nix` for Headless NixOS Flake | ✅ Done | Alta | DevOps Engineer |
| CORE-355 | refactor | Modularización de `syscalls/mod.rs` en `parser.rs` y `oauth_integrations.rs` | ✅ Done | Media | Kernel Engineer |
| CORE-356 | refactor | Modularización y Deduplicación de `router_api.rs` | ✅ Done | Media | Kernel Engineer |
| CORE-357 | fix | Fix WebSocket Real-Time Token Streaming and Evict Completed PIDs from `event_broker` | ✅ Done | Crítica | Kernel Engineer |
| CORE-358 | fix | Enforce `CitadelAuthenticated` Verification and Multi-Tenant Agent/Persona Isolation | ✅ Done | Crítica | Kernel Engineer |
| CORE-359 | fix | Sandbox Tenant `project_root`, Add Default Workspace Fallback, and Prune RateLimiter/Onboarding State | ✅ Done | Alta | Kernel Engineer |
| CORE-360 | fix | Multi-Tenant Key Scoping in KeyPool, Agent Tenant Propagation, and Sticky Cache Key Health Validation | ✅ Done | Crítica | Kernel Engineer |
| CORE-361 | feat | Native Provider Endpoints, Universal OpenRouter Hub Fallback, and Base URL Normalization in CognitiveRouter | ✅ Done | Alta | Kernel Engineer |
| CORE-362 | fix | Accurate Per-Model Cooldowns, Key-Specific Fallback Rate-Limiting, and Complete CatalogSyncer Registration | ✅ Done | Alta | Kernel Engineer |
| CORE-363 | fix | Harden WASM & JS Maker Sandboxes: StoreLimits, SSRF Redirect/IPv6 Guard, Tainted Enforcement, and Path Traversal Fixes | ✅ Done | Crítica | Kernel Engineer |
| CORE-364 | fix | Harden ank-mcp Client Protocol Handshake, Long-Lived SSE Timeouts, Safe Env Isolation, and Server Bootstrap | ✅ Done | Alta | Kernel Engineer |
| CORE-365 | fix | Complete aegis-supervisor Windows Service Lifecycle, Bounded Health Checks, Secret Safety, and Process Reaping | ✅ Done | Alta | Kernel Engineer |
| CORE-366 | fix | Harden aegis-connect-relay & TunnelClient: Token Binding, Reconnect Race Fix, Bounded Queues, Query Preservation, and WSS TLS | ✅ Done | Crítica | Kernel Engineer |
| CORE-367 | fix | Harden Siren WebRTC/WS & Voice API: Citadel Auth & IDOR Protection, Secret Masking, PeerConnection Cleanup, and Opus Sample-Rate Fidelity | ✅ Done | Crítica | Kernel Engineer |
| CORE-368 | fix | Harden ank-cli & WS/System Endpoints: Citadel gRPC Headers, Authenticated Agent/Train WS Handshakes, and Connection Info Guard | ✅ Done | Crítica | Kernel Engineer |
| CORE-369 | fix | Harden Shell UI: Chat Auto-Reconnect, Logout State Purge, Agent/Train WS Protocol Alignment, Siren STT Recovery, and Audio Safety | ✅ Done | Crítica | Shell Engineer |
| CORE-370 | fix | Harden ank-server gRPC: Mandatory Setup Token & Hashing, Process Auth/IDOR Guard, Loopback Default Bind, Live Telemetry, and Full Tenant Purge | ✅ Done | Crítica | Kernel Engineer |
| CORE-371 | fix | Harden Bootstrap Setup & Cognitive Engine Auth, Purge Tenant Keys on Delete, and Clean Tracked Test Databases | ✅ Done | Crítica | Kernel Engineer + Shell Engineer |
| CORE-375-p5 | feat | Catálogo 2026 Embebido en `models.yaml` (Fase 5 — Alias Histórico de Commit `CORE-375`) | ✅ Done | Alta | Kernel Engineer |
| CORE-376-p5 | feat | Soporte Nativo de Tool Calling / Function Calling en Router Cognitivo (Fase 5) | ✅ Done | Alta | Kernel Engineer |
| CORE-377-p5 | feat | Integración del Protocolo MCP (Model Context Protocol) (Fase 5) | ✅ Done | Alta | Kernel Engineer |
| CORE-378-p5 | feat | Motor de Memoria Semántica y RAG Local Embebido (Fase 5) | ✅ Done | Media | Kernel Engineer |
| CORE-379-p5 | feat | Modernización de Interfaz Web (UI/UX) y Generative Artifacts (Fase 5) | ✅ Done | Media | Shell Engineer |
| CORE-505 | test | Login E2E real contra el relay usando node_id | ✅ Done | Alta | QA / DevOps |
| CORE-506 | test | Persistencia real en SQLite de offlineDb.ts en la app mobile | ✅ Done | Alta | App Developer |
| CORE-507 | test | Restore de memoria en app mobile desde backup legacy | ✅ Done | Alta | App Developer |
| CORE-508 | test | E2E de chat validando contenido de respuesta | ✅ Done | Alta | QA / DevOps |
| CORE-509 | chore | Medición de tiempos de compilación y ajuste de split-debuginfo | ✅ Done | Media | Kernel Engineer |
| CORE-510 | feat | Manejo de HTTPS fuera de loopback | ✅ Done | Media | Kernel Engineer |

## EPIC 55 — Mobile App (Orion ID & Web Redirection)

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-310 | fix | Fix TypeScript Icon type compiler error (Spotify icon) | ✅ Done | Alta | UI Engineer |
| CORE-311 | feat | Orion ID login tab and automatic domain resolution | ✅ Done | Alta | App Developer |
| CORE-312 | feat | connected-accounts Web redirect button via expo-web-browser | ✅ Done | Alta | App Developer |

## EPIC 56 — Public MVP / Thesis Validation

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-332 | docs | B1 — Asset de prueba: Grabación de video demostrativo/GIF interactivo | ✅ Done | Alta | UI/Shell Engineer + AI Architect |
| CORE-333 | chore | B2 — Benchmarks: Publicación de resultados reales y reproducibles de PinchBench | ✅ Done | Alta | Arquitecto IA |
| CORE-334 | docs | B3 — Credibilidad: Incorporación de diagramas e insignias de tests en README | ✅ Done | Alta | Kernel Engineer |
| CORE-335 | docs | B4 — Honestidad de alcance: Clarificación de características en desarrollo | ✅ Done | Alta | Arquitecto IA |
| CORE-336 | chore | B5 — On-ramp: Instalador robusto, releases taggeadas y verificación SHA256 | ✅ Done | Alta | DevOps Engineer |
| CORE-337 | feat | B6 — Citadel: Generación de firmas ed25519 automáticas al arranque local (keygen) | ✅ Done | Crítica | Kernel Engineer |
| CORE-338 | docs | B8 — Transparencia: Publicación de notas honestas de dogfooding y uso diario | ✅ Done | Media | Arquitecto IA |
| CORE-339 | fix | Instalador Windows: CLI roto en PowerShell 5.1, canal de update divergente y docs de CLI desactualizadas | ✅ Done | Crítica | DevOps Engineer |
| CORE-340 | fix | Windows: `aegis update` canal stable descargaba de un tag "latest" inexistente (404) | ✅ Done | Alta | DevOps Engineer |
| CORE-341 | fix | Release pipeline: build Windows roto por CMake 4.x y fallos de plataforma silenciados | ✅ Done | Crítica | DevOps Engineer |

## EPIC 58 — Personal Assistant Experience, Zero-Friction UX & Community Onboarding

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-372 | feat | Agent Sandbox & Personal Assistant Simulator (`tools/agent_sandbox/`) | ✅ Done | Crítica | Arquitecto IA |
| CORE-373 | fix | Kernel Multi-Agent Auto-Dispatch & Direct Supervisor Execution (`ank-core`) | ✅ Done | Crítica | Kernel Engineer |
| CORE-374 | chore | Limpieza de Raíz del Repositorio y Actualización de `.gitignore` | ✅ Done | Alta | DevOps Engineer |
| CORE-375 | feat | Kernel Personal Assistant Tools (`log_expense_or_entry`, `query_ledger`, `remember_fact`, `manage_reminder`) en `ank-core` | ✅ Done | Crítica | Kernel Engineer |
| CORE-376 | feat | Chronos Real Conversation Consolidation en `ank-core/src/chronos` | ✅ Done | Alta | Kernel Engineer |
| CORE-377 | feat | Zero-Friction Personal Onboarding Wizard (1-Step Local Setup) en `shell/ui` y `ank-http` | ✅ Done | Crítica | Shell Engineer + Kernel Engineer |
| CORE-378 | fix | Persistencia de Sesión tras Recarga (`F5`) en `shell/ui/src/App.tsx` | ✅ Done | Alta | Shell Engineer |
| CORE-379 | feat | Humanización de Interfaz Web y Panel de Vida Personal (Memoria, Gastos y Tareas en Segundo Plano) en `shell/ui` | ✅ Done | Alta | Shell Engineer |
| CORE-380 | docs | Rediseño de `README.md` y `README.es.md` con Enfoque de Asistente Personal y Casos de Uso | ✅ Done | Crítica | Arquitecto IA |
| CORE-381 | docs | Guía de Colaboración Rápida con Agent Sandbox y `Good First Issues` en `CONTRIBUTING.md` | ✅ Done | Alta | Arquitecto IA |

## EPIC 59 — Antigravity SDK Delegation, Bidirectional IDE Bridge & Natural Voice/Identity Studio

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-382 | feat | Motor de Voz Natural (Femenina/Masculina), Simplificación de Audio en Chat y Estudio de Avatar/Identidad (`shell/ui`) | ✅ Done | Crítica | Shell Engineer |
| CORE-383 | feat | Python Worker Daemon para `google-antigravity` SDK con Streaming de Thoughts y Tool Calls (`tools/antigravity_bridge/`) | ✅ Done | Crítica | AI Architect / Python Engineer |
| CORE-384 | feat | Integración de `AntigravityRunner` en `AgentOrchestrator` para Delegación de Subagentes sin Consumo de API Externa (`ank-core`) | ✅ Done | Crítica | Kernel Engineer |
| CORE-385 | feat | Puente Bidireccional con Antigravity IDE vía Lifecycle Hooks (`Stop`/`PreInvocation`) y Endpoints `/api/antigravity/*` (`ank-http`) | ✅ Done | Alta | Kernel Engineer |
| CORE-386 | feat | Panel de Control de Integración Antigravity SDK y Monitoreo en Vivo en `shell/ui` | ✅ Done | Alta | Shell Engineer |

## EPIC 60 — Real-World Channels (WhatsApp & Google Calendar), Chat UX & ReAct Resilience

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-387 | feat | Observabilidad Proveedor/Modelo Activo, Tools de Proveedores/Módulos y Tablas GFM en Chat (`ank-core`, `shell/ui`) | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-388 | feat | Launcher Web Aislado para Sandbox (`:8090`) y Scripts de Actualización Windows (`tools/agent_sandbox/`, raíz) | ✅ Done | Alta | DevOps Engineer |
| CORE-389 | feat | CRUD Completo de Recordatorios e Historial de Chat Infinito con Limpieza Visual (`ank-core`, `ank-http`, `shell/ui`) | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-390 | feat | Integración Google Calendar y Google OAuth PKCE S256 Compartible (`ank-core/oauth`, `ank-http`, `shell/ui`) | ✅ Done | Crítica | Kernel Engineer + Shell Engineer |
| CORE-391 | feat | Conector WhatsApp QR Multi-Tenant con Anti-Spam, Confirmación y Directorio/Alias Inteligente (`tools/whatsapp_bridge/`, `ank-core/whatsapp`, `ank-http`, `shell/ui`) | ✅ Done | Crítica | Kernel Engineer + Shell Engineer + AI Architect |
| CORE-392 | fix | Failover Dinámico Multi-Proveedor en Bucle ReAct, Streaming SSE UTF-8 Seguro y Recuperación Post-Tool (`ank-core/chal`, `ank-core/router`) | ✅ Done | Crítica | Kernel Engineer |
| CORE-393 | docs | Sincronización de Documentación, Changelog, Arquitectura, Sidecar Docs y Gobernanza (`docs`, `governance/`) | ✅ Done | Alta | Arquitecto IA |

## EPIC 61 — Sandbox Promotion, Security Hardening & SRE Maturation

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-394 | feat | Promoción de Mejoras del Sandbox al Código General (Creator Studio, Hub de Módulos, Respuestas con Descargas y Textarea Autoajustable) | ✅ Done | Crítica | Kernel Engineer + Shell Engineer |
| CORE-395 | fix | CI Verde — Reparar `cargo clippy`, `cargo fmt` y ESLint en `shell/ui` | ✅ Done | Crítica | Kernel Engineer + Shell Engineer |
| CORE-396 | chore | Higiene Git y Gobernanza — Limpieza de Worktrees Huérfanos, Reconciliación de IDs `CORE-375..379` y Rama Limpia hacia `main` | ✅ Done | Alta | DevOps Engineer |
| CORE-397 | feat | Paridad Sandbox → Producción en Instaladores, Updates y `ide_hook.py` | ✅ Done | Crítica | DevOps Engineer |
| CORE-398 | fix | Hardening HTTP/WS — CORS, `is_direct_local_cli_probe`, `quick_personal_setup` y Auth Pre-Upgrade en WebSockets | ✅ Done | Crítica | Kernel Engineer |
| CORE-399 | fix | Integridad `TenantDB` y Symlink Jail (`safe_resolve` en `ReadFile`, `ScribeManager` y `fs.rs`) | ✅ Done | Crítica | Kernel Engineer |
| CORE-400 | fix | Aislamiento Multi-Tenant y SSRF (`agents.rs`, `chal/mod.rs`, `antigravity_bridge`, `vcm/mod.rs`, `video_api`, `engine.rs`, `admin.rs`) | ✅ Done | Crítica | Kernel Engineer |
| CORE-401 | fix | Supply Chain y Secretos (`runtime_deps.rs`, `whatsapp_bridge`, permisos `0600`, `deny.toml`) | ✅ Done | Alta | Kernel Engineer + DevOps Engineer |
| CORE-402 | perf | Tokens de Sesión Citadel, Argon2id en `spawn_blocking` y Pool LRU de `TenantDB` (ADR-034) | ✅ Done | Alta | Kernel Engineer |
| CORE-403 | fix | Estabilidad y Límites SRE (`video_api`, logs acotados, graceful shutdown, `env::set_var` y `AntigravityRunner`) | ✅ Done | Alta | Kernel Engineer |
| CORE-404 | perf | Optimización Frontend (`shell/ui`: selectores `useAegisStore`, `React.lazy()`, optimización de SVGs y `apiClient.ts`) | ✅ Done | Media | Shell Engineer |
| CORE-405 | refactor | Modularización de God Files (`chal/mod.rs`, `useAegisStore.ts`, `ModulesAppHub.tsx`, `VideoStudioPanel.tsx`, scripts Python externos) | ✅ Done | Media | Kernel Engineer + Shell Engineer |
| CORE-406 | chore | Tests UI (Vitest), CI Extendido (`app/`, bridges, `update.ps1`, `sync_tickets_master.py`) y Actualización/Protección de OpenAPI (`/api/docs`) | ✅ Done | Media | Shell Engineer + DevOps Engineer |
| CORE-473 | feat | Cabeceras de seguridad en la UI servida por ank-http | ✅ Done | Alta | Kernel Engineer |

## EPIC 62 — Cognitive Efficiency, Adaptive Intelligence & 2026 Model Matrix

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-407 | chore | Higiene del Repo, Modularización Focalizada (`router/scoring.rs`, `chal/context_builder.rs`) y Mapa de Arquitectura | ✅ Done | Alta | Kernel Engineer |
| CORE-408 | perf | Dynamic Tool Gating, Prompt Cache-First, Deduplicación de `chat_agent.md` y Memoria Selectiva | ✅ Done | Crítica | Kernel Engineer + AI Architect |
| CORE-409 | feat | CMR v4 — Complejidad Adaptativa de Chat (`Quick`/`Standard`/`DeepReasoning`), `benchmark_pct` y `max_tokens` para Razonadores | ✅ Done | Crítica | Kernel Engineer + AI Architect |
| CORE-410 | feat | Catálogo Curado 2026 (`models.yaml`), `update_models.py` y Presets Recomendados en UI/Sandbox | ✅ Done | Alta | AI Architect + Shell Engineer |
| CORE-411 | test | Suite de Regresión de Tokens/Inteligencia, Documentación PinchBench/README y Verificación SRE Completa | ✅ Done | Alta | Kernel Engineer + Shell Engineer |

## EPIC 63 — Hands-Free Voice Biometrics, Dynamic Wake-Word & Native Assistant

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-412 | feat | Biometría Vocal Multi-Perfil v2, Groq Whisper Zero-Config y Endpoint `/api/siren/utterance` | ✅ Done | Crítica | Kernel Engineer + AI Architect |
| CORE-413 | feat | VAD Natural Tolerante a Respiración (`smartVadRecorder`) y Estudio de Voces/Wake-Word en `shell/ui` | ✅ Done | Crítica | Shell Engineer |
| CORE-414 | feat | Demonio de Voz de Escritorio Siempre Activo con Navegador Cerrado (`tools/desktop_voice/`) | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-415 | feat | App Android como Asistente Digital Predeterminado (`ROLE_ASSISTANT`) + `ForegroundService` de Escucha Continua | ✅ Done | Crítica | Shell Engineer |
| CORE-416 | test | Suite de Pruebas de Biometría/Wake-Word/Daemon, Documentación Android Studio/PC y Sincronización SRE | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-417 | feat | Builder Automático Android APK en CI, Auto-Updater In-App (SHA-256) y QR de Descarga en Web | ✅ Done | Alta | DevOps Engineer + Shell Engineer |

## EPIC 64 — Directorio de Personas y Memoria Relacional

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-420 | feat | Directorio de Personas Unificado (registro único, lookup por vínculo y campos tipados) | 🚧 In Progress | Alta | Kernel Engineer + Shell Engineer + AI Architect |

## EPIC 65 — Cierre de QA del Sandbox y App Móvil

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-421 | fix | Historial de chat completo en el bucle conversacional (QA-1) | 🚧 In Progress | Alta | Kernel Engineer |
| CORE-422 | fix | Fallback con capacidad de herramientas tras HTTP 429 (QA-2) | 🚧 In Progress | Alta | Kernel Engineer + AI Architect |
| CORE-423 | feat | Atajo kernel de agradecimientos sin consumo de tokens (QA-5) | 🚧 In Progress | Media | Kernel Engineer + Shell Engineer |
| CORE-424 | fix | Acceso remoto real desde la app / Aegis Connect (QA-10) | ✅ Done | Alta | Kernel Engineer + Shell Engineer + DevOps |
| CORE-425 | fix | APK Android con HTTP claro habilitado y errores de login accionables (QA-13) | 🚧 In Progress | Crítica | Shell Engineer + DevOps |
| CORE-426 | chore | Regla de Firewall de Windows para el sandbox LAN (QA-11) | 🚧 In Progress | Alta | DevOps + Usuario (aprobación UAC) |
| CORE-427 | fix | Cierre de QA en vivo del sandbox — prompt, owner keys, agradecimientos y accesos de cuenta/app (QA-3, QA-4, QA-6, QA-7, QA-8, QA-9) | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-428 | chore | Blindar `.gitignore` contra datos sensibles del sandbox y QA | ✅ Done | Alta | DevOps |
| CORE-429 | fix | Reparar CI de UI (Node 22 y mocks deterministas de TTS neural) | ✅ Done | Alta | Shell Engineer + DevOps |
| CORE-430 | feat | Backup y restore de la memoria del sandbox | 🚧 In Progress | Media | Sandbox Engineer + DevOps |
| CORE-431 | fix | El botón de detener micrófono se auto-reinicia en la UI | 🚧 In Progress | Alta | Shell Engineer + Kernel Engineer |
| CORE-433 | feat | Vista de calendario / agenda para recordatorios | 🚧 In Progress | Media | Shell Engineer + Product Owner |
| CORE-474 | test | Cobertura de tests en flujos críticos y CI de app móvil | ✅ Done | Alta | Shell Engineer + Kernel Engineer |
| CORE-476 | chore | E2E mínimo del camino crítico en CI | ✅ Done | Alta | QA Engineer |

## EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-434 | fix | Pulido responsive móvil, accesibilidad e i18n en `LoginScreen` (QA-16, QA-17) | ✅ Done | Media | Shell Engineer |
| CORE-435 | fix | Resiliencia de supervisores: failover en `iteration >= 1`, fast-fail 503 en Antigravity SDK y cancelación de hijos (QA-20) | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-436 | feat | Inspección read-only de repositorios GitHub sin `git clone` intrusivo y límite de `role` en `spawn_agent` (QA-19) | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-437 | feat | OAuth unificado Web + App Móvil (PKCE) para Spotify y Google sin deadlocks (QA-18) | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-438 | feat | Catálogo 2026 con `supports_vision`, autodetección de tier Paid/Free y priorización de modelos conversacionales potentes (QA-21A) | ✅ Done | Alta | Kernel Engineer + AI Architect + Shell Engineer |
| CORE-439 | feat | Pipeline multimodal end-to-end para imágenes en Chat Web, App Móvil, WebSocket y CHAL (QA-21B) | ✅ Done | Alta | Kernel Engineer + Shell Engineer + AI Architect |

## EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-440 | feat | Modo 24/7 en `MasterEnclave`, esquema proactivo/bóveda en `TenantDB` y ejecutor REST determinístico de `Action Cards` | ✅ Done | Crítica | Kernel Engineer |
| CORE-441 | feat | `ChronosDaemon` v2 real en `ank-server`, *Server Tick* autónomo de recordatorios y cascada cognitiva de 3 niveles | ✅ Done | Crítica | Kernel Engineer + AI Architect |
| CORE-442 | feat | Enrutador multicanal (`Web/App`, `WhatsApp`, `Telegram` nativo) y entrega orgánica de la cola *"lo que estaba por decir"* | ✅ Done | Crítica | Kernel Engineer |
| CORE-443 | feat | UI de `Proactive Action Cards` de 1 clic, ajustes 24/7 + Telegram y migración de confirmaciones de WhatsApp | ✅ Done | Alta | Shell Engineer |
| CORE-444 | feat | Sensores en tiempo real: webhook inbound de WhatsApp Bridge, sync de Google Calendar + Gmail OAuth y *Morning Pulse* | ✅ Done | Alta | Kernel Engineer |
| CORE-445 | feat | App Android: `NotificationListenerService` nativo con *allowlist* anti-OTP y acciones rápidas hacia `ank-server` | ✅ Done | Media | Shell Engineer |
| CORE-446 | feat | Motor del Navegador Integrado (`ank-core::browser`) vía Chromium CDP, perfil persistente por tenant, Hard Gate e inyección ciega | ✅ Done | Crítica | Kernel Engineer |
| CORE-447 | feat | `BrowserSpecialist`, snapshots compactos de accesibilidad (`[ref=N]`) y vigilancias web 24/7 (`manage_web_watcher`) | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-448 | feat | UI del Navegador Integrado en *Split-Screen* junto al chat, miniatura en vivo, inspector y botón *Tomar control* | ✅ Done | Alta | Shell Engineer |
| CORE-449 | feat | Paneles Dinámicos declarativos creados por chat en Dashboard (unificado con `CORE-379-p5`) y suite QA E2E de EPIC 67 | ✅ Done | Media | Shell Engineer + Kernel Engineer |
| CORE-450 | fix | Endurecimiento de seguridad SSRF/file://, ejecución integral de Action Cards, poller 24/7 Telegram y multi-tab CDP | ✅ Done | Alta | Kernel Engineer + Shell Engineer |

## EPIC 68 — Modularización Quirúrgica y Salud del Código

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-451 | chore | Cierre administrativo de EPIC 66/67 y guardián automático de tamaño (`tools/check_file_sizes.py`) | ✅ Done | Alta | Arquitecto IA |
| CORE-452 | refactor | Partición por dominio de `enclave/mod.rs` (`5,843` LOC → submódulos `TenantDB`) | ✅ Done | Alta | Kernel Engineer |
| CORE-453 | refactor | Partición de `chal/tool_handlers.rs` (`3,514` LOC) y adelgazamiento de `chal/mod.rs` (`2,809` LOC) | ✅ Done | Alta | Kernel Engineer |
| CORE-454 | refactor | Limpieza de `router/mod.rs`, `agents/orchestrator.rs`, `video_studio/providers.rs` y ruptura de ciclos con `pcb.rs` | ✅ Done | Media | Kernel Engineer + AI Architect |
| CORE-455 | refactor | Modularización de rutas pesadas en `ank-http` (`siren_api`, `ws/chat`, `personal`, `oauth_api`) | ✅ Done | Alta | Kernel Engineer |
| CORE-456 | refactor | Modularización de componentes monolíticos en `shell/ui` (`SettingsPanel`, `VideoStudioPanel`, `ConnectedAccountsTab`, `ChatTerminal`) | ✅ Done | Media | Shell Engineer |
| CORE-475 | chore | Reducción del tiempo de compilación de Rust | ✅ Done | Alta | Kernel Engineer |
| CORE-478 | refactor | Dividir whatsapp/mod.rs en submodulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-479 | refactor | Dividir tool_registry.rs en submodulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-480 | refactor | Dividir key_pool.rs en submodulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-481 | refactor | Dividir video_studio/executor.rs en submodulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-482 | refactor | Dividir tools/agent_sandbox/sandbox.py en submódulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-483 | refactor | Dividir kernel/crates/ank-server/src/main.rs en submódulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-484 | refactor | Dividir kernel/crates/ank-core/src/router/module_runtime.rs en submódulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-485 | refactor | Dividir shell/ui/src/components/SirenConfigTab.tsx en componentes cohesivos | ✅ Done | Media | Frontend Engineer |
| CORE-486 | refactor | Dividir tools/whatsapp_bridge/index.mjs en módulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-487 | refactor | Dividir kernel/crates/ank-core/src/video_studio/store.rs en submódulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-488 | refactor | Dividir kernel/crates/ank-cli/src/main.rs en módulos cohesivos | ✅ Done | Media | Backend Engineer |
| CORE-502 | fix | Pulido de UX y accesibilidad del Radar en shell/ui | ✅ Done | Media | Frontend Engineer |
| CORE-504 | fix | Pulido visual y de accesibilidad general de la UI de Aegis en shell/ui | ✅ Done | Media | Frontend Engineer |

## EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-432 | feat | Publicación del relay público `wss://` en Hostinger VPS (Caddy + TLS), empaquetado CI y validación 4G/5G | ✅ Done | Crítica | DevOps + Kernel Engineer |
| CORE-460 | feat | Protocolo de Túnel v2: multiplexado WebSocket en `aegis-connect-relay` + `TunnelClient` y URL pública dinámica | ✅ Done | Crítica | Kernel Engineer |
| CORE-461 | feat | App móvil: pairing QR universal, política HTTPS/WSS estricta y perfil dual Remoto/LAN | ✅ Done | Alta | Shell Engineer |
| CORE-462 | feat | Canal push 24/7 zero-knowledge (`mobile_push`): `TenantDB`, `ProactiveOutboxRouter` y `/push/wake` FCM en el relay | ✅ Done | Crítica | Kernel Engineer |
| CORE-463 | feat | App Android: recepción push wake-up, descarga HTTPS de `Action Cards`, botones nativos y bandeja in-app | ✅ Done | Alta | Shell Engineer |
| CORE-464 | feat | OAuth móvil unificado sobre HTTPS: bounce stateless `/oauth/callback/:provider` en el relay + PKCE `ank-server` | ✅ Done | Alta | Kernel Engineer + Shell Engineer |
| CORE-465 | feat | App móvil offline-first (`expo-sqlite`): cola delta FIFO y sync incremental idempotente en `ank-http` | ✅ Done | Crítica | Shell Engineer + Kernel Engineer |
| CORE-466 | test | Suite QA E2E "Fuera de Casa", telemetría de túnel/sync, docs y reconciliación de `CORE-424`/`CORE-425` | 🚧 In Progress | Alta | Kernel Engineer + Shell Engineer + DevOps |
| CORE-467 | feat | Identificador global único de nodo (`node_id`) en Aegis Connect desacoplado del tenant local | ✅ Done | Alta | Kernel Engineer + Shell Engineer |

## EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-468 | fix | Endurecimiento del outbox proactivo: entrega verificable, canal propio WhatsApp, quiet hours fail-safe y drenaje de reintentos | ✅ Done | Crítica | Kernel Engineer |
| CORE-469 | feat | Dominio anticipatorio persistente: bus `proactive_signals`, `Opportunity`, planes compuestos ejecutables y `proactive_undo_log` | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-470 | feat | Motor anticipatorio híbrido (micro-debounce reactivo + Chronos), detector de *Open Loops* y worker Nivel 2 *Read-Only* con herramientas | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-471 | feat | Autonomía delegada (*Standing Orders* Nivel 3 con `Undo`), entrega escalonada (Ambiental / Contextual / Push) y aprendizaje de utilidad | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-472 | feat | Experiencia UI y Móvil "Radar de Aegis": tarjetas compuestas de 1 clic, timeline de auto-ejecuciones con `[Deshacer]` y *Standing Orders* | ✅ Done | Media | Shell Engineer + Kernel Engineer |
| CORE-477 | fix | N+1 del undo de Radar y observabilidad básica | ✅ Done | Alta | Backend Engineer |
| CORE-520 | security | Cross-Tenant Isolation & Global KeyPool Protection | ✅ Done | Crítica | Kernel Engineer |
| CORE-521 | security | Centralized tenant_id Validation & Path Traversal Defense | ✅ Done | Crítica | Kernel Engineer |
| CORE-522 | security | Command Injection, Subprocess Env Isolation & Zero-Panic Fixes | ✅ Done | Crítica | Kernel Engineer |
| CORE-523 | security | CI/CD Supply-Chain, Installer & Sandbox Hardening | ✅ Done | Crítica | DevSecOps / SRE |
| CORE-524 | security | Mobile APK Updater Fail-Closed Integrity & Android Hardening | ✅ Done | Crítica | Mobile Engineer |
| CORE-525 | security | Auth, OAuth, Relay & Secret Exposure Hardening | ✅ Done | Alta | Kernel Engineer |
| CORE-526 | security | Voice Biometrics Gate Consistency & Siren Hardening | ✅ Done | Alta | Kernel Engineer |
| CORE-527 | security | Frontend Web Security (shell/ui) | ✅ Done | Alta | Frontend Engineer |
| CORE-528 | security | SSRF, Lock-Across-Await & File Upload Hardening | ✅ Done | Alta | Kernel Engineer |
| CORE-529 | security | Multi-Tenant Isolation in Agents, Scheduler, DAG & Orchestrator | ✅ Done | Alta | Kernel Engineer |
| CORE-530 | security | Prompt Injection Mitigations, Rate-Limiting & Cryptographic Hygiene | ✅ Done | Media | Kernel Engineer |
| CORE-531 | chore | Infrastructure, Docker, Installers & Bridge Hardening | ✅ Done | Media | DevSecOps / SRE |

## EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-490 | feat | Política de ruteo híbrido local-cloud con fallback automático | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-491 | feat | Catálogo y sync de modelos locales/Ollama con metadata operativa | ✅ Done | Media | Kernel Engineer |
| CORE-492 | feat | BYOK de proveedores gratuitos por tenant (sin pool global) | ✅ Done | Media | Kernel Engineer + Shell Engineer |
| CORE-493 | feat | UX de modos de inferencia y degradación transparente | ✅ Done | Media | Shell Engineer |
| CORE-494 | feat | Compactación determinista de contexto y presupuesto real de tokens | ✅ Done | Alta | Kernel Engineer |
| CORE-495 | fix | Guardas anti-bucle y límites de ejecución del agent loop | ✅ Done | Alta | Kernel Engineer |
| CORE-496 | fix | Ejecutor de comandos unificado y seguro (sin shell interpolation) | ✅ Done | Crítica | Kernel Engineer |
| CORE-497 | test | Suite de evaluación de agentes para CI (calidad de coding) | ✅ Done | Alta | QA Engineer + Kernel Engineer |
| CORE-498 | fix | Contrato de capacidades de modelo/tool y cierre de fallback 429 | ✅ Done | Alta | Kernel Engineer + AI Architect |
| CORE-499 | fix | Redacción centralizada de secretos y hardening de configuración sensible | ✅ Done | Alta | Kernel Engineer |
| CORE-500 | feat | Aislamiento de agentes en worktrees con propiedad de archivos | ✅ Done | Media | Kernel Engineer |
| CORE-501 | chore | Reconciliación de docs/prompts/tickets de orquestación y runtime | ✅ Done | Media | AI Architect + Governance |

## EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-511 | feat | Per-Account KeyHealthMatrix, FailureClass & OpenRouter Tier Probing | ✅ Done | Alta | Kernel Engineer |
| CORE-512 | feat | Proactive x-ratelimit-* Header Parsing & Sliding-Window TPM Pre-Consumption | ✅ Done | Alta | Kernel Engineer |
| CORE-513 | feat | Multi-Iteration ReAct Failover & Failure-Class-Aware Provider Diversity | ✅ Done | Crítica | Kernel Engineer |
| CORE-514 | feat | Split connect/TTFT/stream_idle Timeouts & Real ttft_ewma_ms Telemetry | ✅ Done | Crítica | Kernel Engineer |
| CORE-515 | feat | Universal Free/Low-Cost API Providers (Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Direct) | ✅ Done | Alta | Kernel Engineer |
| CORE-516 | feat | Free-First Intelligent Banding, Prompt-Cache Continuity Bonus & FrugalGPT Escalation | ✅ Done | Alta | Kernel Engineer |
| CORE-517 | feat | Versioned Live Benchmark Feed (benchmarks_v3.json), Weekly GitHub Action & Bayesian Calibration | ✅ Done | Alta | Kernel Engineer |
| CORE-518 | feat | Universal Opt-In CliHarnessDriver (claude, opencode, freebuff, codex, gemini CLI) | ✅ Done | Media | Kernel Engineer |
| CORE-519 | feat | Router v3 Inspector API & Settings UI Panel | ✅ Done | Media | Kernel Engineer |

## EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation

*(No hay tickets registrados)*

## Governance & Tooling

| ID | Tipo | Título | Estado | Prioridad | Asignado a |
|---|---|---|---|---|---|
| CORE-313 | chore | Reconciliación completa de TICKETS_MASTER + script anti-drift | ✅ Done | Media | DevOps + Arquitecto IA |
| CORE-418 | feat | Sandbox Auto-Sync, Telemetría de Errores UI→Disco y Diagnóstico Integrado | ✅ Done | Alta | Kernel Engineer + Shell Engineer + DevOps |
| CORE-419 | feat | Cuenta Owner Unificada, Bootstrap Local Cero-Token, CHAL Guard y Cierre QA Sandbox | ✅ Done | Crítica | Kernel Engineer + Shell Engineer + DevOps |
| CORE-457 | fix | Installer: resolución real del canal stable y `latest` de GitHub | ✅ Done | Crítica | DevOps Engineer |
| CORE-458 | fix | Actualizar wasmtime 36.0.23 → 36.0.24 (RUSTSEC-2026-06xx) | ✅ Done | Crítica | Kernel Engineer |
| CORE-459 | fix | Linux x86_64 compilado contra un baseline de glibc compatible | ✅ Done | Crítica | DevOps Engineer |
| CORE-503 | docs | Sincronizar CHANGELOG y documentación de la tanda PRs #410–#431 | ✅ Done | Media | Docs Engineer |

---

*Leyenda: 📥 Todo · 🚧 In Progress · ✅ Done · ❌ Blocked · ⚠️ Revisar*
