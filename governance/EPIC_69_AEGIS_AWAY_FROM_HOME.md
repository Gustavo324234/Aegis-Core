# EPIC 69 — Aegis Fuera de Casa (`Aegis Connect WSS` Público + App Móvil Offline-First)

- **Fecha:** 2026-12-06
- **Autor:** Arquitecto IA
- **Estado:** 🚧 En Curso (`7/9` Done — `CORE-432` y `CORE-460`..`CORE-465` Done; `CORE-466` en curso; `CORE-467` pendiente)
- **Prerrequisito:** `EPIC 68` cerrada en `main` (`CORE-451`..`CORE-456`) y `CORE-459` (baseline glibc `2.35` en Linux x86_64)

---

## 1. Decisión Arquitectónica

Con `EPIC 68` cerrada y la base de código modularizada, el siguiente salto funcional es habilitar que el usuario opere su nodo Aegis desde cualquier red (4G/5G, fuera de casa) con latencia baja, seguridad de transporte estricta y resiliencia ante cortes de conectividad.

La auditoría previa del código detectó **cuatro brechas reales** que condicionan el diseño:
1. **`aegis-connect-relay` y `TunnelClient` solo proxifican HTTP buffered** (hasta `16 MiB`, timeout `30s`) y no soportan upgrade ni multiplexado WebSocket (`/ws/chat/:tenant`), además de mantener hardcodes en `ank-server/src/main.rs` (`aegistest.orioncrea.com` y `127.0.0.1:8083`).
2. **`ProactiveOutboxRouter` carece de canal móvil 24/7:** hoy solo despacha a WebSocket activo, Telegram y WhatsApp; no existe tabla de dispositivos ni endpoint push.
3. **OAuth móvil fragmentado:** `app/src/services/oauthService.ts` usa esquema custom `aegis://oauth/*` y `androidClientId` vacío para Google, desacoplado del flujo PKCE de `ank-http/src/routes/oauth_api`.
4. **Persistencia móvil limitada y sin cola offline:** `chatStore.ts` guarda hasta 50 mensajes en `expo-secure-store` (inadecuado para historial o colas), y las mutaciones offline (mensajes de chat, acciones de `Action Cards`, `mobile-notifications`) se pierden.

**Decisiones cerradas para EPIC 69:**
1. **Hosting del relay público (`CORE-432`):** Desplegar `aegis-connect-relay` en el **VPS actual de Hostinger** detrás de **Caddy con TLS automático** en un subdominio dedicado (`wss://<host>/ws/connect`), manteniendo soporte **BYO-relay** configurable (`aegis_connect.json` / `AEGIS_CONNECT_RELAY`) y eliminando URLs hardcodeadas.
2. **Protocolo de Túnel v2 (`CORE-460`):** Extender `TunnelFrame` en `aegis-connect-relay` y `ank-core::tunnel::TunnelClient` para **multiplexar WebSockets** (`WsOpen`, `WsAccepted`, `WsRejected`, `WsData`, `WsClose` por `stream_id: Uuid`), preservando `Sec-WebSocket-Protocol` (auth Citadel), ping/pong, límites de concurrencia y backpressure acotado.
3. **Push 24/7 zero-knowledge (`CORE-462`, `CORE-463`):** **FCM wake-up opaco vía relay** (`POST /push/wake` autenticado con token/HMAC del tenant). El push nunca transporta texto privado ni PII hacia Google; solo despierta la app Android incluso en Doze Mode para que descargue la `Action Card` directo desde `ank-server` por HTTPS y muestre acciones nativas (`Aprobar` / `Descartar`) + bandeja in-app. En builds sin `google-services.json`, degrada a WS activo + `WorkManager`.
4. **OAuth móvil unificado sobre HTTPS (`CORE-464`):** **Callback HTTPS fijo en el relay** (`/oauth/callback/:provider`) que resuelve `<tenant>` desde el prefijo del `state` (`<tenant>.<nonce>`) y reenvía sin estado hacia el túnel del tenant sin almacenar ni loguear tokens; `ank-server` completa PKCE S256 en `TenantDB` y retorna `aegis://oauth-done` para `WebBrowser.openAuthSessionAsync`.
5. **App móvil Offline-First (`CORE-465`):** Migrar persistencia de chat y `Action Cards` de `expo-secure-store` a **`expo-sqlite`** (dejando `SecureStore` solo para credenciales), con **cola delta FIFO** para chat, decisiones de `Action Cards` y `mobile-notifications`, idempotencia (`client_msg_id`, `claim_pending_proposal`, `dedup_key`) y pull incremental por cursor (`GET /api/personal/sync/delta?since=...`).
6. **Seguridad de transporte y perfil dual (`CORE-461`):** Forzar `https://` / `wss://` en todo host fuera de RFC1918 (`10.x`, `172.16-31.x`, `192.168.x`), desactivar `usesCleartextTraffic` cuando `PLAY_STORE_BUILD=1`, mantener fallback LAN HTTP explícito en APKs directos y ofrecer perfil dual Remoto/LAN con cambio en 1 toque.

