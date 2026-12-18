# CORE-490: Política de ruteo híbrido local-cloud con fallback automático

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Definir una política explícita de ruteo híbrido. Cuando el modo es `Hybrid`, el router/CHAL intenta local solo si el health gate pasa y el modelo cumple capacidad requerida (contexto, tool-use, presupuesto de complejidad). Ante OOM, timeout, runtime caído, baja velocidad o falta de tool-use requerido, el sistema hace fallback automático a cloud/BYOK si está habilitado; si no hay fallback, degrada con mensaje claro.

## Acceptance Criteria

- [ ] `Hybrid` enruta local para casos elegibles y cloud para casos no elegibles o no saludables.
- [ ] Los fallos locales disparan `decide_excluding`/fallback equivalente sin perder el contexto del turno.
- [ ] Si el turno requiere tools y el modelo local no las soporta, se selecciona un modelo capaz.
- [ ] Se registra el motivo de selección/fallback (local_healthy, excluded_reason, provider final).
- [ ] Tests cubren: PC sin capacidad, local sin tools, local timeout, cloud fallback exitoso.
