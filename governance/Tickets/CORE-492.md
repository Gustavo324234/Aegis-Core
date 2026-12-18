# CORE-492: BYOK de proveedores gratuitos por tenant (sin pool global)

- **Tipo:** feat
- **Estado:** 📥 Todo
- **Prioridad:** Media
- **Épica:** EPIC 71 — Inferencia Local/Híbrida y Modo Gratuito sin Publicidad
- **Asignado a:** Kernel Engineer + Shell Engineer

---

## Description

Permitir que cada tenant configure su propia API key (BYOK) para proveedores con tier gratuito, almacenada cifrada en el enclave. La key es por tenant, nunca compartida globalmente. El router debe aplicar cuota/cooldown por tenant/proveedor, failover y exclusión temporal ante 429/5xx, respetando no-egress por defecto hasta configuración explícita.

## Acceptance Criteria

- [ ] Keys BYOK se guardan cifradas por tenant y no se exponen en logs ni respuestas HTTP.
- [ ] Existe estado de cuota/cooldown por tenant+proveedor+modelo.
- [ ] El router selecciona candidatos BYOK elegibles y aplica fallback en 429/5xx.
- [ ] La UI permite alta/prueba/revocación de key por tenant.
- [ ] No existe pool global de credenciales de usuarios; no se comparten keys entre tenants.
