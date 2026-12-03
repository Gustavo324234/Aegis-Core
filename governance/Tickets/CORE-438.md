# CORE-438: Catálogo 2026 con `supports_vision`, autodetección de tier Paid/Free y priorización de modelos conversacionales potentes (QA-21A)

- **Tipo:** feat
- **Estado:** 🚧 In Progress
- **Prioridad:** Alta
- **Épica:** EPIC 66 — Multimodalidad (Visión), Modelos Potentes, OAuth Unificado y Resiliencia de Supervisores
- **Asignado a:** Kernel Engineer + AI Architect + Shell Engineer

---

## Description

Durante el análisis de logs y del router cognitivo (`QA-21`) se identificaron tres limitaciones que impiden aprovechar modelos conversacionales más potentes y preparar el soporte de visión:

1. **Filtro de tier confundido con circuit breaker (`skipped_count=416`):** en `kernel/crates/ank-core/src/router/mod.rs` (`L512-521`), los modelos con `free_tier_eligible: false` excluidos porque `has_paid_key_for_tenant(...) == false` se insertan en `skipped_by_breaker` y se registran como `"CMR: skipped models whose provider or model circuit is open"`. Además, cuando una key de OpenRouter/Gemini/Groq queda registrada con `is_free_tier = true` por defecto aunque la cuenta tenga saldo/billing activo, **todos los modelos potentes quedan invisibles para el router**, degradando siempre a modelos `:free` pequeños (`nemotron-3.5-lightning:free`).
2. **Ausencia de metadatos multimodales en `ModelEntry`:** `kernel/crates/ank-core/src/router/catalog.rs` (`L38-79`), `models.yaml`, `discovery.rs` y `syncer.rs` no modelan `supports_vision: bool` (ni `supports_audio_input: bool`), por lo que el router no puede distinguir qué modelos aceptan imágenes.
3. **Priorización conversacional:** cuando el operador dispone de keys con crédito o modelos flagship habilitados, los turnos de conversación profunda, análisis y razonamiento deben priorizar modelos conversacionales de alta capacidad sin penalizarlos excesivamente frente a modelos `:free` de baja calidad.

## Cambios propuestos

1. **Modelo de capacidades en `catalog.rs`, `models.yaml`, `discovery.rs` y `syncer.rs`:**
   - Añadir `#[serde(default)] pub supports_vision: bool` en `ModelEntry` (`catalog.rs`).
   - En `syncer.rs` / `discovery.rs`:
     - OpenRouter: leer `architecture.input_modalities` (contiene `"image"`) o `architecture.modality` (`"text+image->text"`) sin degradar valores curados en `models.yaml`.
     - Gemini, OpenAI, Anthropic, Groq y Ollama: inferir/mapear `supports_vision` para familias multimodales (`gemini-*`, `gpt-4o*`, `gpt-4.1*`, `gpt-5*`, `o3*`, `o4-mini*`, `claude-3*`, `claude-sonnet-4*`, `claude-opus-4*`, `llama-3.2-*-vision*`, `llama-4-*`, `qwen*-vl*`, `pixtral*`, `gemma3*`, `llava*`).
   - Actualizar `models.yaml` anotando `supports_vision: true` en todos los modelos multimodales del catálogo curado (tanto paid como free-tier elegibles como Gemini Flash, Qwen-VL `:free`, Llama 4 Maverick/Scout, Gemma 3, etc.).
2. **Autodetección y control explícito de Tier (`Paid` vs `Free`) en `key_pool.rs` y UI:**
   - Al agregar o verificar una key en `key_pool.rs` / rutas de router:
     - **OpenRouter:** consultar `GET https://openrouter.ai/api/v1/auth/key` (`data.is_free_tier` / `usage` / `limit_remaining`) para fijar `is_free_tier` automáticamente.
     - **OpenAI / Anthropic / DeepSeek / xAI:** marcar `is_free_tier = false` por defecto (no tienen plan gratuito de API sin billing).
     - **Gemini / Groq:** conservar detección prudente y permitir conmutar manualmente el flag `is_free_tier` (`Plan Gratuito` ↔ `Con Facturación / Créditos`) desde `TenantKeyManager.tsx` y `GlobalKeyManager.tsx` vía `PUT /api/router/keys/...`.
3. **Separación de diagnósticos y ajuste de scoring en `router/mod.rs` y `scoring.rs`:**
   - Separar `skipped_by_tier` de `skipped_by_breaker` en `router/mod.rs` para que los logs y `/api/router/status` informen con exactitud cuántos modelos se omitieron por falta de key paga vs cuántos están en cooldown real.
   - Ajustar `scoring.rs` para que en `ModelPreference::HybridSmart` / `CloudOnly`, cuando exista key paga activa o modelos conversacionales de tier alto (`task_scores.chat >= 5`, `benchmark_pct` alto), no queden desplazados sistemáticamente por modelos `:free` de menor capacidad debido únicamente al peso de costo cero.

## Acceptance Criteria

- [ ] `ModelEntry` expone `supports_vision: bool` en Rust y en la respuesta JSON del catálogo hacia `shell/ui` (mostrando badge visual de Visión en `Motor IA`).
- [ ] `syncer.rs` detecta `supports_vision` desde `input_modalities` de OpenRouter y preserva flags nativos de `models.yaml`.
- [ ] `router/mod.rs` registra por separado `skipped_by_tier` y `skipped_by_breaker`, eliminando el falso positivo `skipped_count=416` de circuit breakers abiertos.
- [ ] Las API keys permiten autodetección (OpenRouter/proveedores pagos) y edición manual del modo `Gratuito / Con Créditos` en `Motor IA`, habilitando de inmediato los modelos potentes cuando corresponde.
- [ ] Tests unitarios en `router::` para deserialización de `supports_vision`, preservación en `syncer`, separación `skipped_by_tier` vs `skipped_by_breaker` y autodetección/override de `is_free_tier`.
