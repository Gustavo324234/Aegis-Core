# CORE-445: App Android: `NotificationListenerService` nativo con *allowlist* anti-OTP y acciones rápidas hacia `ank-server`

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Shell Engineer

---

## Description

Actualmente `app/src/services/notificationService.ts` es un stub en memoria (`MAX_HISTORY = 20`) que solo escucha notificaciones locales emitidas por Expo, sin acceso al `NotificationListenerService` real de Android ni envío al servidor Aegis.

Este ticket implementa la escucha nativa de notificaciones Android en la app móvil (`app/`) bajo un modelo de **privacidad estricta por *allowlist*** (apagado por defecto, filtrado anti-OTP/2FA en el teléfono antes de enviar) y añade soporte de botones rápidos (*Aprobar* / *Descartar*) en las notificaciones que Aegis muestra en Android.

## Depende de

- `CORE-440` (`POST /api/personal/proactive/:id/{approve,dismiss}`).
- `CORE-442` (`ProactiveOutboxRouter`).

## Archivos Exactos a Modificar / Crear

1. `app/plugins/withAegisAssistant.js` (declaración Android de `NotificationListenerService` + módulo puente Kotlin/Java)
2. `app/src/services/notificationService.ts`
3. `app/app/(main)/settings.tsx` (sección de *Allowlist* de aplicaciones escuchadas y botón para abrir permisos del sistema Android `ACTION_NOTIFICATION_LISTENER_SETTINGS`)
4. `kernel/crates/ank-http/src/routes/personal.rs` (`POST /api/personal/mobile-notifications`)

## Especificación Técnica Paso a Paso

### 1. Servicio Nativo Android + Puente JS (`withAegisAssistant.js` + `notificationService.ts`)
- Registrar `AegisNotificationListenerService` en `AndroidManifest.xml` con permiso `android.permission.BIND_NOTIFICATION_LISTENER_SERVICE`.
- **Filtrado local obligatorio en el teléfono ANTES de cualquier envío de red:**
  1. Ignorar notificaciones del propio paquete de Aegis (`com.aegis...`), notificaciones persistentes de reproducción multimedia/sistema (`FLAG_ONGOING_EVENT`) y resúmenes de grupo vacíos.
  2. **Allowlist estricta:** Solo procesar paquetes incluidos explícitamente por el usuario en `allowedNotificationPackages` (`secureStorage`), por ejemplo billeteras/bancos (`com.mercadopago.wallet`, apps bancarias), apps de envíos o calendario. Por defecto la lista nace **vacía** (`[]`).
  3. **Filtro Anti-OTP / 2FA local:** Si el título o cuerpo contiene códigos de verificación (`/\b\d{4,8}\b/` combinado con palabras `código`, `code`, `OTP`, `token`, `clave`, `verificación`, `2FA`, `no compartas`), **descartar en el dispositivo sin enviar jamás al servidor**.
- Enviar lotes autenticados con cabeceras Citadel a `POST /api/personal/mobile-notifications`: `{ package_name, app_label, title, body, posted_at_ms, dedup_key }`.

### 2. Recepción en `ank-http` y Enlace con `ChronosDaemon` (`personal.rs`)
- Deduplicar `dedup_key` en ventana de 24 h por tenant.
- Si el texto coincide con un pago/compra/transferencia bancaria (`$`, `Pagaste`, `Transferiste`, `Compra aprobada`), Nivel 0/1 pre-arma automáticamente una `proactive_proposal` de tipo `log_expense` con monto y categoría inferida para que el usuario la asiente en su Ledger con 1 toque.

### 3. Botones de Acción Rápida en Notificaciones de Aegis en Android
- Configurar `Notifications.setNotificationCategoryAsync('PROACTIVE_PROPOSAL', [...])` en Expo con dos acciones nativas: **Aprobar (`APPROVE_ACTION`)** y **Descartar (`DISMISS_ACTION`)** que llaman directamente a `/api/personal/proactive/:id/{approve,dismiss}` en segundo plano sin obligar a abrir toda la app.

## Reglas Críticas para el Implementador

- Nunca habilitar escucha global de todas las apps del teléfono por defecto: la *allowlist* explícita y el filtro anti-OTP local son requisitos innegociables de seguridad.
- No romper la compilación Expo / Gradle Android existente (`CORE-417` / `CORE-425`).

## Acceptance Criteria

- [ ] Con la *allowlist* vacía (estado inicial), `notificationService.ts` envía `0` notificaciones a `ank-server`.
- [ ] Una notificación de una app en *allowlist* que contenga un código OTP/2FA es bloqueada localmente en el cliente antes de hacer `fetch`.
- [ ] Una notificación de gasto de una billetera habilitada llega a `/api/personal/mobile-notifications` y crea una `proactive_proposal` (`log_expense`) lista para aprobar en 1 toque.
- [ ] Tests unitarios en TypeScript para el filtro anti-OTP y filtro de *allowlist*, más test en Rust para deduplicación en `/api/personal/mobile-notifications`.
