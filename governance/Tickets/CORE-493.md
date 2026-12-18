# CORE-493: UX de modos de inferencia y degradación transparente

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Media
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Shell Engineer

---

## Description

Exponer modos de inferencia `LocalOnly`, `Hybrid` y `CloudOnly` en la configuración, con mensajes claros de degradación. Cuando local no está disponible o no da capacidad, la UI debe mostrar causa accionable y el sistema debe indicar si hubo fallback automático a cloud/BYOK (cuando el modo lo permite).

## Acceptance Criteria

- [ ] El usuario puede elegir modo de inferencia por configuración.
- [ ] La UI muestra estado local (saludable/no disponible/capacidad insuficiente) y proveedor/modelo efectivo.
- [ ] Los errores de capacidad local se presentan con acción sugerida (instalar runtime, bajar modelo, usar híbrido/BYOK).
- [ ] No se muestra publicidad ni se agregan flujos de tracking publicitario.
- [ ] Tests de UI cubren los tres modos y el estado de degradación.
