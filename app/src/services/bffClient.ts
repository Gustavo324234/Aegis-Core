import { ENDPOINTS } from '@/constants/endpoints';
import type { LoginResponse } from '@/types/auth';
import { assertSafeServerUrl } from './urlPolicy';

function buildUrl(serverUrl: string, path: string): string {
  const safeBase = assertSafeServerUrl(serverUrl, true);
  const queryAt = safeBase.indexOf('?');
  if (queryAt >= 0) {
    return `${safeBase.slice(0, queryAt)}${path}${safeBase.slice(queryAt)}`;
  }
  return `${safeBase}${path}`;
}

function buildWsUrl(serverUrl: string, path: string): string {
  const safeBase = assertSafeServerUrl(serverUrl, true);
  const queryAt = safeBase.indexOf('?');
  const prefix = queryAt >= 0 ? safeBase.slice(0, queryAt) : safeBase;
  const query = queryAt >= 0 ? safeBase.slice(queryAt) : '';
  const wsBase = prefix.startsWith('https://')
    ? prefix.replace('https://', 'wss://')
    : prefix.replace('http://', 'ws://');
  return `${wsBase}${path}${query}`;
}

// NOTE: No pre-hashing here. The ank-server (auth.rs) hashes the session_key
// server-side via hash_passphrase(). The web UI also sends the raw passphrase.
export async function login(
  serverUrl: string,
  email: string,
  password: string,
): Promise<LoginResponse> {
  const response = await fetch(buildUrl(serverUrl, ENDPOINTS.LOGIN), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ tenant_id: email, session_key: password }),
  });

  if (!response.ok) {
    if (response.status === 401) throw new Error('AUTH_FAILURE');
    const detail = (await response.text().catch(() => '')).slice(0, 200);
    throw new Error(`HTTP ${response.status}${detail ? `: ${detail}` : ''}`);
  }

  return {
    session_key: password,
    tenant_id: email,
  };
}

