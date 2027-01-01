# EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence

- **Estado:** ✅ Completa (Fases 1–5 completadas, 9/9 tickets)
- **Prioridad:** Crítica
- **Licencia del repositorio:** `AGPL-3.0-only` *(se mantiene sin cambios para proteger contra forks/SaaS cerrados sin publicar mejoras)*
- **Especificación técnica:** [`docs/architecture/router_v3.md`](../docs/architecture/router_v3.md)

---

## 1. Objetivo y Motivación

El router cognitivo es el corazón de Aegis: cuando un modelo gratuito se queda sin cuota (`429`), se cuelga sin emitir tokens o falla en medio de una tarea de agente, el usuario percibe que *"Aegis no anda"* aunque la lógica de negocio y herramientas funcionen correctamente.

**EPIC 72 (Cognitive Router v3)** convierte la capa de enrutamiento en un plano de decisión universal, sub-milisegundo, consciente del estado real de cada cuenta y auto-calibrado, combinando lo mejor de gateways modernos (**Envoy AI Gateway**, **Bifrost**, **One-API / New-API**, **NotDiamond**, **FrugalGPT**) con la ventaja de estar compilado en Rust dentro del kernel.

---

## 2. Los 6 Pilares de Arquitectura

1. **Aislamiento por Cuenta (`KeyHealthMatrix`) y Detección de Saldo:** fallos `429`/`402`/`401`/`limit: 0` se aíslan estrictamente a `key_id` (o `(key_id, model_id)`), sin abrir el circuit breaker del proveedor completo ni bloquear cuentas hermanas sanas.
2. **Motor de Decisión Sub-Milisegundo + Política *Free-First Inteligente*:** scoring puro sobre snapshot inmutable (`HealthSnapshot`) con 3 bandas (Banda 0 gratis, Banda 1 ultra-económica `< $0.35/Mtok`, Banda 2 premium/CLI).
3. **Inteligencia de Calidad en 2 Capas:** feed JSON versionado actualizado semanalmente + telemetría empírica Bayesiana local por `(model_id, task_type)`.
4. **Failover Multi-Iteración + Timeouts Fast-TTFT:** failover en cualquier iteración del ReAct loop, salto inmediato a otro proveedor ante `5xx`/timeout, y timeouts separados (`connect` / `TTFT` / `stream_idle`).
5. **Ecosistema Universal (15+ APIs + CLI Harnesses):** Cerebras, SambaNova, GitHub Models, Mistral Free y DeepSeek Directo, además de `CliHarnessDriver` opt-in (`claude`, `opencode`, `freebuff`, `codex`, `gemini` CLI).
6. **Observabilidad en UI (`Router v3 Inspector`):** estado por `key_id`, top-3 en vivo por tarea y traza de últimos failovers.

---

## 3. Las 7 Técnicas del Mercado Integradas

1. **Lectura proactiva de headers `x-ratelimit-*`** *(API Gateways / Envoy / Stripe)* → soft-cooldown antes del `429`.
2. **Pre-consumo TPM por ventana deslizante de 60s** *(One-API / New-API + Netflix Adaptive Concurrency)* → evita `413`/`429 TPM` en `0ms`.
3. **Peak EWMA + In-Flight Load Awareness** *(Finagle / Linkerd / Envoy)* → reparte subagentes paralelos entre cuentas; **regla estricta:** nunca alimentar latencia de errores al EWMA (siempre con Outlier Ejection exponencial).
4. **Canales con pesos y auto-disable** *(One-API / New-API)* → aislamiento y alertas por `key_id`.
5. **Prompt-Cache Continuity Bonus** *(NotDiamond + vLLM/SGLang)* → conserva el cache caliente durante ~4–5 min en hilos largos.
6. **Cascada FrugalGPT por señales de calidad** *(RouteLLM + FrugalGPT)* → escala de Banda 0 → Banda 1/2 ante `0 tokens`, JSON de tool roto, `repeated_tool_call` o excusa falsa sin usar tools.
7. **Data Plane en Rust sin locks** *(ventaja de Bifrost/Envoy sobre LiteLLM Python)* → snapshot atómico en el hot path.

---

## 4. Plan de Tickets y Fases

| Ticket | Fase | Título | Prioridad | Estado |
|---|---|---|---|---|
| **CORE-511** | Fase 1 | Per-Account `KeyHealthMatrix`, `FailureClass` & OpenRouter Tier Probing | Alta | ✅ Done |
| **CORE-512** | Fase 1 | Proactive `x-ratelimit-*` Header Parsing & Sliding-Window TPM Pre-Consumption | Alta | ✅ Done |
| **CORE-513** | Fase 2 | Multi-Iteration ReAct Failover & Failure-Class-Aware Provider Diversity | Crítica | ✅ Done |
| **CORE-514** | Fase 2 | Split `connect`/`TTFT`/`stream_idle` Timeouts & Real `ttft_ewma_ms` Telemetry | Crítica | ✅ Done |
| **CORE-515** | Fase 3 | Universal Free/Low-Cost API Providers (Cerebras, SambaNova, GitHub Models, Mistral Free, DeepSeek Direct) | Alta | ✅ Done |
| **CORE-516** | Fase 3 | Free-First Intelligent Banding, Prompt-Cache Continuity Bonus & FrugalGPT Escalation | Alta | ✅ Done |
| **CORE-517** | Fase 4 | Versioned Live Benchmark Feed (`benchmarks_v3.json`), Weekly GitHub Action & Bayesian Calibration | Alta | ✅ Done |
| **CORE-518** | Fase 5 | Universal Opt-In `CliHarnessDriver` (`claude`, `opencode`, `freebuff`, `codex`, `gemini` CLI) | Media | ✅ Done |
| **CORE-519** | Fase 5 | Router v3 Inspector API & Settings UI Panel | Media | ✅ Done |
