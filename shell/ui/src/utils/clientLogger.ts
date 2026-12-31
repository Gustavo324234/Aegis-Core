export interface ClientLogInput {
    level?: 'error' | 'warn' | 'info';
    source: string;
    message: string;
    path?: string;
    stack?: string;
    meta?: string;
}

export interface ReportClientEventOptions {
    allowInTest?: boolean;
}

const DEDUP_WINDOW_MS = 5000;
import { redactClientSecrets } from './safeUrl';

const RATE_WINDOW_MS = 60000;
const MAX_EVENTS_PER_WINDOW = 25;

const recentMessages = new Map<string, number>();
let windowTimestamps: number[] = [];
let globalHandlersInstalled = false;

function readPersistedAuthHeaders(): Record<string, string> {
    try {
        const headers: Record<string, string> = {};
        const raw = window.localStorage?.getItem('aegis-storage');
        if (raw) {
            const parsed = JSON.parse(raw) as {
                state?: { tenantId?: string | null };
            };
            if (parsed?.state?.tenantId) {
                headers['x-citadel-tenant'] = parsed.state.tenantId;
            }
        }
        const tabToken = window.sessionStorage?.getItem('aegis-tab-session-key');
        if (tabToken) {
            headers['x-citadel-key'] = tabToken;
        }
        return headers;
    } catch {
        return {};
    }
}

export function resetClientLoggerStateForTest(): void {
    recentMessages.clear();
    windowTimestamps = [];
}

export function reportClientEvent(
    entry: ClientLogInput,
    opts?: ReportClientEventOptions,
): void {
    if (typeof window === 'undefined') {
        return;
    }
    const mode = (import.meta as unknown as { env?: { MODE?: string } }).env?.MODE;
    if (mode === 'test' && !opts?.allowInTest) {
        return;
    }

    const now = Date.now();
    const dedupKey = `${entry.source}:${entry.message}`;
    const lastSeen = recentMessages.get(dedupKey);
    if (lastSeen !== undefined && now - lastSeen < DEDUP_WINDOW_MS) {
        return;
    }
    recentMessages.set(dedupKey, now);

    // Prune stale deduplication keys occasionally
    if (recentMessages.size > 100) {
        for (const [k, ts] of recentMessages.entries()) {
            if (now - ts >= DEDUP_WINDOW_MS) {
                recentMessages.delete(k);
            }
        }
    }

    windowTimestamps = windowTimestamps.filter((ts) => now - ts < RATE_WINDOW_MS);
    if (windowTimestamps.length >= MAX_EVENTS_PER_WINDOW) {
        return;
    }
    windowTimestamps.push(now);

    const payload = {
        level: entry.level ?? 'error',
        source: entry.source.slice(0, 120),
        message: redactClientSecrets(entry.message).slice(0, 2000),
        path: redactClientSecrets(entry.path ?? window.location?.pathname ?? '/').slice(0, 300),
        ...(entry.stack ? { stack: redactClientSecrets(entry.stack).slice(0, 4000) } : {}),
        ...(entry.meta ? { meta: redactClientSecrets(entry.meta).slice(0, 2000) } : {}),
    };

    try {
        const headers: Record<string, string> = {
            'Content-Type': 'application/json',
            ...readPersistedAuthHeaders(),
        };
        void fetch('/api/system/client-log', {
            method: 'POST',
            headers,
            body: JSON.stringify(payload),
            keepalive: true,
        }).catch(() => {});
    } catch {
        // Ignore telemetry transport errors
    }
}

export function installGlobalErrorHandlers(): void {
    if (typeof window === 'undefined' || globalHandlersInstalled) {
        return;
    }
    globalHandlersInstalled = true;

    window.addEventListener('error', (ev: ErrorEvent) => {
        const target = ev.target as { tagName?: string; src?: string; href?: string } | null;
        if (target && target !== (window as unknown) && target.tagName) {
            const assetUrl = target.src || target.href || 'unknown-asset';
            reportClientEvent({
                level: 'error',
                source: 'window.resource_error',
                message: `Failed to load ${target.tagName}: ${assetUrl}`,
            });
            return;
        }
        reportClientEvent({
            level: 'error',
            source: 'window.error',
            message: ev.message || String(ev.error || 'Uncaught window error'),
            stack: ev.error instanceof Error ? ev.error.stack : undefined,
            meta: ev.filename ? `${ev.filename}:${ev.lineno}:${ev.colno}` : undefined,
        });
    }, true);

    window.addEventListener('unhandledrejection', (ev: PromiseRejectionEvent) => {
        const reason = ev.reason;
        if (reason instanceof DOMException && reason.name === 'AbortError') {
            return;
        }
        const message =
            reason instanceof Error
                ? reason.message
                : typeof reason === 'string'
                  ? reason
                  : JSON.stringify(reason ?? 'Unhandled promise rejection');
        reportClientEvent({
            level: 'error',
            source: 'window.unhandledrejection',
            message: message || 'Unhandled promise rejection',
            stack: reason instanceof Error ? reason.stack : undefined,
        });
    });
}
