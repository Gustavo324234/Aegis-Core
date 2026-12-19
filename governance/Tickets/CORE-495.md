# CORE-495: Guardas anti-bucle y límites de ejecución del agent loop

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer

---

## Description

Endurecer el bucle ReAct/agent loop con guardas explícitas: sin progreso (N pasos sin cambio observable), repetición de tool-call/edición, respuesta final vacía, y exceso de iteraciones con diagnóstico accionable. Las guardas deben emitir eventos estructurados y terminar con estado claro (no loop silencioso).

## Acceptance Criteria

- [x] Se detecta condición de no-progreso y se detiene con motivo estructurado.
- [x] Se detectan bucles de edición/tool-call repetidos con umbral configurable.
- [x] Las respuestas vacías o inválidas disparan recuperación controlada o fallo explícito.
- [x] Los eventos de guarda quedan visibles en logs/telemetría local.
- [x] Tests cubren no-progress, repeated edit loop, empty final reply y max-iterations.
