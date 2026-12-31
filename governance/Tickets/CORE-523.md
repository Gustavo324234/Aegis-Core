# CORE-523: CI/CD Supply-Chain, Installer & Sandbox Hardening

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Crítica
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** DevSecOps / SRE

---

## Description

Remediate critical CI/CD secret exposure, installer secret leakage, and sandbox arbitrary command execution / path traversal vulnerabilities:
1. Remove `RELEASE_PLEASE_TOKEN` from `pr_check.yml` and scope workflow permissions to least privilege.
2. Restrict `publish-native.yml` root permissions to `contents: read` with `contents: write` only on `release`.
3. Redact values in `installer/aegis.ps1::cmd_diag` so `AEGIS_ROOT_KEY` and API keys are never printed.
4. Harden `tools/agent_sandbox/mock_executor.py`, `cli.py`, and `launch_web_server.py`.

## Technical Scope

- `.github/workflows/pr_check.yml`
- `.github/workflows/publish-native.yml`
- `installer/aegis.ps1`
- `tools/agent_sandbox/mock_executor.py`
- `tools/agent_sandbox/cli.py`
- `tools/agent_sandbox/launch_web_server.py`

## Acceptance Criteria

- [x] `pr_check.yml` uses `permissions: contents: read`, no `RELEASE_PLEASE_TOKEN`, and `persist-credentials: false`.
- [x] `publish-native.yml` grants `contents: write` only to the `release` job.
- [x] `installer/aegis.ps1::cmd_diag` prints variable names only (`[REDACTED]`).
- [x] `mock_executor.py` removes `shell=True`, enforces command allowlist and `is_relative_to` on `read_file`/`write_file`/`list_files`.
- [x] `cli.py` (`/view`) and `launch_web_server.py` (`--fresh` `rmtree`) enforce strict directory containment.
