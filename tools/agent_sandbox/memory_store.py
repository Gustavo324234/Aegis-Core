"""Personal memory store, ledger, reminders and topic helpers."""

from __future__ import annotations

import json
import re
import threading
import time
from pathlib import Path
from typing import Any, Dict, List, Optional

from tools.agent_sandbox.config import MEMORY_FILE


CATEGORY_ALIASES = {
    "super": "comida",
    "supermercado": "comida",
    "almacen": "comida",
    "carniceria": "comida",
    "verduleria": "comida",
    "panaderia": "comida",
    "restaurante": "comida",
    "delivery": "comida",
    "alimentos": "comida",
    "nafta": "transporte",
    "combustible": "transporte",
    "uber": "transporte",
    "cabify": "transporte",
    "subte": "transporte",
    "colectivo": "transporte",
    "peaje": "transporte",
    "farmacia": "salud",
    "medico": "salud",
    "gimnasio": "salud",
}


def _fold_spanish_lowercase(text: str) -> str:
    trans = str.maketrans("áàäâãéèëêíìïîóòöôõúùüûñç", "aaaaaeeeeiiiiooooouuuunc")
    return text.strip().lower().translate(trans)


def _stem_spanish_token(tok: str) -> str:
    if len(tok) > 6 and tok.endswith("ciones"):
        return tok[:-6] + "cion"
    if len(tok) > 4 and tok.endswith("ces"):
        return tok[:-3] + "z"
    if len(tok) > 4 and tok.endswith("es") and tok[-3] in "rnldjsz":
        return tok[:-2]
    if len(tok) > 3 and tok.endswith("s"):
        return tok[:-1]
    return tok


_FACT_STOPWORDS = {
    "un", "uno", "una", "unos", "unas", "dos", "tres", "cuatro", "cinco", "seis", "siete",
    "ocho", "nueve", "diez", "primer", "primero", "segunda", "segundo", "tercer", "tercera",
    "tercero", "otro", "otra", "otros", "otras", "mas", "menos", "varios", "varias", "solo",
    "solamente", "actualmente", "ahora", "hoy", "el", "la", "los", "las", "de", "del", "al",
    "a", "en", "con", "por", "para", "sin", "sobre", "es", "soy", "sos", "son", "fue", "era",
    "ser", "esta", "estoy", "estan", "estar", "tiene", "tengo", "tenes", "tienes", "tener",
    "hay", "hace", "hacer", "da", "doy", "dar", "dicta", "dicto", "dictar", "trabaja",
    "trabajo", "trabajar", "usuario", "persona", "que", "como", "cuando", "donde", "y", "e",
    "o", "u", "pero", "tambien", "ademas", "su", "sus", "mi", "mis", "tu", "tus", "me", "te",
    "se", "le", "les", "lo", "nos",
}


def normalize_fact_topic_tokens(fact: str) -> List[str]:
    folded = _fold_spanish_lowercase(fact)
    raw_tokens = [t for t in re.split(r"[^a-z0-9]+", folded) if t]
    tokens = []
    for t in raw_tokens:
        if t.isdigit() or t in _FACT_STOPWORDS:
            continue
        stemmed = _stem_spanish_token(t)
        if len(stemmed) >= 3:
            tokens.append(stemmed)
    return sorted(set(tokens))


def facts_share_topic(cat_a: str, fact_a: str, cat_b: str, fact_b: str) -> bool:
    if fact_a.strip().lower() == fact_b.strip().lower():
        return True
    ta = normalize_fact_topic_tokens(fact_a)
    tb = normalize_fact_topic_tokens(fact_b)
    if not ta or not tb:
        return False
    if ta == tb:
        return True
    set_a, set_b = set(ta), set(tb)
    inter = len(set_a & set_b)
    if inter < 2:
        return False
    union = len(set_a | set_b)
    min_len = min(len(set_a), len(set_b))
    jaccard = inter / union
    containment = inter / min_len
    ca, cb = cat_a.strip().lower(), cat_b.strip().lower()
    if ca == cb or ca == "general" or cb == "general":
        return jaccard >= 0.60 or containment >= 0.80
    return jaccard >= 0.75 or (containment >= 0.99 and min_len >= 2)


