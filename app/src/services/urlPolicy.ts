// CORE-461: Strict transport policy (HTTPS/WSS for public hosts, explicit RFC1918 LAN fallback).

export function isLoopbackHost(rawHost: string): boolean {
  const host = rawHost.trim().toLowerCase().replace(/^\[|\]$/g, '');
  return (
    host === 'localhost' ||
    host === '::1' ||
    host === '0.0.0.0' ||
    /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host)
  );
}

export function isPrivateLanHost(rawHost: string): boolean {
  const host = rawHost.trim().toLowerCase().replace(/^\[|\]$/g, '');
  if (!host) return false;
  if (host.endsWith('.local')) return true;

  const ipv4 = host.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (!ipv4) return false;
  const a = Number(ipv4[1]);
  const b = Number(ipv4[2]);
  const c = Number(ipv4[3]);
  const d = Number(ipv4[4]);
  if ([a, b, c, d].some((n) => n < 0 || n > 255)) return false;

  if (a === 10) return true;
  if (a === 172 && b >= 16 && b <= 31) return true;
  if (a === 192 && b === 168) return true;
  return false;
}

export function ensureProtocol(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)) return trimmed;
  const hostPart = trimmed.split('/')[0].split(':')[0];
  if (isPrivateLanHost(hostPart) || isLoopbackHost(hostPart)) {
    return `http://${trimmed}`;
  }
  return `https://${trimmed}`;
}

/**
 * Enforces HTTPS/WSS for any public (non-RFC1918) host.
 * Loopback addresses are rejected for mobile remote/LAN targets because 127.0.0.1 on the phone is the phone itself.
 */
export function assertSafeServerUrl(rawUrl: string, allowUpgrade = true): string {
  const withProto = ensureProtocol(rawUrl);
  let parsed: URL;
  try {
    parsed = new URL(withProto);
  } catch {
    throw new Error('La URL del servidor no es válida.');
  }

  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new Error('El servidor debe usar http:// o https://.');
  }

  const host = parsed.hostname;
  if (isLoopbackHost(host)) {
    throw new Error(
      `La dirección ${host} apunta al propio teléfono. Usá el relay https:// o la IP LAN de tu PC.`,
    );
  }

  if (parsed.protocol === 'http:' && !isPrivateLanHost(host)) {
    if (allowUpgrade) {
      parsed.protocol = 'https:';
    } else {
      throw new Error(
        'Por seguridad, todo host público fuera de la red local requiere HTTPS/WSS.',
      );
    }
  }

  parsed.hash = '';
  return parsed.toString().replace(/\/+$/, '');
}

/** CORE-467: para QR remotos `/u/<node_id>?tenant=<local_tenant>`, el tenant local
 *  viaja en la query; si no está, se mantiene el fallback al segmento del path. */
export function extractQrTenant(rawUrl: string): string | null {
  try {
    const parsed = new URL(ensureProtocol(rawUrl));
    const queryTenant = parsed.searchParams.get('tenant');
    if (queryTenant && queryTenant.trim()) return queryTenant.trim();
    return extractTenantFromUrlPath(rawUrl);
  } catch {
    return null;
  }
}

export function extractTenantFromUrlPath(rawUrl: string): string | null {
  try {
    const parsed = new URL(ensureProtocol(rawUrl));
    const match = parsed.pathname.match(/\/u\/([^/]+)/);
    if (!match?.[1]) return null;
    try {
      return decodeURIComponent(match[1]);
    } catch {
      return match[1];
    }
  } catch {
    return null;
  }
}

export function stripSecretsFromScannedUrl(url: URL): string {
  const base = new URL(url.toString());
  base.hash = '';
  base.searchParams.delete('setup_token');
  base.searchParams.delete('token');
  // CORE-467: el tenant local se autocompleta en el campo Tenant ID; no ensucia serverUrl.
  base.searchParams.delete('tenant');
  const path = base.pathname.replace(/\/+$/, '');
  return `${base.protocol}//${base.host}${path}${base.search}`;
}
