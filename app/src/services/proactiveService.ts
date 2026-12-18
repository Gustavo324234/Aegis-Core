import { buildUrl } from './bffClient';

export interface ProactiveCard {
  id: number;
  kind: string;
  title: string;
  rationale: string;
  payload?: Record<string, unknown>;
  confidence?: number;
  source_sensor?: string;
  status: string;
  snoozed_until?: string | null;
  created_at?: string;
}

export async function fetchProactiveCards(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<ProactiveCard[]> {
  const res = await fetch(buildUrl(serverUrl, '/api/personal/proactive/cards'), {
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  });
  if (!res.ok) {
    throw new Error(`No se pudieron cargar propuestas (${res.status})`);
  }
  const data = await res.json();
  return Array.isArray(data?.cards) ? data.cards : Array.isArray(data) ? data : [];
}

export async function sendCardDecision(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  proposalId: number,
  action: 'approve' | 'dismiss' | 'snooze',
  minutes: number = 60,
  overridePayload?: Record<string, unknown>,
): Promise<void> {
  const url = buildUrl(serverUrl, `/api/personal/proactive/${proposalId}/${action}`);
  const needsJson = action === 'snooze' || (action === 'approve' && !!overridePayload);
  const body =
    action === 'snooze'
      ? { minutes }
      : action === 'approve' && overridePayload
        ? { override_payload: overridePayload }
        : undefined;
  const init: RequestInit = {
    method: 'POST',
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
      ...(needsJson ? { 'Content-Type': 'application/json' } : {}),
    },
    ...(body ? { body: JSON.stringify(body) } : {}),
  };
  const res = await fetch(url, init);
  if (!res.ok) {
    const txt = (await res.text().catch(() => '')).slice(0, 120);
    throw new Error(`HTTP ${res.status}${txt ? `: ${txt}` : ''}`);
  }
}

/** CORE-472: Undo en 1 clic desde la app móvil. */
export async function sendUndoAction(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  undoId: number,
): Promise<void> {
  const url = buildUrl(serverUrl, `/api/personal/proactive/undo/${undoId}`);
  const res = await fetch(url, {
    method: 'POST',
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  });
  if (!res.ok) {
    const txt = (await res.text().catch(() => '')).slice(0, 160);
    throw new Error(`HTTP ${res.status}${txt ? `: ${txt}` : ''}`);
  }
}

/** CORE-472: snapshot consolidado del Radar de Aegis. */
export interface RadarSnapshot {
  action_required: Record<string, unknown>[];
  resolved_by_aegis: Record<string, unknown>[];
  ambient_briefings?: Record<string, unknown>;
  standing_orders_summary?: Record<string, unknown>;
}

export async function fetchRadar(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<RadarSnapshot> {
  const res = await fetch(buildUrl(serverUrl, '/api/personal/proactive/radar'), {
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  });
  if (!res.ok) {
    throw new Error(`Radar request failed (${res.status})`);
  }
  const data = await res.json();
  return {
    action_required: Array.isArray(data?.action_required) ? data.action_required : [],
    resolved_by_aegis: Array.isArray(data?.resolved_by_aegis) ? data.resolved_by_aegis : [],
    ambient_briefings: data?.ambient_briefings,
    standing_orders_summary: data?.standing_orders_summary,
  };
}

export async function registerMobilePushToken(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  deviceId: string,
  platform: 'android' | 'ios',
  pushToken: string,
  appVersion: string = '1.0.0',
): Promise<void> {
  const res = await fetch(buildUrl(serverUrl, '/api/personal/devices/push-token'), {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
    body: JSON.stringify({
      device_id: deviceId,
      platform,
      push_token: pushToken,
      app_version: appVersion,
    }),
  });
  if (!res.ok) {
    throw new Error(`Push registration failed (${res.status})`);
  }
}

export async function revokeMobilePushToken(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  deviceId: string,
): Promise<void> {
  await fetch(buildUrl(serverUrl, `/api/personal/devices/push-token/${encodeURIComponent(deviceId)}`), {
    method: 'DELETE',
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  }).catch(() => {});
}
