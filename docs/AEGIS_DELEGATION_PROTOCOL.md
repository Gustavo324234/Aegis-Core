# Aegis Delegation Protocol — Architect & Reviewer Workflow

> Standard operating contract so **we plan and evaluate**, and **Aegis modifies the code** inside isolated worktrees (`slot-*`) with deterministic verification and cross-model adversarial review.

---

## 1. Mission Spec Template

Copy and paste this template into Aegis chat (or save as a markdown file and pass to `python tools/dispatch_to_aegis.py --dispatch-file <file>`):

```markdown
[AEGIS_VERIFY_BRANCH:aegis/autodev]

## Goal
<1–2 sentences describing the exact behavior or fix requested.>

## Target Files
- `path/to/file_a.rs`
- `path/to/file_b.ts`

## Exact Changes
1. <Specific change in file A, reusing canonical helper from docs/WIRING_MAP.md.>
2. <Specific change in file B.>

## Constraints
- Never use `.unwrap()` or `.expect()` in non-test Rust code.
- Keep all DB/workspace/memory operations strictly scoped to `tenant_id`.
- Never touch `server_data/`, `.env`, `.env.autodev`, tokens, or push directly to `main`/`master`.
- Append `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` to every commit.

## Verification
VERIFY: cargo fmt --all -- --check
VERIFY: cargo clippy -p ank-core -p ank-http -p ank-server -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err
VERIFY: cargo test -p ank-core --lib <target_module>::tests

## Acceptance Criteria
- [ ] <Expected observable behavior or regression test passes>
- [ ] <No unrelated files modified>
```

> **Note:** Lines starting with `VERIFY:` are extracted deterministically by `engineering_pipeline.rs` (`extract_explicit_verify_commands`) and prioritized ahead of LLM-suggested commands. Commands referencing nonexistent `.ps1`/`.py`/`.sh`/`.bat`/`.cmd` scripts are automatically discarded.

---

## 2. Post-Execution Review Checklist (Human / Architect)

Run the audit helper after Aegis completes a mission:

```powershell
python tools/dispatch_to_aegis.py --audit-branch aegis/autodev
```

Then confirm:
1. **Scope:** `git diff --stat main...origin/<branch>` only touches expected files (no stray `server_data/`, `.env`, or unrelated refactors).
2. **Reuse / Wiring:** Check [`docs/WIRING_MAP.md`](WIRING_MAP.md) to ensure Aegis reused existing canonical helpers/endpoints instead of duplicating them.
3. **Zero-Panic Rust:** Confirm zero added `.unwrap()`/`.expect()` in non-test `.rs` code (also flagged automatically by `dispatch_to_aegis.py --audit-branch`).
4. **Tenant Isolation & Security:** Confirm new routes/tools enforce auth (`CitadelAuthenticated` / `auth.is_master`), SSRF guards, and `tenant_id` scoping.
5. **Verification & Tests:** Confirm all `VERIFY:` commands passed and re-run `python tools/audit_wiring.py --report` if routes, tools, or WS events changed.
6. **Governance:** Update ticket status if tied to a `CORE-NNN` ticket and run `$env:PYTHONIOENCODING="utf-8"; python tools/sync_tickets_master.py --report`.

---

## 3. Break-Glass Direct Editing

External coding agents only bypass Aegis's pipeline when:
- Aegis's own `engineering_pipeline`, router, or build is broken and cannot execute the fix itself, **or**
- The operator explicitly asks for a direct edit (*"editalo vos"*).
