"""Autonomous end-to-end functional and latency QA suite for the Aegis OS sandbox.

Reads credentials from environment variables (`AEGIS_QA_USER`, `AEGIS_QA_PASS`,
`AEGIS_PORT`) so no secrets are ever stored on disk. Snapshots and restores chat
history files and deletes created `[QA-SANDBOX]` facts/reminders on exit.
"""

from __future__ import annotations

import asyncio
import json
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

import websockets

BASE_DIR = Path(__file__).resolve().parent
DATA_DIR = BASE_DIR / "server_data"


def http_json(
    method: str,
    url: str,
    payload: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 20.0,
) -> tuple[int, dict[str, Any] | list[Any] | str, float]:
    """Execute a synchronous HTTP JSON request and return (status, body, elapsed_ms)."""
    req_headers = {"Accept": "application/json"}
    if headers:
        req_headers.update(headers)
    data = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
        req_headers["Content-Type"] = "application/json"

    req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            try:
                return resp.status, json.loads(raw), elapsed_ms
            except json.JSONDecodeError:
                return resp.status, raw, elapsed_ms
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        try:
            return exc.code, json.loads(raw), elapsed_ms
        except json.JSONDecodeError:
            return exc.code, raw, elapsed_ms


def snapshot_history_files(tenant_id: str) -> dict[Path, bytes | None]:
    """Capture original chat_history.log bytes so QA runs leave zero history traces."""
    user_dir = DATA_DIR / "users" / tenant_id
    candidates = [
        user_dir / "chat_history.log",
        user_dir / "workspace" / "chat_history.log",
    ]
    snap: dict[Path, bytes | None] = {}
    for p in candidates:
        snap[p] = p.read_bytes() if p.exists() else None
    return snap


def restore_history_files(snapshot: dict[Path, bytes | None]) -> None:
    """Restore chat_history.log files to their exact pre-test state."""
    for path, content in snapshot.items():
        if content is None:
            if path.exists():
                path.unlink()
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)


async def run_chat_turn(
    ws: Any,
    prompt: str,
    timeout_secs: float = 45.0,
) -> dict[str, Any]:
    """Submit a single prompt over the open ChatWS connection and collect metrics."""
    t0 = time.perf_counter()
    await ws.send(json.dumps({"action": "submit", "prompt": prompt}))

    ttft_ms: float | None = None
    chunks: list[str] = []
    thoughts: list[str] = []
    routing_info: dict[str, Any] | None = None
    errors: list[str] = []
    warnings: list[str] = []
    spawned_events: list[dict[str, Any]] = []
    completed = False

    deadline = time.monotonic() + timeout_secs
    while time.monotonic() < deadline:
        remaining = max(0.5, deadline - time.monotonic())
        try:
            raw = await asyncio.wait_for(ws.recv(), timeout=remaining)
        except asyncio.TimeoutError:
            errors.append(f"timeout after {timeout_secs}s")
            break

        msg = json.loads(raw)
        ev = msg.get("event")
        data = msg.get("data")

        if ev == "syslog":
            continue
        if ev == "agent_event" and isinstance(data, dict):
            if data.get("type") == "spawned":
                spawned_events.append(data)
            continue
        if ev == "warning" and isinstance(data, dict):
            warnings.append(str(data.get("message") or data))
            continue
        if ev == "error":
            if isinstance(data, dict):
                errors.append(str(data.get("message") or data))
            else:
                errors.append(str(data))
            break
        if ev == "kernel_event" and isinstance(data, dict):
            if data.get("routing_info"):
                routing_info = data["routing_info"]
            if data.get("thought"):
                thoughts.append(str(data["thought"]))
            if data.get("output"):
                if ttft_ms is None:
                    ttft_ms = (time.perf_counter() - t0) * 1000.0
                chunks.append(str(data["output"]))
            if data.get("error"):
                errors.append(str(data["error"]))
                break
            su = data.get("status_update")
            if isinstance(su, dict) and su.get("state") == "STATE_COMPLETED":
                completed = True
                break

    total_ms = (time.perf_counter() - t0) * 1000.0
    return {
        "prompt": prompt,
        "completed": completed,
        "ttft_ms": round(ttft_ms, 1) if ttft_ms is not None else None,
        "total_ms": round(total_ms, 1),
        "routing": routing_info,
        "output": "".join(chunks),
        "thoughts_count": len(thoughts),
        "spawned_count": len(spawned_events),
        "errors": errors,
        "warnings": warnings,
    }


