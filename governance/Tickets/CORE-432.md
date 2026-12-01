# CORE-432: Relay público `wss://` de Aegis Connect

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** Otras Características Consolidadas — roadmap de conectividad remota (fuera de las épicas cerradas)
- **Asignado a:** DevOps + Kernel Engineer + Shell Engineer

---

## Description

Dos criterios de CORE-424 dependen de un relay `wss://` público que hoy no existe: el host
Orion no resuelve y `aegistest.orioncrea.com` devuelve 502. Por decisión de scope confirmada
por Tavo el 2026-11-30, esos criterios se separan de EPIC 65 y pasan a esta ticket, dentro
del roadmap de Aegis Connect. CORE-424 conserva sus 3 criterios ya cumplidos y su compuerta
de CI.

El sandbox anuncia hoy un relay local (`ws://127.0.0.1:8083/ws/connect`) inalcanzable desde
el celular fuera de la Wi-Fi. No se debe inventar una URL pública a ciegas: tiene que existir
un host real, verificable desde otra red, antes de cambiar `aegis_connect.json`.

## Cambios propuestos

- Publicar el relay detrás de una URL `wss://` alcanzable y escribirla en `aegis_connect.json`
  sin exponer secretos en logs ni en el QR.
- Hacer que `/api/system/connection-info`, el QR y la UI muestren la URL pública resultante
  cuando exista; si no, degradar con claridad a **LOCAL IP** (`tunnel_status="local_only"`).
- Corregir el scanner de la app (`app/app/(auth)/login.tsx::handleBarCodeScanned`) para
  preservar `/u/<tenant>`, la ruta, la query y el token de setup, en modo local y remoto.
- Evitar que el modo Orion genere dominios inexistentes.

## Acceptance Criteria

- [ ] Existe un relay `wss://` público verificable desde otra red (no loopback, no LAN).
- [ ] `aegis_connect.json` apunta a ese relay y `/api/system/connection-info` reporta
      `tunnel_status="remote"` con la URL pública.
- [ ] Escanear el QR desde la app conecta sin depender de la misma Wi-Fi.
- [ ] El scanner conserva `/u/<tenant>`, ruta, query y token de setup.
- [ ] No se filtran tokens ni secretos en logs ni en el QR.
- [ ] Sin relay público, la UI degrada a LOCAL IP sin anunciar túnel activo.
- [ ] `cargo check --workspace`, `tsc --noEmit` y tests en verde (validación en GitHub).

## Notas

- Bloqueo externo: no hay host público disponible todavía. La ticket queda en 📥 Todo hasta
  que Tavo provea o apruebe un host; no se simula el túnel.
- CORE-426 (regla de Firewall/UAC) sigue siendo el camino válido para LAN mientras tanto.
- CORE-433 (calendario/agenda) es una ticket distinta; la numeración se corrigió el
  2026-12-01 para respetar la decisión de scope de CORE-424 → CORE-432.
