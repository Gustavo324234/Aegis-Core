# Aegis OS — Reproducible Resilience & Isolation Benchmark

Run both the Router v3 `429` burst-isolation benchmark and the multi-tenant isolation checks in a single command (no external API keys or network access required):

```powershell
cargo test -p ank-core --test resilience_and_isolation_bench -- --nocapture
```

## What It Measures

1. **Key-scoped `429` isolation:** simulates 50 sequential requests across two sibling keys (`key-a`, `key-b`) for the same provider/model, injecting HTTP `429` rate limits every 5th request on `key-a`. Verifies:
   - `key-a` failures never trip the provider-wide circuit breaker.
   - Traffic rotates cleanly to healthy `key-b`.
   - Observable counters (`rate_limits_absorbed`, `failover_rotations`, `free_turns_completed`, `free_share_pct`) match actual events.
   - Average decision overhead in microseconds.
2. **Multi-tenant isolation:** verifies that non-master tenants are blocked from executing interpreters (`python3`), absolute host paths (`cat /etc/passwd`, `git -C /etc status`), and from inheriting host `AEGIS_PROJECT_ROOT` / `current_dir()` fallbacks.
