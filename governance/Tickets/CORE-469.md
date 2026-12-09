# CORE-469: Modelo persistente de oportunidad anticipatoria, máquina de estados y migración de esquema

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Alta
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer + AI Architect
- **Depende de:** CORE-468, CORE-440, CORE-441

---

## Description

El esquema actual (`proactive_proposals` + `proactive_outbox`, `enclave/mod.rs:449-521`) mezcla evento, propuesta y entrega, sin vigencia ni máquina de estados formal. Para que Aegis anticipe necesidades (`CORE-470`), primero hace falta un dominio persistente de **Oportunidad** separado de `Proposal`, con transiciones legales, auditoría y migración no destructiva.

Este ticket **no** implementa el motor de correlación: sólo el modelo, el esquema y la compatibilidad con consumidores existentes.

## Cambios Propuestos

### 1. Tablas nuevas

- `proactive_opportunities`:
  - `id INTEGER PRIMARY KEY AUTOINCREMENT`
  - `tenant_id TEXT NOT NULL` (defensivo; el archivo ya es por tenant)
  - `kind TEXT NOT NULL`, `payload_json TEXT NOT NULL`
  - `confidence REAL`, `urgency REAL`, `impact REAL`, `relevance REAL`, `fatigue_cost REAL`
  - `score REAL`
  - `not_before DATETIME`, `expires_at DATETIME`
  - `dedup_key TEXT NOT NULL`, `correlation_id TEXT`, `proposal_id INTEGER`
  - `status TEXT NOT NULL DEFAULT 'observing'`
  - `created_at DATETIME DEFAULT CURRENT_TIMESTAMP`, `updated_at DATETIME`
  - índices: `(status, not_before, expires_at)`, `(dedup_key)`, `(correlation_id)`.
- `opportunity_signals` (join N:M): `opportunity_id`, `source_sensor`, `signal_ref` (ID/hash, **no** contenido crudo), `weight REAL`.
- `opportunity_transitions` (auditoría): `opportunity_id`, `from_status`, `to_status`, `reason`, `created_at`.
- `proactive_attention_budget`: `tenant_id`, `kind`, `day` (YYYY-MM-DD), `used INTEGER`, PK `(tenant_id, kind, day)`.

### 2. Máquina de estados

Estados: `observing`, `predicted`, `prepared`, `approved`, `dismissed`, `snoozed`, `executed`, `failed`, `expired`.

Transiciones legales (tabla de la épica §3.1):
- `observing → predicted | expired`
- `predicted → prepared | dismissed | expired`
- `prepared → approved | snoozed | dismissed | expired | failed`
- `snoozed → prepared | dismissed | expired`
- `approved → executed | failed`
- `executed | dismissed | failed | expired` = terminales.

Reglas duras:
- `expires_at <= now()` fuerza `expired` y bloquea `approved`/`executed`.
- Toda transición escribe en `opportunity_transitions` y en `record_sync_log`.
- API de dominio acotada: `create_opportunity`, `transition_opportunity`, `get_opportunity`, `list_due_opportunities`, `claim_opportunity`, `expire_stale_opportunities`.

### 3. Migración y compatibilidad

- Backfill idempotente y no destructivo desde `proactive_proposals` existentes → oportunidades `prepared`/`observed` según estado, preservando `proposal_id`.
- No borrar ni renombrar tablas existentes en esta ola.
- Actualizar `GET /api/personal/sync/delta` para incluir estado de oportunidad.
- `context_builder` y UI de Action Cards siguen funcionando; la oportunidad enlaza `proposal_id`.

### 4. Retención

- Job de purga (o función invocable) para oportunidades `expired`/`executed` con antigüedad mayor a N días (configurable), evitando crecimiento sin límite.

---

## Acceptance Criteria

- [ ] Existe una oportunidad persistente separada de `Proposal`, con vigencia (`not_before`/`expires_at`) y estado trazable.
- [ ] La máquina de estados rechaza transiciones ilegales y registra auditoría de cada cambio.
- [ ] Una oportunidad con `expires_at <= now()` no puede pasar a `approved`/`executed`.
- [ ] El backfill es idempotente y no destructivo; ejecutarlo dos veces no duplica oportunidades.
- [ ] `sync/delta`, `context_builder` y UI existentes no se rompen.
- [ ] `source_signals` guarda IDs/hashes, no contenido privado crudo.
- [ ] La purga de oportunidades antiguas está acotada y testeada.

---

## Verification

```bash
cargo test -p ank-core --lib proactive
cargo test -p ank-core --lib enclave
cargo test -p ank-http --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/sync_tickets_master.py --report
```
