# Session Handoff — Desktop/Web Changes & Mobile App Parity Guide (`2026-12-08`)

> **Purpose:** Consolidate all changes implemented in this session across `kernel/` and `shell/ui/` so a new conversation focused on the mobile app (`app/`) has complete context without losing details.

---

## 1. OAuth 1-Click Unificado (Google & Spotify vía Orion ID)

### Qué cambió
- **Relay (`connect.orioncrea.com` / VPS `2.24.90.189`):**
  - `kernel/crates/aegis-connect-relay/src/main.rs` y `oauth_bounce.rs`: soporte de relay OAuth bounce y `/oauth/token/google` para intercambio/refresh sin requerir `client_secret` local en el cliente.
- **Backend (`ank-core` & `ank-http`):**
  - `kernel/crates/ank-core/src/oauth/mod.rs`: flujo unificado de tokens/refresh para `google` y `spotify`.
  - `kernel/crates/ank-http/src/routes/oauth_api/google.rs`, `spotify.rs`, `mod.rs`, `tests.rs`:
    - `GET /api/oauth/spotify/token`: devuelve `{ access_token }` del tenant para el reproductor web/móvil.
    - Scopes extra de Google (incluyendo YouTube, Calendar, Gmail, Drive, etc.) habilitados en el flujo unificado.
- **Web UI (`shell/ui`):**
  - `shell/ui/src/components/connected_accounts/OAuthProvidersSection.tsx`: flujo simplificado de 1-click para conectar Google y Spotify.
- **Mobile (`app/`):**
  - `app/src/constants/oauth.ts` ya fue tocado parcialmente en la sesión previa; en el nuevo chat revisar paridad completa de 1-click OAuth (Google + Spotify) en la UI móvil.

---

## 2. Reproductor de Música (Spotify + YouTube + Cola Aleatoria y Bucle)

### Qué cambió
- **Tool `play_music` en Kernel (`ank-core`):**
  - `kernel/crates/ank-core/src/agents/tool_registry.rs`
  - `kernel/crates/ank-core/src/chal/context_builder.rs`
  - `kernel/crates/ank-core/src/chal/tools/channels_users.rs`
  - `kernel/crates/ank-core/src/chal/tools/mod.rs`
  - Soporta acciones `play`, `pause`, `resume`, `stop`, `volume` y proveedores `spotify` / `youtube` (prioridad automática según cuentas conectadas) emitiendo tags `[MUSIC_PLAY:spotify:<id>]`, `[MUSIC_PLAY:youtube:<id>]`, `[MUSIC_PAUSE]`, `[MUSIC_RESUME]`, `[MUSIC_STOP]`, `[MUSIC_VOLUME:<0-100>]`.
- **Nuevo endpoint sin consumo de tokens (`ank-http`):**
  - `kernel/crates/ank-http/src/routes/music_api.rs`:
    - `POST /api/music/related` (autenticado con `x-citadel-tenant` y `x-citadel-key`).
    - Body: `{ "provider": "spotify" | "youtube", "query": string, "exclude_ids": string[] }`
    - Respuesta: `{ "tracks": [{ "videoId": string, "title": string, "channel": string, "thumbnail": string, "provider": "spotify" | "youtube" }] }`
- **Web UI (`shell/ui`):**
  - `shell/ui/src/store/musicStore.ts`: cola (`queue`, `currentIndex`, `playedIndices`), `shuffle: true` por defecto, `repeatMode: 'off' | 'all' | 'one'`, `replayNonce`, `toggleShuffle()`, `cycleRepeatMode()`, `nextTrack()`, `prevTrack()`, `handleTrackEnded()`.
  - `shell/ui/src/components/MusicPlayer.tsx`: Spotify Web Playback SDK + fallback embed + YouTube IFrame API; controles de **Aleatorio**, **Anterior**, **Play/Pausa**, **Siguiente**, **Bucle (`off`/`all`/`one`)** y volumen; detección automática de fin de tema en ambos proveedores.
  - `shell/ui/src/store/slices/chatSlice.ts`: parsing de tags `[MUSIC_*]` y eventos `music_play`.

### Pendiente para la App Móvil (`app/`)
- Integrar controles equivalentes (**Aleatorio por defecto**, **Bucle `off`/`all`/`one`**, **Anterior / Siguiente**) y consumir `POST /api/music/related` al finalizar un tema para continuar reproducción sin consumir tokens de LLM.
- Verificar reproducción en segundo plano / controles nativos para Spotify y YouTube en `app/`.

---

## 3. Voz / Wakeword Interactivo sin Consumo de Tokens

