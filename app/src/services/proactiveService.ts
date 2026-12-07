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
): Promise<void> {
  const url = buildUrl(serverUrl, `/api/personal/proactive/${proposalId}/${action}`);
  const init: RequestInit = {
    method: 'POST',
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
      ...(action === 'snooze' ? { 'Content-Type': 'application/json' } : {}),
    },
    ...(action === 'snooze' ? { body: JSON.stringify({ minutes }) } : {}),
  };
  const res = await fetch(url, init);
  if (!res.ok) {
    const txt = (await res.text().catch(() => '')).slice(0, 120);
    throw new Error(`HTTP ${res.status}${txt ? `: ${txt}` : ''}`);
  }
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
