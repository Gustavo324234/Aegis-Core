import * as WebBrowser from 'expo-web-browser';
import { buildUrl } from './bffClient';

WebBrowser.maybeCompleteAuthSession();

export interface ConnectedAccountStatus {
  connected: boolean;
  email?: string;
  scope?: string;
}

export type OAuthProvider = 'google' | 'spotify';

/**
 * CORE-464: Unified HTTPS OAuth PKCE flow via ank-server + relay bounce (`/oauth/callback/:provider`).
 * Opens Chrome Custom Tabs / ASWebAuthenticationSession and returns on `aegis://oauth-done`.
 * No tokens touch the mobile JS layer or relay storage.
 */
export async function connectProviderUnified(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  provider: OAuthProvider,
): Promise<{ status: 'ok' | 'cancel' }> {
  const startRes = await fetch(buildUrl(serverUrl, `/api/oauth/${provider}/start`), {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
    body: JSON.stringify({
      client: 'mobile',
      ...(provider === 'google' ? { include_extra_scopes: true } : {}),
    }),
  });

  if (!startRes.ok) {
    const detail = (await startRes.text().catch(() => '')).slice(0, 180);
    throw new Error(detail || `No se pudo iniciar OAuth para ${provider} (HTTP ${startRes.status})`);
  }

  const startData = await startRes.json();
  const authUrl = startData?.auth_url as string | undefined;
  if (!authUrl) {
    throw new Error('El servidor no devolvió auth_url.');
  }

  const returnUri = 'aegis://oauth-done';
  const result = await WebBrowser.openAuthSessionAsync(authUrl, returnUri);

  if (result.type === 'cancel' || result.type === 'dismiss') {
    return { status: 'cancel' };
  }
  if (result.type !== 'success') {
    throw new Error(`OAuth no completado (${result.type})`);
  }

  try {
    const callbackUrl = new URL(result.url);
    const statusParam = callbackUrl.searchParams.get('status');
    if (statusParam && statusParam !== 'ok') {
      const reason = callbackUrl.searchParams.get('reason') || 'Autorización rechazada';
      throw new Error(reason);
    }
  } catch (err) {
    if (err instanceof Error && !err.message.includes('Invalid URL')) {
      throw err;
    }
  }

  return { status: 'ok' };
}

export async function getOAuthStatus(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
): Promise<Record<string, ConnectedAccountStatus>> {
  const res = await fetch(buildUrl(serverUrl, '/api/oauth/status'), {
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  });
  if (!res.ok) return {};
  return res.json();
}

export async function disconnectProvider(
  serverUrl: string,
  tenantId: string,
  sessionKey: string,
  provider: string,
): Promise<void> {
  await fetch(buildUrl(serverUrl, `/api/oauth/${provider}`), {
    method: 'DELETE',
    headers: {
      'x-citadel-tenant': tenantId,
      'x-citadel-key': sessionKey,
    },
  });
}
