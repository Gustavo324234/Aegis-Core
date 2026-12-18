# CORE-464: OAuth móvil unificado sobre HTTPS: bounce stateless `/oauth/callback/:provider` en el relay + PKCE `ank-server`

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Kernel Engineer + Shell Engineer
- **Depende de:** CORE-460

---

## Description

Hoy la vinculación OAuth de Google y Spotify está duplicada e incompleta en móvil:
- `app/src/services/oauthService.ts` usa `expo-auth-session` con esquema custom `aegis://oauth/*` y tiene `androidClientId: ''` en `app/src/constants/oauth.ts`, lo que impide autorizar Google de forma confiable desde APKs fuera de Expo Go.
- Por otro lado, `ank-http/src/routes/oauth_api` implementa PKCE S256 por tenant, pero Google y Spotify no admiten wildcards en Redirect URIs (`https://<relay>/u/*/api/oauth/google/callback`), impidiendo usar rutas por-tenant directamente con un único Client ID compartido.

La solución unificada usa **una Redirect URI HTTPS fija en el relay público** (`/oauth/callback/:provider`) como bounce stateless hacia el túnel del tenant correspondiente.

## Cambios Propuestos

- **Bounce stateless en `aegis-connect-relay` (`kernel/crates/aegis-connect-relay/src/`):**
  - Agregar ruta `GET /oauth/callback/:provider` (validando `provider` ∈ `["google", "spotify"]`).
  - Extraer `<tenant_slug>` del prefijo del query param `state` (`<tenant_slug>.<nonce>`), validar formato estricto (`normalize_tenant_slug`, rechazar caracteres inválidos con `400`), verificar túnel activo del tenant y proxificar el callback hacia `/api/oauth/:provider/callback?...` dentro del túnel.
  - Garantizar que el relay **no almacena, inspecciona ni loguea** `code`, `state` completo ni tokens OAuth.
- **Flujo PKCE unificado en `ank-http` (`kernel/crates/ank-http/src/routes/oauth_api/`):**
  - Añadir `client: Option<String>` (`"web"` | `"mobile"`) en `GoogleStartBody` y `PendingOAuthFlow` (`mod.rs`, `google.rs`, `spotify.rs`).
  - Cuando exista relay público activo y no haya override manual de `redirect_uri`, generar `redirect_uri = https://<relay_host>/oauth/callback/<provider>` y `state = format!("{}.{}", tenant_slug, nonce)`.
  - Al finalizar el intercambio PKCE S256 y guardar los tokens cifrados en `TenantDB`:
    - Si `client == "web"`: conservar el HTML de cierre actual.
    - Si `client == "mobile"`: responder con redirect `302` (y fallback link HTML) hacia `aegis://oauth-done?provider=<provider>&status=ok` (o `status=error&reason=...`, sin exponer tokens ni secretos en la URI).
- **Simplificación de `app/` (`app/src/services/oauthService.ts`, `app/app/(main)/connected-accounts.tsx`, `app/src/constants/oauth.ts`):**
  - Reemplazar el flujo directo de `expo-auth-session` + `POST /api/oauth/tokens` por:
    1. `POST /api/oauth/{provider}/start` (`{ client: "mobile" }`) vía `buildUrl(serverUrl, ...)`.
    2. `WebBrowser.openAuthSessionAsync(auth_url, "aegis://oauth-done")`.
    3. Refresco inmediato de `GET /api/oauth/status` tras completar la sesión.
  - Actualizar el banner informativo de `connected-accounts.tsx` y mantener compatibilidad para usuarios self-hosted con `redirect_uri` propia.

## Acceptance Criteria

- [x] `aegis-connect-relay` expone `GET /oauth/callback/:provider` stateless, valida `provider` y el prefijo `<tenant_slug>` de `state`, y no registra `code` ni tokens en logs.
- [x] `ank-http` genera `state` con prefijo `<tenant_slug>.<nonce>` y `redirect_uri` fija del relay cuando aplica, completa el intercambio PKCE S256 en `TenantDB` y redirige a `aegis://oauth-done` cuando `client == "mobile"`.
- [x] La app móvil conecta Google y Spotify desde `connected-accounts.tsx` usando Chrome Custom Tabs (`openAuthSessionAsync`) sobre HTTPS real sin requerir `androidClientId` separado ni enviar tokens desde el cliente.
- [x] En modo LAN sin relay público, se mantiene error claro o fallback documentado sin romper web ni self-hosted BYO-relay.
- [x] Tests de `oauth_api` y `aegis-connect-relay` cubren estado válido multi-tenant, rechazo de `state` malformado y redirect `aegis://oauth-done`.

## Verification

- `cargo test -p aegis-connect-relay` → `7 passed; 0 failed` (incluye `oauth_bounce::tests::test_parse_tenant_prefixed_state` y `test_oauth_bounce_validation_and_tunnel_forwarding`).
- `cargo test -p ank-http --lib routes::oauth_api` → `4 passed; 0 failed` (incluye `test_resolve_oauth_redirect_and_mobile_done_html`).
- `cd app && npx tsc --noEmit && npm run lint` → exit `0`.
