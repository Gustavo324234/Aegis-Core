# CORE-500: Aislamiento de agentes en worktrees con propiedad de archivos

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer

---

## Description

Hacer real el spawn paralelo de agentes con aislamiento por worktree/branch y ownership explícito de archivos. Cada especialista debe trabajar en un espacio controlado; el supervisor integra cambios con reglas deterministas. Evitar colisiones de escritura entre agentes.

## Acceptance Criteria

- [x] `spawn` paralelo crea/usa worktrees o espacios aislados por agente cuando aplica.
- [x] Existe registro de ownership/lock de rutas por agente.
- [x] Conflictos de escritura se detectan y reportan con acción sugerida.
- [x] La síntesis consolida resultados sin perder trazabilidad de cambios.
- [x] Tests cubren dos agentes en paralelo, conflicto de archivo y merge/controlado.
