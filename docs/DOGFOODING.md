# Aegis OS — Dogfooding & Real-World Operations Notes

> Honest notes from running Aegis OS as a solo-maintainer project.

---

## 1. Current Setup

Aegis OS is built and maintained by a solo developer (`Gustavo Aversente`) and runs in two environments:

- **Development workstation (Windows):** local development, testing, and desktop usage.
- **VPS (Hostinger, 2 vCPU / 8 GB RAM, Linux x86_64):** runs `ank-server` natively as a `systemd` service (`aegis.service`) behind Nginx Proxy Manager (TLS termination) for multi-tenant beta testing.

We do **not** publish usage counts, routing percentages, or cost-savings numbers until we have a reproducible benchmark script checked into the repository.

---

## 2. Real Issues Found & Fixed

Running the server day-to-day surfaced concrete bugs that shaped the current architecture (tracked in `governance/Tickets/`):

### Infinite synthesis loop (`CORE-288`)
- **Problem:** A sub-agent reporting back to its parent supervisor could re-trigger a synthesis step and risk an infinite loop.
- **Fix:** Added single-report idempotency guards in the orchestrator so child-report synthesis cannot recurse indefinitely.

### Repeated enclave reopen on keep-alive (`CORE-189`)
- **Problem:** Periodic session keep-alive requests were reopening the SQLCipher enclave unnecessarily every ~126 seconds.
- **Fix:** Avoided unnecessary enclave initialization on session keep-alive requests.

### Malformed model tool-call payloads (`CORE-303`)
- **Problem:** Cloud models occasionally returned malformed tool-call payloads that broke strict parsing mid-loop.
- **Fix:** Added defensive cognitive loop handling and boundary autocorrection before surfacing errors.

---

## 3. Private Beta Status

A small private beta (up to 5 invited testers) is being used to collect real-world logs, installation friction points, and routing failures before a broader public release.
