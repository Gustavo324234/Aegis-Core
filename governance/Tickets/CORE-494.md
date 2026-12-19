# CORE-494: Compactación determinista de contexto y presupuesto real de tokens

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer

---

## Description

Reemplazar estimaciones heurísticas de tokens por contabilidad de presupuesto más fiable y agregar compactación determinista antes de resumir con LLM. La compactación debe preservar pedidos del usuario, decisiones, TODOs, rutas/archivos tocados, errores y resultados recientes de tools; debe respetar presupuesto duro/objetivo y evitar reescrituras que no reduzcan tamaño.

## Acceptance Criteria

- [x] VCM/chat context usan un presupuesto de tokens consistente (tokenizer o estimador calibrado con margen seguro).
- [x] Existe compactación mecánica determinista con reglas de preservación y descarte.
- [x] La compactación no se ejecuta si no reduce tamaño efectivo.
- [x] Se registran métricas de compaction (antes/después, motivo, bloques descartados/preservados).
- [x] Tests cubren conversaciones largas, tool outputs grandes y preservación de evidencia clave.
