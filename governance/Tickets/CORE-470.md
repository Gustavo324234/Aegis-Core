# CORE-470: Motor de correlación, predicción y consolidación dentro de `ChronosDaemon`

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer + AI Architect
- **Depende de:** CORE-469, CORE-441, CORE-443, CORE-444, CORE-462, CORE-465

---

## Description

Con el dominio de Oportunidad (`CORE-469`) y el outbox endurecido (`CORE-468`), Aegis necesita un ciclo periódico que observe señales, las correlacione, prediga una necesidad y prepare una acción reversible escalando según confianza/urgencia/fatiga, sin molestar ni exceder cuotas.

El motor vive como módulo nuevo `chronos::anticipatory`, consumido por `ChronosDaemon` (`chronos/mod.rs:174`). **No** se crea un segundo daemon ni un segundo scheduler.

## Cambios Propuestos

### 1. Ubicación y ciclo

- Nuevo módulo `chronos::anticipatory` con `run_anticipatory_cycle(now)`.
- Cadencia propia `last_anticipatory_cycle` (sugerido 10–15 min, configurable).
- Guardia *single-flight* para que ticks solapados de 30s no dupliquen.
- Reloj inyectable (`now`) para tests deterministas.

### 2. Pipeline

1. Observar señales de calendario, Gmail, WhatsApp, gastos, recordatorios, watchers web, ubicación (si habilitada), historial y proyectos.
2. Agrupar señales relacionadas dentro de una ventana temporal.
3. Calcular `score = clamp01(0.35·relevancia + 0.30·confianza + 0.20·urgencia + 0.15·impacto − 0.20·fatiga)`.
4. Deduplicar por `dedup_key` determinístico (hash de tenant+kind+entidades+bucket temporal).
5. Consolidar señales de la misma necesidad en una sola oportunidad.
6. Preparar propuesta/borrador reversible respetando permisos, quiet hours, presupuesto de atención y `expires_at`.
7. Escalar según umbrales por tenant.

### 3. Reutilización cognitiva y de presupuesto

- **Nivel 0 (Rust puro):** correlación y dedupe baratos; no consumen tokens.
- **Nivel 1/2:** sólo si hace falta, vía `cascade::evaluate_signal_cascade` respetando `daily_llm_budget` (`chronos/cascade.rs`). El motor **no** crea un presupuesto paralelo.

### 4. Escalamiento seguro

- Confianza baja: observar, sin notificar.
- Confianza media: preparar borrador o una única pregunta contextual.
- Confianza alta + acción reversible + permiso persistente: ejecutar o dejar preparado.
- Acción irreversible: aprobación explícita.
- Urgencia crítica: superar quiet hours sólo para `kind`s de allowlist documentada y con tope (p. ej. máx. 1 push crítico nocturno).
- Excepción single-source crítica: recordatorio vencido, conflicto inminente, fallo de pago, cambio crítico de watcher pueden superar el umbral con `min_dispatch_score` reforzado, sin exigir dos fuentes.
- Prohibido enviar secretos, texto privado o PII por push zero-knowledge.

### 5. Caps y aislamiento

- Máx. señales escaneadas por ciclo, máx. oportunidades creadas, máx. despachos por ciclo/tenant.
- Respetar el presupuesto de atención (`proactive_attention_budget`).
- Aislamiento multi-tenant en el broadcast de `realtime_tx`.

### 6. Consolidación de notificaciones

- Una reunión cercana ⇒ una única tarjeta de preparación.
- Gastos similares ⇒ consolidado o comparado.
- Cascada de recordatorios vencidos ⇒ un resumen ordenado.

### 7. Set inicial de ciclos

1. Preparación de reuniones próximas.
2. Recordatorios vencidos o conflictivos.
3. Anticipación de gastos e inconsistencias.
4. Morning Pulse contextual y consolidado.
5. Riesgos de proyectos/bloqueos (calendario/chat/Git).
6. Cambios relevantes de watchers web, Gmail y WhatsApp.

---

## Acceptance Criteria

- [ ] El motor corre dentro de `ChronosDaemon` con cadencia propia y guardia single-flight; no existe un segundo daemon.
- [ ] El ciclo correlaciona señales y calcula el score según la fórmula operacionalizada.
- [ ] Correr el mismo tick dos veces no duplica oportunidades (idempotencia por `dedup_key`).
- [ ] Una oportunidad puede correlacionar ≥2 fuentes; las excepciones single-source críticas están documentadas y con umbral reforzado.
- [ ] Toda llamada LLM pasa por `evaluate_signal_cascade` y `daily_llm_budget`; al agotarse, se detiene limpiamente.
- [ ] Caps por ciclo/tenant y presupuesto de atención respetados.
- [ ] Quiet hours y expiración se respetan antes de despachar.
- [ ] Un tenant nunca recibe la oportunidad de otro (test de aislamiento).
- [ ] Tests deterministas con reloj inyectado y de concurrencia.

---

## Verification

```bash
cargo test -p ank-core --lib chronos
cargo test -p ank-core --lib proactive
cargo test -p ank-core --lib agents::
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/sync_tickets_master.py --report
```