---

## 2. Invariantes Obligatorias

> **LEER ANTES DE EJECUTAR CUALQUIER TICKET DE EPIC 69:**
> 1. **Zero-Panic y Zero-Warnings:** prohibido `.unwrap()` / `.expect()` en código Rust de producción (`clippy::unwrap_used`, `clippy::expect_used`). Todo el workspace debe pasar `cargo fmt --all -- --check` y `cargo clippy --workspace -- -D warnings`.
> 2. **Zero-Knowledge en Push y Relay:** el payload FCM enviado por `POST /push/wake` solo puede incluir señales opacas (`event: "proactive_sync"`, `proposal_id`, `priority`); **prohibido** enviar contenido de mensajes, resúmenes o PII a FCM. El relay jamás persiste tokens OAuth ni credenciales de usuario.
> 3. **HTTPS/WSS estricto en hosts públicos:** la app móvil (`app/`) debe rechazar `http://` y `ws://` para cualquier destino fuera de rangos privados RFC1918 (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`).
> 4. **Aislamiento multi-tenant intacto:** no relajar chequeos de `TenantDB`, `CitadelAuthenticated` ni la vinculación HMAC/token por tenant en el relay y en `/oauth/callback/:provider`.
> 5. **Límite de tamaño y arquitectura modular (`tools/check_file_sizes.py`):** ningún archivo fuente nuevo o modificado puede superar `1,200` líneas. Si `aegis-connect-relay` u otro módulo crece por encima de ~`700` líneas, dividirlo en submódulos cohesivos. No agregar verticales de negocio dentro de `ank-core`.
> 6. **Compatibilidad glibc 2.35 en CI (`CORE-459`):** todo binario publicado para Linux x86_64 (incluido `aegis-connect-relay`) debe compilar en `ubuntu-22.04` y pasar la verificación de símbolos `GLIBC_2.35`.

---

## 3. Mapa de Tickets y Orden de Ejecución

| Ola | ID | Tipo | Título | Depende de | Estado |
|---|---|---|---|---|---|
| 0 | [CORE-460](./Tickets/CORE-460.md) | feat | Protocolo de Túnel v2: multiplexado WebSocket en `aegis-connect-relay` + `TunnelClient` y URL pública dinámica | — | ✅ Done |
| 0 | [CORE-432](./Tickets/CORE-432.md) | feat | Publicación del relay público `wss://` en Hostinger VPS (Caddy + TLS), empaquetado CI y validación 4G/5G | CORE-460 | ✅ Done |
| 1 | [CORE-461](./Tickets/CORE-461.md) | feat | App móvil: pairing QR universal, política HTTPS/WSS estricta y perfil dual Remoto/LAN | CORE-460 | ✅ Done |
| 1 | [CORE-462](./Tickets/CORE-462.md) | feat | Canal push 24/7 zero-knowledge (`mobile_push`): `TenantDB`, `ProactiveOutboxRouter` y `/push/wake` FCM en el relay | CORE-460 | ✅ Done |
| 1 | [CORE-463](./Tickets/CORE-463.md) | feat | App Android: recepción push wake-up, descarga HTTPS de `Action Cards`, botones nativos y bandeja in-app | CORE-462 | ✅ Done |
| 1 | [CORE-464](./Tickets/CORE-464.md) | feat | OAuth móvil unificado sobre HTTPS: bounce stateless `/oauth/callback/:provider` en el relay + PKCE `ank-server` | CORE-460 | ✅ Done |
| 2 | [CORE-465](./Tickets/CORE-465.md) | feat | App móvil offline-first (`expo-sqlite`): cola delta FIFO y sync incremental idempotente en `ank-http` | CORE-461, CORE-463 | ✅ Done |
| 2 | [CORE-466](./Tickets/CORE-466.md) | test | Suite QA E2E "Fuera de Casa", telemetría de túnel/sync, docs y reconciliación de `CORE-424`/`CORE-425` | CORE-432, CORE-464, CORE-465 | 🚧 In Progress |
| 2 | [CORE-467](./Tickets/CORE-467.md) | feat | Identificador global único de nodo (`node_id`) en Aegis Connect desacoplado del tenant local | CORE-432, CORE-460, CORE-461 | 📝 Pending |

```mermaid
flowchart LR
    C460["CORE-460: Túnel v2 WS + URL dinámica"] --> C432["CORE-432: Relay wss:// VPS + Caddy + CI"]
    C460 --> C461["CORE-461: App QR universal + HTTPS/WSS + Dual"]
    C460 --> C462["CORE-462: Push 24/7 zero-knowledge (Kernel + Relay)"]
    C460 --> C464["CORE-464: OAuth móvil HTTPS bounce + PKCE"]
    C462 --> C463["CORE-463: Android FCM wake + Action Cards"]
    C461 --> C465["CORE-465: App offline-first expo-sqlite + Sync"]
    C463 --> C465
    C432 --> C466["CORE-466: QA E2E 4G/5G + Docs + Reconciliación"]
    C464 --> C466
    C465 --> C466
    C432 --> C467["CORE-467: node_id único multiusuario"]
    C461 --> C467
```

*(Nota: en Ola 1, `CORE-461`, `CORE-462` y `CORE-464` pueden desarrollarse en paralelo una vez cerrado `CORE-460`.)*

---

## 4. Relación con Tickets Previos

- **`CORE-432` absorbido:** separado originalmente de `CORE-424` (`EPIC 65`) por decisión de alcance del `2026-11-30` y listado hasta ahora en *Otras Características Consolidadas*, pasa oficialmente a **EPIC 69** como el ticket de publicación e infraestructura del relay en el VPS Hostinger.
- **Reconciliación de `EPIC 65` (`CORE-424`, `CORE-425`):** `CORE-466` verifica en campo (4G/5G real) y cierra formalmente los criterios remotos pendientes de `CORE-424` y la política de transporte de `CORE-425`.

---

## 5. Criterios Globales de Cierre de EPIC 69

- `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace` y `cargo clippy --workspace -- -D warnings -D clippy::unwrap_used -D clippy::expect_used` en verde.
- `cd app && npm run lint && npx tsc --noEmit` y tests unitarios de `syncEngine`/`offlineDb` en verde.
- `cd shell/ui && npx tsc --noEmit && npm run lint -- --max-warnings 0 && npm test && npm run build` en verde.
- `python tools/check_file_sizes.py --check` en verde (`0` violaciones) y `python tools/sync_tickets_master.py --report` con `0` discrepancias.
- QA real aprobado en dispositivo Android fuera de la Wi-Fi (4G/5G): pairing QR, chat WebSocket en vivo, OAuth Google + Spotify HTTPS, wake-up push de `Action Card` en Doze Mode y sincronización offline tras modo avión sin duplicados.
