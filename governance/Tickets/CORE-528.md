# CORE-528: SSRF, Lock-Across-Await & File Upload Hardening

- **Tipo:** security
- **Estado:** 📥 Todo
- **Prioridad:** Alta
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Wave 2 remediation for remaining high-severity SSRF, `RwLock`-across-`.await`, and unbounded upload vulnerabilities across `ank-http`, `ank-mcp`, `ank-core/router`, `ank-core/browser`, and `ank-core/video_studio`.

## Technical Scope

- `kernel/crates/ank-http/src/routes/providers.rs`
- `kernel/crates/ank-http/src/routes/router_api.rs`
- `kernel/crates/ank-http/src/routes/workspace.rs`
- `kernel/crates/ank-http/src/routes/browser_api.rs`
- `kernel/crates/ank-http/src/routes/mcp_api.rs`
- `kernel/crates/ank-http/src/routes/oauth_api/google.rs`
- `kernel/crates/ank-http/src/routes/oauth_api/mod.rs`
- `kernel/crates/ank-mcp/src/sse.rs`
- `kernel/crates/ank-mcp/src/registry.rs`
- `kernel/crates/ank-core/src/router/discovery.rs`
- `kernel/crates/ank-core/src/router/syncer.rs`
- `kernel/crates/ank-core/src/browser/guards.rs`
- `kernel/crates/ank-core/src/browser/mod.rs`
- `kernel/crates/ank-core/src/video_studio/providers/`

## Acceptance Criteria

- [ ] All user-supplied provider/MCP/browser/video URLs validate scheme, block private/metadata IPs (including IPv4-mapped IPv6), and restrict redirects.
- [ ] `router_api.rs` and `providers.rs` drop `RwLockReadGuard` before network I/O.
- [ ] `workspace.rs` upload streams with size limit, extension allowlist, and symlink checks.
- [ ] `oauth_api/mod.rs` replaces `postMessage(..., "*")` with expected `targetOrigin`.
