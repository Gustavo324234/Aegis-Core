# CORE-446: Motor del Navegador Integrado (`ank-core::browser`) vía Chromium CDP, perfil persistente por tenant, Hard Gate e inyección ciega

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Crítica
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer

---

## Description

La visión central de Aegis es funcionar como **una persona trabajando para vos en una PC 24/7**, capaz de abrir, inspeccionar y operar sitios web reales con sesión persistente, mientras el usuario puede observar la página e intervenir en vivo desde dentro de Aegis.

Este ticket construye el motor nativo en Rust (`ank-core::browser`) hablando **Chrome DevTools Protocol (CDP)** directo sobre `tokio-tungstenite` (ya incluido en `ank-core/Cargo.toml`, **sin añadir crates nuevas**), con aislamiento de perfil por tenant, streaming interactivo por WebSocket, prevención SSRF, inyección ciega de credenciales desde Citadel y **Hard Gate** obligatorio ante pagos, formularios irreversibles o 2FA/CAPTCHA.

> **Convención de nombres:** No usar el término `"Handoff"` en módulos, tipos, rutas ni UI. El subsistema se denomina **Navegador Integrado de Aegis** (`ank-core::browser` / `BrowserManager`).

## Depende de

- `CORE-440` (tablas `browser_domain_policies`, `site_credentials` y `proactive_proposals`).

## Archivos Exactos a Modificar / Crear

1. `kernel/crates/ank-core/src/browser/mod.rs` (descubrimiento de binario Chromium/Chrome/Edge, ciclo de vida por tenant y aislamiento de directorios)
2. `kernel/crates/ank-core/src/browser/cdp.rs` (cliente JSON-RPC asíncrono sobre `tokio_tungstenite` para `Target`, `Page`, `Runtime`, `Input`, `Accessibility` y `Network`)
3. `kernel/crates/ank-core/src/browser/guards.rs` (validador anti-SSRF, detector de Hard Gate financiero/irreversible y detector de bloqueo 2FA/CAPTCHA)
4. `kernel/crates/ank-core/src/lib.rs`
5. `kernel/crates/ank-http/src/ws/browser.rs` y `kernel/crates/ank-http/src/routes/mod.rs` (WebSocket autenticado `/ws/browser` y rutas REST `/api/browser/*`)
6. `kernel/crates/ank-server/src/main.rs` (registro en `AppState` y `shutdown()` ordenado en `CORE-403`)

## Especificación Técnica Paso a Paso

### 1. Descubrimiento de Binario y Perfil Persistente Aislado por Tenant (`browser/mod.rs`)
- Buscar binario en orden: variable `AEGIS_BROWSER_BIN`, luego rutas estándar de `chromium`, `google-chrome`, `msedge.exe` (Windows siempre trae Edge basado en Chromium preinstalado) y `chrome.exe`.
- Por cada tenant activo que solicite navegación, lanzar proceso hijo con:
  - `--user-data-dir={AEGIS_DATA_DIR}/users/{tenant_id}/browser_profile` (permisos `0700` en Unix; **jamás compartir perfil entre tenants**).
  - `--headless=new`, `--remote-debugging-port=0` (leer el endpoint `ws://127.0.0.1:<port>/devtools/browser/...` desde `stderr`), `--no-first-run`, `--disable-sync`, `--window-size=1280,800`.
- `ControlMode` por sesión de tenant: `Agent` (Aegis opera; UI observa) ↔ `User` (usuario tomó el control; las acciones de Aegis quedan en pausa hasta que el usuario pulse *Devolver a Aegis*).
- Auto-hibernación: cerrar el proceso Chromium del tenant tras `15` minutos sin pestañas en uso ni `control_mode == User` (conservando intacto `browser_profile` en disco).

