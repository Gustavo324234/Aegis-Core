import { AppState, type AppStateStatus } from 'react-native';
import NetInfo from '@react-native-community/netinfo';
import { create } from 'zustand';
import { nanoid } from 'nanoid/non-secure';
import * as bffClient from './bffClient';
import * as offlineDb from './offlineDb';
import { isIdempotentUndoFailure, undoMutationId } from './radarOffline';
import { sendCardDecision, sendUndoAction, type ProactiveCard } from './proactiveService';

export interface SyncAuthContext {
  serverUrl: string | null;
  tenantId: string | null;
  sessionKey: string | null;
}

interface SyncStateStore {
  isOnline: boolean;
  isSyncing: boolean;
  pendingCount: number;
  lastSyncAtMs: number | null;
  lastError: string | null;
  refreshPendingCount: () => Promise<void>;
}

export const useSyncStore = create<SyncStateStore>((set) => ({
  isOnline: true,
  isSyncing: false,
  pendingCount: 0,
  lastSyncAtMs: null,
  lastError: null,
  refreshPendingCount: async () => {
    const cnt = await offlineDb.countPendingOutbox().catch(() => 0);
    set({ pendingCount: cnt });
  },
}));

let drainInFlight = false;

export async function enqueueOfflineChatMessage(payload: {
  client_msg_id: string;
  prompt: string;
  task_type: string;
  images?: bffClient.ChatImagePayload[];
}): Promise<void> {
  await offlineDb.enqueueOutboxMutation(payload.client_msg_id, 'chat_message', payload);
  await useSyncStore.getState().refreshPendingCount();
}

export async function enqueueCardAction(payload: {
  proposal_id: number;
  action: 'approve' | 'dismiss' | 'snooze';
  minutes?: number;
  override_payload?: Record<string, unknown>;
}): Promise<void> {
  const mutationId = `card-${payload.proposal_id}-${payload.action}-${nanoid(8)}`;
  await offlineDb.markCachedCardStatus(
    payload.proposal_id,
    payload.action === 'approve' ? 'approved' : payload.action === 'dismiss' ? 'dismissed' : 'pending',
  );
  await offlineDb.enqueueOutboxMutation(mutationId, 'card_action', payload);
  await useSyncStore.getState().refreshPendingCount();
}

/** CORE-472: encola un Undo offline con id determinístico e idempotente. */
export async function enqueueUndoAction(payload: { undo_id: number }): Promise<void> {
  await offlineDb.markCachedUndoStatus(payload.undo_id, 'undone').catch(() => {});
  await offlineDb.enqueueOutboxMutation(undoMutationId(payload.undo_id), 'undo_action', payload);
  await useSyncStore.getState().refreshPendingCount();
}

export async function enqueueMobileNotification(payload: Record<string, unknown>): Promise<void> {
  const dedup = typeof payload.dedup_key === 'string' && payload.dedup_key ? payload.dedup_key : nanoid();
  await offlineDb.enqueueOutboxMutation(`notif-${dedup}`, 'mobile_notification', payload);
  await useSyncStore.getState().refreshPendingCount();
}

