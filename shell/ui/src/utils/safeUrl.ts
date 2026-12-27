/**
 * Validates that a URL uses an allowed web scheme (`http:` or `https:`).
 * Returns the trimmed URL string if safe, or `null` otherwise.
 */
export function isSafeHttpUrl(raw?: string | null): string | null {
  if (!raw || typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return trimmed;
    }
    return null;
  } catch {
    return null;
  }
}

/**
 * Validates links rendered inside Markdown messages (`http:`, `https:`, `mailto:`, or safe relative paths).
 */
export function isSafeMarkdownHref(raw?: string | null): string | null {
  if (!raw || typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith('#') || (trimmed.startsWith('/') && !trimmed.startsWith('//'))) {
    return trimmed;
  }
  try {
    const parsed = new URL(trimmed);
    if (
      parsed.protocol === 'http:' ||
      parsed.protocol === 'https:' ||
      parsed.protocol === 'mailto:'
    ) {
      return trimmed;
    }
    return null;
  } catch {
    return null;
  }
}

/**
 * Redacts common secret/token patterns from strings before client-side telemetry logging.
 */
export function redactClientSecrets(input: string): string {
  return input
    .replace(/Bearer\s+[A-Za-z0-9._~+/=-]+/gi, 'Bearer [REDACTED]')
    .replace(/\bsk-[A-Za-z0-9_-]{8,}/g, '[REDACTED_KEY]')
    .replace(/\bgsk_[A-Za-z0-9_-]{8,}/g, '[REDACTED_KEY]')
    .replace(/\bAIza[0-9A-Za-z_-]{16,}/g, '[REDACTED_KEY]')
    .replace(/\bcst_[A-Za-z0-9_-]{6,}/g, '[REDACTED_TOKEN]')
    .replace(/\bgh[pousr]_[A-Za-z0-9_]{12,}/g, '[REDACTED_TOKEN]')
    .replace(/(setup_token|api_key|session_key|token|access_token)=([^&\s]+)/gi, '$1=[REDACTED]');
}
