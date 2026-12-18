# CORE-467: Identificador global único de nodo (`node_id`) en Aegis Connect desacoplado del tenant local

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Kernel Engineer + Shell Engineer
- **Depende de:** CORE-432, CORE-460, CORE-461

---

## Description

Actualmente `aegis_connect.json` y el relay `aegis-connect-relay` usan el mismo string `tenant` tanto para el login local en Citadel (por ejemplo `tavo`) como para la ruta pública del túnel (`https://connect.orioncrea.com/u/tavo`). Aunque la firma HMAC con `AEGIS_RELAY_SECRET` impide que otro usuario secuestre el túnel existente (`401 Unauthorized`), usar el nombre visible del usuario como ruta pública genera **colisiones de nombres** cuando miles de usuarios eligen slugs comunes repetidos (dos usuarios distintos llamados `tavo`).

La solución es **desacoplar el identificador público único del nodo (`node_id`) del usuario/tenant local (`tenant`)**:
- Orion ID asigna a cada nodo un `node_id` global único e irrepetible (por ejemplo `nd_7f3a9c2b` o `tavo-9f2a`) y emite el token HMAC atado a `aegis-relay:<node_id>`.
- El túnel público responde en `https://<relay>/u/<node_id>` (y soporta particionamiento por región configurando `relay_url`, por ejemplo `wss://sa1.connect.orioncrea.com/ws/connect`).
- En su servidor Aegis local, cada usuario sigue iniciando sesión normalmente con su `tenant` / email local (`tavo`), mientras que el QR generado por `/api/system/connection-info` transporta ambos datos de forma transparente (`https://<relay>/u/<node_id>?tenant=<local_tenant>`).
- Se mantiene retrocompatibilidad completa cuando `node_id` no está presente en `aegis_connect.json` (haciendo fallback a `tenant`).

---

## Cambios Propuestos

- **Relay público (`kernel/crates/aegis-connect-relay/src/`):**
  - `main.rs`, `auth.rs`, `oauth_bounce.rs`: tratar el slug del túnel como `node_id` opaco (validación HMAC contra `aegis-relay:<node_id>` sin asumir relación con el usuario local de Citadel), y registrar `.route("/u/:tenant/", any(proxy_request))` además de `/u/:tenant` para evitar `404` cuando un cliente/navegador agrega barra final `/`.
- **Cliente de túnel y daemon (`kernel/crates/ank-core/src/tunnel/`, `kernel/crates/ank-server/src/main.rs`):**
  - `protocol.rs`, `client.rs`, `ank-server/src/main.rs`: agregar campo opcional `node_id: Option<String>` en `ConnectConfig` (`aegis_connect.json`). Si existe y no está vacío, usarlo al abrir el WebSocket contra el relay y en `derive_public_tunnel_url`; si no existe, mantener fallback a `tenant`.
- **HTTP status, config y OAuth (`kernel/crates/ank-http/src/routes/`):**
  - `status.rs`: en `GET /api/system/connection-info`, emitir `qr_url` como `https://<relay>/u/<node_id>?tenant=<local_tenant>` cuando `node_id != local_tenant` (preservando `tunnel_url` limpia para `https://<relay>/u/<node_id>`).
  - `workspace.rs`: preservar `node_id` (y permitir recibirlo al guardar `orion_id_token`) al escribir `aegis_connect.json`.
  - `oauth_api/mod.rs`: prefijar `state` OAuth con `<node_id>.<nonce>` (cuando haya `node_id` remoto activo) para que `/oauth/callback/:provider` enrute al nodo correcto aun cuando múltiples usuarios compartan el tenant local `tavo`.
- **App móvil (`app/src/services/urlPolicy.ts`, `app/app/(auth)/login.tsx`):**
  - En `stripSecretsFromScannedUrl` / `handleBarCodeScanned`: leer primero `?tenant=` del QR escaneado (después limpiarlo de la URL guardada en `serverUrl`) y usar `extractTenantFromUrlPath` solo como fallback cuando no venga `?tenant=`. De este modo, al escanear `https://connect.orioncrea.com/u/nd_7f3a9c2b?tenant=tavo`, la app guarda `serverUrl = https://connect.orioncrea.com/u/nd_7f3a9c2b` y autocompleta `Tenant ID = tavo`.

---

## Acceptance Criteria

- [x] Dos instancias distintas de Aegis con el mismo `tenant` local (`tavo`) y distinto `node_id` (`nd_aaa`, `nd_bbb`) pueden conectarse simultáneamente al mismo `aegis-connect-relay` y atender tráfico en `/u/nd_aaa` y `/u/nd_bbb` sin colisión.
- [x] Instancias existentes con `aegis_connect.json` sin `node_id` continúan funcionando sin cambios (fallback automático a `tenant`).
- [x] `GET https://<relay>/u/<node_id>/` (con barra final) y `GET https://<relay>/u/<node_id>` responden ambos `200` a través del túnel.
- [x] Al escanear un QR `https://<relay>/u/<node_id>?tenant=<local_tenant>` en `app/app/(auth)/login.tsx`, `serverUrl` se guarda limpio como `https://<relay>/u/<node_id>` y `tenantInput` se autocompleta con `<local_tenant>`.
- [x] El bounce OAuth (`/oauth/callback/:provider`) enruta correctamente al túnel por `<node_id>` sin colisión entre usuarios homónimos.
- [x] Tests unitarios actualizados en `aegis-connect-relay`, `ank-core::tunnel`, `ank-http::routes::status` y `app/tests/`.

---

## Reconciliación (2026-12-18)

- El commit `60913b9` tiene el texto `(CORE-467)` en el mensaje, pero no implementa `node_id`: no hay `node_id` en `aegis-connect-relay`, `ank-core::tunnel`, `ank-http::routes::status`, `ConnectionQR` ni `login.tsx` de la app.
- Implementación real: `aegis-connect-relay` acepta `node_id` (header/query) y valida HMAC contra `aegis-relay:<node_id>` con fallback a tenant; `TunnelClient` y `ank-server` leen `node_id` de `aegis_connect.json` (o `ORION_ID_NODE_ID`); `derive_public_tunnel_url` y `/api/system/connection-info` generan `/u/<node_id>` y QR con `?tenant=<local_tenant>`; OAuth usa `state=<node_id>.<nonce>`; `workspace.rs` deriva/preserva `node_id` desde el token de Orion ID; la app guarda `serverUrl` limpio y autocompleta el tenant local desde `?tenant=`.
- Verificación local: `cargo test -p aegis-connect-relay` (10/10), `cargo test -p ank-core --lib tunnel` (5/5), `npm --prefix app test` (15/15), `tsc --noEmit` y `npm run lint` OK; `check_file_sizes` OK y `sync_tickets_master --report` sin discrepancias. Los tests de `ank-http` y `clippy --workspace` se validan en CI.

## Verification

```bash
cargo test -p aegis-connect-relay
cargo test -p ank-core --lib tunnel
cargo test -p ank-http --lib routes::status
npm --prefix app test
```