class PersonalMemoryStore:
    def __init__(self, path: Path):
        self.path = path
        self.lock = threading.Lock()
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.data = self._load()

    def _default_data(self) -> Dict[str, Any]:
        return {
            "facts": [],
            "ledger": [],
            "reminders": [],
            "chat_history": [],
            "compacted_summary": "",
            "last_consolidated_turn_count": 0,
        }

    def _load(self) -> Dict[str, Any]:
        if not self.path.exists():
            return self._default_data()
        try:
            loaded = json.loads(self.path.read_text(encoding="utf-8"))
            default = self._default_data()
            for k, v in default.items():
                if k not in loaded:
                    loaded[k] = v
            return loaded
        except Exception:
            return self._default_data()

    def save(self):
        with self.lock:
            self.path.write_text(
                json.dumps(self.data, indent=2, ensure_ascii=False),
                encoding="utf-8",
            )

    def reset(self):
        with self.lock:
            self.data = self._default_data()
        self.save()

    def add_fact(
        self,
        category: str,
        fact: str,
        action: str = "upsert",
        fact_id: Optional[Any] = None,
    ) -> Dict[str, Any]:
        category = (category or "").strip().lower() or "general"
        fact = (fact or "").strip()
        action = (action or "upsert").strip().lower()
        parsed_id: Optional[int] = None
        if fact_id is not None and str(fact_id).strip():
            try:
                parsed_id = int(str(fact_id).strip().lstrip("#").strip())
            except ValueError:
                parsed_id = None

        with self.lock:
            if action == "delete":
                if parsed_id is None:
                    return {"status": "error", "detail": "Indicá el id de la nota a eliminar."}
                before = len(self.data["facts"])
                self.data["facts"] = [f for f in self.data["facts"] if f.get("id") != parsed_id]
                if len(self.data["facts"]) == before:
                    return {"status": "not_found", "id": parsed_id}
                res = {"status": "deleted", "id": parsed_id}
            else:
                if not fact:
                    return {"status": "error", "detail": "El hecho no puede estar vacío."}
                ts = time.strftime("%Y-%m-%d %H:%M:%S")
                updated_entry = None
                prev_fact = None

                if parsed_id is not None:
                    for existing in self.data["facts"]:
                        if existing.get("id") == parsed_id:
                            prev_fact = existing["fact"]
                            existing["category"] = category
                            existing["fact"] = fact
                            existing["timestamp"] = ts
                            updated_entry = existing
                            break

                if updated_entry is not None:
                    self.data["facts"] = [
                        f for f in self.data["facts"]
                        if f.get("id") == parsed_id
                        or not facts_share_topic(category, fact, f.get("category", "general"), f.get("fact", ""))
                    ]
                    res = {"status": "updated", "previous_fact": prev_fact, "entry": updated_entry}
                else:
                    exact = next(
                        (f for f in self.data["facts"] if f["fact"].strip().lower() == fact.lower()),
                        None,
                    )
                    if exact is not None:
                        return {"status": "already_known", "fact": exact}

                    matches = [
                        f for f in self.data["facts"]
                        if facts_share_topic(category, fact, f.get("category", "general"), f.get("fact", ""))
                    ]
                    if matches:
                        primary = matches[-1]
                        prev_fact = primary["fact"]
                        primary["category"] = category
                        primary["fact"] = fact
                        primary["timestamp"] = ts
                        dup_ids = {m["id"] for m in matches[:-1]}
                        if dup_ids:
                            self.data["facts"] = [f for f in self.data["facts"] if f["id"] not in dup_ids]
                        res = {"status": "updated", "previous_fact": prev_fact, "entry": primary}
                    else:
                        next_id = max((int(f.get("id", 0)) for f in self.data["facts"]), default=0) + 1
                        entry = {
                            "id": next_id,
                            "category": category,
                            "fact": fact,
                            "timestamp": ts,
                        }
                        self.data["facts"].append(entry)
                        res = {"status": "saved", "entry": entry}
        self.save()
        return res

    def log_entry(self, domain: str, category: str, amount: float, description: str) -> Dict[str, Any]:
        domain = (domain or "gastos").strip().lower()
        raw_cat = (category or "otros").strip().lower()
        norm_cat = CATEGORY_ALIASES.get(raw_cat, raw_cat)

        with self.lock:
            entry = {
                "id": len(self.data["ledger"]) + 1,
                "domain": domain,
                "category": norm_cat,
                "amount": float(amount),
                "description": description.strip() or raw_cat,
                "timestamp": time.strftime("%Y-%m-%d %H:%M:%S"),
            }
            self.data["ledger"].append(entry)

            cat_total = sum(
                x["amount"]
                for x in self.data["ledger"]
                if x["domain"] == domain and x["category"] == norm_cat
            )
            domain_total = sum(
                x["amount"]
                for x in self.data["ledger"]
                if x["domain"] == domain
            )
        self.save()
        return {
            "status": "recorded",
            "entry": entry,
            "category_total": cat_total,
            "domain_total": domain_total,
        }

    def query_ledger(self, domain: Optional[str] = None, category: Optional[str] = None) -> Dict[str, Any]:
        with self.lock:
            items = list(self.data["ledger"])

        if domain:
            d_norm = domain.strip().lower()
            items = [x for x in items if x["domain"] == d_norm]

        if category and category.strip().lower() not in ("all", "todos", "todas", ""):
            c_raw = category.strip().lower()
            c_norm = CATEGORY_ALIASES.get(c_raw, c_raw)
            items = [x for x in items if x["category"] == c_norm]

        by_category: Dict[str, float] = {}
        for x in items:
            cat = x["category"]
            by_category[cat] = by_category.get(cat, 0.0) + x["amount"]

        total = sum(x["amount"] for x in items)
        return {
            "total": total,
            "count": len(items),
            "totals_by_category": by_category,
            "recent_entries": items[-10:],
        }

    def manage_reminder(self, action: str, text: str = "", time_hint: str = "") -> Dict[str, Any]:
        action = (action or "list").strip().lower()
        with self.lock:
            if action == "add":
                item = {
                    "id": len(self.data["reminders"]) + 1,
                    "text": text.strip(),
                    "time_hint": time_hint.strip(),
                    "completed": False,
                    "timestamp": time.strftime("%Y-%m-%d %H:%M:%S"),
                }
                self.data["reminders"].append(item)
                res = {"status": "added", "reminder": item}
            elif action == "complete":
                matched = []
                for r in self.data["reminders"]:
                    if not r["completed"] and text.lower() in r["text"].lower():
                        r["completed"] = True
                        matched.append(r)
                res = {"status": "completed", "updated": matched}
            else:
                pending = [r for r in self.data["reminders"] if not r["completed"]]
                res = {"status": "ok", "pending_reminders": pending}
        self.save()
        return res

    def append_turn(self, role: str, content: str):
        if not content:
            return
        with self.lock:
            self.data["chat_history"].append({
                "role": role,
                "content": content,
                "timestamp": time.strftime("%Y-%m-%d %H:%M:%S"),
            })
            # Sliding window: keep last 24 messages in active window
            if len(self.data["chat_history"]) > 24:
                older = self.data["chat_history"][:-16]
                self.data["chat_history"] = self.data["chat_history"][-16:]
                snippet = " | ".join(f"{m['role']}: {m['content'][:80]}" for m in older)
                if self.data["compacted_summary"]:
                    self.data["compacted_summary"] = (self.data["compacted_summary"] + " || " + snippet)[-2000:]
                else:
                    self.data["compacted_summary"] = snippet[-2000:]
        self.save()

    def get_recent_messages(self, limit: int = 12) -> List[Dict[str, str]]:
        with self.lock:
            turns = self.data["chat_history"][-limit:]
            return [{"role": t["role"], "content": t["content"]} for t in turns]

    def build_system_memory_injection(self) -> str:
        with self.lock:
            facts = list(self.data["facts"])
            ledger = list(self.data["ledger"])
            reminders = [r for r in self.data["reminders"] if not r["completed"]]
            summary = self.data.get("compacted_summary", "")

        sections = []

        if facts:
            fact_lines = [f"- [#{f['id']}] [{f['category']}] {f['fact']}" for f in facts[-25:]]
            sections.append("[MEMORIA A LARGO PLAZO DEL USUARIO]\n" + "\n".join(fact_lines))
        else:
            sections.append("[MEMORIA A LARGO PLAZO DEL USUARIO]\n(Sin hechos registrados aún)")

        if ledger:
            by_cat: Dict[str, float] = {}
            for item in ledger:
                if item["domain"] == "gastos":
                    by_cat[item["category"]] = by_cat.get(item["category"], 0.0) + item["amount"]
            tot_str = ", ".join(f"{k}: ${v:,.0f}" for k, v in by_cat.items())
            last_3 = [f"  * {x['description']} ({x['category']}): ${x['amount']:,.0f}" for x in ledger[-3:]]
            sections.append(
                f"[RESUMEN FINANCIERO ACTUAL]\nTotales de gastos por categoría: {tot_str or 'Ninguno'}\nÚltimos movimientos:\n"
                + "\n".join(last_3)
            )

        if reminders:
            rem_lines = [f"- {r['text']}" + (f" ({r['time_hint']})" if r['time_hint'] else "") for r in reminders]
            sections.append("[RECORDATORIOS PENDIENTES]\n" + "\n".join(rem_lines))

        if summary:
            sections.append(f"[RESUMEN DE CONVERSACIONES ANTERIORES]\n{summary}")

        return "\n\n".join(sections)