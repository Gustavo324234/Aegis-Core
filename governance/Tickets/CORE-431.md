# CORE-431: El botón de detener micrófono se auto-reinicia en la UI

- **Tipo:** fix
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 65 — Cierre de QA del Sandbox y App Móvil
- **Asignado a:** Shell Engineer + Kernel Engineer

---

## Description

En el sandbox (`:8090`) el micrófono parece no poder apagarse: al presionar “Detener micrófono”
se captura, se detiene y vuelve a iniciarse. Hay dos causas independientes:

1. `handleToggleMic()` → `stopSirenStream()` → `_aegis_smart_vad_capture.stopNow()` dispara
   `onComplete`, que llama a `restartMicForConversation()` cuando `autoContinueMic === true`
   o `inputMode === 'conversation'`. El flag guardado en `aegis_natural_voice_prefs` estaba
   en `true`, así que un stop explícito se convertía en un restart inmediato.
2. La escucha pasiva (`inputMode === 'wakeword'`) mantiene un `startContinuousWakeMonitor`
   con `getUserMedia` abierto. Cambiar a `text` la detiene en el navegador, pero
   `setInputMode('wakeword')` hace POST `always_on_enabled: true` y la vuelta a `text`
   no hace el POST inverso, por lo que el backend queda marcado como siempre-activo.

## Mitigación aplicada en vivo (sin build)

- `autoContinueMic` → `false` en `localStorage['aegis_natural_voice_prefs']`.
- Escucha pasiva desactivada desde el botón “Desactivar escucha pasiva”.
- Verificado: `vadCapture=false`, `wakeMonitor=false`, `wakeRec=false`, `audioStream=false`.

## Cambios pendientes (requieren rebuild de UI)

- `ChatTerminal.tsx` / `sirenSlice.ts`: que un stop explícito suprima el auto-restart,
  diferenciándolo de un fin de utterance normal (flag en el store, p. ej.
  `suppressAutoRestart` consumido por `restartMicForConversation`).
- `sirenSlice.ts`: al salir de `wakeword` hacia `text`, hacer POST
  `always_on_enabled: false` para no dejar el backend en modo siempre-activo.
- Ajustar defaults/tests de UI para que el estado del micrófono sea determinista tras un stop.

## Acceptance Criteria

- [ ] Presionar “Detener micrófono” deja `isRecording=false` y no reinicia la captura.
- [ ] Presionar “Desactivar escucha pasiva” cierra el `MediaStream` y no lo reabre.
- [ ] `always_on_enabled` queda `false` al volver a modo `text`.
- [ ] El comportamiento es igual con `autoContinueMic=true` y en modo `conversation`.
- [ ] Validación en GitHub; no se ejecutan builds ni tests locales de Rust/UI.

## Notas

- El default de `autoContinueMic` en `naturalVoice.ts` ya es `false`; el valor `true` venía
  de `localStorage` del sandbox, no del código.
- CORE-424 (relay `wss://`) y CORE-426 (Firewall/UAC) siguen pendientes y son independientes.
