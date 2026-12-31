"""CLI entrypoint for the Aegis agent sandbox."""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

from tools.agent_sandbox.agent import AgentSandbox
from tools.agent_sandbox.config import BASE_DIR, LOG_FILE, MEMORY_FILE, WORKSPACE_DIR
from tools.agent_sandbox.llm_client import LLMClient


def run_interactive(sandbox: AgentSandbox):
    print("\n" + "=" * 68)
    print(" 🤖 Aegis Personal Assistant Sandbox — Chat Único Infinito")
    print(f" Modelo    : {sandbox.client.provider} ({sandbox.client.model})")
    print(f" Memoria   : {MEMORY_FILE}")
    print(f" Workspace : {WORKSPACE_DIR}")
    print(f" Verbose   : {'ON' if sandbox.verbose else 'OFF'} (cambiar con /verbose)")
    print("=" * 68)
    print(" Comandos rápidos:")
    print("   /memoria     - Ver todo lo que Aegis recuerda de vos")
    print("   /gastos      - Ver tabla de gastos y totales por categoría")
    print("   /chronos     - Ejecutar aprendizaje automático en segundo plano")
    print("   /jobs        - Ver estado de agentes trabajando en segundo plano")
    print("   /workspace   - Listar archivos creados por los agentes")
    print("   /view <file> - Ver contenido de un archivo")
    print("   /clear       - Limpiar memoria y archivos para empezar de cero")
    print("   /verbose     - Activar/desactivar trazas técnicas en vivo")
    print("   /exit        - Salir")
    print("=" * 68 + "\n")

    while True:
        try:
            user_input = input("\n[User] > ").strip()
            if not user_input:
                continue

            if user_input.lower() in ("/exit", "/quit", "exit", "quit"):
                break

            if user_input == "/verbose":
                sandbox.verbose = not sandbox.verbose
                print(f"[Sandbox] Modo debug detallado: {'ACTIVADO' if sandbox.verbose else 'DESACTIVADO'}")
                continue

            if user_input in ("/memoria", "/memory"):
                print("\n" + "-" * 55)
                print(sandbox.memory.build_system_memory_injection())
                print("-" * 55)
                continue

            if user_input == "/gastos":
                q = sandbox.memory.query_ledger(domain="gastos")
                print("\n--- 💰 [Balance de Gastos Registrados] ---")
                print(f"Total Acumulado: ${q['total']:,.2f} ({q['count']} movimientos)")
                print("\nDesglose por categoría:")
                for cat, tot in q["totals_by_category"].items():
                    print(f"  • {cat.capitalize():<15}: ${tot:,.2f}")
                print("\nÚltimos movimientos:")
                for item in q["recent_entries"]:
                    print(f"  [{item['timestamp']}] {item['description']} ({item['category']}) -> ${item['amount']:,.2f}")
                print("-------------------------------------------")
                continue

            if user_input == "/chronos":
                print("[Chronos] Analizando conversación reciente para extraer aprendizajes a largo plazo...")
                res = sandbox.run_chronos_consolidation()
                if res.get("status") == "ok":
                    saved = res.get("new_facts_saved", [])
                    if saved:
                        print(f"[Chronos] ¡Se aprendieron {len(saved)} hecho(s) nuevo(s)!:")
                        for s in saved:
                            print(f"  + [{s['category']}] {s['fact']}")
                    else:
                        print("[Chronos] No se detectaron hechos nuevos para agregar (ya estaban en memoria).")
                else:
                    print(f"[Chronos] Resultado: {res}")
                continue

            if user_input == "/jobs":
                if not sandbox.background_jobs:
                    print("[Jobs] No hay tareas en segundo plano registradas en esta sesión.")
                else:
                    print("\n--- ⚙️ [Tareas en Segundo Plano] ---")
                    for j in sandbox.background_jobs:
                        print(f"  • [{j['job_id']}] {j['name']} | Estado: {j['status']} | Inicio: {j['started_at']}")
                        if j.get("summary"):
                            print(f"    Resumen: {j['summary']}")
                continue

            if user_input == "/workspace":
                files = list(WORKSPACE_DIR.glob("**/*"))
                print(f"\n[Archivos en Workspace ({len(files)} total)]:")
                for f in files:
                    if f.is_file():
                        rel = f.relative_to(WORKSPACE_DIR)
                        print(f"  - {rel} ({f.stat().st_size} bytes)")
                continue

            if user_input.startswith("/view "):
                fname = user_input.split(" ", 1)[1].strip()
                ws_root = WORKSPACE_DIR.resolve()
                target = (ws_root / fname).resolve()
                if not target.is_relative_to(ws_root):
                    print("[Error] Ruta fuera del workspace no permitida.")
                    continue
                if target.exists() and target.is_file():
                    print(f"\n--- [Contenido de {fname}] ---")
                    print(target.read_text(encoding="utf-8"))
                    print("--- [Fin del Archivo] ---")
                else:
                    print(f"[Error] Archivo no encontrado: {fname}")
                continue

            if user_input == "/clear":
                sandbox.memory.reset()
                for f in WORKSPACE_DIR.glob("*"):
                    if f.is_file() and f.name != "aegis_memory.json":
                        f.unlink()
                print("[Sandbox] Memoria de Aegis y archivos del workspace reiniciados a cero.")
                continue

            if user_input == "/log":
                if LOG_FILE.exists():
                    lines = LOG_FILE.read_text(encoding="utf-8").splitlines()[-25:]
                    print("\n--- [Últimos Eventos en sandbox.log] ---")
                    for l in lines:
                        print(l)
                    print("--- [Fin de Logs] ---")
                else:
                    print("[Sandbox] El archivo de log está vacío.")
                continue

            if not sandbox.verbose:
                print("[Aegis pensando...]")

            # En modo interactivo las tareas pesadas corren en segundo plano sin bloquear el chat
            res = sandbox.process_user_query(user_input, async_background=True)

            if res.get("status") == "error":
                print(f"\n[ERROR] Falló la solicitud: {res.get('message')}")
                continue

            if res.get("personal_tools_used") and not sandbox.verbose:
                for pt in res["personal_tools_used"]:
                    tname = pt["tool"]
                    if tname == "log_expense_or_entry":
                        entry = pt["result"].get("entry", {})
                        cat_tot = pt["result"].get("category_total", 0)
                        print(f"  💾 [Gasto registrado: ${entry.get('amount', 0):,.0f} en '{entry.get('category')}' | Acumulado categoría: ${cat_tot:,.0f}]")
                    elif tname == "remember_fact":
                        entry = pt["result"].get("entry") or pt["result"].get("fact", {})
                        print(f"  🧠 [Memoria a largo plazo guardada: {entry.get('fact', '')}]")
                    elif tname == "manage_reminder":
                        print(f"  📌 [Recordatorio actualizado]")

            if res["type"] == "delegated_task":
                args = res["spawn_args"]
                w = res.get("worker_result") or {}
                job = w.get("job", {})
                print(f"  🚀 [Agente lanzado en 2do plano ({job.get('job_id', 'worker')}): {args.get('name')}]")

            if res.get("chat_reply"):
                print(f"\n[Aegis] {res['chat_reply']}")

            print(f"(Tiempo: {res['elapsed']:.2f}s)")

        except KeyboardInterrupt:
            print("\nSaliendo.")
            break


