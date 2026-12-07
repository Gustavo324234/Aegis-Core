# CORE-463: App Android: recepción push wake-up, descarga HTTPS de `Action Cards`, botones nativos y bandeja in-app

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 69 — Aegis Fuera de Casa (Aegis Connect WSS Público + App Móvil Offline-First)
- **Asignado a:** Shell Engineer
- **Depende de:** CORE-462

---

## Description

Con el canal `mobile_push` activo en el kernel y el relay (`CORE-462`), la app Android debe despertar al recibir un wake-up FCM data-only (incluso en Doze Mode o con la app cerrada), descargar el detalle completo de la `Proactive Action Card` directamente desde su `ank-server` por HTTPS (preservando la arquitectura zero-knowledge), y presentar al usuario la notificación nativa con botones **Aprobar** / **Descartar**, además de una bandeja in-app para gestionar propuestas pendientes o posponerlas (`snooze`).

Los builds locales o de forks sin `google-services.json` no deben fallar al compilar: la app debe degradar limpiamente a entrega por WebSocket activo + sincronización periódica (`WorkManager` / background fetch).

## Cambios Propuestos

- **Configuración FCM condicional en build (`app/plugins/withAegisAssistant.js`, `app/app.json`, `.github/workflows/publish-native.yml`):**
  - Soportar receptor nativo FCM (`FirebaseMessagingService` / Expo Notifications FCM) cuando `google-services.json` esté presente; en CI inyectarlo desde secreto `GOOGLE_SERVICES_JSON_B64` si existe, sin romper builds sin credenciales Firebase.
  - Mantener fallback automático a WebSocket + tarea periódica en background (`WorkManager`) cuando FCM no esté disponible.
- **Ciclo de vida del token y handler wake-up (`app/src/services/notificationService.ts`):**
  - Registrar el `device_id` y `push_token` en `POST /api/personal/devices/push-token` tras login y renovación de token; revocar con `DELETE /api/personal/devices/push-token/:device_id` en logout.
  - Al recibir el wake-up opaco (`event: "proactive_sync"`), consultar `GET /api/personal/proactive/cards` directo contra `ank-server` vía `buildUrl(serverUrl, ...)` y renderizar la notificación local con categoría `PROACTIVE_PROPOSAL` (`APPROVE_ACTION` / `DISMISS_ACTION`), soportando ejecución en segundo plano sin abrir la app.
- **Bandeja in-app de `Action Cards` (`app/app/(main)/` y `chat.tsx`):**
  - Añadir pantalla o modal/drawer de `Action Cards` pendientes con badge de contador en el header de `chat.tsx`.
  - Permitir **Aprobar**, **Posponer (`snooze`)** y **Descartar** con feedback optimista y manejo explícito de errores/offline (integrable con la cola delta de `CORE-465`).

## Acceptance Criteria

- [x] Tras autenticarse en Android con FCM habilitado, el dispositivo registra su `push_token` en `ank-server`; al cerrar sesión lo revoca.
- [x] Al llegar un wake-up data-only FCM con pantalla apagada/app cerrada, la app descarga las `Action Cards` directo desde `ank-server` por HTTPS y muestra la notificación con botones `Aprobar` y `Descartar`.
- [x] Pulsar `Aprobar` o `Descartar` en la notificación ejecuta la acción contra `ank-server` sin abrir obligatoriamente la UI principal.
- [x] Existe una bandeja in-app accesible desde `chat.tsx` que lista cards pendientes y soporta `approve`, `snooze` y `dismiss`.
- [x] Un build Android sin `google-services.json` compila en verde y degrada a WS + sync periódico sin crashes.
- [x] `cd app && npm run lint && npx tsc --noEmit` en verde.

## Verification

- `cd app && npx tsc --noEmit` → exit `0`.
- `cd app && npm run lint` → exit `0` (`0` errors).
- `.github/workflows/publish-native.yml` validado con `yaml.safe_load` → `YAML OK` (inyección condicional de `GOOGLE_SERVICES_JSON_B64`).
