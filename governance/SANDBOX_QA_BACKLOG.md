# Sandbox QA Backlog — Hallazgos, Mejoras en Vivo y Tareas de Cierre

Documento vivo donde registramos todo lo que detectamos durante las pruebas interactivas del sandbox antes de compilar/testear la versión final para promoción.

---

## ✅ Aplicado en vivo en Sandbox (HMR / Python)

- **#2 (Parcial en vivo) — Selector de Idioma `ES | EN` y Autodetección:**
  - `shell/ui/src/i18n.ts`: autodetección de idioma del navegador (`navigator.language`) cuando no hay preferencia guardada, en lugar de forzar `'en'`.
  - `shell/ui/src/components/LanguageSwitcher.tsx`: switcher rápido `ES | EN` agregado en `PersonalQuickSetup` y `LoginScreen`.
  - `shell/ui/src/components/PersonalQuickSetup.tsx`: traducido completo vía `useTranslation()`.
- **#4 (Parcial en vivo) — Setup Token Transparente en Sandbox:**
  - `shell/ui/vite.config.ts`: middleware dev `/__aegis_local_setup` que lee `tools/agent_sandbox/server_data/setup_url.txt`.
  - `shell/ui/src/components/PersonalQuickSetup.tsx`: auto-completa el `setup_token` local, oculta el input manual tras un badge de verificación local (con opción *"Editar token"*) y detecta llaves globales ya activas (`/api/engine/status`) para no obligar a reingresar una API key.
  - `shell/ui/src/App.tsx`: unifica el primer arranque en `PersonalQuickSetup` incluso cuando se entra con `?setup_token=...` (dejando el bootstrap clásico opcional).
- **#5 (Aplicado en vivo) — Crash `VIEW ERROR` en `ChatTerminal` (`msg.id === undefined`):**
  - Causa detectada en `ui_client.log`: `kernel/crates/ank-http/src/ws/chat.rs` emitía mensajes directos/onboarding (`{ "event": "kernel_event", "data": { "output": text } }`) sin campo `pid`, dejando `msg.id = undefined` en `chatSlice.ts` y rompiendo `ChatTerminal.tsx` en `msg.id.startsWith('hist-')`.
  - Fix aplicado en `chatSlice.ts` (fallback `resolvedPid` + guarda en `appendToken` y `agent_event`), `ChatTerminal.tsx` (guarda `safeId` incluso sobre mensajes corruptos ya en memoria) y `shared.ts` (`mapHistoricalMessages`).
- **UX Minimalista Unificada (Aplicado en vivo via Vite HMR — cero pérdida de funciones):**
  - `shell/ui/src/components/ChatTerminal.tsx`: eliminada la franja superior de telemetría (`TelemetryDashboard`), el título técnico `Aegis Shell v0.1.15`, la etiqueta `tenant // Active Domain`, el botón duplicado de `Settings` junto a Enviar y los 3 botones separados (`Dashboard` + `Mi Asistente` + `Módulos`), unificados en una cabecera única limpia con **Avatar + Nombre**, **Mi Espacio**, **Limpiar vista** (solo si hay mensajes) y **Ajustes**. Estado vacío actualizado con saludo cálido y 3 sugerencias iniciales.
  - `shell/ui/src/components/Dashboard.tsx` (`Mi Espacio`) + `ModulesAppHub.tsx` (`embedded`): hub adaptativo con 3 pestañas claras (`Resumen` · `Mini-Apps` · `Avanzado`). En `Resumen` (`Vista inteligente`), si no hay gastos/recordatorios/hechos cargados, no muestra tarjetas vacías de `$0,00` ni formularios técnicos; todo lo técnico (`Puente Antigravity`, `AgentTreeWidget`, Kanban, Terminal, Git, CodeViewer, PRs) queda accesible bajo `Avanzado`.
  - `shell/ui/src/components/SettingsPanel.tsx` + `SirenConfigTab.tsx`: consolidado de 6 pestañas redundantes a 4 claras (`Asistente`, `Motor IA`, `Cuenta`, `Sistema`), unificando la voz/micrófono bajo `Asistente`, promoviendo las API keys personales arriba en `Motor IA`, sumando cambio reactivo de idioma + QR móvil + cerrar sesión en `Cuenta` y agrupando Telemetría/Logs/Entrenamiento en `Sistema`.
