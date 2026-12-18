# CORE-491: Catálogo y sync de modelos locales/Ollama con metadata operativa

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Media
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer

---

## Description

Completar la integración de modelos locales en catálogo/sync. Los modelos descubiertos (Ollama u otro runtime local soportado) deben entrar al flujo con metadata útil para ruteo y UX: `is_local`, `cost=0`, `supports_tools`, contexto, familia, estado de salud y requisitos mínimos estimados. El scoring debe considerar capacidad de hardware además de `is_local`.

## Acceptance Criteria

- [ ] El sync registra modelos locales con metadata completa y sin marcar campos desconocidos como válidos por defecto.
- [ ] `models.yaml`/catálogo soporta entradas locales o plantillas locales documentadas.
- [ ] El router puede preferir local cuando es saludable y apto para el turno.
- [ ] La UI/API de modelos expone claramente qué modelos son locales y su estado.
- [ ] Tests cubren sync Ollama, modelo local con/sin tools y selección por scoring.
