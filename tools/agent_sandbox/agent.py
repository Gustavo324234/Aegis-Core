"""AgentSandbox orchestration extracted from sandbox.py."""

from __future__ import annotations

import json
import threading
import time
from pathlib import Path
from typing import Any, Dict, List, Optional

from tools.agent_sandbox.config import (
    BASE_DIR,
    LOG_FILE,
    MEMORY_FILE,
    PROMPTS_DIR,
    WORKSPACE_DIR,
    log_event,
)
from tools.agent_sandbox.llm_client import LLMClient
from tools.agent_sandbox.memory_store import PersonalMemoryStore
from tools.agent_sandbox.mock_executor import MockToolExecutor
from tools.agent_sandbox.tool_defs import *


class AgentSandbox:
    def __init__(self, client: LLMClient, prompt_version: str = "v2_direct", verbose: bool = False):
        self.client = client
        self.version = prompt_version
        self.verbose = verbose
        self.prompts_path = PROMPTS_DIR / prompt_version
        self.executor = MockToolExecutor(WORKSPACE_DIR)
        self.memory = PersonalMemoryStore(MEMORY_FILE)
        self.background_jobs: List[Dict[str, Any]] = []
        self.last_user_activity = time.time()

        # Load prompts
        if prompt_version == "v2_direct":
            self.chat_prompt = (self.prompts_path / "chat_conductor.md").read_text(encoding="utf-8")
            self.worker_prompt = (self.prompts_path / "lead_worker.md").read_text(encoding="utf-8")
            self.sub_prompt = (self.prompts_path / "sub_specialist.md").read_text(encoding="utf-8")
        else:
            self.chat_prompt = (self.prompts_path / "chat_agent.md").read_text(encoding="utf-8")
            self.worker_prompt = (self.prompts_path / "project_supervisor.md").read_text(encoding="utf-8")
            self.sub_prompt = (self.prompts_path / "specialist.md").read_text(encoding="utf-8")

    def execute_personal_tool(self, fn_name: str, fn_args: Dict[str, Any]) -> str:
        """Executes instant personal assistant tools (memory, expenses, reminders)."""
        if fn_name == "log_expense_or_entry":
            res = self.memory.log_entry(
                domain=fn_args.get("domain", "gastos"),
                category=fn_args.get("category", "otros"),
                amount=fn_args.get("amount", 0),
                description=fn_args.get("description", ""),
            )
            return json.dumps(res, ensure_ascii=False)

        elif fn_name == "query_ledger":
            res = self.memory.query_ledger(
                domain=fn_args.get("domain"),
                category=fn_args.get("category"),
            )
            return json.dumps(res, ensure_ascii=False)

        elif fn_name == "remember_fact":
            res = self.memory.add_fact(
                category=fn_args.get("category", "general"),
                fact=fn_args.get("fact", ""),
                action=fn_args.get("action", "upsert"),
                fact_id=fn_args.get("id"),
            )
            return json.dumps(res, ensure_ascii=False)

        elif fn_name == "manage_reminder":
            res = self.memory.manage_reminder(
                action=fn_args.get("action", "list"),
                text=fn_args.get("text", ""),
                time_hint=fn_args.get("time_hint", ""),
            )
            return json.dumps(res, ensure_ascii=False)

        return json.dumps({"error": f"Unknown personal tool: {fn_name}"})

    def run_worker_loop(self, task_name: str, task_scope: str, max_turns: int = 10) -> Dict[str, Any]:
        """Runs the Worker execution loop with tools and immediate automatic dispatch."""
        system_content = f"[TASK CONTEXT]\nTask: {task_name}\nScope: {task_scope}\n\n{self.worker_prompt}"
        messages = [
            {"role": "system", "content": system_content},
            {"role": "user", "content": f"Begin execution for task: {task_scope}"}
        ]

        if self.verbose:
            print(f"\n[DEBUG: Lead Worker] Starting loop for task '{task_name}'")
            print(f"[DEBUG: Lead Worker] Scope: {task_scope}")
        log_event(f"Worker Loop Started: task={task_name}, scope={task_scope[:100]}")

        tools = [TOOL_READ_FILE, TOOL_WRITE_FILE, TOOL_LIST_FILES, TOOL_EXECUTE_COMMAND, TOOL_REPORT]
        execution_trace = []

        for turn in range(max_turns):
            if self.verbose:
                print(f"\n--- [Lead Worker Turn {turn + 1}/{max_turns}] ---")

            resp = self.client.chat_completion(messages, tools=tools)
            if "error" in resp:
                err_msg = resp["error"]
                if self.verbose:
                    print(f"[ERROR: Lead Worker] LLM call failed: {err_msg}")
                log_event(f"Worker Turn {turn+1} Error: {err_msg}")
                return {"status": "error", "error": err_msg, "trace": execution_trace}

            tool_calls = resp.get("tool_calls") or []
            content = resp.get("content")

            trace_entry = {
                "turn": turn + 1,
                "content": content,
                "tool_calls": tool_calls,
                "elapsed": resp.get("elapsed", 0),
            }
            execution_trace.append(trace_entry)

            if self.verbose and content:
                print(f"[Lead Worker Speech]: {content}")

            finished = False
            report_summary = None

            assistant_msg: Dict[str, Any] = {"role": "assistant"}
            if content:
                assistant_msg["content"] = content
            if tool_calls:
                assistant_msg["tool_calls"] = tool_calls
            messages.append(assistant_msg)

            if not tool_calls:
                if self.verbose:
                    print(f"[DEBUG: Lead Worker] Completed turn with text (0 tool calls).")
                log_event(f"Worker Completed (text): {content[:100] if content else 'empty'}")
                return {
                    "status": "completed",
                    "summary": content or "Execution finished without tool call",
                    "turns": turn + 1,
                    "trace": execution_trace,
                }

            for tc in tool_calls:
                fn = tc["function"]
                fn_name = fn["name"]
                try:
                    fn_args = json.loads(fn["arguments"])
                except Exception as e:
                    fn_args = {"raw": fn.get("arguments", "")}
                    if self.verbose:
                        print(f"[ERROR] Failed to parse tool arguments JSON: {e}")

                if self.verbose:
                    args_preview = json.dumps(fn_args, ensure_ascii=False)
                    if len(args_preview) > 120:
                        args_preview = args_preview[:117] + "..."
                    print(f"[Worker Tool Call] -> {fn_name}({args_preview})")

                tool_result = self.executor.execute(fn_name, fn_args)

                if self.verbose:
                    res_preview = tool_result
                    if len(res_preview) > 120:
                        res_preview = res_preview[:117] + "..."
                    print(f"[Worker Tool Result] <- {res_preview}")

                log_event(f"Tool {fn_name}: args={fn_args}, result={tool_result[:100]}")

                messages.append({
                    "role": "tool",
                    "tool_call_id": tc["id"],
                    "content": tool_result
                })

                if fn_name == "report":
                    finished = True
                    report_summary = fn_args.get("summary", "")

            if finished:
                if self.verbose:
                    print(f"[DEBUG: Lead Worker] Finished via report(): {report_summary}")
                log_event(f"Worker Finished via report(): {report_summary[:100]}")
                return {
                    "status": "completed",
                    "summary": report_summary,
                    "turns": turn + 1,
                    "trace": execution_trace,
                }

        log_event(f"Worker max turns ({max_turns}) reached.")
        return {
            "status": "max_turns_reached",
            "turns": max_turns,
            "trace": execution_trace,
        }

    def _spawn_background_worker(self, task_name: str, task_scope: str) -> Dict[str, Any]:
        """Spawns a worker in a non-blocking background thread so the user can keep chatting."""
        job_id = f"bg_job_{len(self.background_jobs) + 1}"
        job_record = {
            "job_id": job_id,
            "name": task_name,
            "scope": task_scope,
            "status": "running",
            "started_at": time.strftime("%H:%M:%S"),
            "summary": None,
        }
        self.background_jobs.append(job_record)

        def _bg_runner():
            res = self.run_worker_loop(task_name, task_scope)
            job_record["status"] = res.get("status", "completed")
            job_record["summary"] = res.get("summary") or res.get("error") or "Finalizado"
            job_record["finished_at"] = time.strftime("%H:%M:%S")
            # Inject completion into memory so Aegis knows it finished
            self.memory.append_turn(
                "system",
                f"[NOTIFICACIÓN DE TAREA EN SEGUNDO PLANO '{task_name}' ({job_id})]: Estado={job_record['status']}. Resumen: {job_record['summary']}"
            )
            print(f"\n\n🔔 [SEGUNDO PLANO COMPLETADO - {task_name} ({job_id})]:")
            print(f"   Resumen: {job_record['summary']}")
            print("[User] > ", end="", flush=True)

        t = threading.Thread(target=_bg_runner, daemon=True)
        t.start()
        return job_record

    def process_user_query(self, query: str, async_background: bool = False) -> Dict[str, Any]:
        """
        End-to-end Aegis Personal Assistant flow:
        - Injects long-term memory, financial ledger summary, reminders & recent chat window.
        - Runs ReAct loop for instant personal tools (expenses, memory, reminders).
        - Delegates heavy tasks via spawn_agent (async in interactive mode, sync in test mode).
        """
        start = time.time()
        self.last_user_activity = start
        log_event(f"Chat Turn: User message = {query[:100]}")

        memory_block = self.memory.build_system_memory_injection()
        full_system_prompt = f"{self.chat_prompt}\n\n{memory_block}"

        messages: List[Dict[str, Any]] = [{"role": "system", "content": full_system_prompt}]
        messages.extend(self.memory.get_recent_messages(limit=12))
        messages.append({"role": "user", "content": query})

        chat_tools = [
            TOOL_LOG_EXPENSE,
            TOOL_QUERY_LEDGER,
            TOOL_REMEMBER_FACT,
            TOOL_MANAGE_REMINDER,
            TOOL_SPAWN_AGENT,
        ]

        personal_tools_used = []
        spawn_call_args = None
        worker_result = None

        # Up to 3 ReAct iterations for instant personal tools
        for step in range(3):
            if self.verbose:
                print(f"\n[DEBUG: Aegis Chat] Turn {step + 1} (Model: {self.client.model})")

            resp = self.client.chat_completion(messages, tools=chat_tools)
            if "error" in resp:
                return {"status": "error", "message": resp["error"], "elapsed": time.time() - start}

            tool_calls = resp.get("tool_calls") or []
            content = resp.get("content")

            if not tool_calls:
                # Final conversational response ready
                self.memory.append_turn("user", query)
                self.memory.append_turn("assistant", content or "")
                if spawn_call_args:
                    return {
                        "type": "delegated_task",
                        "chat_reply": content,
                        "spawn_args": spawn_call_args,
                        "worker_result": worker_result,
                        "personal_tools_used": personal_tools_used,
                        "elapsed": time.time() - start,
                    }
                return {
                    "type": "direct_reply",
                    "chat_reply": content,
                    "personal_tools_used": personal_tools_used,
                    "elapsed": time.time() - start,
                }

            # Append assistant message with tool_calls
            assistant_msg: Dict[str, Any] = {"role": "assistant"}
            if content:
                assistant_msg["content"] = content
            assistant_msg["tool_calls"] = tool_calls
            messages.append(assistant_msg)

            for tc in tool_calls:
                fn_name = tc["function"]["name"]
                try:
                    fn_args = json.loads(tc["function"]["arguments"])
                except Exception:
                    fn_args = {}

                if self.verbose:
                    print(f"[Aegis Tool] -> {fn_name}({json.dumps(fn_args, ensure_ascii=False)})")

                if fn_name == "spawn_agent":
                    spawn_call_args = fn_args
                    task_name = fn_args.get("name", "task")
                    task_scope = fn_args.get("scope", query)

                    if async_background:
                        job_info = self._spawn_background_worker(task_name, task_scope)
                        worker_result = {"status": "running_in_background", "job": job_info}
                        tool_output = json.dumps({
                            "status": "spawned_in_background",
                            "job_id": job_info["job_id"],
                            "message": "Agent is now working in the background. Confirm briefly to the user so they can keep chatting."
                        })
                    else:
                        worker_result = self.run_worker_loop(task_name, task_scope)
                        tool_output = json.dumps({
                            "status": worker_result.get("status"),
                            "summary": worker_result.get("summary"),
                        }, ensure_ascii=False)
                else:
                    tool_output = self.execute_personal_tool(fn_name, fn_args)
                    personal_tools_used.append({"tool": fn_name, "args": fn_args, "result": json.loads(tool_output)})
                    log_event(f"Personal Tool {fn_name}: args={fn_args}, result={tool_output[:120]}")

                if self.verbose:
                    print(f"[Aegis Tool Result] <- {tool_output[:140]}")

                messages.append({
                    "role": "tool",
                    "tool_call_id": tc["id"],
                    "content": tool_output,
                })

            # If in sync mode and we already ran a heavy worker, we can return right away
            if spawn_call_args and not async_background:
                self.memory.append_turn("user", query)
                summary_text = (worker_result or {}).get("summary") or "Tarea completada."
                self.memory.append_turn("assistant", summary_text)
                return {
                    "type": "delegated_task",
                    "chat_reply": content or summary_text,
                    "spawn_args": spawn_call_args,
                    "worker_result": worker_result,
                    "personal_tools_used": personal_tools_used,
                    "elapsed": time.time() - start,
                }

        # Fallback if loop ends
        return {
            "type": "direct_reply",
            "chat_reply": "Listo, procesado.",
            "personal_tools_used": personal_tools_used,
            "elapsed": time.time() - start,
        }

    def run_chronos_consolidation(self) -> Dict[str, Any]:
        """
        Chronos Daemon: Analyzes recent dialogue when idle and extracts implicit facts
        or habits about the user into long-term memory.
        """
        recent = self.memory.get_recent_messages(limit=10)
        if not recent:
            return {"status": "skipped", "reason": "No recent conversation to consolidate."}

        convo_text = "\n".join(f"{m['role'].upper()}: {m['content']}" for m in recent)
        prompt = (
            "Sos el módulo Chronos de consolidación de memoria a largo plazo de Aegis OS.\n"
            "Analizá la siguiente conversación reciente y extraé únicamente hechos nuevos, gustos, "
            "costumbres, proyectos o datos personales del usuario que valga la pena recordar en el futuro.\n"
            "Respondé ESTRICTAMENTE con un JSON válido con el formato:\n"
            '{"extracted_facts": [{"category": "preferencias|rutina|trabajo|salud|general", "fact": "..."}]}\n'
            'Si no hay hechos nuevos relevantes, respondé: {"extracted_facts": []}\n\n'
            f"CONVERSACIÓN RECIENTE:\n{convo_text}"
        )

        resp = self.client.chat_completion([{"role": "user", "content": prompt}], temperature=0.1)
        if "error" in resp:
            return {"status": "error", "error": resp["error"]}

        raw = (resp.get("content") or "").strip()
        # Extract JSON block if wrapped in markdown
        if "```" in raw:
            parts = raw.split("```")
            for p in parts:
                p_clean = p.strip()
                if p_clean.startswith("json"):
                    p_clean = p_clean[4:].strip()
                if p_clean.startswith("{"):
                    raw = p_clean
                    break

        try:
            parsed = json.loads(raw)
            new_facts = parsed.get("extracted_facts", [])
            saved = []
            for item in new_facts:
                if item.get("fact"):
                    r = self.memory.add_fact(item.get("category", "general"), item["fact"])
                    if r["status"] == "saved":
                        saved.append(r["entry"])

            log_event(f"Chronos Consolidation: extracted {len(saved)} new facts.")
            return {"status": "ok", "new_facts_saved": saved}
        except Exception as e:
            return {"status": "parse_error", "raw": raw, "error": str(e)}