"""Tests unitarios de memory_backup.py (CORE-430). Sin cargo ni builds."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from tools.agent_sandbox import memory_backup as mb  # noqa: E402


class MemoryBackupTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.memory_file = self.root / "aegis_memory.json"
        self.backup_dir = self.root / "backups"
        self.memory_file.write_text(
            json.dumps(
                {
                    "facts": [{"id": 1, "fact": "original"}],
                    "ledger": [],
                    "reminders": [],
                    "chat_history": [{"role": "user", "content": "secreto de chat"}],
                    "compacted_summary": "resumen original",
                    "last_consolidated_turn_count": 3,
                },
                ensure_ascii=False,
            ),
            encoding="utf-8",
        )

    def test_backup_excludes_chat_by_default(self) -> None:
        path, checksum = mb.create_backup(self.memory_file, self.backup_dir)
        _, data = mb.load_backup(path)
        self.assertNotIn("chat_history", data)
        self.assertEqual(data["facts"][0]["fact"], "original")
        self.assertEqual(len(checksum), 64)
        self.assertTrue(path.name.startswith("aegis_memory_"))

    def test_backup_can_include_chat_explicitly(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file, self.backup_dir, include_chat=True
        )
        _, data = mb.load_backup(path)
        self.assertEqual(len(data["chat_history"]), 1)

    def test_tampered_backup_fails_verify(self) -> None:
        path, _ = mb.create_backup(self.memory_file, self.backup_dir)
        wrapper = json.loads(path.read_text(encoding="utf-8"))
        wrapper["payload"]["data"]["facts"][0]["fact"] = "modificado"
        path.write_text(json.dumps(wrapper, ensure_ascii=False), encoding="utf-8")
        with self.assertRaises(mb.BackupError):
            mb.load_backup(path)

    def test_restore_replace_preserves_chat_history(self) -> None:
        path, _ = mb.create_backup(self.memory_file, self.backup_dir)
        wrapper = json.loads(path.read_text(encoding="utf-8"))
        wrapper["payload"]["data"]["facts"] = [{"id": 9, "fact": "nuevo"}]
        wrapper["checksum"] = mb._checksum(wrapper["payload"]["data"])
        path.write_text(json.dumps(wrapper, ensure_ascii=False), encoding="utf-8")

        mb.restore_backup(path.name, self.memory_file, self.backup_dir)

        restored = json.loads(self.memory_file.read_text(encoding="utf-8"))
        self.assertEqual(restored["facts"][0]["id"], 9)
        self.assertEqual(len(restored["chat_history"]), 1)

    def test_restore_merge_does_not_duplicate_ids(self) -> None:
        path, _ = mb.create_backup(self.memory_file, self.backup_dir)
        wrapper = json.loads(path.read_text(encoding="utf-8"))
        wrapper["payload"]["data"]["facts"] = [
            {"id": 1, "fact": "original"},
            {"id": 2, "fact": "agregado"},
        ]
        wrapper["checksum"] = mb._checksum(wrapper["payload"]["data"])
        path.write_text(json.dumps(wrapper, ensure_ascii=False), encoding="utf-8")

        mb.restore_backup(
            path.name, self.memory_file, self.backup_dir, mode="merge"
        )

        restored = json.loads(self.memory_file.read_text(encoding="utf-8"))
        self.assertEqual([f["id"] for f in restored["facts"]], [1, 2])

    def test_dry_run_does_not_write_and_creates_no_backup(self) -> None:
        path, _ = mb.create_backup(self.memory_file, self.backup_dir)
        before = self.memory_file.read_bytes()
        backups_before = len(list(self.backup_dir.glob("*.json")))

        result = mb.restore_backup(
            path.name, self.memory_file, self.backup_dir, dry_run=True
        )

        self.assertTrue(result["dry_run"])
        self.assertIsNone(result["safety_backup"])
        self.assertEqual(self.memory_file.read_bytes(), before)
        self.assertEqual(len(list(self.backup_dir.glob("*.json"))), backups_before)

    def test_restore_creates_safety_backup_without_chat(self) -> None:
        path, _ = mb.create_backup(self.memory_file, self.backup_dir)
        mb.restore_backup(path.name, self.memory_file, self.backup_dir)
        backups = mb.list_backups(self.backup_dir)
        self.assertEqual(len(backups), 2)
        for _, payload, state in backups:
            self.assertEqual(state, "ok")
            self.assertNotIn("chat_history", payload["included"])


if __name__ == "__main__":
    unittest.main()
