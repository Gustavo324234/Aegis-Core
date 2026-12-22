# CORE-515: Universal Free/Low-Cost API Providers (Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Direct)

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Ampliar el ecosistema nativo de proveedores OpenAI-compatible para multiplicar la cuota gratuita real y sumar opciones ultra-económicas de altísima velocidad sin depender solo de OpenRouter `:free`.

## Technical Scope

- `kernel/crates/ank-core/src/router/url_norm.rs`
- `kernel/crates/ank-core/src/router/discovery.rs`
- `kernel/crates/ank-core/src/router/models.yaml`
- `shell/ui/src/constants/enginePresets.ts` (presets de UI)

## Acceptance Criteria

- [x] Soporte canónico (alias, URL default, `/models` discovery y catálogo) para **Cerebras**, **SambaNova**, **GitHub Models**, **Mistral Free** y **DeepSeek Direct**.
- [x] Presets listos en la UI de configuración de API keys.
- [x] Tests unitarios de normalización de proveedor y URLs en `router::tests`.