### Qué cambió
- **Preferencias de trato y tono (`shell/ui`):**
  - `shell/ui/src/audio/naturalVoice.ts`: agregados `UserGender = 'male' | 'female' | 'neutral'` (`userGender`) y `personaTone?: 'cordial' | 'warm' | 'direct'` en `VoicePrefs`.
  - `shell/ui/src/components/settings/AssistantProfileTab.tsx`: selector **"¿Cómo querés que te trate en respuestas rápidas por voz?"** (`Señor` / `Señora` / `Neutro`) y detección automática de `personaTone` desde el prompt de `/api/persona`.
- **Banco de frases precargadas y detección de cierre (`shell/ui`):**
  - `shell/ui/src/audio/wakePhrases.ts`:
    - `detectPersonaTone(personaPrompt)`
    - `pickWakeGreeting(userGender, tone)` (rotación sin repetir, ej. cordial + `male`: `"¡Sí, señor!"`, `"¿En qué le puedo ayudar, señor?"`, etc.; equivalente para `female` y `neutral`)
    - `pickWakeFarewell(userGender, tone)` (rotación sin repetir, ej. `"¡De nada, señor!"`, `"Un placer ayudarle, señor."`, etc.)
    - `isFarewellUtterance(text)` (detecta agradecimientos/cierres puros como `"gracias"`, `"muchas gracias"`, `"listo"`, `"eso es todo"`, `"chau"` sin interceptar pedidos reales).
- **Flujo en `sirenSlice.ts`:**
  - `shell/ui/src/store/slices/sirenSlice.ts`:
    - Al recibir `wake_only: true` desde `/api/siren/utterance` (o wakeword sin comando en WebSpeech): reproduce el saludo precargado con `speakNaturalText` (0 tokens) y arma `armWakeFollowupWindow` recién al terminar el TTS.
    - En modo `followup`: si el usuario agradece/cierra (`isFarewellUtterance(command)`), reproduce la despedida precargada (0 tokens), resetea `wakeFollowupUntil: 0` y vuelve a estado `standby` esperando nuevamente el nombre.

### Pendiente para la App Móvil (`app/`)
- Replicar la misma lógica en `app/plugins/withAegisAssistant.js` y `app/src/services/voiceService.ts`:
  - Cuando `/api/siren/utterance` devuelve `wake_only: true`, responder localmente por TTS nativo con una frase variada según trato/personalidad (0 tokens) y abrir ventana de escucha de seguimiento.
  - En seguimiento, detectar agradecimientos/cierres localmente (`isFarewellUtterance`), responder `"¡De nada!"` (variado, 0 tokens) y cerrar la conversación volviendo a espera del wakeword.
  - Exponer selector de trato (`Señor` / `Señora` / `Neutro`) en la configuración móvil.

---

## 4. Verificación Ejecutada en esta Sesión

- `shell/ui` (`vitest`):
  - `wakePhrases.test.ts` (4 passed)
  - `sirenSlice.test.ts` (5 passed)
  - `musicStore.test.ts` (4 passed)
- `shell/ui` (`npm run build` — `tsc && vite build`): exit code `0`.
- `kernel` (`cargo check -p ank-http`): exit code `0`.
- `graphify update .`: ejecutado y actualizado (exit code `0`).
- **Nota operativa:** reiniciar el servidor/binario del backend (`ank-server`) para que quede activa la nueva ruta `POST /api/music/related`.

---

## 5. Paridad Móvil Aplicada & APK Release (`app/`)

- **OAuth 1-Click Unificado:** `app/src/constants/oauth.ts`, `app/app/(main)/connected-accounts.tsx` (flujo Orion ID PKCE sobre HTTPS).
- **Reproductor de Música:** `app/src/stores/musicStore.ts`, `app/src/components/MusicPlayer.tsx`, `app/src/stores/chatStore.ts`, `app/src/services/bffClient.ts`, `app/app/(main)/chat.tsx` (Spotify + YouTube, cola aleatoria por defecto, bucle `off`/`all`/`one`, `POST /api/music/related`).
- **Voz / Wakeword 0-tokens:** `app/src/audio/wakePhrases.ts`, `app/src/stores/settingsStore.ts`, `app/app/(main)/settings.tsx`, `app/src/services/voiceService.ts`, `app/src/services/aegisAssistantNative.ts`, `app/plugins/withAegisAssistant.js` (selector `Señor`/`Señora`/`Neutro`, `wake_only` con TTS local y `isFarewellUtterance` en JS y en el servicio Kotlin `AegisVoiceForegroundService`).
- **Verificación móvil:** `npm test` (`8/8` passed) y `npx tsc --noEmit` (exit code `0`).
- **Build & Ubicación del APK actualizado (`2026-12-08`):**
  - Prebuild y compilación: `npx expo prebuild --platform android` + `.\gradlew.bat assembleRelease` (`BUILD SUCCESSFUL`).
  - Salida Gradle: `app/android/app/build/outputs/apk/release/app-release.apk` (`104.733.970` bytes).
  - Copia consolidada para transferir al teléfono: `tools/agent_sandbox/server_data/aegis-android.apk` (`104.733.970` bytes).
