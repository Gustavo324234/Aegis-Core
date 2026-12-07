import { create } from 'zustand';
import { nanoid } from 'nanoid/non-secure';
import type { ChatMessage, SyncDeliveryStatus } from '@/types/chat';
import * as offlineDb from '@/services/offlineDb';

interface ChatState {
  messages: ChatMessage[];
  isLoaded: boolean;
  isStreaming: boolean;
  isProcessingTool: boolean;
  isConversationMode: boolean;
  error: string | null;

  hydrateFromSqlite: () => Promise<void>;
  addUserMessage: (content: string, opts?: { clientMsgId?: string; syncStatus?: SyncDeliveryStatus }) => string;
  markMessageSyncStatus: (clientMsgId: string, status: SyncDeliveryStatus) => void;
  mergeServerDeltaMessages: (
    delta: { role: 'user' | 'assistant'; content: string; timestamp_ms: number }[],
  ) => void;
  startAssistantMessage: () => void;
  appendToken: (token: string) => void;
  finalizeMessage: () => void;
  setProcessingTool: (status: boolean) => void;
  setConversationMode: (status: boolean) => void;
  setError: (error: string) => void;
  clearError: () => void;
  reset: () => void;
}

export const useChatStore = create<ChatState>((set, get) => ({
  messages: [],
  isLoaded: false,
  isStreaming: false,
  isProcessingTool: false,
  isConversationMode: false,
  error: null,

  hydrateFromSqlite: async () => {
    if (get().isLoaded) return;
    const cached = await offlineDb.loadCachedMessages(100).catch(() => []);
    set({ messages: cached, isLoaded: true });
  },

  addUserMessage: (content, opts) => {
    const clientMsgId = opts?.clientMsgId ?? nanoid();
    const syncStatus: SyncDeliveryStatus = opts?.syncStatus ?? 'synced';
    const msg: ChatMessage = {
      id: clientMsgId,
      role: 'user',
      content,
      isStreaming: false,
      timestamp: Date.now(),
      clientMsgId,
      syncStatus,
    };
    set((s) => ({ messages: [...s.messages, msg] }));
    void offlineDb.upsertCachedMessage(msg).catch(() => {});
    return clientMsgId;
  },

  markMessageSyncStatus: (clientMsgId, status) => {
    set((s) => ({
      messages: s.messages.map((m) =>
        m.clientMsgId === clientMsgId || m.id === clientMsgId ? { ...m, syncStatus: status } : m,
      ),
    }));
    void offlineDb.updateMessageSyncStatus(clientMsgId, status).catch(() => {});
  },

  mergeServerDeltaMessages: (delta) => {
    if (delta.length === 0) return;
    set((s) => {
      const existing = [...s.messages];
      for (const item of delta) {
        const id = `srv-${item.timestamp_ms}-${item.role}`;
        const dup = existing.some(
          (m) =>
            m.id === id ||
            (m.role === item.role &&
              m.content === item.content &&
              Math.abs(m.timestamp - item.timestamp_ms) < 5000),
        );
        if (!dup) {
          existing.push({
            id,
            role: item.role,
            content: item.content,
            isStreaming: false,
            timestamp: item.timestamp_ms,
            syncStatus: 'synced',
          });
        }
      }
      existing.sort((a, b) => a.timestamp - b.timestamp);
      return { messages: existing.slice(-200) };
    });
  },

  startAssistantMessage: () =>
    set((s) => ({
      isStreaming: true,
      messages: [
        ...s.messages,
        {
          id: nanoid(),
          role: 'assistant',
          content: '',
          isStreaming: true,
          timestamp: Date.now(),
          syncStatus: 'synced',
        },
      ],
    })),

  appendToken: (token) =>
    set((s) => {
      const msgs = [...s.messages];
      const last = msgs.findLastIndex((m) => m.role === 'assistant');
      if (last >= 0) {
        msgs[last] = { ...msgs[last], content: msgs[last].content + token };
      }
      return { messages: msgs };
    }),

  finalizeMessage: () =>
    set((s) => {
      const msgs = [...s.messages];
      const last = msgs.findLastIndex((m) => m.role === 'assistant');
      if (last >= 0) {
        const finalized = { ...msgs[last], isStreaming: false, syncStatus: 'synced' as const };
        msgs[last] = finalized;
        void offlineDb.upsertCachedMessage(finalized).catch(() => {});
      }
      return { messages: msgs, isStreaming: false, isProcessingTool: false };
    }),

  setProcessingTool: (status) => set({ isProcessingTool: status }),

  setConversationMode: (status) => set({ isConversationMode: status }),

  setError: (error) =>
    set((s) => {
      const msgs = [...s.messages];
      const last = msgs.findLastIndex((m) => m.role === 'assistant' && m.isStreaming);
      if (last >= 0) msgs[last] = { ...msgs[last], content: `Error: ${error}`, isStreaming: false };
      return { messages: msgs, isStreaming: false, isProcessingTool: false, error };
    }),

  clearError: () => set({ error: null }),
  reset: () => {
    void offlineDb.clearCachedMessages().catch(() => {});
    set({ messages: [], isStreaming: false, isProcessingTool: false, error: null });
  },
}));
