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
        self.server_data_dir = self.root / "server_data"
        self.tenant_dir = self.server_data_dir / "users" / "tavo"
        self.tenant_dir.mkdir(parents=True)
        self.tenant_db = self.tenant_dir / "memory.db"
        self.tenant_wal = self.tenant_dir / "memory.db-wal"
        self.tenant_db_bytes = b"\x00SQLCipher-encrypted-memory-db\xff" * 8
        self.tenant_wal_bytes = b"encrypted-wal-frames" * 4
        self.tenant_db.write_bytes(self.tenant_db_bytes)
        self.tenant_wal.write_bytes(self.tenant_wal_bytes)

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

    def test_backup_excludes_tenant_db_by_default(self) -> None:
        path, _ = mb.create_backup(self.memory_file, self.backup_dir)
        _, data = mb.load_backup(path)
        self.assertNotIn("tenant_dbs", data)

    def test_backup_with_tenant_db_keeps_ciphertext_and_sha256(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        payload, data = mb.load_backup(path)
        self.assertEqual(payload["schema"], 2)
        self.assertIn("tenant_dbs", payload["included"])
        entries = data["tenant_dbs"]
        self.assertEqual([entry["tenant"] for entry in entries], ["tavo"])
        files = {item["name"]: item for item in entries[0]["files"]}
        self.assertEqual(set(files), {"memory.db", "memory.db-wal"})
        self.assertEqual(files["memory.db"]["sha256"], mb._sha256_bytes(self.tenant_db_bytes))
        self.assertEqual(files["memory.db"]["size"], len(self.tenant_db_bytes))
        raw = __import__("base64").b64decode(files["memory.db"]["content_b64"])
        self.assertEqual(raw, self.tenant_db_bytes)

    def test_tampered_tenant_snapshot_fails_verify(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        wrapper = json.loads(path.read_text(encoding="utf-8"))
        item = wrapper["payload"]["data"]["tenant_dbs"][0]["files"][0]
        import base64

        tampered = bytearray(base64.b64decode(item["content_b64"]))
        tampered[0] ^= 0xFF
        item["content_b64"] = base64.b64encode(bytes(tampered)).decode("ascii")
        path.write_text(json.dumps(wrapper, ensure_ascii=False), encoding="utf-8")
        with self.assertRaises(mb.BackupError):
            mb.load_backup(path)

    def test_restore_full_with_tenant_db(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        # Cambiar ambos orígenes después del backup.
        self.memory_file.write_text(
            json.dumps(mb.default_memory_data()), encoding="utf-8"
        )
        self.tenant_db.write_bytes(b"corrupted-or-newer-db")
        self.tenant_wal.write_bytes(b"newer-wal")
        stale_shm = self.tenant_dir / "memory.db-shm"
        stale_shm.write_bytes(b"stale-shm")

        result = mb.restore_backup(
            path.name,
            self.memory_file,
            self.backup_dir,
            server_data_dir=self.server_data_dir,
        )

        self.assertTrue(result["tenant_dbs_restored"])
        restored_memory = json.loads(self.memory_file.read_text(encoding="utf-8"))
        self.assertEqual(restored_memory["facts"][0]["fact"], "original")
        self.assertEqual(self.tenant_db.read_bytes(), self.tenant_db_bytes)
        self.assertEqual(self.tenant_wal.read_bytes(), self.tenant_wal_bytes)
        self.assertFalse(stale_shm.exists())
        # El safety backup guarda también el estado previo de TenantDB.
        backups = mb.list_backups(self.backup_dir)
        self.assertEqual(len(backups), 2)
        safety = [p for p, _, _ in backups if p.name != path.name][0]
        _, safety_data = mb.load_backup(safety)
        self.assertIn("tenant_dbs", safety_data)
        safety_db = __import__("base64").b64decode(
            safety_data["tenant_dbs"][0]["files"][0]["content_b64"]
        )
        self.assertEqual(safety_db, b"corrupted-or-newer-db")

    def test_restore_dry_run_with_both_origins_does_not_write(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        self.memory_file.write_text(
            json.dumps(mb.default_memory_data()), encoding="utf-8"
        )
        self.tenant_db.write_bytes(b"changed-db")
        memory_before = self.memory_file.read_bytes()
        db_before = self.tenant_db.read_bytes()
        backups_before = len(list(self.backup_dir.glob("*.json")))

        result = mb.restore_backup(
            path.name,
            self.memory_file,
            self.backup_dir,
            dry_run=True,
            server_data_dir=self.server_data_dir,
        )

        self.assertTrue(result["dry_run"])
        self.assertEqual(result["tenant_dbs"], ["tavo"])
        self.assertFalse(result["tenant_dbs_restored"])
        self.assertEqual(self.memory_file.read_bytes(), memory_before)
        self.assertEqual(self.tenant_db.read_bytes(), db_before)
        self.assertEqual(len(list(self.backup_dir.glob("*.json"))), backups_before)

    def test_restore_removes_stale_wal_when_snapshot_has_no_wal(self) -> None:
        self.tenant_wal.unlink()
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        self.tenant_db.write_bytes(b"changed-db")
        self.tenant_wal.write_bytes(b"stale-wal")
        mb.restore_backup(
            path.name,
            self.memory_file,
            self.backup_dir,
            server_data_dir=self.server_data_dir,
        )
        self.assertEqual(self.tenant_db.read_bytes(), self.tenant_db_bytes)
        self.assertFalse(self.tenant_wal.exists())

    def test_tenant_name_path_traversal_is_rejected(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        wrapper = json.loads(path.read_text(encoding="utf-8"))
        wrapper["payload"]["data"]["tenant_dbs"][0]["tenant"] = "../evil"
        wrapper["checksum"] = mb._checksum(wrapper["payload"]["data"])
        path.write_text(json.dumps(wrapper, ensure_ascii=False), encoding="utf-8")
        with self.assertRaises(mb.BackupError):
            mb.load_backup(path)

    def test_merge_mode_does_not_overwrite_tenant_db(self) -> None:
        path, _ = mb.create_backup(
            self.memory_file,
            self.backup_dir,
            include_tenant_db=True,
            server_data_dir=self.server_data_dir,
        )
        self.tenant_db.write_bytes(b"live-db")
        result = mb.restore_backup(
            path.name,
            self.memory_file,
            self.backup_dir,
            mode="merge",
            server_data_dir=self.server_data_dir,
        )
        self.assertFalse(result["tenant_dbs_restored"])
        self.assertEqual(self.tenant_db.read_bytes(), b"live-db")


if __name__ == "__main__":
    unittest.main()
