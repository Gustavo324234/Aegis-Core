# CORE-531: Infrastructure, Docker, Installers & Bridge Hardening

- **Tipo:** chore
- **Estado:** ✅ Done
- **Prioridad:** Media
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** DevSecOps / SRE

---

## Description

Wave 2 hardening for deployment scripts, Docker images, GitHub Actions SHA pinning, `aegis-connect-relay`, `ank-cli`, `aegis-supervisor`, `whatsapp_bridge`, `antigravity_bridge`, `desktop_voice`, and `fine-tuning` scripts.

## Technical Scope

- `.github/workflows/*.yml` (SHA pinning)
- `installer/Dockerfile`, `installer/Dockerfile.autodev`
- `installer/docker-compose.yml`, `installer/docker-compose.autodev.yml`
- `installer/install.sh`, `installer/install.ps1`, `installer/deploy-autodev-vps.sh`
- `deploy.py`
- `kernel/crates/aegis-connect-relay/src/push_wake.rs`
- `kernel/crates/aegis-connect-relay/src/main.rs`
- `kernel/crates/aegis-supervisor/src/supervisor.rs`
- `kernel/crates/ank-cli/src/update.rs`
- `tools/antigravity_bridge/ide_hook.py`
- `tools/desktop_voice/aegis_voice_daemon.py`
- `tools/fine-tuning/fine_tune.py`

## Acceptance Criteria

- [x] GitHub Actions SHA pinning completed in Wave 1 (`CORE-523`).
- [x] `Dockerfile` and `Dockerfile.autodev` run as non-root users with hardened credential helper and protected-branch rejection; `docker-compose.yml` binds HTTP to `127.0.0.1` by default and requires `AEGIS_ROOT_KEY`.
- [x] `install.sh` / `install.ps1` fail closed when SHA-256 checksums are missing (explicit opt-in override only).
- [x] `push_wake.rs` validates `token_uri == https://oauth2.googleapis.com/token` and writes temp `.pem` only in a private `0700` dir (`0600` file) with RAII `Drop` cleanup.
- [x] `aegis-supervisor` replaces hardcoded `"development_key"` with a random ephemeral UUID key.
- [x] `fine_tune.py` defaults to `trust_remote_code=False` behind CLI flag.
- [x] `ide_hook.py` validates `AEGIS_BASE_URL` and fails closed when `AEGIS_HOOK_TOKEN` is missing.
- [x] `aegis_voice_daemon.py` sanitizes startup args, uses `--` separator for `espeak`, and removes `or passphrase` token fallback.
