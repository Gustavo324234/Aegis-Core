# CORE-443: UI de `Proactive Action Cards` de 1 clic, ajustes 24/7 + Telegram y migración de confirmaciones de WhatsApp

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Shell Engineer

---

## Description

Para que la proactividad de Aegis se sienta ágil y sin fricción, las propuestas preparadas por Aegis (incluyendo envíos pendientes de WhatsApp con `confirmation_required`, sugerencias de agenda, cumpleaños y hallazgos de vigilancias web) deben presentarse como **Tarjetas de Acción (*Proactive Action Cards*)** con botones de **1 clic** (*Aprobar*, *Posponer 1h*, *Descartar*) en lugar de obligar al usuario a escribir `"sí, confirmalo"` en el chat. Además, el usuario necesita controles claros para activar el **Modo Asistente 24/7**, vincular **Telegram** y elegir sus canales preferidos.

## Depende de

- `CORE-440` (`GET /api/personal/proactive/cards`, `POST /api/personal/proactive/:id/{approve,snooze,dismiss}`, `GET/PUT /api/personal/proactive/settings`).
- `CORE-442` (evento WebSocket `proactive_card` y rutas `/api/telegram/*`).

## Archivos Exactos a Modificar / Crear

1. `shell/ui/src/components/proactive/ProactiveActionCard.tsx` (nuevo)
2. `shell/ui/src/components/proactive/ProactiveTray.tsx` (nuevo — bandeja colapsable silenciosa en la parte superior del chat y widget en Dashboard)
3. `shell/ui/src/store/slices/chatSlice.ts` y `shell/ui/src/store/types.ts`
4. `shell/ui/src/components/ChatTerminal.tsx`
5. `shell/ui/src/components/Dashboard.tsx`
6. `shell/ui/src/components/ConnectedAccountsTab.tsx`
7. `shell/ui/src/i18n.ts` (claves `es` y `en`)
8. `app/src/components/ChatBubble.tsx` y `app/app/(main)/connected-accounts.tsx` (paridad en app móvil)

## Especificación Técnica Paso a Paso

### 1. Componente `ProactiveActionCard.tsx` y `ProactiveTray.tsx`
- Muestra ícono según `kind` (`send_whatsapp`, `send_telegram`, `create_calendar_event`, `log_expense`, `reschedule_reminder`, `web_action`), título claro, motivo breve (`rationale`), vista previa legible del payload (destinatario + texto editable si es un mensaje; monto + categoría si es un gasto; fecha/hora si es evento) y tres botones:
  - **Primario (`Aprobar` / `Enviar ahora` / `Agendar`):** llama `POST /api/personal/proactive/:id/approve` con estado de carga local y feedback visual inmediato (`✅ Listo`) sin bloquear el input del chat.
  - **Secundario (`Posponer 1h`):** llama `POST /api/personal/proactive/:id/snooze` (`{ "minutes": 60 }`).
  - **Terciario (`Descartar`):** llama `POST /api/personal/proactive/:id/dismiss`.
- **Comportamiento silencioso al abrir (`CORE-442`):** Al montar `ChatTerminal` o `Dashboard`, consulta `GET /api/personal/proactive/cards` y muestra la bandeja compacta arriba si hay propuestas o avisos pendientes **sin reproducir TTS automático**; solo eventos `proactive_card` nuevos recibidos en vivo con prioridad `high`/`critical` y voz activa anuncian un resumen corto.

### 2. Migración de Confirmaciones de WhatsApp a 1 Clic
- Cuando `manage_whatsapp(send_message)` genera un `PendingWhatsAppMessage` (`confirmation_required`), crear también su `proactive_proposal` asociada (o renderizar la tarjeta inline con botón **Enviar WhatsApp** directo a `/api/whatsapp/pending/:id/confirm` y **Cancelar** a `/api/whatsapp/pending/:id/cancel`), manteniendo compatibilidad si el usuario igual prefiere decir `"sí, envialo"` por voz.

### 3. Panel de Modo 24/7, Canales y Vinculación de Telegram (`ConnectedAccountsTab.tsx` + App)
- **Sección "Asistente 24/7 y Avisos Proactivos":**
  - Switch **Modo Asistente 24/7** (con nota clara de privacidad: *"Permite que Aegis trabaje para vos aunque cierres la sesión o se reinicie la PC; al apagarlo se borra al instante la llave de fondo"*).
  - Selector multi-opción de canales habilitados (`En la App/Web`, `WhatsApp`, `Telegram`) + nota informativa de que si ninguno está activo, Aegis guarda lo pendiente para la próxima charla.
  - Horario de descanso (*Quiet Hours*: desde `23:00` hasta `08:00`) y control deslizante/input de **Presupuesto diario de IA en segundo plano** (`5` a `200` chequeos/día).
- **Tarjeta de Telegram Bot:**
  - Input de `Bot Token` (creado con `@BotFather`), botón **Generar código de vinculación**, visualización clara del comando `/start 123456` para enviar desde Telegram, estado en vivo (`Conectado al chat #...`) y botón **Desvincular**.

## Reglas Críticas para el Implementador

- Usar `useShallow` en selectores de `useAegisStore` (`CORE-404`) para evitar re-renders innecesarios durante el streaming de tokens del chat.
- Todas las cadenas visibles deben existir en español e inglés en `shell/ui/src/i18n.ts` (`CORE-434`).
- Diseño responsive probado tanto en desktop como en móvil (`375x667`).

## Acceptance Criteria

- [ ] Las `ProactiveActionCard` ejecutan **Aprobar**, **Posponer 1h** y **Descartar** en 1 clic contra los endpoints REST sin enviar mensajes artificiales al chat ni consumir turnos de LLM.
- [ ] Un envío de WhatsApp con confirmación pendiente muestra botones interactivos **Enviar ahora** y **Cancelar** directamente en la interfaz.
- [ ] Desde `Cuentas Conectadas` se puede activar/desactivar Modo 24/7, configurar *Quiet Hours*, ajustar el presupuesto diario y vincular/desvincular un bot de Telegram con código de 6 dígitos.
- [ ] Tests en Vitest (`shell/ui/src/__tests__/`) cubriendo renderizado de `ProactiveActionCard`, clic en aprobar/descartar y actualización del store al recibir el evento WS `proactive_card`.
- [ ] `npx tsc --noEmit` y `npm test` en `shell/ui` en verde.
