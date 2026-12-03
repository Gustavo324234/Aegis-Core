# CORE-437: OAuth unificado Web + App Móvil (PKCE) para Spotify y Google sin deadlocks (QA-18)

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores
- **Asignado a:** Kernel Engineer + Shell Engineer

---

## Description

En el QA en vivo con dispositivo móvil (`QA-18`) se detectó un bloqueo circular al intentar vincular cuentas de **Spotify** y **Google**:

1. **App Android fuerza salida al navegador:** `app/app/(main)/connected-accounts.tsx` (`L57-99`) no utiliza `app/src/services/oauthService.ts` (que ya implementa OAuth PKCE nativo con `aegis://oauth/{google|spotify}` y persistencia vía `POST /api/oauth/tokens`), sino que abre el navegador del teléfono (`WebBrowser.openBrowserAsync(serverUrl)`) con el mensaje *"todas las vinculaciones de cuentas deben gestionarse directamente a través del portal web de Aegis OS"*.
2. **Portal Web devuelve al usuario a la app en Spotify (deadlock):** en `shell/ui/src/components/ConnectedAccountsTab.tsx` (`L840-874`), la tarjeta de Spotify carece de botón **Conectar** y muestra *"Desconectado (se vincula desde Orion Connect / app móvil)"*. Además, `kernel/crates/ank-http/src/routes/oauth_api.rs` (`L696-707`) solo expone `/google/{config,start,callback}`, sin endpoints equivalentes para Spotify.
3. **Restricción de Google OAuth sobre IPs LAN HTTP:** abrir el portal web desde el navegador del celular usando una IP privada HTTP (`http://192.168.x.x:8090`) choca con la política de Google OAuth 2.0, que rechaza Redirect URIs sobre IPs privadas sin TLS (solo permite `https://`, `http://localhost` o esquemas nativos con PKCE).

## Cambios propuestos

1. **Backend (`kernel/crates/ank-http/src/routes/oauth_api.rs` + `ank-core/src/oauth/mod.rs`):**
   - Implementar el flujo OAuth 2.0 Authorization Code + PKCE completo para Spotify en web:
     - `POST /api/oauth/spotify/config` (guardar/limpiar `client_id`, `client_secret` opcional y `redirect_uri` personalizada; usar como fallback por defecto el `client_id` público PKCE de Aegis OS si no hay override).
     - `POST /api/oauth/spotify/start` (generar `state` + `code_verifier`/`code_challenge` S256 y URL de `https://accounts.spotify.com/authorize`).
     - `GET /api/oauth/spotify/callback` (intercambiar `code` por `access_token` + `refresh_token`, consultar `GET https://api.spotify.com/v1/me` para persistir `email`/`display_name` en `TenantDB`, y emitir `postMessage` `aegis-oauth-complete` igual que Google).
   - En `receive_tokens` (`POST /api/oauth/tokens`), cuando la app móvil envíe tokens sin `email`, resolver automáticamente el perfil (`userinfo` de Google / `/v1/me` de Spotify) para mostrar la cuenta conectada en ambos clientes.
2. **Web UI (`shell/ui/src/components/ConnectedAccountsTab.tsx`):**
   - Incorporar botón **Conectar Spotify** (y **Reautorizar** / configuración opcional de `OAuth Client`) con popup PKCE y actualización automática al recibir `aegis-oauth-complete`, eliminando el texto circular *"se vincula desde Orion Connect / app móvil"*.
   - Detectar cuando el navegador accede por HTTP a una IP privada LAN (`192.168.x.x` / `10.x.x.x` / `172.16-31.x.x`): mostrar un aviso accionable en la tarjeta de Google indicando vincular desde `http://localhost:<port>` en la PC o directamente desde los botones nativos de la app móvil.
3. **App Móvil (`app/app/(main)/connected-accounts.tsx`, `app/src/services/oauthService.ts`, `app/src/constants/oauth.ts`):**
   - Restaurar botones nativos **Conectar Google** y **Conectar Spotify** por tarjeta invocando `connectProvider(provider)` + `saveTokensToServer(serverUrl, tenantId, sessionKey, tokens)` y botón **Desconectar** (`DELETE /api/oauth/:provider`), dejando *"Abrir Panel Web"* únicamente como acción secundaria opcional.
   - Soportar selección de `androidClientId` / `clientId` en `oauthService.ts` y mensajes de error claros si falta registrar el redirect esquema/SHA-1 en consola de Google/Spotify.

## Acceptance Criteria

- [ ] Desde la Web UI en PC (`http://localhost:8090`), tanto **Google** como **Spotify** muestran botón **Conectar**, abren el flujo OAuth PKCE y quedan vinculados con refresh automático en `TenantDB`.
- [ ] Ya no existe en `ConnectedAccountsTab.tsx` el mensaje circular que envía al usuario de la web a la app mientras la app lo envía a la web.
- [ ] Desde la App Android (`connected-accounts.tsx`), tocar **Conectar Spotify** o **Conectar Google** ejecuta el flujo PKCE y guarda los tokens en el servidor vía `POST /api/oauth/tokens` sin obligar a loguearse manualmente en el portal web móvil.
- [ ] Si se abre la Web UI desde una IP LAN HTTP en el navegador del celular, la UI advierte claramente la restricción de Redirect URI de Google y guía al método válido (`localhost` en PC o flujo nativo en app).
- [ ] Tests unitarios en `oauth_api.rs` para `/spotify/start`, `/spotify/callback` (escapado XSS + `postMessage`) y enriquecimiento de perfil en `/tokens`; `tsc --noEmit` limpio en `shell/ui` y `app/`.
