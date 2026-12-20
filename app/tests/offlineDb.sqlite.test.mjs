import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import {
  upsertCachedMessage,
  loadCachedMessages,
  clearCachedMessages,
  resetOfflineDbForTests,
  setOfflineDbOpenerForTests,
} from '../src/services/offlineDb.ts';

function makeAdapter(dbPath) {
  const db = new DatabaseSync(dbPath);
  return {
    async execAsync(source) {
      db.exec(source);
    },
    async runAsync(source, params = []) {
      const stmt = db.prepare(source);
      const info = stmt.run(...params);
      return { changes: info.changes, lastInsertRowId: info.lastInsertRowid };
    },
    async getAllAsync(source, params = []) {
      const stmt = db.prepare(source);
      return stmt.all(...params);
    },
    async getFirstAsync(source, params = []) {
      const stmt = db.prepare(source);
      const rows = stmt.all(...params);
      return rows.length ? rows[0] : null;
    },
  };
}

test('offlineDb: persists chat messages in real SQLite across reopen', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aegis-offline-'));
  const dbPath = path.join(dir, 'aegis_offline.db');
  const opener = async () => makeAdapter(dbPath);

  setOfflineDbOpenerForTests(opener);
  resetOfflineDbForTests();

  await upsertCachedMessage({
    id: 'msg-1',
    role: 'user',
    content: 'hola sqlite',
    timestamp: 1000,
    syncStatus: 'synced',
  });

  // Reopen by resetting the cached connection.
  resetOfflineDbForTests();
  const loaded = await loadCachedMessages();
  assert.equal(loaded.length, 1);
  assert.equal(loaded[0].id, 'msg-1');
  assert.equal(loaded[0].content, 'hola sqlite');

  await clearCachedMessages();
  resetOfflineDbForTests();
  const afterClear = await loadCachedMessages();
  assert.equal(afterClear.length, 0);
});