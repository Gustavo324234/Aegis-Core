# CORE-424: Acceso remoto real desde la app / Aegis Connect (QA-10)

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Kernel Engineer + Shell Engineer + DevOps

---

## Description

El sandbox anuncia un túnel "activo" que en realidad apunta a un relay local (`ws://127.0.0.1:8083/ws/connect`), inalcanzable desde el celular. Además:

- `app/app/(auth)/login.tsx::handleBarCodeScanned` toma solo `url.origin` y descarta el prefijo `/u/<tenant>`.
- El modo Orion de la app construye `https://<id>.aegis.orioncrea.com`, dominio que no resuelve (`tavo`, `gustavo-creative`); `aegistest.orioncrea.com` devuelve 502.
- El usuario no tiene una URL pública usable para conectar el celular fuera de la Wi-Fi.

## Fix propuesto

- Publicar el relay detrás de una URL WSS alcanzable y escribirla en `aegis_connect.json` (sin exponer secretos en logs).
- Hacer que el QR/UI muestre la URL pública resultante y que la app la use tal cual (preservando ruta/query).
- Corregir el scanner para distinguir modo local vs. remoto sin perder `/u/<tenant>` ni el token de setup.
- Si el host Orion definitivo no está disponible, degradar con claridad a modo **LOCAL IP** en vez de fingir túnel activo.

**Estado del código:** `relay_target_is_loopback()` en `routes/status.rs` → `tunnel_status="local_only"` + `tunnel_message`; el QR usa la IP LAN. Test puntual `relay_target_is_loopback_detects_local_relays_only ... ok`. `aegis_connect.json` sigue con `ws://127.0.0.1:8083/ws/connect`: **no hay relay público real**, así que no se inventó una URL `wss://` a ciegas. Mientras tanto el camino válido es LAN + CORE-426.

## Acceptance Criteria

- [x] `/api/system/connection-info` deja de anunciar "túnel activo" cuando el relay apunta a loopback: reporta `tunnel_status="local_only"` y `tunnel_message`, y el QR usa la IP LAN.
- ➡️ Relay `wss://` público verificable desde otra red → **movido a CORE-432** (decisión de scope 2026-11-30; no hay host público disponible).
- ➡️ Escanear el QR desde la app conecta sin depender de la misma Wi-Fi → **movido a CORE-432** (depende del relay público).
- [x] El modo Orion no genera dominios inexistentes; la UI indica que el relay es local y ofrece LOCAL IP.
- [x] No se filtran tokens en logs ni en el QR.
- [x] `cargo check --workspace`, `tsc --noEmit` y tests en verde.

## Reconciliación (2026-12-18)

- PR #392 mergeado en `main` con CI en verde.
- Los dos criterios remotos fueron movidos a `CORE-432` por la decisión de alcance del 2026-11-30; `CORE-432` está Done (relay público `wss://` en VPS).
- El QA físico remoto pendiente se sigue en `CORE-466`.
