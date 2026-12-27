# CORE-531: Infrastructure, Docker, Installers & Bridge Hardening

- **Tipo:** chore
- **Estado:** 📥 Todo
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

- [ ] GitHub Actions pinned to commit SHAs.
- [ ] `Dockerfile` and `Dockerfile.autodev` run as non-root users; `docker-compose.yml` binds HTTP to `127.0.0.1` by default.
- [ ] `install.sh` / `install.ps1` fail closed when SHA-256 checksums are missing.
- [ ] `push_wake.rs` signs FCM JWT in memory without writing PEM files to `/tmp`.
- [ ] `fine_tune.py` defaults to `trust_remote_code=False`.
- [ ] `ide_hook.py` fails closed when `AEGIS_HOOK_TOKEN` is missing.
