# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| Latest (`main`) | ✅ Yes |
| Older releases | ⚠️ Best effort |

## Reporting a Vulnerability

**Please do not open a public GitHub Issue for security vulnerabilities.**

If you discover a security issue in Aegis OS, report it privately:

1. Open a [GitHub Security Advisory](https://github.com/Gustavo324234/Aegis-Core/security/advisories/new)
2. Describe the vulnerability, steps to reproduce, and potential impact
3. You will receive a response within 7 days

We will acknowledge the report, investigate, and coordinate a fix before any public disclosure.

## Scope

Security reports are welcomed for:

- Authentication bypass or privilege escalation in the Citadel Protocol
- Multi-tenant data isolation failures (one tenant accessing another tenant's data)
- Remote code execution via any Aegis endpoint
- Vulnerabilities in the `ank-http` or `ank-core` crates
- Secrets (API keys, `AEGIS_ROOT_KEY`) exposed in logs, responses, or error messages

Out of scope:
- Issues in third-party dependencies (report those upstream)
- Vulnerabilities requiring physical access to the server

## Transport Security & Security Headers

- **HTTPS outside loopback:** In production, terminate TLS in front of Aegis. Use direct TLS (`AEGIS_TLS_CERT`) or a reverse proxy/tunnel that sets `x-forwarded-proto: https` (and forwards client IP headers). Do not expose the plain HTTP listener on a non-loopback interface.
- **UI security headers (`CORE-473`):** every UI response served by `ank-http` includes `Content-Security-Policy`, `X-Frame-Options: DENY` and `X-Content-Type-Options: nosniff`. `Strict-Transport-Security` (HSTS) is sent only when the request is HTTPS (`AEGIS_TLS_CERT`, `https` scheme, or `x-forwarded-proto: https`).
- **Bootstrap trust boundary:** direct, non-proxied requests from loopback (`localhost`/`127.0.0.1`/`::1`, without proxy or cross-origin headers) can use zero-token personal setup. Remote, proxied or cross-origin requests must present a valid `setup_token`.
- **Backups:** encrypted tenant DB snapshots from `tools/agent_sandbox/memory_backup.py --include-tenant-db` contain SQLCipher ciphertext in byte form and never store session keys; `--include-chat` adds sensitive chat data. Backups are git-ignored and must never be published or committed.

## Disclosure Policy

Once a fix is available and released, the vulnerability will be disclosed publicly
via a GitHub Security Advisory with full details and CVE assignment if applicable.

We follow coordinated disclosure and ask that reporters do the same — please allow
reasonable time for a fix before public disclosure.
