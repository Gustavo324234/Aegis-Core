# CORE-461: App móvil: pairing QR universal, política HTTPS/WSS estricta y perfil dual Remoto/LAN

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Shell Engineer
- **Depende de:** CORE-460

---

## Description

Actualmente `app/app/(auth)/login.tsx` asume dominios `.orioncrea.com` y fuerza `targetEmail = 'admin'` en el modo Orion, mientras que `app/src/services/notificationService.ts` (`L65`, `L106`) y `app/app/(main)/connected-accounts.tsx` (`L51`, `L68`) concatenan `${serverUrl}/api/...` directamente en lugar de usar `buildUrl(serverUrl, ...)` (lo que rompe rutas `/u/<tenant>` y querystrings cuando se opera detrás del relay).

Además, `app/app.json` mantiene `usesCleartextTraffic: true` globalmente (`CORE-425`), por lo que la app no impide que un usuario o QR configure accidentalmente `http://` o `ws://` hacia un host público en 4G/5G.

## Cambios Propuestos

- **Pairing QR universal (`app/app/(auth)/login.tsx`, `app/src/stores/authStore.ts`, `app/src/services/secureStorage.ts`):**
  - Eliminar la heurística acoplada a `.orioncrea.com` y el hardcode `email = 'admin'` cuando hay `/u/<tenant>` u otro usuario configurado.
  - Soportar cualquier URL remota `https://` de relay (propio o BYO) escaneada por QR o ingresada manualmente, preservando `/u/<tenant>`, ruta, query y token de setup sin registrar secretos en logs.
- **Unificación de URL builder (`app/src/services/bffClient.ts`, `notificationService.ts`, `connected-accounts.tsx`):**
  - Reemplazar toda concatenación manual `${serverUrl}/api/...` por `buildUrl(serverUrl, ...)` para garantizar compatibilidad total con prefijos `/u/<tenant>`.
- **Política HTTPS/WSS estricta para hosts públicos (`app/src/services/bffClient.ts`):**
  - Implementar validador `isPrivateLanHost(host)` para rangos RFC1918 (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) y mDNS `.local`.
  - Rechazar `http://` y `ws://` en cualquier host público (no-RFC1918), actualizando automáticamente o exigiendo `https://` / `wss://` con error accionable.
- **Control de `usesCleartextTraffic` por build (`app/app.json`, `app/plugins/withAegisAssistant.js`):**
  - Desactivar `usesCleartextTraffic` automáticamente cuando `PLAY_STORE_BUILD=1`; mantenerlo habilitado en APKs directos exclusivamente para el fallback LAN explícito.
- **Perfil dual Remoto/LAN (`app/src/stores/authStore.ts`, `app/app/(main)/settings.tsx`):**
  - Almacenar `remoteServerUrl` y `localServerUrl` (cuando estén disponibles tras pairing/connection-info), priorizar `remoteServerUrl` (`https://`/`wss://`) al estar fuera de casa y permitir cambiar entre modo Remoto y LAN en 1 toque desde Settings.

## Acceptance Criteria

- [x] La app conecta mediante QR o URL manual contra cualquier relay `https://` (Hostinger o BYO) preservando `/u/<tenant>` sin hardcodear `.orioncrea.com` ni `'admin'`.
- [x] Todos los endpoints REST/WS de `app/` usan `buildUrl`/`buildWsUrl` (sin concatenaciones rotas con `/u/<tenant>`).
- [x] `bffClient` bloquea `http://`/`ws://` hacia hosts no-RFC1918 y valida `https://`/`wss://` obligatorio en modo remoto.
- [x] En `PLAY_STORE_BUILD=1`, el manifest Android generado no habilita `usesCleartextTraffic`; en builds directos se mantiene solo para fallback LAN.
- [x] El usuario puede alternar entre perfil Remoto y perfil LAN en 1 toque desde Settings sin re-escanear el QR.
- [x] `cd app && npm run lint && npx tsc --noEmit` y tests unitarios de `bffClient` / política de URL pasan en verde.

## Verification

- `cd app && npx tsc --noEmit` → exit `0`.
- `cd app && npm run lint` → exit `0` (`0` errors).
- `cd app && npm test` → `4 passed; 0 failed` (`tests/epic69_offline_and_url.test.mjs`).
