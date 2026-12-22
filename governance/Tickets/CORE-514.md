# CORE-514: Split connect/TTFT/stream_idle Timeouts & Real ttft_ewma_ms Telemetry

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Crítica
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Reemplazar el timeout plano de 20–30s por timeouts separados (`connect = 5s`, `TTFT = 8s` para `:free`/fallback, `15s` primario pago, `25s` `DeepReasoning`, `stream_idle = 15s`) y medir el verdadero **Time to First Token (`ttft_ewma_ms`)** solo en streams exitosos (evitando la trampa de fast-failure de Finagle/Envoy donde errores `429`/`400` rápidos parecen "veloz").

## Technical Scope

- `kernel/crates/ank-core/src/chal/drivers/cloud.rs`
- `kernel/crates/ank-core/src/router/rate_tracker.rs`
- `kernel/crates/ank-core/src/router/scoring.rs`

## Acceptance Criteria

- [ ] Timeout de primer token (TTFT) corta en ~8s en modelos `:free`/fallback y clasifica como `FailureClass::TtftTimeout`.
- [ ] `stream_idle_timeout` corta streams colgados a mitad de respuesta sin esperar al infinito.
- [ ] `ttft_ewma_ms` se registra únicamente al recibir el primer chunk de contenido válido (nunca en errores).
- [ ] `scoring.rs` prioriza `ttft_ewma_ms` sobre `avg_latency_ms` estático cuando hay muestras suficientes.
- [ ] Tests unitarios validando corte TTFT y exclusión de errores en EWMA.