export async function getStatus(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<boolean> {
  try {
    const response = await fetch(buildUrl(serverUrl, ENDPOINTS.STATUS), {
      headers: {
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
      },
    });
    return response.ok;
  } catch {
    return false;
  }
}

export interface ConnectionInfoPayload {
  local_url: string;
  tunnel_url?: string | null;
  tunnel_status: string;
  tunnel_message?: string | null;
  qr_url: string;
}

export async function fetchConnectionInfo(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<ConnectionInfoPayload | null> {
  try {
    const res = await fetch(buildUrl(serverUrl, '/api/system/connection-info'), {
      headers: {
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
      },
    });
    if (!res.ok) return null;
    return res.json();
  } catch {
    return null;
  }
}

// --- WebSocket Chat (Aegis-Core ank-server protocol) ---

export interface MusicPlayPayload {
  provider?: string;
  video_id?: string;
  track_uri?: string;
  track_id?: string;
  title?: string;
  channel?: string;
  thumbnail?: string;
}

export interface MusicControlPayload {
  action?: string;
  value?: string;
}

export interface ChatCallbacks {
  onToken: (token: string) => void;
  onDone: () => void;
  onError: (message: string) => void;
  onProactiveCard?: (card: Record<string, unknown>) => void;
  onMusicPlay?: (payload: MusicPlayPayload) => void;
  onMusicControl?: (payload: MusicControlPayload) => void;
}

export function connectChat(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  callbacks: ChatCallbacks,
): WebSocket {
  const url = buildWsUrl(serverUrl, ENDPOINTS.CHAT_WS(tenantId));
  const ws = new WebSocket(url, [`session-key.${sessionKey}`]);

  ws.onmessage = (event) => {
    try {
      const msg = JSON.parse(event.data as string);
      const { event: type, data } = msg;

      switch (type) {
        case 'syslog':
          console.log('[Kernel Syslog]', data);
          break;
        case 'proactive_card':
          if (data && typeof data === 'object') {
            callbacks.onProactiveCard?.(data as Record<string, unknown>);
          }
          break;
        case 'music_play':
          if (data && typeof data === 'object') {
            callbacks.onMusicPlay?.(data as MusicPlayPayload);
          }
          break;
        case 'music_control':
          if (data && typeof data === 'object') {
            callbacks.onMusicControl?.(data as MusicControlPayload);
          }
          break;
        case 'kernel_event':
          if (data.output) {
            callbacks.onToken(data.output);
          } else if (data.thought) {
            console.log('[Thought]', data.thought);
          } else if (data.status_update?.state === 'STATE_COMPLETED') {
            callbacks.onDone();
          } else if (data.error) {
            callbacks.onError(data.error);
          }
          break;
        case 'error':
          callbacks.onError(data || 'Unknown server error');
          break;
      }
    } catch (e) {
      console.error('WS Parse Error', e);
      callbacks.onError('Failed to parse server message');
    }
  };

  ws.onerror = () => callbacks.onError('WebSocket connection error');
  ws.onclose = (event) => {
    if (event.code !== 1000) {
      callbacks.onError(`Connection closed unexpectedly (${event.code})`);
    }
  };

  return ws;
}

export interface ChatImagePayload {
  mime_type: string;
  data_base64: string;
}

export function sendChatMessage(
  ws: WebSocket,
  message: string,
  taskType: string = 'chat',
  images?: ChatImagePayload[],
  clientMsgId?: string,
): void {
  if (ws.readyState === WebSocket.OPEN) {
    const payload: Record<string, unknown> = {
      prompt: message,
      action: 'submit',
      task_type: taskType,
    };
    if (images && images.length > 0) {
      payload.images = images;
    }
    if (clientMsgId) {
      payload.client_msg_id = clientMsgId;
    }
    ws.send(JSON.stringify(payload));
  }
}

export async function uploadFile(serverUrl: string, formData: FormData): Promise<any> {
  const response = await fetch(buildUrl(serverUrl, ENDPOINTS.UPLOAD), {
    method: 'POST',
    body: formData,
  });
  return response.json();
}

export async function fetchPersona(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<{ persona: string; is_configured: boolean }> {
  const res = await fetch(buildUrl(serverUrl, '/api/persona'), {
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  });
  if (!res.ok) return { persona: '', is_configured: false };
  return res.json();
}

export interface SyncDeltaResponse {
  server_cursor_ms: number;
  messages: {
    role: 'user' | 'assistant';
    content: string;
    timestamp: string;
    timestamp_ms: number;
  }[];
  proactive_cards: Record<string, unknown>[];
  /** CORE-472: claves aditivas del dominio anticipatorio (CORE-469/471). */
  opportunities?: Record<string, unknown>[];
  proactive_undo_log?: Record<string, unknown>[];
  standing_orders?: Record<string, unknown>[];
  anticipatory_mode?: string;
}

export async function fetchSyncDelta(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  sinceMs: number,
  limit: number = 50,
): Promise<SyncDeltaResponse> {
  const res = await fetch(
    buildUrl(serverUrl, `/api/personal/sync/delta?since=${Math.max(0, Math.floor(sinceMs))}&limit=${limit}`),
    {
      headers: {
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
      },
    },
  );
  if (!res.ok) {
    throw new Error(`Sync delta failed (${res.status})`);
  }
  return res.json();
}

export interface RelatedTrackItem {
  videoId: string;
  title: string;
  channel: string;
  thumbnail: string;
  provider: 'spotify' | 'youtube';
}

export async function fetchRelatedTracks(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  params: { provider: string; query: string; excludeIds: string[] },
): Promise<RelatedTrackItem[]> {
  try {
    const res = await fetch(buildUrl(serverUrl, '/api/music/related'), {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
      },
      body: JSON.stringify({
        provider: params.provider,
        query: params.query,
        exclude_ids: params.excludeIds,
      }),
    });
    if (!res.ok) return [];
    const data = await res.json();
    return Array.isArray(data?.tracks) ? data.tracks : [];
  } catch {
    return [];
  }
}

export async function fetchSpotifyToken(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<string | null> {
  try {
    const res = await fetch(buildUrl(serverUrl, '/api/oauth/spotify/token'), {
      headers: {
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
      },
    });
    if (!res.ok) return null;
    const data = await res.json();
    return typeof data?.access_token === 'string' ? data.access_token : null;
  } catch {
    return null;
  }
}

export { buildUrl, buildWsUrl };
