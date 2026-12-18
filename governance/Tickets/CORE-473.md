# CORE-473: Cabeceras de seguridad en la UI servida por ank-http

- **Tipo:** feat
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 61 — Sandbox Promotion, Security Hardening & SRE Maturation
- **Asignado a:** Kernel Engineer

---

## Description

La UI servida por `ank-http` (`static_files::spa_handler`) no envía cabeceras de seguridad. Agregar CSP, `X-Frame-Options`, `X-Content-Type-Options` y HSTS (solo cuando la petición es HTTPS) a todas las respuestas de la UI. Documentar que en producción se debe terminar TLS (directo o reverse proxy) fuera de loopback.

## Acceptance Criteria

- [x] `GET` de cualquier recurso de la UI incluye `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff` y `Content-Security-Policy`.
- [x] HSTS (`Strict-Transport-Security`) solo se envía cuando la petición es HTTPS (`AEGIS_TLS_CERT`, esquema `https` o `x-forwarded-proto: https`).
- [x] Tests unitarios verifican las cabeceras en HTTP y HTTPS.
- [x] `cargo fmt`, `cargo clippy`, `cargo test -p ank-http` y `sync_tickets_master --report` en verde (validado en CI).

## Verification

```bash
cargo test -p ank-http --lib static_files
python tools/sync_tickets_master.py --report
```