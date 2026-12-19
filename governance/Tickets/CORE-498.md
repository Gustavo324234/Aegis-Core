# CORE-498: Contrato de capacidades de modelo/tool y cierre de fallback 429

- **Tipo:** fix
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer + AI Architect

---

## Description

Hacer first-class la capacidad de tool-use por modelo/proveedor en catálogo, router y serialización de tools. Completar el cierre de CORE-422: en fallback por 429, solo elegir modelos capaces cuando el turno requiere tools; si no hay candidato capaz, fallar con error explícito y accionable, nunca con una negación falsa de capacidades.

## Acceptance Criteria

- [x] Catálogo expone `supports_tools`/capacidades equivalentes y el router las consume.
- [x] El fallback 429 no selecciona modelos sin tools para turnos tool-dependent.
- [x] La serialización de tools respeta capacidades del provider/modelo.
- [x] Logs muestran modelo elegido y `supports_tools` efectivo.
- [x] Tests cubren 429 + tool-required + fallback capaz/incapaz.

## Implementation Notes

- `ModelCapabilities` y `ModelEntry::capabilities()` en `router/catalog.rs` son el contrato único; `supports_tools` refleja la capacidad efectiva (catálogo + probe runtime `tool_use_support`).
- `chal::chat_turn_requires_tools` ahora marca también los turnos de subagentes (`agent_id.is_some()`) como tool-dependent.
- El router filtra a modelos con `effective_supports_tools()` cuando el turno requiere tools, rechaza `model_override` incapaz y devuelve un error explícito y accionable si no queda ningún candidato capaz (incluido el caso de 429 que excluye al primario).
- `build_fallback_chain` excluye siempre modelos sin tool-use en turnos tool-dependent; los loops de fallback de `execution.rs`, `stream_collector.rs` y `agent_loop.rs` saltean defensivamente cualquier fallback incapaz y lo registran en logs.
- La serialización de tools pasa por `ToolRegistry::serialize_tools_for_model` y `agent_tools_for_model`: si `supports_tools` es falso no se envían esquemas al modelo. La API de modelos expone además las capacidades efectivas.
- Logs: la decisión de routing incluye `supports_tools`, `tool_use_support` y `capabilities`; cada hop de fallback registra `model`, `provider`, `supports_tools` y `tools_sent`.
- Tests: `router::catalog::tests::test_capabilities_contract_exposes_effective_tool_support`, `router::tests_scoring::tests::test_tool_dependent_turn_rejects_only_incapable_candidates`, `router::tests_scoring::tests::test_429_tool_dependent_fallback_only_capable`, `router::tests_scoring::tests::test_fallback_chain_filters_tool_incapable_models`, `agents::tool_registry::tests::test_core_498_serialization_respects_tool_capability`.

## Verification

- `cargo test -p ank-core --lib -- router::` (83 passed)
- `cargo test -p ank-core --lib -- tool_registry::tests router::tests_scoring::tests::test_429 router::tests_scoring::tests::test_tool_dependent` (passed)
- `cargo clippy -p ank-core` con `-D warnings`
