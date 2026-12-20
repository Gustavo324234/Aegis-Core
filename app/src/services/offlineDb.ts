import type * as SQLite from 'expo-sqlite';
import type { ChatMessage, SyncDeliveryStatus } from '../types/chat';
import type { ProactiveCard } from './proactiveService';

import type {
  RadarOpportunity,
  RadarResolvedItem,
  RadarUndoEntry,
} from './radarOffline';

export type OutboxKind = 'chat_message' | 'card_action' | 'undo_action' | 'mobile_notification';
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

// Test hook: allow injecting a real SQLite implementation (e.g. node:sqlite in tests).
let dbOpener: (name: string) => Promise<SQLite.SQLiteDatabase> = async (name) => {
  const mod = await import('expo-sqlite');
  return mod.openDatabaseAsync(name);
};

export function setOfflineDbOpenerForTests(
  opener: (name: string) => Promise<SQLite.SQLiteDatabase>,
): void {
  dbOpener = opener;
}

// Test hook: allow injecting the legacy secure storage provider.
let secureStorageProvider: {
  getLegacyChatMemory: () => Promise<string | null>;
  clearLegacyChatMemory: () => Promise<void>;
} | null = null;

export function setOfflineSecureStorageForTests(provider: {
  getLegacyChatMemory: () => Promise<string | null>;
  clearLegacyChatMemory: () => Promise<void>;
} | null): void {
  secureStorageProvider = provider;
}

export function resetOfflineDbForTests(): void {
  dbPromise = null;
  migratedLegacy = false;
  secureStorageProvider = null;
}

