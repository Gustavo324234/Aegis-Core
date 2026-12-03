import { ENDPOINTS } from '@/constants/endpoints';
import type { LoginResponse } from '@/types/auth';

function ensureProtocol(url: string): string {
  if (url.startsWith('http://') || url.startsWith('https://')) return url;
  return `http://${url}`;
}

function buildUrl(serverUrl: string, path: string): string {
  const base = ensureProtocol(serverUrl).replace(/\/+$/, '');
  // CORE-424: la URL del QR puede traer /u/<tenant> y query; insertamos el
  // endpoint antes del '?' en vez de concatenarlo después de la query.
  const queryAt = base.indexOf('?');
  if (queryAt >= 0) {
    return `${base.slice(0, queryAt)}${path}${base.slice(queryAt)}`;
  }
  return `${base}${path}`;
}

function buildWsUrl(serverUrl: string, path: string): string {
  const base = ensureProtocol(serverUrl).replace(/\/+$/, '');
  const queryAt = base.indexOf('?');
  const prefix = queryAt >= 0 ? base.slice(0, queryAt) : base;
  const query = queryAt >= 0 ? base.slice(queryAt) : '';
  const wsBase = prefix.startsWith('https://')
    ? prefix.replace('https://', 'wss://')
    : prefix.replace('http://', 'ws://');
  return `${wsBase}${path}${query}`;
}

// NOTE: No pre-hashing here. The ank-server (auth.rs) hashes the session_key
// server-side via hash_passphrase(). The web UI also sends the raw passphrase.
// Pre-hashing would cause double-hashing and authentication failure.

export async function login(
  serverUrl: string,
  email: string,
  password: string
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
  
  // The kernel returns {"message": "...", "status": "authenticated"}
  // We normalize it to what the AuthStore expects.
  // session_key = raw passphrase (consistent with web UI / useAegisStore)
  return {
    session_key: password,
    tenant_id: email,
  };
}

export async function getStatus(
  serverUrl: string,
  tenantId: string,
  sessionKey: string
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

// --- WebSocket Chat (Aegis-Core ank-server protocol) ---

export interface ChatCallbacks {
  onToken: (token: string) => void;
  onDone: () => void;
  onError: (message: string) => void;
}

export function connectChat(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  callbacks: ChatCallbacks
): WebSocket {
  const url = buildWsUrl(serverUrl, ENDPOINTS.CHAT_WS(tenantId));
  
  // sessionKey as subprotocol with session-key. prefix per Aegis kernel spec
  const ws = new WebSocket(url, [`session-key.${sessionKey}`]);

  ws.onmessage = (event) => {
    try {
      const msg = JSON.parse(event.data as string);
      const { event: type, data } = msg;

      switch (type) {
        case 'syslog':
          console.log('[Kernel Syslog]', data);
          break;
        case 'kernel_event':
          if (data.output) {
            callbacks.onToken(data.output);
          } else if (data.thought) {
            // Optional: show thoughts in UI? For now just log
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
  images?: ChatImagePayload[]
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
    ws.send(JSON.stringify(payload));
  }
}

export async function uploadFile(
  serverUrl: string,
  formData: FormData
): Promise<any> {
  const response = await fetch(buildUrl(serverUrl, ENDPOINTS.UPLOAD), {
    method: 'POST',
    body: formData,
  });
  return response.json();
}

export async function fetchPersona(
  serverUrl: string,
  tenantId: string,
  sessionKey: string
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

export { buildUrl, buildWsUrl };