def run_scenarios(sandbox: AgentSandbox, scenarios_path: Path):
    scenarios = json.loads(scenarios_path.read_text(encoding="utf-8"))
    sandbox.memory.reset()
    print("\n" + "=" * 70)
    print(f" Running Aegis Personal Assistant Benchmark Scenarios ({sandbox.version})")
    print(f" Model: {sandbox.client.model} ({sandbox.client.provider})")
    print("=" * 70)

    passed = 0
    total = len(scenarios)

    for sc in scenarios:
        sc_id = sc["id"]
        name = sc["name"]
        msg = sc["user_message"]
        exp_action = sc["expected_action"]

        print(f"\n[{sc_id}] {name}")
        print(f"  Input: \"{msg}\"")

        if sc_id == "code_bug_fix":
            (WORKSPACE_DIR / "config.json").write_text(json.dumps({"port": 8080, "env": "dev"}), encoding="utf-8")

        res = sandbox.process_user_query(msg, async_background=False)

        if res.get("status") == "error":
            print(f"  Result: FAIL (API Error: {res.get('message')})")
            continue

        actual_action = res["type"]
        tools_used = [t["tool"] for t in res.get("personal_tools_used", [])]
        success = False

        if exp_action == "direct_reply" and actual_action == "direct_reply":
            success = True
            reply_preview = (res.get("chat_reply") or "").replace("\n", " ")
            print(f"  Result: PASS (Answered directly: \"{reply_preview[:65]}...\")")
        elif exp_action == "personal_tool" and tools_used:
            exp_tool = sc.get("expected_tool")
            if not exp_tool or exp_tool in tools_used:
                success = True
                reply_preview = (res.get("chat_reply") or "").replace("\n", " ")
                print(f"  Result: PASS (Used {tools_used} -> \"{reply_preview[:65]}...\")")
            else:
                print(f"  Result: FAIL (Expected tool {exp_tool}, got {tools_used})")
        elif exp_action == "spawn_agent" and actual_action == "delegated_task":
            w = res["worker_result"]
            if w.get("status") == "completed":
                success = True
                print(f"  Result: PASS (Spawned worker, executed & reported in {w['turns']} turns)")
                print(f"  Summary: {w.get('summary', '')[:80]}...")
            else:
                print(f"  Result: FAIL (Worker failed with status: {w.get('status')})")
        else:
            print(f"  Result: FAIL (Expected {exp_action}, got {actual_action}, tools={tools_used})")

        if success:
            passed += 1

    print("\n" + "=" * 70)
    print(f" Scorecard: {passed}/{total} Passed ({(passed/total)*100:.0f}%)")
    print("=" * 70 + "\n")


def main():
    parser = argparse.ArgumentParser(description="Aegis Personal Assistant Simulator & Sandbox")
    parser.add_argument("--provider", default="openrouter", choices=["gemini", "openrouter", "groq"])
    parser.add_argument("--model", default=None, help="LLM model name")
    parser.add_argument("--version", default="v2_direct", choices=["v1_legacy", "v2_direct"])
    parser.add_argument("--test", action="store_true", help="Run automated scenarios")
    parser.add_argument("--interactive", action="store_true", help="Start interactive CLI session")
    parser.add_argument("-v", "--verbose", action="store_true", help="Enable detailed debug output")
    args = parser.parse_args()

    client = LLMClient(provider=args.provider, model=args.model)
    sandbox = AgentSandbox(client, prompt_version=args.version, verbose=args.verbose)

    if args.test:
        run_scenarios(sandbox, BASE_DIR / "scenarios.json")
    else:
        run_interactive(sandbox)


if __name__ == "__main__":
    main()