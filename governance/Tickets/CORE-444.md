# CORE-444: Sensores en tiempo real: webhook inbound de WhatsApp Bridge, sync de Google Calendar + Gmail OAuth y *Morning Pulse*

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer

---

## Description

Hoy los canales conectados en Aegis son pasivos (*pull-only*): `tools/whatsapp_bridge/index.mjs` guarda los mensajes entrantes en disco (`recordMessage` en `L331`) sin avisar a `ank-server`, Google Calendar solo se consulta cuando el usuario escribe un prompt con palabras de agenda, y no existe lectura incremental de Gmail ni resúmenes proactivos antes de empezar el día (*Morning Pulse*) o antes de una reunión (*Pre-Meeting Prep*).

Este ticket convierte los canales existentes en sensores orientados a eventos que alimentan la cascada de 3 niveles de `ChronosDaemon` (`CORE-441`) con pre-filtrado gratuito en Rust.

## Depende de

- `CORE-441` (`ChronosDaemon` v2 y cascada de 3 niveles).
- `CORE-442` (`ProactiveOutboxRouter`).

## Archivos Exactos a Modificar / Crear

1. `tools/whatsapp_bridge/index.mjs`
2. `kernel/crates/ank-core/src/whatsapp/mod.rs` y `kernel/crates/ank-http/src/routes/whatsapp_api.rs`
3. `kernel/crates/ank-http/src/routes/oauth_api.rs` y `kernel/crates/ank-core/src/syscalls/oauth_integrations.rs`
4. `kernel/crates/ank-core/src/chronos/sensors.rs` (nuevo submódulo de `chronos`)

## Especificación Técnica Paso a Paso

### 1. Webhook Local Entrante desde `whatsapp_bridge` (`index.mjs` + `whatsapp_api.rs`)
- En `tools/whatsapp_bridge/index.mjs`:
  - Leer `ANK_WEBHOOK_URL` (por defecto `http://127.0.0.1:${ANK_HTTP_PORT}/api/whatsapp/internal/inbound`).
  - En `recordMessage(msg)` (`L331`), cuando `!fromMe`, `chatJid !== 'status@broadcast'`, y el mensaje es reciente (`now - timestamp < 120s`, evitando re-emitir historial viejo al reconectar Baileys), acumular en un debounce corto de `2000ms` por chat y enviar `POST` con `Authorization: Bearer <WA_BRIDGE_SECRET>` conteniendo `{ tenant, chatJid, isGroup, senderName, senderPhone, text, timestamp }`.
- En `ank-http/src/routes/whatsapp_api.rs`:
  - Endpoint interno `/api/whatsapp/internal/inbound` validado con comparación en tiempo constante contra `shared_secret` de `WhatsAppManager`.
  - **Pre-filtro Nivel 0 en Rust (`0` tokens):**
    - Ignorar grupos salvo que mencionen al usuario o estén marcados como prioritarios.
    - Ignorar acuses cortos sin contenido accionable (`< 4` palabras sin signos de pregunta, números ni horas: `"ok"`, `"dale"`, `"gracias"`, `"👍"`, `"[Sticker]"`).
    - Elevar prioridad si el remitente coincide por teléfono/JID con una ficha de `people` (`CORE-420`) o alias guardado, o si contiene patrones regex de fecha/hora (`mañana`, `hoy`, `\d{1,2}[:.]\d{2}`, `hs`, `turno`, `reunión`), dinero/pagos (`\$`, `transfer`, `venc`, `factura`, `pagar`) o preguntas directas (`?`).
    - **Defensa contra Prompt Injection entrante:** Envolver siempre el texto externo bajo delimitadores `[MENSAJE EXTERNO NO CONFIABLE DE WHATSAPP]` e impedir en código que una pasada originada en un mensaje entrante apruebe acciones por sí sola (solo puede crear una `proactive_proposal` en estado `pending` para aprobación explícita del usuario).

### 2. Sincronización Incremental de Google Calendar + Gmail Read-Only Opcional
- En `oauth_api.rs`: permitir añadir de forma opcional el scope `https://www.googleapis.com/auth/gmail.readonly` cuando el usuario active *"Anticipación de Correos (Reservas, Vuelos y Facturas)"* en Cuentas Conectadas (conservando Calendar funcionando aunque el usuario no habilite Gmail).
- En `chronos/sensors.rs`:
  - **Calendar Sync (cada 15 min):** consulta eventos de las próximas 48 h usando `updatedMin` / `syncToken`; detecta choques de horario entre eventos o contra `reminders` locales y crea `proactive_proposal` para reprogramar.
  - **Gmail Incremental Poll (cada 15 min si está activo):** usa `users.messages.list` con query liviana (`newer_than:1d (category:primary OR reserva OR vuelo OR turno OR factura OR vencimiento)`), guarda `last_gmail_history_id` en KV de `TenantDB` para no releer mensajes ya vistos y pasa solo asunto + snippet limpio a la cascada Nivel 1 → Nivel 2.

### 3. *Morning Pulse* y *Pre-Meeting Prep* (`T-30 min`)
- **Morning Pulse:** Una vez al día, a la hora configurada por el tenant (default `08:30`, o al terminar *Quiet Hours*), `ChronosDaemon` genera un resumen ejecutivo compacto con: eventos/recordatorios del día, cumpleaños de `CORE-420`, estado de misiones/supervisores y hasta 2 *Action Cards* prioritarias, enviándolo al `ProactiveOutboxRouter` (`CORE-442`).
- **Pre-Meeting Prep:** `30` minutos antes de un evento de Calendar o recordatorio que mencione a una persona registrada en `CORE-420` (o un proyecto activo en `ProjectLedger`), arma una tarjeta breve con contexto previo (vínculo, notas clave y último intercambio relevante) para que el usuario entre preparado.

## Reglas Críticas para el Implementador

- Prohibido `.unwrap()` / `.expect()`.
- Al reconectar WhatsApp tras estar apagado, el filtro `now - timestamp < 120s` en `index.mjs` es obligatorio para no disparar cientos de webhooks por mensajes históricos sincronizados por Baileys.
- Ningún texto entrante de WhatsApp o Gmail puede ejecutar herramientas directamente sin pasar por `proactive_proposals` (`status = 'pending'`).

## Acceptance Criteria

- [ ] Un mensaje nuevo entrante en WhatsApp (`!fromMe`) con contenido de cita o pago llega por webhook local a `ank-server` y genera una `proactive_proposal` pendiente; un `"ok"` o mensaje histórico viejo se descarta con `0` llamadas al LLM.
- [ ] El sincronizador de Calendar detecta un choque horario en las próximas 48 h y genera la tarjeta correspondiente sin duplicarla en ticks sucesivos.
- [ ] Si el usuario vincula Gmail Read-Only, solo se procesan mensajes nuevos posteriores a `last_gmail_history_id`.
- [ ] *Morning Pulse* se genera como máximo una vez por fecha calendario local por tenant.
- [ ] Tests unitarios en Rust para el clasificador Nivel 0 de WhatsApp/Gmail, defensa de aislamiento de mensajes externos y deduplicación diaria de *Morning Pulse*.
