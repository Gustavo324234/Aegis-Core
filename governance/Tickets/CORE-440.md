# CORE-440: Modo 24/7 en `MasterEnclave`, esquema proactivo/bóveda en `TenantDB` y ejecutor REST determinístico de `Action Cards`

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 67 — Asistente Personal 24/7, Motor Proactivo Multicanal, Navegador Integrado y Paneles Vivos
- **Asignado a:** Kernel Engineer

---

## Description

Hoy `TenantDB::open(tenant_id, session_key)` (`kernel/crates/ank-core/src/enclave/mod.rs:206`) requiere la `session_key_hash` en memoria (`CitadelSessionStore` expira a las 12 h y se vacía al reiniciar el proceso), lo que impide que Aegis trabaje 24/7 tras un reinicio. Además, Aegis carece de tablas persistentes para propuestas accionables (*Action Cards*), cola de mensajes diferidos (*"lo que estaba por decir"*), vigilancias web y credenciales de sitios.

Este ticket construye toda la capa de datos cifrada y el ejecutor REST determinístico (que ejecuta aprobaciones de 1 clic en Rust con `0` tokens de LLM) sobre los cuales se apoyan todos los demás tickets de `EPIC 67`.

## Archivos Exactos a Modificar

1. `kernel/crates/ank-core/src/enclave/master.rs`
2. `kernel/crates/ank-core/src/enclave/mod.rs`
3. `kernel/crates/ank-http/src/routes/personal.rs`

## Especificación Técnica Paso a Paso

### 1. Custodia Opt-In de Llave 24/7 en `MasterEnclave` (`master.rs`)
En `MasterEnclave::init_schema()` (`master.rs:61`), agregar la tabla (dentro de `admin.db`, que ya está cifrada con SQLCipher bajo `AEGIS_ROOT_KEY`):
```sql
CREATE TABLE IF NOT EXISTS background_24_7_tenants (
    tenant_id TEXT PRIMARY KEY,
    session_key_hash TEXT NOT NULL,
    quiet_hours_start TEXT NOT NULL DEFAULT '23:00',
    quiet_hours_end TEXT NOT NULL DEFAULT '08:00',
    daily_llm_budget INTEGER NOT NULL DEFAULT 30,
    preferred_channels_json TEXT NOT NULL DEFAULT '["web","whatsapp","telegram"]',
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```
Implementar en `MasterEnclave`:
- `pub async fn set_tenant_24_7_mode(&self, tenant_id: &str, enabled: bool, session_key_hash: Option<&str>) -> Result<()>`:
  - Si `enabled == true`, exige `session_key_hash` no vacío (y distinto de `"default"`) y hace `INSERT INTO background_24_7_tenants ... ON CONFLICT(tenant_id) DO UPDATE`.
  - Si `enabled == false`, ejecuta `DELETE FROM background_24_7_tenants WHERE tenant_id = ?1` inmediatamente.
- `pub async fn update_tenant_24_7_prefs(&self, tenant_id: &str, quiet_start: &str, quiet_end: &str, daily_budget: u32, channels_json: &str) -> Result<bool>`.
- `pub async fn list_active_24_7_tenants(&self) -> Result<Vec<BackgroundTenantConfig>>` (struct pública con `tenant_id`, `session_key_hash`, `quiet_hours_start`, `quiet_hours_end`, `daily_llm_budget`, `preferred_channels: Vec<String>`).
- `pub async fn get_tenant_24_7_config(&self, tenant_id: &str) -> Result<Option<BackgroundTenantConfig>>`.
- **Regla de seguridad:** Si se resetea o cambia la contraseña de un tenant (`reset_tenant_password` / cambio de clave), eliminar o actualizar su fila en `background_24_7_tenants` para no dejar una llave obsoleta que falle al abrir `memory.db`.

### 2. Nuevas Tablas Proactivas y Bóveda Web en `TenantDB` (`enclave/mod.rs`)
En `TenantDB::init_schema()`, crear de forma idempotente:
```sql
CREATE TABLE IF NOT EXISTS proactive_proposals (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    rationale TEXT NOT NULL DEFAULT '',
    payload_json TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0.8,
    source_sensor TEXT NOT NULL DEFAULT 'chronos',
    status TEXT NOT NULL DEFAULT 'pending',
    snoozed_until DATETIME,
    expires_at DATETIME,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS proactive_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    proposal_id INTEGER,
    message_text TEXT NOT NULL,
    priority TEXT NOT NULL DEFAULT 'normal',
    status TEXT NOT NULL DEFAULT 'queued',
    delivered_via TEXT,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    delivered_at DATETIME
);

CREATE TABLE IF NOT EXISTS proactive_feedback (
    kind TEXT NOT NULL,
    source_sensor TEXT NOT NULL,
    approved_count INTEGER NOT NULL DEFAULT 0,
    dismissed_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, source_sensor)
);

CREATE TABLE IF NOT EXISTS web_watchers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    instruction TEXT NOT NULL,
    interval_minutes INTEGER NOT NULL DEFAULT 120,
    last_content_hash TEXT,
    last_summary TEXT,
    last_checked_at DATETIME,
    status TEXT NOT NULL DEFAULT 'active',
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS browser_domain_policies (
    domain TEXT PRIMARY KEY,
    trust_level TEXT NOT NULL DEFAULT 'standard',
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS site_credentials (
    domain TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    secret_b64 TEXT NOT NULL,
    nonce_b64 TEXT NOT NULL,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
```
Implementar métodos tipados en `TenantDB`:
- `create_proactive_proposal(...) -> Result<i64>`, `list_pending_proposals(limit: u32) -> Result<Vec<Value>>`, `resolve_proposal(id: i64, new_status: &str, snoozed_until: Option<&str>) -> Result<Option<Value>>` (actualizando también `proactive_feedback` cuando `new_status` es `"approved"` o `"dismissed"`).
- `enqueue_proactive_outbox(proposal_id: Option<i64>, message_text: &str, priority: &str) -> Result<i64>`, `list_queued_outbox(limit: u32) -> Result<Vec<Value>>`, `mark_outbox_delivered(ids: &[i64], via: &str) -> Result<usize>`.
- CRUD de `web_watchers`, `browser_domain_policies` y `site_credentials` (cifrando la contraseña en `site_credentials` con `aes_gcm::Aes256Gcm` derivado por SHA-256 de `session_key + "::aegis_site_vault"`; `list_site_credentials` **nunca** devuelve la contraseña, solo `domain`, `username` y `updated_at`).