def extract_id_set(summary_data: Any, key: str) -> set[int]:
    if not isinstance(summary_data, dict):
        return set()
    items = summary_data.get(key) or []
    ids: set[int] = set()
    for item in items:
        if isinstance(item, dict) and isinstance(item.get("id"), int):
            ids.add(item["id"])
    return ids


async def run_suite() -> int:
    user = os.environ.get("AEGIS_QA_USER", "").strip()
    password = os.environ.get("AEGIS_QA_PASS", "")
    port = int(os.environ.get("AEGIS_PORT", "8090"))
    run_tag = f"QA{int(time.time()) % 100000}"
    if not user or not password:
        print("ERROR: Set AEGIS_QA_USER and AEGIS_QA_PASS environment variables.", file=sys.stderr)
        return 2

    base_http = f"http://127.0.0.1:{port}"
    base_ws = f"ws://127.0.0.1:{port}"

    report: dict[str, Any] = {
        "rest": {},
        "ws_turns": [],
        "crud_checks": {},
        "modules_check": {},
        "cleanup": {},
        "passed": True,
    }

    # 1. Health check & bootstrap status
    st, body, ms = http_json("GET", f"{base_http}/health")
    report["rest"]["health"] = {"status": st, "ms": round(ms, 1), "body": body}
    if st != 200:
        print(json.dumps(report, indent=2, ensure_ascii=False))
        return 1

    st_bs, body_bs, ms_bs = http_json("GET", f"{base_http}/api/auth/bootstrap-status")
    report["rest"]["bootstrap_status"] = {"status": st_bs, "ms": round(ms_bs, 1), "body": body_bs}
    if st_bs != 200 or not isinstance(body_bs, dict) or body_bs.get("requires_setup_token") is not False:
        report["passed"] = False

    # 2. Login
    st, login_body, login_ms = http_json(
        "POST",
        f"{base_http}/api/auth/login",
        {"tenant_id": user, "session_key": password},
        timeout=25.0,
    )
    report["rest"]["login"] = {
        "status": st,
        "ms": round(login_ms, 1),
        "auth_status": login_body.get("status") if isinstance(login_body, dict) else login_body,
        "role": login_body.get("role") if isinstance(login_body, dict) else None,
    }
    if (
        st != 200
        or not isinstance(login_body, dict)
        or login_body.get("status") != "authenticated"
        or login_body.get("role") != "owner"
    ):
        report["passed"] = False
        print(json.dumps(report, indent=2, ensure_ascii=False))
        return 1

    token = login_body.get("session_token") or password
    auth_headers = {"x-citadel-tenant": user, "x-citadel-key": token}

    # 3. Pre-test snapshots
    history_snapshot = snapshot_history_files(user)
    _, initial_summary, _ = http_json("GET", f"{base_http}/api/personal/summary", headers=auth_headers)
    initial_fact_ids = extract_id_set(initial_summary, "facts")
    initial_rem_ids = extract_id_set(initial_summary, "reminders")
    initial_exp_ids = set(
        item["id"]
        for item in ((initial_summary.get("ledger") or {}).get("recent_entries") or [])
        if isinstance(item, dict) and isinstance(item.get("id"), int)
    ) if isinstance(initial_summary, dict) else set()
    _, initial_mods, _ = http_json("GET", f"{base_http}/api/router/modules", headers=auth_headers)
    initial_creator_active = False
    if isinstance(initial_mods, dict):
        for mod in initial_mods.get("modules", []):
            if mod.get("module_id") == "aegis.domain.creator":
                initial_creator_active = bool(mod.get("active"))

    try:
        # 4. REST latency benchmark
        for name, path in [
            ("engine_status", "/api/engine/status"),
            ("router_models", "/api/router/models"),
            ("router_modules", "/api/router/modules"),
            ("persona", "/api/persona"),
            ("personal_summary", "/api/personal/summary"),
            ("siren_config", "/api/siren/config"),
            ("chronos_events", "/api/chronos/events?limit=5"),
            ("admin_tenants_owner", "/api/admin/tenants"),
            ("prs_no_github_token", "/api/prs"),
        ]:
            code, _, ep_ms = http_json("GET", f"{base_http}{path}", headers=auth_headers)
            report["rest"][name] = {"status": code, "ms": round(ep_ms, 1)}
            if code >= 400:
                report["passed"] = False

        # 4b. Owner sub-user create + delete roundtrip
        c_sub, sub_body, _ = http_json(
            "POST",
            f"{base_http}/api/admin/tenant",
            {"username": "qa_subuser_tmp"},
            headers=auth_headers,
        )
        c_sub_del, _, _ = http_json(
            "DELETE",
            f"{base_http}/api/admin/tenant/qa_subuser_tmp",
            headers=auth_headers,
        )
        report["owner_subuser_roundtrip"] = {"create": c_sub, "delete": c_sub_del}
        if c_sub != 200 or c_sub_del != 200:
            report["passed"] = False

        # 5. Direct microkernel module REST test
        if not initial_creator_active:
            code_en, _, ms_en = http_json(
                "POST",
                f"{base_http}/api/router/modules/aegis.domain.creator/enable",
                {"enabled": True},
                headers=auth_headers,
            )
        else:
            code_en, ms_en = 200, 0.0
        code_exec, exec_body, ms_exec = http_json(
            "POST",
            f"{base_http}/api/router/modules/aegis.domain.creator/execute",
            {"tool_name": "creator_get_overview", "arguments": {}},
            headers=auth_headers,
        )
        report["modules_check"] = {
            "enable_status": code_en,
            "enable_ms": round(ms_en, 1),
            "execute_status": code_exec,
            "execute_ms": round(ms_exec, 1),
            "success": isinstance(exec_body, dict) and exec_body.get("success") is not False,
        }
        if code_exec >= 400:
            report["passed"] = False

        if not initial_creator_active:
            http_json(
                "POST",
                f"{base_http}/api/router/modules/aegis.domain.creator/enable",
                {"enabled": False},
                headers=auth_headers,
            )

        # 6. WebSocket functional battery
        ws_url = f"{base_ws}/ws/chat/{user}"
        async with websockets.connect(
            ws_url,
            subprotocols=[f"session-key.{token}"],
            open_timeout=15.0,
            close_timeout=5.0,
        ) as ws:
            # Consume initial welcome/syslog frames briefly
            while True:
                try:
                    raw = await asyncio.wait_for(ws.recv(), timeout=0.6)
                    parsed = json.loads(raw)
                    if parsed.get("event") in ("syslog", "agent_event"):
                        continue
                except asyncio.TimeoutError:
                    break

            await ws.send(json.dumps({"action": "clear_history"}))
            try:
                await asyncio.wait_for(ws.recv(), timeout=2.0)
            except asyncio.TimeoutError:
                pass

            prompts = [
                ("T1_chat_speed", "Hola, respondé en una sola oración corta: ¿estás operativo?"),
                (
                    "T2_remember_fact",
                    f"Guardá en mi memoria personal este dato nuevo [{run_tag}]: mi código de proyecto favorito es Zafiro-{run_tag}.",
                ),
                (
                    "T3_manage_reminder",
                    f"Agendame un recordatorio [{run_tag}] para mañana a las 10:00 que diga Revisar servidor {run_tag}.",
                ),
                ("T3b_greeting_after_revisar", "hola"),
                ("T3c_log_expense", f"Anotá un gasto de $123 en café [{run_tag}]."),
                ("T4_query_ledger", "¿Cuánto llevo gastado registrado hasta ahora en mi resumen?"),
                ("T5_manage_modules", "¿Qué módulos o mini-apps tenés disponibles en este momento?"),
                (
                    "T6_analytical",
                    "Dame 3 ventajas concretas y breves de usar SQLite cifrado local frente a una base en la nube para un asistente personal.",
                ),
            ]

            for test_id, text in prompts:
                res = await run_chat_turn(ws, text, timeout_secs=55.0)
                res["id"] = test_id
                # Truncate output preview slightly only if huge, keep full length metadata
                res["output_chars"] = len(res["output"])
                res["output_preview"] = res["output"][:320]
                report["ws_turns"].append(res)
                if not res["completed"] or res["errors"] or not res["output"].strip():
                    report["passed"] = False
                if test_id in ("T3_manage_reminder", "T3b_greeting_after_revisar") and res["spawned_count"] > 0:
                    report["passed"] = False

        # 7. Verify DB side-effects of T2 & T3 + test PUT/POST/DELETE CRUD
        _, after_summary, _ = http_json("GET", f"{base_http}/api/personal/summary", headers=auth_headers)
        after_facts = (after_summary.get("facts") or []) if isinstance(after_summary, dict) else []
        after_rems = (after_summary.get("reminders") or []) if isinstance(after_summary, dict) else []

        new_facts = [f for f in after_facts if f.get("id") not in initial_fact_ids]
        new_rems = [r for r in after_rems if r.get("id") not in initial_rem_ids]
        after_exps = ((after_summary.get("ledger") or {}).get("recent_entries") or []) if isinstance(after_summary, dict) else []
        new_exps = [e for e in after_exps if e.get("id") not in initial_exp_ids]

        fact_ok = any(run_tag.lower() in str(f.get("fact", "")).lower() or "zafiro" in str(f.get("fact", "")).lower() for f in new_facts)
        rem_ok = any(run_tag.lower() in str(r.get("description", "")).lower() or "servidor" in str(r.get("description", "")).lower() for r in new_rems)
        exp_ok = len(new_exps) > 0 and isinstance(new_exps[0].get("id"), int)

        put_ok = False
        if new_facts:
            fid = new_facts[0]["id"]
            c_put, _, _ = http_json(
                "PUT",
                f"{base_http}/api/personal/facts/{fid}",
                {"category": "preferencias", "fact": f"[{run_tag}] Zafiro verificado"},
                headers=auth_headers,
            )
            put_ok = c_put == 200

        complete_ok = False
        if new_rems:
            rid = new_rems[0]["id"]
            c_comp, _, _ = http_json(
                "POST",
                f"{base_http}/api/personal/reminders/{rid}/complete",
                {},
                headers=auth_headers,
            )
            complete_ok = c_comp == 200

        report["crud_checks"] = {
            "new_facts_count": len(new_facts),
            "fact_persisted": fact_ok,
            "fact_put_update_ok": put_ok,
            "new_reminders_count": len(new_rems),
            "reminder_persisted": rem_ok,
            "reminder_complete_ok": complete_ok,
            "new_expenses_count": len(new_exps),
            "expense_persisted_with_id": exp_ok,
        }
        if not fact_ok or not rem_ok or not put_ok or not complete_ok or not exp_ok:
            report["passed"] = False

    finally:
        # 8. Cleanup all QA artifacts & restore user chat history
        _, final_summary, _ = http_json("GET", f"{base_http}/api/personal/summary", headers=auth_headers)
        deleted_facts = 0
        deleted_rems = 0
        deleted_exps = 0
        if isinstance(final_summary, dict):
            for f in final_summary.get("facts") or []:
                fid = f.get("id")
                if isinstance(fid, int) and (
                    fid not in initial_fact_ids
                    or "qa-sandbox" in str(f.get("fact", "")).lower()
                    or run_tag.lower() in str(f.get("fact", "")).lower()
                ):
                    c, _, _ = http_json("DELETE", f"{base_http}/api/personal/facts/{fid}", headers=auth_headers)
                    if c == 200:
                        deleted_facts += 1
            for r in final_summary.get("reminders") or []:
                rid = r.get("id")
                if isinstance(rid, int) and (
                    rid not in initial_rem_ids
                    or "qa-sandbox" in str(r.get("description", "")).lower()
                    or run_tag.lower() in str(r.get("description", "")).lower()
                ):
                    c, _, _ = http_json("DELETE", f"{base_http}/api/personal/reminders/{rid}", headers=auth_headers)
                    if c == 200:
                        deleted_rems += 1
            for exp in ((final_summary.get("ledger") or {}).get("recent_entries") or []):
                eid = exp.get("id")
                if isinstance(eid, int) and (
                    eid not in initial_exp_ids
                    or "qa-sandbox" in str(exp.get("description", "")).lower()
                    or run_tag.lower() in str(exp.get("description", "")).lower()
                ):
                    c, _, _ = http_json("DELETE", f"{base_http}/api/personal/expenses/{eid}", headers=auth_headers)
                    if c == 200:
                        deleted_exps += 1

        if not initial_creator_active:
            http_json(
                "POST",
                f"{base_http}/api/router/modules/aegis.domain.creator/enable",
                {"enabled": False},
                headers=auth_headers,
            )

        await asyncio.sleep(0.4)
        restore_history_files(history_snapshot)
        report["cleanup"] = {
            "deleted_facts": deleted_facts,
            "deleted_reminders": deleted_rems,
            "deleted_expenses": deleted_exps,
            "creator_restored": not initial_creator_active,
            "history_restored": True,
        }

    print(json.dumps(report, indent=2, ensure_ascii=False))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(asyncio.run(run_suite()))
