export interface SyncDeltaMessage {
  role: 'user' | 'assistant';
  content: string;
  timestamp: string;
  timestamp_ms: number;
}

export interface CachedDeltaMessage {
  id: string;
  role: 'user' | 'assistant';
  content: string;
  isStreaming: false;
  timestamp: number;
  syncStatus: 'synced';
}

/** CORE-474: mapeo estable de mensajes delta a filas cacheadas offline. */
export function cachedMessageFromDelta(message: SyncDeltaMessage): CachedDeltaMessage {
  return {
    id: `srv-${message.timestamp_ms}-${message.role}`,
    role: message.role === 'user' ? 'user' : 'assistant',
    content: message.content,
    isStreaming: false,
    timestamp: message.timestamp_ms,
    syncStatus: 'synced',
  };
}

/** CORE-474: ordena mensajes cacheados por timestamp ascendente (carga offline). */
export function sortCachedMessagesByTimestamp<T extends { timestamp: number }>(
  rows: T[],
): T[] {
  return [...rows].sort((a, b) => a.timestamp - b.timestamp);
}