async function getDb(): Promise<SQLite.SQLiteDatabase> {
  if (!dbPromise) {
    dbPromise = (async () => {
      const db = await dbOpener('aegis_offline.db');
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

        CREATE TABLE IF NOT EXISTS radar_opportunities (
          id INTEGER PRIMARY KEY,
          kind TEXT NOT NULL,
          title TEXT NOT NULL,
          rationale TEXT NOT NULL DEFAULT '',
          payload_json TEXT NOT NULL DEFAULT '{}',
          status TEXT NOT NULL DEFAULT 'prepared',
          delivery_tier TEXT NOT NULL DEFAULT '',
          expires_at TEXT,
          undo_id INTEGER,
          proposal_id INTEGER,
          updated_at TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS radar_undo_log (
          id INTEGER PRIMARY KEY,
          opportunity_id INTEGER,
          action_kind TEXT NOT NULL DEFAULT '',
          status TEXT NOT NULL DEFAULT 'available',
          expires_at TEXT,
          created_at TEXT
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
    const secureStorage =
      secureStorageProvider ??
      (await import('./secureStorage'));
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

// ── CORE-472: hidratación offline del Radar de Aegis desde sync/delta ─────

export async function upsertRadarDelta(
  opportunities: unknown[],
  undoLog: unknown[],
): Promise<void> {
  const db = await getDb();
  for (const raw of opportunities) {
    if (!raw || typeof raw !== 'object') continue;
    const opp = raw as Record<string, unknown>;
    if (typeof opp.id !== 'number') continue;
    let payloadJson = '{}';
    if (opp.payload && typeof opp.payload === 'object') {
      payloadJson = JSON.stringify(opp.payload);
    } else if (typeof opp.payload_json === 'string') {
      payloadJson = opp.payload_json;
    }
    await db.runAsync(
      `INSERT INTO radar_opportunities
         (id, kind, title, rationale, payload_json, status, delivery_tier, expires_at, undo_id, proposal_id, updated_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(id) DO UPDATE SET
         kind = excluded.kind,
         title = excluded.title,
         rationale = excluded.rationale,
         payload_json = excluded.payload_json,
         status = excluded.status,
         delivery_tier = excluded.delivery_tier,
         expires_at = excluded.expires_at,
         undo_id = excluded.undo_id,
         proposal_id = excluded.proposal_id,
         updated_at = excluded.updated_at`,
      [
        opp.id,
        String(opp.kind || ''),
        String(opp.title || ''),
        String(opp.rationale || ''),
        payloadJson,
        String(opp.status || 'prepared'),
        String(opp.delivery_tier || ''),
        opp.expires_at ? String(opp.expires_at) : null,
        typeof opp.undo_id === 'number' ? opp.undo_id : null,
        typeof opp.proposal_id === 'number' ? opp.proposal_id : null,
        String(opp.updated_at || ''),
      ],
    );
  }
  for (const raw of undoLog) {
    if (!raw || typeof raw !== 'object') continue;
    const entry = raw as Record<string, unknown>;
    if (typeof entry.id !== 'number') continue;
    await db.runAsync(
      `INSERT INTO radar_undo_log (id, opportunity_id, action_kind, status, expires_at, created_at)
       VALUES (?, ?, ?, ?, ?, ?)
       ON CONFLICT(id) DO UPDATE SET
         opportunity_id = excluded.opportunity_id,
         action_kind = excluded.action_kind,
         status = excluded.status,
         expires_at = excluded.expires_at,
         created_at = excluded.created_at`,
      [
        entry.id,
        typeof entry.opportunity_id === 'number' ? entry.opportunity_id : null,
        String(entry.action_kind || ''),
        String(entry.status || 'available'),
        entry.expires_at ? String(entry.expires_at) : null,
        entry.created_at ? String(entry.created_at) : null,
      ],
    );
  }
}

export async function loadCachedRadarOpportunities(): Promise<RadarOpportunity[]> {
  const db = await getDb();
  const rows = await db.getAllAsync<Record<string, unknown>>(
    `SELECT id, kind, title, rationale, payload_json, status, delivery_tier, expires_at,
            undo_id, proposal_id, updated_at
     FROM radar_opportunities
     ORDER BY updated_at DESC, id DESC`,
  );
  return rows.map((r) => {
    let payload: Record<string, unknown> = {};
    try {
      const parsed = JSON.parse(String(r.payload_json || '{}'));
      payload = parsed && typeof parsed === 'object' ? parsed : {};
    } catch {
      payload = {};
    }
    return {
      id: Number(r.id),
      kind: String(r.kind || ''),
      title: String(r.title || ''),
      rationale: String(r.rationale || ''),
      payload,
      status: String(r.status || 'prepared'),
      delivery_tier: String(r.delivery_tier || ''),
      expires_at: r.expires_at ? String(r.expires_at) : null,
      undo_id: typeof r.undo_id === 'number' ? r.undo_id : null,
      proposal_id: typeof r.proposal_id === 'number' ? r.proposal_id : null,
      updated_at: String(r.updated_at || ''),
    };
  });
}

export async function loadCachedUndoLog(): Promise<RadarUndoEntry[]> {
  const db = await getDb();
  const rows = await db.getAllAsync<Record<string, unknown>>(
    `SELECT id, opportunity_id, action_kind, status, expires_at, created_at
     FROM radar_undo_log ORDER BY id DESC`,
  );
  return rows.map((r) => ({
    id: Number(r.id),
    opportunity_id: typeof r.opportunity_id === 'number' ? r.opportunity_id : null,
    action_kind: String(r.action_kind || ''),
    status: String(r.status || 'available'),
    expires_at: r.expires_at ? String(r.expires_at) : null,
    created_at: r.created_at ? String(r.created_at) : null,
  }));
}

export async function loadCachedResolvedByAegis(): Promise<RadarResolvedItem[]> {
  const [opportunities, undoLog] = await Promise.all([
    loadCachedRadarOpportunities(),
    loadCachedUndoLog(),
  ]);
  const { normalizeResolvedByAegis } = await import('./radarOffline');
  return normalizeResolvedByAegis(opportunities, undoLog);
}

export async function markCachedUndoStatus(undoId: number, status: string): Promise<void> {
  const db = await getDb();
  await db.runAsync(`UPDATE radar_undo_log SET status = ? WHERE id = ?`, [status, undoId]);
}
