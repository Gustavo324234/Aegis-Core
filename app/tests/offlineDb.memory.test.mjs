import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import {
  loadCachedMessages,
  resetOfflineDbForTests,
  setOfflineDbOpenerForTests,
  setOfflineSecureStorageForTests,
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

test('offlineDb: restores chat memory from legacy backup', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aegis-memory-'));
  const dbPath = path.join(dir, 'aegis_offline.db');
  let cleared = false;

  resetOfflineDbForTests();
  setOfflineDbOpenerForTests(async () => makeAdapter(dbPath));
  setOfflineSecureStorageForTests({
    async getLegacyChatMemory() {
      return JSON.stringify({
        state: { messages: [{ id: 'legacy-1', role: 'user', content: 'hola', timestamp: 123 }] },
      });
    },
    async clearLegacyChatMemory() {
      cleared = true;
    },
  });

  const loaded = await loadCachedMessages();
  assert.equal(loaded.length, 1);
  assert.equal(loaded[0].id, 'legacy-1');
  assert.equal(loaded[0].content, 'hola');
  assert.equal(cleared, true);
});
