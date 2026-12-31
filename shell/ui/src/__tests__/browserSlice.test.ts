import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createBrowserSlice } from '../store/slices/browserSlice';
import type { BrowserSlice } from '../store/slices/browserSlice';
import type { StoreGet, StoreSet } from '../store/types';

type BrowserStore = BrowserSlice & {
    tenantId: string | null;
    sessionKey: string | null;
};

class MockWebSocket {
    static readonly OPEN = 1;
    static readonly CONNECTING = 0;
    readyState = MockWebSocket.OPEN;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: (() => void) | null = null;
    send = vi.fn();
    close = vi.fn();

    constructor() {}

    receive(data: unknown) {
        this.onmessage?.({ data: JSON.stringify(data) });
    }
}

describe('browserSlice WebSocket events', () => {
    let state: BrowserStore;
    let socket: MockWebSocket;

    beforeEach(() => {
        vi.stubGlobal('WebSocket', MockWebSocket);
        vi.stubGlobal('window', { location: { protocol: 'http:', host: 'localhost' } });
        const set: StoreSet = (partial) => {
            const update = typeof partial === 'function' ? partial(state as never) : partial;
            Object.assign(state, update);
        };
        const get = (() => state) as StoreGet;
        state = {
            tenantId: 'tenant-1',
            sessionKey: 'session-key',
            ...createBrowserSlice(set, get),
        };
        state.connectBrowserStream();
        socket = state.browserSocket as unknown as MockWebSocket;
    });

    it('stores a string browser_error payload exactly', () => {
        const message = 'Destino local/interno bloqueado por SSRF: 127.0.0.1';

        socket.receive({ event: 'browser_error', data: message });

        expect(state.browserError).toBe(message);
    });

    it('extracts the message from an object browser_error payload', () => {
        socket.receive({ event: 'browser_error', data: { message: 'CDP timeout' } });

        expect(state.browserError).toBe('CDP timeout');
    });

    it('clears browserError on browser_state', () => {
        state.setBrowserError('Previous error');

        socket.receive({ event: 'browser_state', data: { url: 'https://example.com', tabs: [] } });

        expect(state.browserError).toBeNull();
    });

    it('clears browserError on navigation', () => {
        state.setBrowserError('Previous error');

        state.browserNavigate('https://example.com');

        expect(state.browserError).toBeNull();
    });
});
