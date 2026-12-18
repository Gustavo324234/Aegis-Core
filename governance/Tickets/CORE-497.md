# CORE-497: Suite de evaluación de agentes para CI (calidad de coding)

- **Tipo:** test
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** QA Engineer + Kernel Engineer

---

## Description

Agregar una suite de evaluación de comportamiento de agentes, separada de benchmarks de modelos. Debe cubrir tareas pequeñas y reproducibles de coding (editar archivo, correr test, usar tool correcta, no-loop, síntesis única) y ejecutarse en CI como smoke/regression. PinchBench/model scores quedan como metadata de modelos, no como evidencia de calidad del agente.

## Acceptance Criteria

- [ ] Existe suite de evals deterministas para spawn/síntesis/tool-choice/no-loop.
- [ ] CI ejecuta un subconjunto smoke con tiempo acotado.
- [ ] Los resultados generan artefactos/logs legibles para diagnóstico.
- [ ] Fallos de eval bloquean PR cuando corresponda al smoke suite.
- [ ] La documentación distingue eval de modelo vs eval de agente.