- **Estabilidad WebSocket & Prompt (`agentsSlice.ts`, `chat_agent.md`):**
  - `shell/ui/src/store/slices/agentsSlice.ts`: corregida la tormenta de reconexiones paralelas de `/ws/agents/<tenant>` registrando `agentSocket` de inmediato y deduplicando `agentReconnectTimer`.
  - `kernel/config/agents/chat_agent.md`: regla añadida para describir capacidades en lenguaje humano sin exponer nombres internos en `snake_case`.
- **Suite Autónoma QA (`tools/agent_sandbox/qa_functional_suite.py`):**
  - Ejecutada de punta a punta contra `:8090` (con snapshot y limpieza automática sin ensuciar el historial ni la DB de `tavo`): 6/6 turnos WebSocket completados (`T1_chat_speed` 1843ms, `T2_remember_fact` 1969ms, `T3_manage_reminder` 3288ms, `T4_query_ledger` 8402ms, `T5_manage_modules` 4840ms, `T6_analytical` 5092ms), CRUD de memoria/recordatorios verificado (`PUT`/`POST`/`DELETE`) y módulo `aegis.domain.creator` probado vía REST (`enable` 61ms, `execute` 142ms).
- **Fix `Limpiar vista` (`ChatTerminal.tsx`, `chatSlice.ts`):**
  - Evitada la recarga automática de mensajes viejos al enviar el primer mensaje tras `Limpiar vista`: ahora `manualHistoryGateRef` bloquea la paginación automática hasta que el usuario pulsa el botón de cargar anteriores, y `handleScroll` exige scroll explícito hacia arriba sobre un contenedor scrolleable. Además `clearChatView()` envía `{ action: 'clear_history' }` por WebSocket para limpiar el contexto en memoria del socket activo.
- **Escucha Pasiva de Voz (`ChatTerminal.tsx`, `smartVadRecorder.ts`, `sirenSlice.ts`, `SirenConfigTab.tsx`):**
  - Expuesto botón directo de **Escucha pasiva (`Radio`)** junto al micrófono con banner de estado en vivo (`aegis-passive-voice`), activación automática de voz hablada al encender escucha pasiva y sincronización bidireccional con `"Escucha Activada"` en Ajustes.
  - Hardened `createAudioContext16kOrNative()` (fallback a sampleRate nativo + `ctx.resume()`), piso RMS `0.009` más sensible para micrófonos de webcam, y feedback explícito ante errores de permisos.
  - Verificado `/api/siren/utterance` (`mode="wakeword"`) contra `:8090` con audio sintetizado en español vía `groq-whisper-turbo`: ruido ambiente ignorado (`no_wake_phrase`), `"Jarvis escuchame"` abre ventana (`wake_only: true`), y `"Jarvis escuchame, qué día es hoy"` extrae el comando correctamente.
 - **Atajo "gracias" sin tokens + gestor global para el owner (Aplicado en vivo via HMR):**
   - `utils/thanksReply.ts` + `ChatTerminal.tsx`: agradecimientos sueltos (ES/EN, con signos/emoji/intensificadores) se responden localmente al instante sin llamar al router; cualquier pedido junto al "gracias" sigue el flujo normal. Verificado en la pestaña: 0 envíos WebSocket y respuesta inmediata.
   - `SettingsPanel.tsx`: `GlobalKeyManager` conectado en Motor IA para `owner`/`admin` (ver/modificar/activar/borrar/exportar/importar claves globales).
 - **Accesos de conexión visibles (Aplicado en vivo via HMR):**
   - `Ajustes → Cuenta` ahora arranca con **Conectar Aegis**: accesos directos a **Aegis Connect** (abre Orion ID y salta a Motor IA → pestaña *Aegis Connect* con el campo de token), **Google Calendar** (scroll a cuentas OAuth) y **App Android** (QR + APK).
   - `Motor IA → Aegis Connect` incluye el enlace explícito *"Abrir Orion ID → Ingresar con Google → Generar Token (Aegis OS)"*.
   - El botón **App Android** quedó fijo en la cabecera del panel de Ajustes (QR + APK), así que no se pierde al conectarse y cambiar a `Motor IA`.
   - El diálogo de vinculación muestra la dirección usable (IP LAN) con botón Copiar, indicando que en la app se elige **Satélite / Local** y se pega en **Server URL**; advierte que el relay conectado es local (`127.0.0.1:8083`) y por eso no sirve para remoto.