export async function drainOutboxAndPullDelta(
  auth: SyncAuthContext,
  options?: {
    sendWsChat?: (prompt: string, taskType: string, images?: bffClient.ChatImagePayload[], clientMsgId?: string) => boolean;
    onDeltaMessages?: (msgs: bffClient.SyncDeltaResponse['messages']) => void;
    onDeltaCards?: (cards: ProactiveCard[]) => void;
    onDeltaRadar?: () => void;
  },
): Promise<void> {
  if (drainInFlight || !auth.serverUrl || !auth.tenantId || !auth.sessionKey) {
    return;
  }
  const { isOnline } = useSyncStore.getState();
  if (!isOnline) return;

  drainInFlight = true;
  useSyncStore.setState({ isSyncing: true, lastError: null });

  try {
    const items = await offlineDb.listPendingOutboxFifo();
    for (const item of items) {
      await offlineDb.markOutboxStatus(item.mutation_id, 'syncing', item.attempts + 1, null);
      let payload: Record<string, unknown> = {};
      try {
        payload = JSON.parse(item.payload_json);
      } catch {
        await offlineDb.removeOutboxMutation(item.mutation_id);
        continue;
      }

      try {
        if (item.kind === 'chat_message') {
          const clientMsgId = String(payload.client_msg_id || item.mutation_id);
          const prompt = String(payload.prompt || '');
          const taskType = String(payload.task_type || 'chat');
          const images = Array.isArray(payload.images)
            ? (payload.images as bffClient.ChatImagePayload[])
            : undefined;
          const sent = options?.sendWsChat?.(prompt, taskType, images, clientMsgId) ?? false;
          if (!sent) {
            throw new Error('WebSocket no conectado aún');
          }
          await offlineDb.updateMessageSyncStatus(clientMsgId, 'synced');
          await offlineDb.removeOutboxMutation(item.mutation_id);
        } else if (item.kind === 'card_action') {
          const pid = Number(payload.proposal_id);
          const action = payload.action as 'approve' | 'dismiss' | 'snooze';
          const minutes = typeof payload.minutes === 'number' ? payload.minutes : 60;
          const overridePayload =
            payload.override_payload && typeof payload.override_payload === 'object'
              ? (payload.override_payload as Record<string, unknown>)
              : undefined;
          await sendCardDecision(
            auth.serverUrl,
            auth.tenantId,
            auth.sessionKey,
            pid,
            action,
            minutes,
            action === 'approve' ? overridePayload : undefined,
          );
          await offlineDb.removeOutboxMutation(item.mutation_id);
        } else if (item.kind === 'undo_action') {
          const undoId = Number(payload.undo_id);
          try {
            await sendUndoAction(auth.serverUrl, auth.tenantId, auth.sessionKey, undoId);
          } catch (undoErr) {
            const undoMsg = undoErr instanceof Error ? undoErr.message : 'Undo failed';
            if (!isIdempotentUndoFailure(undoMsg)) {
              throw undoErr;
            }
          }
          await offlineDb.markCachedUndoStatus(undoId, 'undone').catch(() => {});
          await offlineDb.removeOutboxMutation(item.mutation_id);
        } else if (item.kind === 'mobile_notification') {
          const res = await fetch(bffClient.buildUrl(auth.serverUrl, '/api/personal/mobile-notifications'), {
            method: 'POST',
            headers: {
              'Content-Type': 'application/json',
              'x-citadel-tenant': auth.tenantId,
              'x-citadel-key': auth.sessionKey,
            },
            body: JSON.stringify(payload),
          });
          if (!res.ok) {
            throw new Error(`HTTP ${res.status}`);
          }
          await offlineDb.removeOutboxMutation(item.mutation_id);
        }
      } catch (err) {
        const msg = err instanceof Error ? err.message : 'Sync failed';
        await offlineDb.markOutboxStatus(item.mutation_id, 'failed', item.attempts + 1, msg);
        if (item.kind === 'chat_message') {
          await offlineDb.updateMessageSyncStatus(
            String(payload.client_msg_id || item.mutation_id),
            'failed',
          );
        }
        useSyncStore.setState({ lastError: msg });
        break; // Preserve FIFO ordering on failure
      }
    }

    // Pull incremental delta from ank-server after draining FIFO queue
    const cursorMs = await offlineDb.getSyncCursorMs();
    const delta = await bffClient.fetchSyncDelta(auth.serverUrl, auth.tenantId, auth.sessionKey, cursorMs);
    if (delta.messages.length > 0) {
      for (const m of delta.messages) {
        await offlineDb.upsertCachedMessage({
          id: `srv-${m.timestamp_ms}-${m.role}`,
          role: m.role === 'user' ? 'user' : 'assistant',
          content: m.content,
          isStreaming: false,
          timestamp: m.timestamp_ms,
          syncStatus: 'synced',
        });
      }
      options?.onDeltaMessages?.(delta.messages);
    }
    if (delta.proactive_cards.length > 0) {
      const cards = delta.proactive_cards as unknown as ProactiveCard[];
      await offlineDb.upsertProactiveCardsCache(cards);
      options?.onDeltaCards?.(cards);
    }
    // CORE-472: hidratar planes compuestos y entradas de Undo desde delta.
    if (
      Array.isArray(delta.opportunities) ||
      Array.isArray(delta.proactive_undo_log)
    ) {
      await offlineDb.upsertRadarDelta(
        Array.isArray(delta.opportunities) ? delta.opportunities : [],
        Array.isArray(delta.proactive_undo_log) ? delta.proactive_undo_log : [],
      );
      options?.onDeltaRadar?.();
    }
    if (delta.server_cursor_ms > cursorMs) {
      await offlineDb.setSyncCursorMs(delta.server_cursor_ms);
    }

    useSyncStore.setState({ lastSyncAtMs: Date.now() });
  } catch (err) {
    useSyncStore.setState({
      lastError: err instanceof Error ? err.message : 'Error de sincronización',
    });
  } finally {
    drainInFlight = false;
    await useSyncStore.getState().refreshPendingCount();
    useSyncStore.setState({ isSyncing: false });
  }
}

export function startConnectivityMonitor(onReconnect: () => void): () => void {
  const unsubNet = NetInfo.addEventListener((state) => {
    const online = Boolean(state.isConnected && state.isInternetReachable !== false);
    const prev = useSyncStore.getState().isOnline;
    useSyncStore.setState({ isOnline: online });
    if (online && !prev) {
      onReconnect();
    }
  });

  const subApp = AppState.addEventListener('change', (nextState: AppStateStatus) => {
    if (nextState === 'active' && useSyncStore.getState().isOnline) {
      onReconnect();
    }
  });

  void useSyncStore.getState().refreshPendingCount();

  return () => {
    unsubNet();
    subApp.remove();
  };
}
