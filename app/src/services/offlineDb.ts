import * as SQLite from 'expo-sqlite';
import type { ChatMessage, SyncDeliveryStatus } from '@/types/chat';
import type { ProactiveCard } from '@/services/proactiveService';
import * as secureStorage from '@/services/secureStorage';

export type OutboxKind = 'chat_message' | 'card_action' | 'mobile_notification';
export type OutboxStatus = 'pending' | 'syncing' | 'failed';

export interface OutboxMutation {
  mutation_id: string;
  kind: OutboxKind;
  payload_json: string;
  status: OutboxStatus;
  attempts: number;
  created_at: number;
  last_error: string | null;
}

let dbPromise: Promise<SQLite.SQLiteDatabase> | null = null;
let migratedLegacy = false;

async function getDb(): Promise<SQLite.SQLiteDatabase> {
  if (!dbPromise) {
    dbPromise = (async () => {
      const db = await SQLite.openDatabaseAsync('aegis_offline.db');
      await db.execAsync(`
        PRAGMA journal_mode = WAL;
        CREATE TABLE IF NOT EXISTS chat_messages (
          id TEXT PRIMARY KEY,
          role TEXT NOT NULL,
          content TEXT NOT NULL,
          timestamp INTEGER NOT NULL,
          client_msg_id TEXT,
          sync_status TEXT NOT NULL DEFAULT 'synced',
          proactive_proposal_id INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_chat_messages_ts ON chat_messages(timestamp ASC);

        CREATE TABLE IF NOT EXISTS proactive_cards (
          id INTEGER PRIMARY KEY,
          kind TEXT NOT NULL,
          title TEXT NOT NULL,
          rationale TEXT NOT NULL DEFAULT '',
          payload_json TEXT NOT NULL DEFAULT '{}',
          confidence REAL NOT NULL DEFAULT 0.8,
          source_sensor TEXT NOT NULL DEFAULT 'chronos',
          status TEXT NOT NULL DEFAULT 'pending',
          snoozed_until TEXT,
          created_at TEXT,
          updated_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS offline_outbox (
          mutation_id TEXT PRIMARY KEY,
          kind TEXT NOT NULL,
          payload_json TEXT NOT NULL,
          status TEXT NOT NULL DEFAULT 'pending',
          attempts INTEGER NOT NULL DEFAULT 0,
          created_at INTEGER NOT NULL,
          last_error TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_offline_outbox_fifo ON offline_outbox(created_at ASC);

        CREATE TABLE IF NOT EXISTS sync_state (
          key TEXT PRIMARY KEY,
          value TEXT NOT NULL
        );
      `);
      return db;
    })();
  }
  const db = await dbPromise;
  if (!migratedLegacy) {
    migratedLegacy = true;
    await migrateLegacyChatFromSecureStore(db);
  }
  return db;
}

async function migrateLegacyChatFromSecureStore(db: SQLite.SQLiteDatabase): Promise<void> {
  try {
    const raw = await secureStorage.getLegacyChatMemory();
    if (!raw) return;
    const parsed = JSON.parse(raw);
    const msgs: ChatMessage[] = Array.isArray(parsed?.state?.messages)
      ? parsed.state.messages
      : Array.isArray(parsed?.messages)
        ? parsed.messages
        : [];
    for (const m of msgs) {
      if (m && typeof m.id === 'string' && typeof m.content === 'string') {
        await db.runAsync(
          `INSERT OR IGNORE INTO chat_messages (id, role, content, timestamp, sync_status)
           VALUES (?, ?, ?, ?, 'synced')`,
          [m.id, m.role === 'user' ? 'user' : 'assistant', m.content, Number(m.timestamp) || Date.now()],
        );
      }
    }
    await secureStorage.clearLegacyChatMemory();
  } catch {
    // Best-effort migration
  }
}

type CachedMessageRow = {
  id: string;
  role: string;
  content: string;
  timestamp: number;
  client_msg_id: string | null;
  sync_status: string;
  proactive_proposal_id: number | null;
};

export async function loadCachedMessages(limit: number = 100): Promise<ChatMessage[]> {
  const db = await getDb();
  const rows = await db.getAllAsync<CachedMessageRow>(
    `SELECT id, role, content, timestamp, client_msg_id, sync_status, proactive_proposal_id
     FROM chat_messages
     ORDER BY timestamp DESC
     LIMIT ?`,
    [limit],
  );
  return rows.reverse().map((r: CachedMessageRow) => ({
    id: r.id,
    role: r.role === 'user' ? 'user' : 'assistant',
    content: r.content,
    isStreaming: false,
    timestamp: r.timestamp,
    clientMsgId: r.client_msg_id ?? undefined,
    syncStatus: (r.sync_status as SyncDeliveryStatus) || 'synced',
    proactiveProposalId: r.proactive_proposal_id ?? undefined,
  }));
}

export async function upsertCachedMessage(msg: ChatMessage): Promise<void> {
  const db = await getDb();
  await db.runAsync(
    `INSERT INTO chat_messages (id, role, content, timestamp, client_msg_id, sync_status, proactive_proposal_id)
     VALUES (?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT(id) DO UPDATE SET
       content = excluded.content,
       sync_status = excluded.sync_status,
       client_msg_id = COALESCE(excluded.client_msg_id, chat_messages.client_msg_id)`,
    [
      msg.id,
      msg.role,
      msg.content,
      msg.timestamp,
      msg.clientMsgId ?? null,
      msg.syncStatus ?? 'synced',
      msg.proactiveProposalId ?? null,
    ],
  );
}

