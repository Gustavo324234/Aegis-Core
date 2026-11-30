# CORE-425: APK Android con HTTP claro habilitado y errores de login accionables (QA-13)

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Crítica
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Shell Engineer + DevOps

---

## Description

El celular llega al backend y las credenciales son correctas (login desde navegador y desde PC → 200), pero la app muestra `Login Failed`. El APK de nightly no contiene `usesCleartextTraffic` ni `networkSecurityConfig`; en Android 9+ el default es `false`, por lo que el `fetch` a `http://192.168.1.8:8090` es bloqueado por el sistema. Además el alert ocultaba el motivo real bajo un genérico `Connection error: ...`.

## Fix propuesto

- Agregar `expo-build-properties` con `android.usesCleartextTraffic=true` (`app/app.json`, `app/package.json`).
- `bffClient.login` debe propagar `HTTP <status>: <body>` y `login.tsx` mostrar ese texto sin prefijos engañosos.
- Instalar dependencias y regenerar el APK; verificar el manifest del binario resultante.
- Probar login desde la app en LOCAL IP con `http://192.168.1.8:8090`.

**Estado del build:** `npm install` limpio; se agregó `query-string@^7.1.3` porque `expo-router@4.0.22` lo importa sin declararlo. `gradlew.bat assembleRelease --no-daemon` → **BUILD SUCCESSFUL in 33m 51s**. Artefacto: `app/android/app/build/outputs/apk/release/app-release.apk` (94.331.440 bytes), copiado a `tools/agent_sandbox/server_data/aegis-android.apk`. SHA-256 `53c1d4e4bcf116f2583db6f1d2765d56ce7b223d10a36b05ffca45c10ee6805a`. Manifest verificado: `android:usesCleartextTraffic="true"`; confirmado además con `aapt dump xmltree <apk> AndroidManifest.xml` sobre el artefacto final (`android:usesCleartextTraffic=0xffffffff`).
**Descarga desde el celular:** nuevos `GET /api/system/apk/status` y `GET /api/system/apk` en `routes/status.rs`; `ConnectionQR.tsx` usa `http://<IP-LAN>:8090/api/system/apk` en el QR y deja el nightly como alternativa. Requiere rebuild del backend y la regla de firewall de CORE-426.

## Acceptance Criteria

- [x] El APK generado contiene `android:usesCleartextTraffic="true"` en el manifest.
- [ ] La app logea en el sandbox con usuario `tavo` y la password del owner. (Pendiente: instalar el APK en el celular; requiere firewall de CORE-426.)
- [ ] Un error HTTP se muestra con status y motivo en el alert. (Pendiente de prueba en el celular.)
- [x] `npm install` en `app/` y build del APK completos; SHA-256 del artefacto registrado (`53c1d4e4bcf116f2583db6f1d2765d56ce7b223d10a36b05ffca45c10ee6805a`).
