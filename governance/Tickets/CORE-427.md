# CORE-427: Cierre de QA en vivo del sandbox — prompt, owner keys, agradecimientos y accesos de cuenta/app (QA-3, QA-4, QA-6, QA-7, QA-8, QA-9)

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Kernel Engineer + Shell Engineer

---

## Description

Lote de correcciones aplicadas **en vivo sin recompilación** durante la sesión de QA del sandbox (`:5173` Vite HMR + `:8090`). CORE-418/419 cerraron la iteración anterior; estos hallazgos aparecieron después y merecen su propio respaldo de gobernanza.

1. **QA-3 — capacidad de WhatsApp en el prompt:** `kernel/config/agents/chat_agent.md` endurece la regla de no inventar permisos de WhatsApp y explica el flujo de `manage_whatsapp`. Sandbox reiniciado sin rebuild; prompt recargado (4715 chars).
2. **QA-4 — owner sin gestor de keys:** `SettingsPanel.tsx` muestra `GlobalKeyManager` para `isOwner || isAdmin` (sin forzar `isAdmin`, porque `App.tsx` renderizaría `AdminDashboard`). Verificado `GET /api/admin/tenants` y `GET /api/router/keys/global?tenant_id=tavo` → 200, y `PUT /api/router/keys/global/:id` no-op → 200.
3. **QA-6 — agradecimientos 0 token en la UI:** `shell/ui/src/utils/thanksReply.ts` + `ChatTerminal.tsx` responden `gracias`/`thanks` sueltos sin enviar WS; cualquier pedido adicional sigue el flujo normal. Cubre texto escrito en la UI; voz/reintentos quedan en CORE-423.
4. **QA-7 — accesos de cuenta discoverables:** `SettingsPanel.tsx → Cuenta` expone conectar Orion ID / Google y descargar app; `TenantKeyManager.tsx → Motor IA → Aegis Connect` con link a Orion.
5. **QA-8 —App Android** fija en la cabecera del modal de Ajustes; `showQR` elevado al panel para abrirlo desde cualquier pestaña.
6. **QA-9 — QR con IP LAN:** `ConnectionQR.tsx` usa `http://192.168.1.8:8090` cuando el túnel apunta a loopback, con badge "Solo LAN", aviso, botón Copiar y pista de `/health` desde el celular.

## Acceptance Criteria

- [x] `:5173` y `:8090` operativos; `tsc --noEmit` limpio y Vitest 44/44 tras cada lote.
- [x] Prompt de QA-3 recargado en el sandbox sin compilación.
- [x] Owner ve y puede usar el gestor global de API keys sin caer en `AdminDashboard`.
- [x] `__wsSends === 0` para "gracias" suelto desde la UI; "gracias, hacé tal cosa" no se intercepta.
- [x] Desde Cuenta y desde Motor IA se accede a Orion ID, App Android y Google Calendar.
- [x] El QR ya no muestra `127.0.0.1:8083/u/tavo` como dirección del servidor.

## Notas

- Los ítems que sí requieren compilación están en CORE-421..CORE-426 y CORE-420 Fase B, agrupados en el lote final de `governance/SANDBOX_QA_BACKLOG.md`.
