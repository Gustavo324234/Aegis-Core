# CORE-517: Versioned Live Benchmark Feed (benchmarks_v3.json), Weekly GitHub Action & Bayesian Calibration

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 72 — Cognitive Router v3: Universal Multi-Account, Fast-TTFT & Live Quality Intelligence
- **Asignado a:** Kernel Engineer

---

## Description

Mantener actualizado qué modelo rinde mejor para cada tarea sin recompilar Aegis, combinando un feed externo JSON versionado (`kernel/config/benchmarks_v3.json`, actualizado semanalmente vía GitHub Action con fallback offline) y calibración empírica Bayesiana local por `(model_id, task_type)` midiendo éxito real de `tool_calling`, `completion_rate` y `tps_ewma`.

## Technical Scope

- `kernel/config/benchmarks_v3.json`
- `.github/workflows/update_benchmarks.yml`
- `kernel/crates/ank-core/src/router/syncer.rs`
- `kernel/crates/ank-core/src/router/catalog.rs`
- `kernel/crates/ank-core/src/router/scoring.rs`

## Acceptance Criteria

- [ ] `CatalogSyncer` descarga y cachea `benchmarks_v3.json` con fallback al archivo embebido si no hay red.
- [ ] GitHub Action semanal actualiza el feed con metadatos de OpenRouter y rankings abiertos.
- [ ] `Q_eff = (1 - w_emp) * Q_feed + w_emp * Q_emp` con prior Bayesiano `(successes + 2) / (total + 3)`.
- [ ] Tests validando carga offline del feed y fusión Bayesiana.
