# CORE-456: Modularización de componentes monolíticos en `shell/ui` (`SettingsPanel`, `VideoStudioPanel`, `ConnectedAccountsTab`, `ChatTerminal`)

- **Tipo:** refactor
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 68 — Modularización Quirúrgica y Salud del Código
- **Asignado a:** Shell Engineer

---

## Description

Cuatro componentes centrales de `shell/ui/src/components/` superan las `1,300` líneas mezclando múltiples pestañas, estado local complejo y lógica de renderizado. Se deben dividir en subcomponentes cohesivos por carpeta conservando intactos los exports públicos, las claves `i18n`, el comportamiento de accesibilidad y el bundle splitting.

## Plan de Subcomponentes (`shell/ui/src/components/`)

1. **`SettingsPanel.tsx` (`1,594` LOC) → `settings/` + `SettingsPanel.tsx` (~250 LOC):**
   - `settings/personaUtils.ts`: tipos `PersonaData`, `GlobalProviderEntry`, `parsePersonaString`, `composePersonaString`.
   - `settings/AssistantProfileTab.tsx`: identidad del asistente, estilo, avatar, voz y configuración 24/7.
   - `settings/MotorAiTab.tsx`: wrapper de `RouterConfigTab` + `GlobalKeyManager` para `owner`/`admin`.
   - `settings/AccountTab.tsx`: accesos de conexión, gestión de subusuarios (`owner`), cambio de contraseña y QR móvil.
   - `settings/SystemTab.tsx`: logs, métricas, backup/restore y entrenamiento.
2. **`VideoStudioPanel.tsx` (`1,477` LOC) → ampliar `video_studio/`:**
   - Extraer `SceneListEditor.tsx`, `ProviderConfigDrawer.tsx` y `RenderProgressBar.tsx` hacia `components/video_studio/`, dejando `VideoStudioPanel.tsx` bajo `700` líneas.
3. **`ConnectedAccountsTab.tsx` (`1,449` LOC) → `connected_accounts/` + `ConnectedAccountsTab.tsx` (~200 LOC):**
   - `types.ts` y utilidades (`getApiBase`, `formatEpochTime`).
   - `OAuthProvidersSection.tsx`: Google Calendar/Gmail y Spotify.
   - `WhatsAppBridgeSection.tsx`: QR, estado, rate limiting y cola de confirmación.
   - `TelegramBotSection.tsx`: configuración de bot token y whitelist de chat IDs.
4. **`ChatTerminal.tsx` (`1,347` LOC) → `chat/` + `ChatTerminal.tsx` (~450 LOC):**
   - `chat/ChatHeader.tsx`: cabecera limpia, selector de modelo/modo y acciones de vista.
   - `chat/MessageList.tsx`: renderizado Markdown/GFM, `renderTextWithLineBreaks`, adjuntos y tarjetas de descarga.
   - `chat/ChatComposer.tsx`: textarea autoajustable, carga de imágenes multimodales, micrófono y escucha pasiva.

## Acceptance Criteria

- [x] `SettingsPanel.tsx` (`124`), `VideoStudioPanel.tsx` (`666`), `ConnectedAccountsTab.tsx` (`17`) y `ChatTerminal.tsx` (`630`) quedan por debajo de `700` líneas cada uno, y ningún archivo nuevo bajo `shell/ui/src/` supera `800` líneas:
  - `components/settings/`: `personaUtils.ts` (`58`), `AssistantProfileTab.tsx` (`504`), `MotorAiTab.tsx` (`256`), `AccountTab.tsx` (`358`), `SystemTab.tsx` (`328`).
  - `components/video_studio/`: `RenderProgressBar.tsx` (`25`), `ProviderConfigDrawer.tsx` (`139`), `CreateProjectDrawer.tsx` (`213`), `EngineSelectorGrid.tsx` (`250`), `ProjectHeaderCard.tsx` (`119`), `SceneListEditor.tsx` (`306`) (además de `ChatVideoResultCard.tsx` `223`, `MediaPreviews.tsx` `210`, `types.ts` `206`, `useAuthenticatedBlobUrl.ts` `46`).
  - `components/connected_accounts/`: `types.ts` (`75`), `OAuthProvidersSection.tsx` (`774`), `WhatsAppBridgeSection.tsx` (`591`).
  - `components/chat/`: `chatUtils.ts` (`68`), `ChatHeader.tsx` (`131`), `MessageList.tsx` (`411`), `ChatComposer.tsx` (`381`).
- [x] Entradas `SettingsPanel.tsx`, `VideoStudioPanel.tsx`, `ConnectedAccountsTab.tsx` y `ChatTerminal.tsx` eliminadas de `LEGACY_CEILINGS` en `tools/check_file_sizes.py`.
- [x] `tsc`, ESLint (`--max-warnings 0`), Vitest y `vite build` pasan sin advertencias ni regresiones de UI.

## Verification

- `cd shell/ui; npx tsc --noEmit` → exit `0`.
- `cd shell/ui; npm run lint` (`--max-warnings 0`) → exit `0`.
- `cd shell/ui; npm test` → `12 passed (12)`, `63 passed (63)` (`0` failed).
- `cd shell/ui; npm run build` → exit `0` (2169 módulos compilados en `18.76s`).
- `python tools/check_file_sizes.py --check` → exit `0` (`0` violaciones).
