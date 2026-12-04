"""End-to-end regression suite for EPIC 67 (24/7 Assistant, Action Cards, Browser Vault & Dynamic Panels).

Reads `AEGIS_QA_USER`, `AEGIS_QA_PASS`, and `AEGIS_PORT` (default 3000) from the environment.
"""

from __future__ import annotations

import json
import os
import sys
import time
import urllib.error
import urllib.request
from typing import Any


def http_json(
    method: str,
    url: str,
    payload: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 15.0,
) -> tuple[int, Any, float]:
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
            return resp.status, json.loads(raw) if raw else {}, elapsed_ms
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        try:
            return exc.code, json.loads(raw), elapsed_ms
        except json.JSONDecodeError:
            return exc.code, raw, elapsed_ms


def authenticate(base_url: str, tenant: str, passphrase: str) -> dict[str, str]:
    status, body, _ = http_json(
        "POST",
        f"{base_url}/api/auth/login",
        {"tenant_id": tenant, "passphrase": passphrase},
    )
    if status != 200 or not isinstance(body, dict) or not body.get("session_key"):
        raise RuntimeError(f"Login failed ({status}): {body}")
    return {
        "x-citadel-tenant": tenant,
        "x-citadel-key": str(body["session_key"]),
    }


def run_suite() -> None:
    port = os.environ.get("AEGIS_PORT", "3000")
    base_url = f"http://127.0.0.1:{port}"
    tenant = os.environ.get("AEGIS_QA_USER", "root")
    passphrase = os.environ.get("AEGIS_QA_PASS", "")
    if not passphrase:
        print("AEGIS_QA_PASS is required to run qa_proactive_suite.py", file=sys.stderr)
        sys.exit(2)

    headers = authenticate(base_url, tenant, passphrase)

    # 1. 24/7 mode lifecycle + preferred_channels = []
    st, _, _ = http_json(
        "PUT",
        f"{base_url}/api/personal/proactive/settings",
        {
            "enabled": True,
            "quiet_hours_start": "23:00",
            "quiet_hours_end": "08:00",
            "daily_llm_budget": 25,
            "preferred_channels": [],
        },
        headers,
    )
    assert st == 200, f"Enable 24/7 failed: {st}"

    st, cfg, _ = http_json("GET", f"{base_url}/api/personal/proactive/settings", None, headers)
    assert st == 200 and cfg.get("enabled") is True and cfg.get("preferred_channels") == [], cfg

    st, _, _ = http_json(
        "PUT",
        f"{base_url}/api/personal/proactive/settings",
        {"enabled": False},
        headers,
    )
    assert st == 200, f"Disable 24/7 failed: {st}"

    # 2. Mobile notification -> proactive proposal -> 1-click 0-token approve
    dedup_key = f"qa_epic67_{int(time.time())}"
    st, mob_res, _ = http_json(
        "POST",
        f"{base_url}/api/personal/mobile-notifications",
        {
            "package_name": "com.mercadopago.wallet",
            "app_label": "Mercado Pago",
            "title": "Pagaste $1200 en Café QA",
            "body": "Compra aprobada",
            "posted_at_ms": int(time.time() * 1000),
            "dedup_key": dedup_key,
        },
        headers,
    )
    assert st == 200 and mob_res.get("status") == "proposal_created", mob_res
    prop_id = mob_res["proposal_id"]

    st, approve_res, elapsed_ms = http_json(
        "POST",
        f"{base_url}/api/personal/proactive/{prop_id}/approve",
        None,
        headers,
    )
    assert st == 200 and approve_res.get("success") is True, approve_res
    print(f"[OK] Deterministic 1-click approve completed in {elapsed_ms:.1f}ms")

    # 3. Browser vault & domain policies (never expose secret)
    st, _, _ = http_json(
        "POST",
        f"{base_url}/api/browser/credentials",
        {"domain": "qa-example.com", "username": "qa_user", "secret": "qa_super_secret"},
        headers,
    )
    assert st == 200
    st, creds_res, _ = http_json("GET", f"{base_url}/api/browser/credentials", None, headers)
    assert st == 200 and "qa_super_secret" not in json.dumps(creds_res), creds_res
    st, _, _ = http_json(
        "PUT",
        f"{base_url}/api/browser/domain-policies",
        {"domain": "qa-example.com", "trust_level": "trusted_non_financial"},
        headers,
    )
    assert st == 200, f"Set domain policy failed: {st}"
    http_json("DELETE", f"{base_url}/api/browser/credentials/qa-example.com", None, headers)

    # 4. Declarative Dynamic Panels: reject invalid spec, create valid budget panel, hydrate & delete
    st, _, _ = http_json(
        "POST",
        f"{base_url}/api/personal/panels",
        {"title": "Bad", "spec": {"blocks": [{"type": "raw_html_script"}]}},
        headers,
    )
    assert st == 400, f"Invalid panel spec must be rejected with 400, got {st}"

    st, panel_res, _ = http_json(
        "POST",
        f"{base_url}/api/personal/panels",
        {
            "title": "QA Presupuesto Comida",
            "icon": "Wallet",
            "spec": {
                "blocks": [
                    {
                        "type": "budget_progress",
                        "label": "Comida este mes",
                        "category": "comida",
                        "limit_amount": 250000,
                    }
                ]
            },
        },
        headers,
    )
    assert st == 200 and panel_res.get("id"), panel_res
    panel_id = panel_res["id"]

    st, panels_list, _ = http_json("GET", f"{base_url}/api/personal/panels", None, headers)
    assert st == 200 and any(p["id"] == panel_id for p in panels_list.get("panels", [])), panels_list
    http_json("DELETE", f"{base_url}/api/personal/panels/{panel_id}", None, headers)
    print("[OK] qa_proactive_suite.py passed all EPIC 67 checks.")


if __name__ == "__main__":
    run_suite()
