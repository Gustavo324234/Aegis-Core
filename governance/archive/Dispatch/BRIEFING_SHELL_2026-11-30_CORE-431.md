# BRIEFING — Shell Engineer
## CORE-431: el botón de detener micrófono se auto-reinicia
**Fecha:** 2026-11-30
**Branch:** `fix/core-431-mic-stop-no-autorestart`
**Ticket:** `governance/Tickets/CORE-431.md` (leerlo primero)

## Contexto

Al presionar "Detener micrófono" la captura se detiene y vuelve a iniciarse. Hay dos
causas independientes, ya diagnosticadas. Hoy solo existe una mitigación en vivo
(`autoContinueMic=false` en `localStorage` y escucha pasiva apagada a mano): **el código
sigue sin corregirse**. Este briefing cubre solo ese código, todo en `shell/ui`.

No se espera trabajo de Kernel. Salvo la verificación de solo lectura del punto 3.

## Lo verificado en `shell/ui/src/store/slices/sirenSlice.ts`

- `stopSirenStream()` llama a `_aegis_smart_vad_capture.stopNow()`, que dispara `onComplete`.
  Ese `stopNow()` envía lo ya capturado (comportamiento intencional: no perder el enunciado).
- Hay **3 puntos de auto-restart** con la misma condición
  `get().inputMode === 'conversation' || loadVoicePrefs().autoContinueMic`:
  1. `startSmartPcmDictation` → `onComplete` sin voz.
  2. `submitUtteranceToKernel` modo `direct` con `accepted=false` (que no sea `speaker_mismatch`).
  3. `startBrowserBreathAwareDictation` → `flushAndSend` con texto vacío.
- `setInputMode('wakeword')` hace `POST /api/siren/voice-settings {always_on_enabled: true}`.
  Salir de `wakeword` **no** hace el POST inverso.
- `startWakewordListener` → `onError` hace `set({ inputMode: 'text' })` directo, saltándose `setInputMode`.
- `restartMicForConversation` solo chequea `isRecording` y llama a `startSirenStream`.

**No verificado:** `ChatTerminal.tsx` (`handleToggleMic` y otros llamadores). Auditarlo
con búsqueda de `restartMicForConversation` y `stopSirenStream` en todo `shell/ui/src`.

## Cambios

### 1. Flag `suppressAutoRestart` (`store/types.ts`, store inicial y `sirenSlice.ts`)

- Agregar `suppressAutoRestart: boolean` al estado, con valor inicial `false`.
- `stopSirenStream()` lo setea en `true` **al entrar** (cubre el botón, el cambio de modo y cualquier otro llamador).
- `startSirenStream()` lo setea en `false` **al entrar**: un inicio explícito del usuario lo limpia.
- `restartMicForConversation()` retorna sin hacer nada si el flag está en `true`.
- El flag **no se consume por una sola vez**: queda activo hasta el próximo inicio explícito.
  Así cubre también el reinicio posterior a la respuesta/TTS en modo `conversation`,
  que no pasa por `onComplete`.
- No modificar la condición de los 3 puntos de auto-restart: el chequeo vive en `restartMicForConversation`, una sola vez.

### 2. Salida de `wakeword` apaga el backend
- Extraer un helper (por ejemplo `postAlwaysOn(enabled: boolean)`) que haga el POST existente con los mismos headers.
- `setInputMode`: si `prev === 'wakeword'` y el nuevo modo no es `wakeword`, `postAlwaysOn(false)`.
- `startWakewordListener` → `onError`: llamar también a `postAlwaysOn(false)`, porque ese camino no pasa por `setInputMode`.
- Mantener el `.catch(() => {})` actual: un fallo de red no debe romper el cambio de modo.

### 3. Verificación de solo lectura
Leer el handler de `POST /api/siren/voice-settings` en `kernel/crates/ank-http` y confirmar que acepta
`always_on_enabled: false`. Si lo rechaza o lo ignora, **no tocar Rust**: reportarlo y se abre un ticket de Kernel.

### 4. Tests de UI (escribirlos, no ejecutarlos localmente)
Archivo nuevo `shell/ui/src/__tests__/sirenSlice.test.ts`, mismo estilo que `thanksReply.test.ts`.
Casos mínimos, mockeando `fetch` y `loadVoicePrefs`:
- `stopSirenStream` deja `suppressAutoRestart=true`.
- `restartMicForConversation` no llama a `startSirenStream` con el flag en `true`, con `autoContinueMic=true` y con `inputMode='conversation'`.
- `startSirenStream` limpia el flag.
- Salir de `wakeword` hacia `text` envía `always_on_enabled: false`; entrar a `wakeword` sigue enviando `true`.
- Tras un stop, el estado queda determinista: `isRecording=false`.

## Criterios de aceptación (del ticket)

- [ ] Presionar "Detener micrófono" deja `isRecording=false` y no reinicia la captura.
- [ ] Presionar "Desactivar escucha pasiva" cierra el `MediaStream` y no lo reabre.
- [ ] `always_on_enabled` queda `false` al volver a modo `text`.
- [ ] Mismo comportamiento con `autoContinueMic=true` y en modo `conversation`.
- [ ] Validación en GitHub (CI).

## Reglas

- **Sin builds ni tests locales** (decisión registrada en el ticket): la verificación es CI.
- Sin placeholders ni TODOs. Sin `any` nuevos.
- No tocar `naturalVoice.ts`: el default `autoContinueMic=false` ya es correcto; el `true` venía de `localStorage`.
- No cambiar el comportamiento de `stopNow()` (enviar lo capturado hasta el stop).
- Alcance cerrado a CORE-431. Si aparece otro bug de voz, anotarlo y no corregirlo.

## Entrega

No hacer push ni crear PR: lo hace Tavo. Dejar el trabajo en la rama con este commit:

```
fix(shell): CORE-431 evitar auto-reinicio del micrófono tras detener
```

Al terminar, reportar: qué llamadores de `restartMicForConversation` / `stopSirenStream` se auditaron
en `ChatTerminal.tsx` y si el handler de `voice-settings` acepta `false`.
