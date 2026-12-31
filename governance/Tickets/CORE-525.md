# CORE-525: Auth, OAuth, Relay & Secret Exposure Hardening

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Fix high-severity authentication, OAuth, relay binding, and secret exposure findings across `ank-server`, `aegis-connect-relay`, `ank-http`, and `ank-core`:
1. Stop logging `setup_token` in plaintext to `stdout` / `ank.log`.
2. Persist `aegis_connect.json` with restrictive permissions via `write_secret_file`.
3. Enforce strict `tenant_id`-to-token binding and `redirect_uri` validation in `oauth_bounce.rs`.
4. Enforce TTL check in `spotify_oauth_callback`.
5. Add rate limiting to `admin.rs::delete_tenant_body`.
6. Strip URLs (`e.without_url()`) from `reqwest` errors in `telegram/mod.rs`.
7. Pass GitHub token via `http.extraheader` instead of URL in `git/bridge.rs`.

## Technical Scope

- `kernel/crates/ank-server/src/main.rs`
- `kernel/crates/ank-server/src/tunnel.rs`
- `kernel/crates/aegis-connect-relay/src/oauth_bounce.rs`
- `kernel/crates/ank-http/src/routes/oauth_api/spotify.rs`
- `kernel/crates/ank-http/src/routes/admin.rs`
- `kernel/crates/ank-core/src/telegram/mod.rs`
- `kernel/crates/ank-core/src/git/bridge.rs`

## Acceptance Criteria

- [x] `setup_token` is never printed in logs; only the protected file path is logged.
- [x] `aegis_connect.json` is written via `write_secret_file`.
- [x] `oauth_bounce.rs` removes the `|| token_tenant...` bypass and validates `redirect_uri`.
- [x] `spotify_oauth_callback` enforces `OAUTH_FLOW_TTL_SECS`.
- [x] `delete_tenant_body` checks `state.auth_rate_limiter`.
- [x] `telegram/mod.rs` uses `without_url()` on `reqwest::Error`.
- [x] `git/bridge.rs` uses `GIT_CONFIG_*` `http.extraheader` instead of embedding tokens in URLs.