### 3. Endpoints REST y Ejecutor Determinístico 0-Tokens (`personal.rs`)
Montar en `ank-http/src/routes/personal.rs`:
- `GET /api/personal/proactive/settings` y `PUT /api/personal/proactive/settings` (activa/desactiva Modo 24/7 en `MasterEnclave` usando `auth.session_key_hash`, quiet hours, canales preferidos y `daily_llm_budget`).
- `GET /api/personal/proactive/cards` → retorna `{ "proposals": [...], "queued_outbox": [...] }` filtrando propuestas expiradas o con `snoozed_until > now`.
- `POST /api/personal/proactive/:id/approve`: lee `kind` y `payload_json` de la propuesta en `pending` y ejecuta la acción **directamente en Rust sin llamar al LLM**:
  - `log_expense`: llama `db.add_expense(amount, description, category)`.
  - `create_reminder` / `reschedule_reminder`: llama `db.add_reminder_with_recurrence` o `db.update_reminder`.
  - `send_whatsapp`: si existe `pending_wa_id` o `(to_jid, text)`, invoca `state.whatsapp.send_confirmed_or_direct(...)`.
  - `create_calendar_event`: ejecuta creación contra Google Calendar si hay token OAuth válido.
  - Marca la propuesta como `approved`, marca cualquier `proactive_outbox` asociado como `delivered_via = "ui_approve"` y retorna `{ "success": true, "execution_result": ... }`.
- `POST /api/personal/proactive/:id/snooze` (body `{ "minutes": 60 }`) y `POST /api/personal/proactive/:id/dismiss`.

## Reglas Críticas para el Implementador

- Prohibido `.unwrap()` y `.expect()` en código no-test.
- `list_site_credentials` y cualquier endpoint HTTP jamás deben retornar el texto plano de una contraseña guardada.
- Al cambiar la contraseña del usuario en `auth.rs` / `server.rs`, invocar `set_tenant_24_7_mode(tenant_id, false, None)` (o re-grabar la nueva `session_key_hash`) para evitar fallos de descifrado en `TenantDB`.

## Acceptance Criteria

- [x] Activar Modo 24/7 persiste la configuración en `MasterEnclave` y permite reabrir `TenantDB` tras simular un reinicio de memoria; desactivarlo borra la fila de `background_24_7_tenants` inmediatamente.
- [x] `POST /api/personal/proactive/:id/approve` ejecuta `log_expense`, `create_reminder` y `reschedule_reminder` en `<50ms` con `0` llamadas al router de IA y actualiza `proactive_feedback`.
- [x] `site_credentials` cifra/descifra internamente con `Aes256Gcm` y nunca expone el secreto en listados JSON.
- [x] Tests unitarios en `enclave::tests` para ciclo de vida 24/7, `proactive_proposals`, `proactive_outbox`, `proactive_feedback` y `site_credentials`.
- [x] `cargo check --workspace`, `cargo test -p ank-core -p ank-http` y `cargo clippy --workspace -- -D warnings` en verde (PR `#399`, commit `e0da802`).

## Auditoría Post-Merge (`PR #399` — 2026-12-04)

Implementación fusionada en `main` (`e0da802`). En la auditoría arquitectónica posterior se identificaron **4 ajustes de endurecimiento** incorporados como **Paso 0 obligatorio de `CORE-441` (Sesión 2)**:
1. **Rollback de `status = 'processing'` a `'pending'` ante fallos en `approve_proactive_card` (`personal.rs:279-526`):** evitar que un error transitorio de WhatsApp, Google Calendar o validación deje la propuesta trabada en `'processing'` e invisible para reintentar.
2. **Validación Zero-Panic de longitud de nonce (`enclave/mod.rs:1390-1399`):** verificar `nonce_bytes.len() == 12` antes de `Nonce::from_slice(&nonce_bytes)` devolviendo `Err` limpio en lugar de `panic!`.
3. **Alineación de `trust_level` en `set_browser_domain_policy` (`enclave/mod.rs:1276-1279`):** aceptar `"ask_always" | "standard" | "trusted_non_financial"` (mapeando los alias `"restricted" -> "ask_always"` y `"trusted" -> "trusted_non_financial"` para compatibilidad con `CORE-446`/`CORE-448`).
4. **Soporte de `preferred_channels = []` y mejoras en `personal.rs`:** permitir lista vacía en `sanitize_channels` (`personal.rs:100`, modo *"guardar siempre en cola para la próxima charla"*), normalizar categoría con `normalize_expense_category` en `approve_proactive_card` (`L327`) y reutilizar `state.hal.http_client` con timeout explícito (`L497`).
