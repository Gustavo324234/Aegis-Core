import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { reportClientEvent, resetClientLoggerStateForTest } from '../utils/clientLogger';

describe('clientLogger', () => {
    const fetchMock = vi.fn();

    beforeEach(() => {
        resetClientLoggerStateForTest();
        fetchMock.mockReset();
        fetchMock.mockResolvedValue(new Response(null, { status: 204 }));
        vi.stubGlobal('fetch', fetchMock);
    });

    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it('is silent in test mode unless allowInTest is passed', () => {
        reportClientEvent({
            source: 'api_client',
            message: 'ignored during test',
        });
        expect(fetchMock).not.toHaveBeenCalled();
    });

    it('posts sanitized JSON payload to /api/system/client-log when allowInTest is true', () => {
        reportClientEvent(
            {
                level: 'error',
                source: 'react.error_boundary',
                message: 'Boom in view',
                path: '/chat',
                stack: 'Error: Boom\n  at Chat',
                meta: 'componentStack',
            },
            { allowInTest: true },
        );

        expect(fetchMock).toHaveBeenCalledTimes(1);
        const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit];
        expect(url).toBe('/api/system/client-log');
        expect(init.method).toBe('POST');
        expect(init.keepalive).toBe(true);
        const parsed = JSON.parse(String(init.body));
        expect(parsed).toMatchObject({
            level: 'error',
            source: 'react.error_boundary',
            message: 'Boom in view',
            path: '/chat',
            stack: 'Error: Boom\n  at Chat',
            meta: 'componentStack',
        });
    });

    it('deduplicates identical source+message bursts within the dedup window', () => {
        reportClientEvent(
            { source: 'window.error', message: 'Duplicate error' },
            { allowInTest: true },
        );
        reportClientEvent(
            { source: 'window.error', message: 'Duplicate error' },
            { allowInTest: true },
        );
        reportClientEvent(
            { source: 'window.error', message: 'Different error' },
            { allowInTest: true },
        );

        expect(fetchMock).toHaveBeenCalledTimes(2);
    });
});