export async function updateMessageSyncStatus(
  clientMsgId: string,
  status: SyncDeliveryStatus,
): Promise<void> {
  const db = await getDb();
  await db.runAsync(
    `UPDATE chat_messages SET sync_status = ? WHERE client_msg_id = ? OR id = ?`,
    [status, clientMsgId, clientMsgId],
  );
}

export async function clearCachedMessages(): Promise<void> {
  const db = await getDb();
  await db.runAsync(`DELETE FROM chat_messages`);
}

export async function upsertProactiveCardsCache(cards: ProactiveCard[]): Promise<void> {
  const db = await getDb();
  const now = Date.now();
  for (const card of cards) {
    await db.runAsync(
      `INSERT INTO proactive_cards (id, kind, title, rationale, payload_json, confidence, source_sensor, status, snoozed_until, created_at, updated_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(id) DO UPDATE SET
         title = excluded.title,
         rationale = excluded.rationale,
         payload_json = excluded.payload_json,
         status = excluded.status,
         snoozed_until = excluded.snoozed_until,
         updated_at = excluded.updated_at`,
      [
        card.id,
        card.kind,
        card.title,
        card.rationale ?? '',
        JSON.stringify(card.payload ?? {}),
        card.confidence ?? 0.8,
        card.source_sensor ?? 'chronos',
        card.status ?? 'pending',
        card.snoozed_until ?? null,
        card.created_at ?? null,
        now,
      ],
    );
  }
}

type CachedCardRow = {
  id: number;
  kind: string;
  title: string;
  rationale: string;
  payload_json: string;
  confidence: number;
  source_sensor: string;
  status: string;
  snoozed_until: string | null;
  created_at: string | null;
};

export async function loadPendingProactiveCardsCache(): Promise<ProactiveCard[]> {
  const db = await getDb();
  const rows = await db.getAllAsync<CachedCardRow>(
    `SELECT id, kind, title, rationale, payload_json, confidence, source_sensor, status, snoozed_until, created_at
     FROM proactive_cards
     WHERE status = 'pending'
     ORDER BY id DESC`,
  );
  return rows.map((r: CachedCardRow) => {
    let payload: Record<string, unknown> = {};
    try {
      payload = JSON.parse(r.payload_json || '{}');
    } catch {
      payload = {};
    }
    return {
      id: r.id,
      kind: r.kind,
      title: r.title,
      rationale: r.rationale,
      payload,
      confidence: r.confidence,
      source_sensor: r.source_sensor,
      status: r.status,
      snoozed_until: r.snoozed_until,
      created_at: r.created_at ?? undefined,
    };
  });
}

export async function markCachedCardStatus(id: number, status: string): Promise<void> {
  const db = await getDb();
  await db.runAsync(
    `UPDATE proactive_cards SET status = ?, updated_at = ? WHERE id = ?`,
    [status, Date.now(), id],
  );
}

export async function enqueueOutboxMutation(
  mutationId: string,
  kind: OutboxKind,
  payload: Record<string, unknown>,
): Promise<void> {
  const db = await getDb();
  await db.runAsync(
    `INSERT OR IGNORE INTO offline_outbox (mutation_id, kind, payload_json, status, attempts, created_at, last_error)
     VALUES (?, ?, ?, 'pending', 0, ?, NULL)`,
    [mutationId, kind, JSON.stringify(payload), Date.now()],
  );
}

export async function listPendingOutboxFifo(): Promise<OutboxMutation[]> {
  const db = await getDb();
  return db.getAllAsync<OutboxMutation>(
    `SELECT mutation_id, kind, payload_json, status, attempts, created_at, last_error
     FROM offline_outbox
     ORDER BY created_at ASC`,
  );
}

export async function countPendingOutbox(): Promise<number> {
  const db = await getDb();
  const row = await db.getFirstAsync<{ cnt: number }>(`SELECT COUNT(*) AS cnt FROM offline_outbox`);
  return row?.cnt ?? 0;
}

export async function markOutboxStatus(
  mutationId: string,
  status: OutboxStatus,
  attempts: number,
  lastError: string | null,
): Promise<void> {
  const db = await getDb();
  await db.runAsync(
    `UPDATE offline_outbox SET status = ?, attempts = ?, last_error = ? WHERE mutation_id = ?`,
    [status, attempts, lastError, mutationId],
  );
}

export async function removeOutboxMutation(mutationId: string): Promise<void> {
  const db = await getDb();
  await db.runAsync(`DELETE FROM offline_outbox WHERE mutation_id = ?`, [mutationId]);
}

export async function getSyncCursorMs(): Promise<number> {
  const db = await getDb();
  const row = await db.getFirstAsync<{ value: string }>(
    `SELECT value FROM sync_state WHERE key = 'cursor_ms'`,
  );
  const parsed = row ? Number(row.value) : 0;
  return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
}

export async function setSyncCursorMs(cursorMs: number): Promise<void> {
  const db = await getDb();
  await db.runAsync(
    `INSERT INTO sync_state (key, value) VALUES ('cursor_ms', ?)
     ON CONFLICT(key) DO UPDATE SET value = excluded.value`,
    [String(Math.max(0, Math.floor(cursorMs)))],
  );
}