---

## ✅ Cierre Aplicado (`CORE-419` — Rust / Instalador / UI / Verificación E2E)

### 1. ✅ Facilitar la instalación para cualquier usuario (1 clic)
- **Aplicado (`CORE-419`):**
  - Añadido lanzador de 1 clic sin privilegios de administrador [Iniciar_Aegis.bat](file:///e:/Aegis/Aegis-Core/Iniciar_Aegis.bat) (auto-crea enclave en `%LOCALAPPDATA%\Aegis`, inicia `ank-server.exe` con UI embebida y abre el navegador).
  - [install.ps1](file:///e:/Aegis/Aegis-Core/installer/install.ps1) y [install.sh](file:///e:/Aegis/Aegis-Core/installer/install.sh) abren automáticamente `http://localhost:<port>` al finalizar la instalación.

### 2. ✅ Soporte Multilenguaje Completo (`i18n`) y Propagación al Chat
- **Aplicado (`CORE-419`):**
  - [i18n.ts](file:///e:/Aegis/Aegis-Core/shell/ui/src/i18n.ts), [App.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/App.tsx), [Dashboard.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/components/Dashboard.tsx), [SettingsPanel.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/components/SettingsPanel.tsx) y [PersonalQuickSetup.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/components/PersonalQuickSetup.tsx) traducidos en `es`/`en`.
  - [chatSlice.ts](file:///e:/Aegis/Aegis-Core/shell/ui/src/store/slices/chatSlice.ts) envía `ui_lang` en cada turno, [ws/chat.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/ws/chat.rs) lo persiste en `TenantDB` y [context_builder.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/context_builder.rs) instruye al modelo a responder en el idioma elegido.

### 3. ✅ Unificación de Cuenta Principal (`Owner`) + Subusuarios Opcionales + Gestión desde el Chat
- **Aplicado (`CORE-419`):**
  - [master.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/enclave/master.rs), [citadel.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/citadel.rs), [auth.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/routes/auth.rs) y [admin.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/routes/admin.rs): el usuario inicial pasa a ser `owner` con migración automática de instalaciones previas, acceso directo al chat completo y permisos de administración de subusuarios.
  - Nueva tool `manage_users` en [tool_registry.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/agents/tool_registry.rs) y [tool_handlers.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/tool_handlers.rs) protegida estrictamente por rol `owner`.
  - Sección **Usuarios y Equipo** integrada en [SettingsPanel.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/components/SettingsPanel.tsx) (`Cuenta`).

### 4. ✅ Eliminar fricción del `Setup Token` en producción local (`ank-http`)
- **Aplicado (`CORE-419`):**
  - Nuevo endpoint `GET /api/auth/bootstrap-status` y validación en [auth.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/routes/auth.rs) que exime el `setup_token` manual únicamente en conexiones directas no proxied desde loopback sin `Origin` externo, manteniendo exigencia estricta para proxy/remoto/cross-origin.
  - [PersonalQuickSetup.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/components/PersonalQuickSetup.tsx) detecta `/api/auth/bootstrap-status` automáticamente.

### 5. ✅ Consistencia de `pid` en WebSocket y Mutex de escritura en `ui_client.log` (`ank-http`)
- **Aplicado (`CORE-419`):**
  - `send_onboarding_message` en [ws/chat.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/ws/chat.rs) emite `pid` explícito y `append_client_log_entry` en [status.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/routes/status.rs) serializa escrituras/rotación mediante `Mutex<()>`.

### 6. ✅ Falso positivo en CHAL Guard (`video_produce_auto`) ante preguntas de capacidades
- **Aplicado (`CORE-419`):**
  - [chal/mod.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/mod.rs) y [prompt_helpers.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/prompt_helpers.rs) exigen `autocorrect_retries == 0` y módulo de video activo antes de sintetizar `video_produce_auto`, y ya no disparan por mencionar nombres de herramientas internas.

### 7. ✅ Filtrado de modelos no conversacionales en Groq (`ank-core/src/router/`)
- **Aplicado (`CORE-419`):**
  - `is_non_chat_model_id` en [discovery.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/router/discovery.rs) y [syncer.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/router/syncer.rs) excluye modelos `whisper`, `orpheus`, `playai`, `prompt-guard`, `llama-guard` y `safeguard`.

### 8. ✅ Borrado de gastos + failover rápido tras stream vacío
- **Aplicado (`CORE-419`):**
  - `TenantDB::delete_expense` en [enclave/mod.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/enclave/mod.rs), `DELETE /api/personal/expenses/:id` en [personal.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/routes/personal.rs), soporte `action="delete"` en `query_ledger` y botón de borrado en [Dashboard.tsx](file:///e:/Aegis/Aegis-Core/shell/ui/src/components/Dashboard.tsx).
  - Failover inmediato en [chal/mod.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/mod.rs) cuando un stream devuelve 0 tokens habiendo proveedores de respaldo.

### 9. ✅ Evitar creación fantasma de `ProjectSupervisor` en `CHAL Guard` (`ank-core/src/chal/`)
- **Aplicado (`CORE-419`):**
  - [prompt_helpers.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/prompt_helpers.rs) y [chal/mod.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-core/src/chal/mod.rs) ya no clasifican recordatorios/gastos/saludos como tareas técnicas y solo sintetizan `spawn_agent` cuando el asistente explícitamente declaró haber delegado (`claims_delegation == true`).

### 10. ✅ Manejo limpio de `GET /api/prs` sin GitHub token (`ank-http/src/routes/prs.rs`)
- **Aplicado (`CORE-419`):**
  - [prs.rs](file:///e:/Aegis/Aegis-Core/kernel/crates/ank-http/src/routes/prs.rs) devuelve `200 OK []` en lugar de `500 InternalError` cuando no hay token de GitHub configurado.

---

## ⏳ Pendiente de compilación (lote final)

Registro de hallazgos que requieren tocar Rust (`ank-core` / `ank-http` / `ank-server`) o regenerar el binario y/o `shell/ui/dist`. **No se ejecutan durante la sesión de QA en vivo**: se agrupan aquí y se compilan/testean juntos cuando se indique.

| # | Hallazgo / ticket | Archivos previstos | Motivo del diferimiento | Estado |
|---|---|---|---|---|
| QA-1 | "Enviá el resumen de los neones a Guada": el modelo dice que no tiene el texto (historial recortado a 12 turnos) | `kernel/crates/ank-http/src/ws/chat.rs` → CORE-421 | Código aplicado: ventana configurable `AEGIS_CHAT_HISTORY_LIMIT` (default 60, clamp 1..200), precarga y caché alineadas, log `injected/omitted`; el historial persistido no se recorta. Falta validación final y rebuild del binario | 🚧 CORE-421 |
| QA-2 | Enviar WhatsApp: tras 429 el fallback (`openai/gpt-oss-120b`) no llama a la herramienta y responde que no tiene acceso/permisos | `kernel/crates/ank-core/src/router/*` → CORE-422 | Corregidos los 15 fallos: `checked_sub` en `rate_tracker` para el overflow de `Instant`, sync que no degrada capabilities nativas, scoring con factor tool-use y `effective_supports_tools()`. Última corrida local `router::` **80/80**, `cargo check -p ank-core` OK. Por decisión del usuario no se corren más tests/builds locales: verificación final en GitHub Actions; falta rebuild y prueba en vivo | 🚧 CORE-422 (código listo, CI pendiente) |
| QA-3 | Negación de capacidad de WhatsApp endurecida en el prompt del Chat Agent | `kernel/config/agents/chat_agent.md` | Sin compilación; sandbox reiniciado y prompt recargado (4715 chars) | ✅ Aplicado |
| QA-4 | El owner no tenía UI para ver/modificar las API keys globales: `GlobalKeyManager` estaba huérfano y `RouterConfigTab` filtraba por `isAdmin` (owner llega como `isOwner`) | `shell/ui/src/components/SettingsPanel.tsx` | Sin compilación (Vite HMR); owner/admin ve ahora el gestor global en Motor IA. Verificado `PUT /api/router/keys/global/:id` → 200 con el token del owner | ✅ Aplicado |
| QA-5 | Responder "gracias" sigue consumiendo tokens y yendo al router en voz, clientes WS directos y reintentos | `kernel/crates/ank-http/src/ws/chat.rs` → CORE-423 | Código aplicado: atajo kernel tras onboarding (antes del status/PCB), reply determinista ES/EN, persistencia `USER`+`ASSISTANT` en `chat_history.log` y `session_history`, cero llamadas al router. La UI no envía estos mensajes, así que no hay duplicado. Falta validación final y rebuild | 🚧 CORE-423 |
| QA-6 | Atajo local de agradecimientos en la UI (0 tokens, respuesta inmediata) | `shell/ui/src/utils/thanksReply.ts`, `shell/ui/src/components/ChatTerminal.tsx`, `shell/ui/src/__tests__/thanksReply.test.ts` | Sin compilación (Vite HMR); "gracias/muchas gracias/thanks" sueltos se responden sin enviar WS (verificado `__wsSends === 0`), "gracias, hacé tal cosa" sigue al flujo normal. 24 tests verdes. No persiste en historial del server ni cubre voz hasta QA-5 | ✅ Aplicado |
| QA-7 | No había forma discoverable de conectar Orion ID / Google ni de descargar la app: los accesos estaban escondidos en pestañas distintas | `shell/ui/src/components/SettingsPanel.tsx` (`Cuenta` → "Conectar Aegis"), `shell/ui/src/components/RouterConfig/TenantKeyManager.tsx` (`Motor IA` → pestaña `Aegis Connect` + link a `https://orioncrea.com/`) | Sin compilación (Vite HMR); verificado en vivo: Cuenta muestra 3 accesos, "Aegis Connect" abre Motor IA con el campo de token y el link a Orion, "App Android" abre el QR con el APK, "Google Calendar" hace scroll a OAuth. tsc limpio, 44/44 tests | ✅ Aplicado |
| QA-8 | Al conectarse con Orion ID, el panel queda en `Motor IA → Aegis Connect` y el acceso "App Android" desaparece de la vista (estaba solo en `Cuenta`) | `shell/ui/src/components/SettingsPanel.tsx` (botón **App Android** fijo en la cabecera del modal; estado `showQR` elevado al panel para que el QR funcione desde cualquier pestaña) | Sin compilación (Vite HMR); verificado en vivo desde `Motor IA`: la cabecera muestra "App Android", abre el QR y la pestaña "2. Bajar APK" expone el link. tsc limpio, 44/44 tests | ✅ Aplicado |
| QA-9 | La app mostraba `127.0.0.1:8083` (relay local del túnel) como dirección del servidor: inalcanzable desde el celular y sin indicación de qué cargar | `shell/ui/src/components/ConnectionQR.tsx` (QR y dirección usan la IP LAN `http://192.168.1.8:8090` cuando el túnel apunta a loopback; badge "Solo LAN", aviso del relay local, botón Copiar e instrucción "Satélite / Local → Server URL") | Sin compilación (Vite HMR); verificado en vivo: ya no aparece `127.0.0.1:8083/u/tavo`, muestra la IP LAN y explica el ingreso. tsc limpio, 44/44 tests | ✅ Aplicado |
| QA-10 | Acceso remoto real desde la app: `aegis_connect.json` tiene `relay_url = ws://127.0.0.1:8083/ws/connect`, por lo que el "túnel activo" no es público; además el scanner de la app toma solo `url.origin` y descarta el prefijo `/u/<tenant>`, y el modo Orion de la app construye `https://<id>.aegis.orioncrea.com` (no resuelve para `tavo` ni `gustavo-creative`; `aegistest.orioncrea.com` da 502) | `routes/status.rs` + `ConnectionQR.tsx` → CORE-424 | No se inventa relay público: `/api/system/connection-info` reporta `tunnel_status="local_only"` y el QR usa la IP LAN. Scanner de `login.tsx` ya arreglado. Hasta que exista un relay `wss://` real, el camino válido es **Satélite / Local** + firewall (CORE-426) | 🚧 CORE-424 (bloqueado por relay público) |
| QA-11 | El celular no conecta a `http://192.168.1.8:8090`: el server sí escucha en `0.0.0.0:8090` y `/health` responde 200 desde la PC, pero Windows Firewall tiene los 3 perfiles activos y **0 reglas inbound Allow** | `tools/agent_sandbox/allow_firewall.ps1` → CORE-426 | Verificado: IP LAN `192.168.1.8`, listener `0.0.0.0:8090`, health 200 local. Script auto-elevado (UAC) creado; el intento desde el agente dio `Acceso denegado`. Falta que el usuario lo ejecute y confirme UAC | 🚧 Requiere UAC del usuario |
| QA-12 | La app muestra `Login Failed` aun en **LOCAL IP** con los datos correctos | App `app/app/(auth)/login.tsx` + conectividad del teléfono | **Credenciales descartadas:** `POST http://192.168.1.8:8090/api/auth/login` con `tenant_id=tavo` y la password del sandbox → **200** `Citadel Handshake Successful`, `role=owner`. Falta el mensaje secundario del alert (¿`Invalid credentials`, `Connection error: Network request failed`, HTTP 429?). La UI del QR ahora sugiere abrir `/health` desde el navegador del celular para separar red de app | 🚧 En diagnóstico |
| QA-13 | Causa probable del `Login Failed`: la app usa **HTTP claro** (`http://192.168.1.8:8090`) y Android 9+ bloquea el cleartext por defecto; además el alert ocultaba el motivo (`Connection error: ...` sin status/body) | `app/package.json`, `app/app.json`, `app/src/services/bffClient.ts`, `app/app/(auth)/login.tsx` → CORE-425 | **APK recompilado**: `assembleRelease` OK en 33m 51s, manifest con `android:usesCleartextTraffic="true"`, SHA-256 `53c1d4e4…6805a`, servido en `/api/system/apk` y QR local. Falta instalar en el celular y confirmar login; depende de CORE-426 (firewall) | 🚧 CORE-425 (APK listo, prueba en celular pendiente) |
| QA-14 | Directorio telefónico desorganizado: datos de personas repartidos entre `personal_facts` (texto libre), `wa_contact_aliases` (KV con tope 200 y sin borrado), `chat_history.log` y fragmentos L3; un cumpleaños dicho como "5/3" no se puede resolver después por "mi hija" si la nota original decía "Ana" | `governance/Tickets/CORE-420.md` + Fase A en `kernel/config/agents/chat_agent.md` y `shell/ui/src/components/PersonalAssistantDrawer.tsx`; Fase B en `enclave/mod.rs`, `tool_registry.rs`, `tool_handlers.rs`, `context_builder.rs`, `routes/personal.rs` | Fase A aplicada en vivo. Fase B escrita; corregidas las 4 fallas iniciales y el último detalle de cumple (`--03-05` se invertía a `--05-03`, ya guardado idempotente en `normalize_birthday`). Última suite local conocida 25/26 antes de ese guard; además se ajustó el conteo de tools del `ChatAgent` (14 → 15) por `manage_people`. Por decisión del usuario no se corren más tests locales: verificación final en GitHub Actions. Falta rebuild y prueba en vivo | 🚧 CORE-420 (código listo, CI pendiente) |

**Regla de trabajo acordada:** los arreglos de UI se aplican en vivo con Vite HMR (`:5173`, backend `:8090`) y se validan con `tsc --noEmit` + Vitest. Los cambios Rust se anotan en esta tabla y se reservan para el lote final (`cargo check/test --workspace` + rebuild del sandbox).
