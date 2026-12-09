# CORE-471: Aprendizaje de utilidad, métricas y rollout controlado (modo sombra + flag por tenant)

- **Tipo:** feat
- **Estado:** 📝 Pending
- **Prioridad:** Media
- **Épica:** EPIC 70 — Inteligencia Anticipatoria, Resiliencia del Outbox y Aprendizaje de Utilidad
- **Asignado a:** Kernel Engineer + Shell Engineer
- **Depende de:** CORE-470

---

## Description

El motor anticipatorio (`CORE-470`) no debe salir a producción a ciegas ni "aprender" sobre usuarios reales sin control. Este ticket agrega la memoria adaptativa de utilidad, las métricas sin PII y un rollout progresivo (modo sombra + flag por tenant), reutilizando `proactive_feedback` y `confidence_threshold_for_feedback` (`chronos/cascade.rs:50`) en vez de inventar un mecanismo paralelo.

## Cambios Propuestos

### 1. Memoria adaptativa por tenant

Registrar y usar:
- canales preferidos y horas útiles;
- aceptación, descarte, snooze y silencio;
- frecuencia por `kind`;
- fatiga de atención;
- acciones ejecutadas con éxito o fallo.

La actualización del score/umbral **nunca** reemplaza controles explícitos del usuario.

### 2. Deshardcodear umbrales

- Reemplazar los valores fijos `0.95`/`0.70` de `confidence_threshold_for_feedback` por configuración por tenant con **piso de seguridad**.
- El ajuste por feedback es acotado (p. ej. ±N puntos por ventana) y auditable.

### 3. Definición medible de "utilidad"

- Tasa de aprobación (`approved / (approved + dismissed)`).
- Tasa de descarte y de snooze por `kind`.
- Proxy de utilidad: acción del usuario dentro de X minutos tras la tarjeta.
- Guardrail: si la tasa de descarte de un `kind` supera el umbral, se degrada o silencia automáticamente ese `kind`.

### 4. Métricas y logs estructurados (sin PII)

- Contadores: oportunidades evaluadas, preparadas, entregadas, aprobadas, descartadas, snoozed, expiradas, repetidas, fallidas.
- Emitidos como `tracing` estructurado con nombres de campo fijos; prohibido incluir `message_text`, título, rationale o PII.
- Tests que verifiquen ausencia de PII en los campos emitidos.

### 5. Rollout progresivo

- Flag por tenant `anticipatory_enabled` (default **off**).
- **Modo sombra (dry-run):** registra oportunidades y decisiones sin despachar; permite comparar contra el comportamiento actual.
- Catálogo explícito de acciones reversibles permitidas; lo irreversible siempre pide aprobación.
- Activación gradual por `kind` tras validar guardrails.

---

## Acceptance Criteria

- [ ] Aceptar, descartar, snoozear o ignorar ajusta el score/umbral local dentro de pisos de seguridad, sin exportar contenido privado.
- [ ] Los umbrales de feedback son configurables por tenant y auditables; no hay valores mágicos hardcodeados.
- [ ] Existe una definición medible de utilidad y un guardrail que degrada `kind`s con descarte alto.
- [ ] Métricas estructuradas cubren el ciclo completo y no incluyen PII (test que lo verifica).
- [ ] Flag `anticipatory_enabled` default off y modo sombra operativos.
- [ ] Activar/desactivar el flag no rompe `context_builder`, UI ni `sync/delta`.
- [ ] El catálogo de acciones reversibles es explícito; lo irreversible exige aprobación.

---

## Verification

```bash
cargo test -p ank-core --lib proactive
cargo test -p ank-core --lib chronos
cargo test -p ank-http --lib
cargo fmt --all -- --check
cargo clippy --workspace -- -D warnings
python tools/sync_tickets_master.py --report
```
