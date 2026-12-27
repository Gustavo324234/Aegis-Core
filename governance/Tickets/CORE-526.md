# CORE-526: Voice Biometrics Gate Consistency & Siren Hardening

- **Tipo:** security
- **Estado:** ✅ Done
- **Prioridad:** Alta
- **Épica:** EPIC 73 — Comprehensive Security Hardening & Code Audit Remediation
- **Asignado a:** Kernel Engineer

---

## Description

Close biometric gate bypass and privacy/DoS gaps in Siren voice endpoints:
1. Prevent bypassing the speaker verification gate in `utterance.rs` when `audio_b64` is sent without `pcm_b64`.
2. Stop logging full plaintext voice transcripts at `INFO` level.
3. Check `audio_buffer` size *before* `extend_from_slice` in `ws/siren.rs`.

## Technical Scope

- `kernel/crates/ank-http/src/routes/siren_api/utterance.rs`
- `kernel/crates/ank-http/src/ws/siren.rs`

## Acceptance Criteria

- [x] When `gate_enabled && !profiles.is_empty()` and `pcm_16k` is absent, `utterance.rs` returns `accepted: false, reason: "speaker_verification_required"`.
- [x] `utterance.rs` logs `transcript_len` instead of plaintext `transcript`.
- [x] `ws/siren.rs` checks `audio_buffer.len().saturating_add(data.len()) > MAX_BYTES` before copying.
