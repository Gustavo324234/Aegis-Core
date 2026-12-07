# CORE-432: Publicación del relay público `wss://` en Hostinger VPS (Caddy + TLS), empaquetado CI y validación 4G/5G

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** DevOps + Kernel Engineer
- **Depende de:** CORE-460

---

## Description

Dos criterios de `CORE-424` dependían de un relay `wss://` público inexistente: el host Orion no resolvía y `aegistest.orioncrea.com` devolvía `502`. Por decisión de scope confirmada el `2026-11-30`, esos criterios se separaron de `EPIC 65` hacia este ticket, el cual queda oficialmente absorbido dentro de **EPIC 69** (Ola 0, inmediatamente después de `CORE-460`).

Actualmente el sandbox anuncia un relay local (`ws://127.0.0.1:8083/ws/connect`) inalcanzable desde el celular fuera de la Wi-Fi. La topología definida para EPIC 69 es desplegar `aegis-connect-relay` en el **VPS actual de Hostinger** detrás de **Caddy con TLS automático** en un subdominio dedicado (`wss://<host>/ws/connect`), manteniendo soporte **BYO-relay** configurable (`aegis_connect.json` / `AEGIS_CONNECT_RELAY`) para despliegues self-hosted.

## Cambios Propuestos

- **Empaquetado CI de `aegis-connect-relay` (`.github/workflows/publish-native.yml`):**
  - Compilar e incluir el binario `aegis-connect-relay` en el artefacto `linux-x86_64` compilado en `ubuntu-22.04` (respetando el baseline `GLIBC_2.35` y el paso *Verify glibc baseline* de `CORE-459`).
  - Publicar el binario junto con los assets de release/nightly para despliegues reproducibles.
- **Templates de despliegue reproducible (`installer/relay/`):**
  - `aegis-connect-relay.service`: unidad `systemd` hardened (`DynamicUser=yes`, `NoNewPrivileges=yes`, `AEGIS_RELAY_PORT`, `AEGIS_RELAY_SECRET`, `AEGIS_RELAY_ALLOW_DEV_TOKENS=false`).
  - `Caddyfile`: reverse proxy HTTPS/WSS automático con upgrade WebSocket transparente, soporte `/ws/connect`, `/u/*`, `/oauth/callback/*` y `/push/wake` (con timeouts compatibles con WebSockets persistentes).
  - Documentación paso a paso en `installer/README.md` para Hostinger VPS y para usuarios BYO-relay.
- **Despliegue y configuración de instancia (`aegis_connect.json`):**
  - Desplegar `aegis-connect-relay` en el VPS de Hostinger detrás de Caddy y verificar TLS + `/health` + handshake `wss://` desde red externa (4G/5G).
  - Generar/provisionar tokens HMAC firmados con `AEGIS_RELAY_SECRET` y escribir `relay_url` público en `aegis_connect.json` sin exponer secretos en logs ni en el QR.
  - Confirmar que sin relay público configurado (o apuntando a loopback), `/api/system/connection-info` y la UI degradan claramente a **LOCAL IP** (`tunnel_status="local_only"`).

## Acceptance Criteria

- [x] `publish-native.yml` compila y empaqueta `aegis-connect-relay` para Linux x86_64 verificando `GLIBC_2.35` máximo (`objdump -T`).
- [x] Existen templates reproducibles en `installer/relay/` (`systemd` + `Caddyfile`) y guía de operación en `installer/README.md` (Hostinger VPS + BYO-relay).
- [x] Existe un relay `wss://` público corriendo en el VPS Hostinger detrás de TLS (`npm-app-1` / Let's Encrypt en `wss://connect.orioncrea.com/ws/connect`), verificable desde red externa (`200` `/health`, `101 Switching Protocols` WSS).
- [x] `aegis_connect.json` apunta al relay `wss://` y `GET /api/system/connection-info` reporta túnel remoto activo (`tunnel=Some("https://connect.orioncrea.com/u/tavo") status=active`) con `qr_url` pública `https://connect.orioncrea.com/u/tavo`.
- [x] Escanear el QR desde la app móvil conecta por 4G/5G sin depender de la misma Wi-Fi ni abrir puertos en el router del usuario (verificado en dispositivo físico con APK release de EPIC 69 el `2026-12-07`, incluyendo `ws/chat` y `ws/siren` activos).
- [x] No se filtran tokens ni `AEGIS_RELAY_SECRET` en logs, QR ni respuestas públicas.
- [x] Sin relay público, la UI degrada a `LOCAL IP` sin anunciar túnel remoto activo.

## Verification

```bash
# 1. Baseline glibc y compilación release del relay
cargo build --release -p aegis-connect-relay
objdump -T target/release/aegis-connect-relay | grep -o 'GLIBC_[0-9][0-9.]*' | sort -Vu | tail -1

# 2. Verificación externa del relay (desde host fuera de LAN / red móvil)
curl -fsS https://<relay-host>/health

# 3. Verificación de connection-info en ank-server conectado al relay
curl -fsS -H "x-citadel-tenant: <tenant>" -H "x-citadel-key: <key>" http://127.0.0.1:8090/api/system/connection-info
```

## Notas

- `CORE-433` (calendario/agenda) es una ticket distinta; la numeración se corrigió el `2026-12-01` para respetar la separación `CORE-424` → `CORE-432`.
- `CORE-426` (regla de Firewall/UAC) sigue siendo el camino válido para uso local en LAN.
- `2026-12-06`: Desplegado `aegis-connect-relay v0.1.5` en Hostinger VPS (`2.24.90.189`, `/usr/local/bin/aegis-connect-relay`, backup `.bak-20260525`) con `/etc/aegis-relay/relay.env` (`chmod 600`, `AEGIS_RELAY_ALLOW_DEV_TOKENS=false`) y TLS Let's Encrypt en `npm-app-1` (`connect.orioncrea.com`, expira `2027-03-07`). Verificado desde red externa: `/health` (`200 {"status":"ok"}`), `/ws/connect` inválido (`401`), `/push/wake` inválido (`401`), `/oauth/callback/google?state=malformed` (`400`), `https://aegis.orioncrea.com/` (`200`), handshake WSS real con HMAC (`101 Switching Protocols`), y `tools/agent_sandbox/server_data/aegis_connect.json` configurado (ignorado por `.gitignore`).
- `2026-12-07`: Verificado end-to-end con APK release de EPIC 69 desde teléfono físico en 4G/5G: pairing por QR hacia `https://connect.orioncrea.com/u/tavo`, `/api/system/connection-info` (`status=active`), `ws/siren` y chat ReAct en tiempo real funcionando fuera de Wi-Fi.