### 2. Guardia Anti-SSRF, *Hard Gate* y Pausa en 2FA/CAPTCHA (`browser/guards.rs`)
- **Anti-SSRF:** En modo `ControlMode::Agent`, rechazar esquemas distintos de `https://` y `http://` (bloquear `file://`, `javascript:`, `data:`, `chrome://`) y resolver DNS bloqueando loopback (`127.0.0.0/8`, `::1`), link-local (`169.254.0.0/16`), metadata cloud y redes privadas RFC1918 salvo dominios explícitamente autorizados por el `owner`.
- **Hard Gate a nivel de Kernel (no de prompt):** Antes de ejecutar `click` o `press("Enter")` en modo `Agent`, inspeccionar el texto/atributos (`aria-label`, `name`, `id`, `innerText`, `type="submit"`) del nodo objetivo:
  - Si coincide con verbos de transacción financiera o acción irreversible (`pagar`, `comprar`, `transferir`, `confirmar pago`, `checkout`, `place order`, `pay now`, `eliminar cuenta`, `borrar definitivamente`), o es un submit en un dominio con `trust_level == "ask_always"`, **bloquear el clic**, tomar captura del viewport actual y crear una `proactive_proposal` (`kind = "web_action"`) / `ask_user` esperando aprobación explícita de 1 clic.
- **Detector de 2FA / Login vencido / CAPTCHA:** Si la página presenta desafío CAPTCHA (Cloudflare Turnstile, reCAPTCHA, hCaptcha) o pantalla de código 2FA/OTP, **detener inmediatamente la navegación autónoma** (prohibido intentar resolver o eludir CAPTCHAs), cambiar el estado a `WaitingUserTakeover` y notificar a la UI para que el usuario resuelva con *Tomar control*.

### 3. Inyección Ciega desde la Bóveda Citadel
- Método `BrowserManager::fill_saved_credential(tenant_id, session_key, tab_id, domain)`:
  - Verifica que el `origin` actual de la pestaña coincida exactamente (eTLD+1 / hostname HTTPS) con `domain`.
  - Descifra `site_credentials` en memoria Rust e inyecta usuario y contraseña mediante `Input.insertText` / `DOM.focus` sobre los selectores `input[type="email"]/input[name*="user"]` e `input[type="password"]`, limpiando el buffer (`zeroize` manual) y retornando al agente únicamente `{ "status": "filled", "domain": domain }` (**cero exposición de la clave al LLM ni a logs**).

### 4. WebSocket Interactivo `/ws/browser` (`ank-http/src/ws/browser.rs`)
- Autenticación pre-upgrade idéntica a `ws/chat.rs` (`CORE-398` / Citadel).
- Mensajes Servidor → Cliente: `browser_state` (`tabs`, `active_tab_id`, `url`, `title`, `control_mode`, `agent_step`), `screencast_frame` (base64 JPEG calidad 65 vía `Page.startScreencast`), `network_log` (últimos 30 requests resumidos para el Inspector: método, URL, status HTTP, duración).
- Mensajes Cliente → Servidor: `take_control`, `release_control`, `navigate { url }`, `new_tab`, `close_tab`, `switch_tab`, `mouse_event`, `key_event`, `scroll_event` (solo ejecuta `mouse_event`/`key_event` del usuario cuando `control_mode == User`).

## Reglas Críticas para el Implementador

- Prohibido `.unwrap()` / `.expect()` y prohibido añadir crates externas nuevas (usar `tokio-tungstenite` ya presente).
- Matar todos los procesos Chromium hijos en `BrowserManager::shutdown()` durante el apagado de `ank-server`.
- Nunca intentar resolver CAPTCHAs por código ni exponer `secret_b64` descifrado fuera de `fill_saved_credential`.

## Acceptance Criteria

- [ ] `BrowserManager` aísla `users/<tenant>/browser_profile` por tenant, bloquea URLs `file://` y `127.0.0.1` en modo `Agent`, y cierra procesos hijos limpiamente en `shutdown()`.
- [ ] El `Hard Gate` intercepta cualquier intento de clic autónomo sobre botones de pago/compra/borrado irreversible y exige confirmación explícita del usuario.
- [ ] Ante un CAPTCHA o pantalla 2FA, el motor entra en `WaitingUserTakeover` sin reintentar ni evadir el control.
- [ ] `fill_saved_credential` valida coincidencia estricta de dominio HTTPS y no filtra la contraseña en el valor de retorno ni en trazas.
- [ ] Tests unitarios exhaustivos en `browser::guards` (SSRF, detección de botones de pago/checkout en ES/EN, detección 2FA/CAPTCHA y validación de origen para credenciales).
