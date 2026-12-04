import { buildWsUrl } from '../shared';
import type {
    AegisState,
    BrowserControlMode,
    BrowserNetworkLogEntry,
    BrowserTabSummary,
    StoreGet,
    StoreSet,
} from '../types';

export type BrowserSlice = Pick<
    AegisState,
    | 'browserSocket'
    | 'browserPanelOpen'
    | 'browserActive'
    | 'browserTabs'
    | 'browserActiveTabId'
    | 'browserUrl'
    | 'browserTitle'
    | 'browserControlMode'
    | 'browserAgentStep'
    | 'browserScreencastFrame'
    | 'browserNetworkLog'
    | 'setBrowserPanelOpen'
    | 'connectBrowserStream'
    | 'disconnectBrowserStream'
    | 'browserTakeControl'
    | 'browserReleaseControl'
    | 'browserNavigate'
    | 'browserNewTab'
    | 'browserCloseTab'
    | 'browserSwitchTab'
    | 'browserSendMouse'
    | 'browserSendKey'
    | 'browserSendScroll'
>;

function sendBrowserCmd(get: StoreGet, payload: Record<string, unknown>) {
    const ws = get().browserSocket;
    if (ws && ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify(payload));
    }
}

export const createBrowserSlice = (set: StoreSet, get: StoreGet): BrowserSlice => ({
    browserSocket: null,
    browserPanelOpen: false,
    browserActive: false,
    browserTabs: [],
    browserActiveTabId: null,
    browserUrl: '',
    browserTitle: '',
    browserControlMode: 'agent',
    browserAgentStep: '',
    browserScreencastFrame: null,
    browserNetworkLog: [],

    setBrowserPanelOpen: (open: boolean) => {
        set({ browserPanelOpen: open });
        if (open) {
            get().connectBrowserStream();
        }
    },

    connectBrowserStream: () => {
        const { tenantId, sessionKey, browserSocket } = get();
        if (!tenantId || !sessionKey) return;
        if (
            browserSocket &&
            (browserSocket.readyState === WebSocket.OPEN ||
                browserSocket.readyState === WebSocket.CONNECTING)
        ) {
            return;
        }
        const wsUrl = buildWsUrl(`/ws/browser/${encodeURIComponent(tenantId)}`);
        const ws = new WebSocket(wsUrl, [`session-key.${sessionKey}`]);
        set({ browserSocket: ws });

        ws.onmessage = (ev) => {
            try {
                const msg = JSON.parse(ev.data as string) as {
                    event?: string;
                    data?: Record<string, unknown>;
                };
                if (msg.event === 'browser_state' && msg.data) {
                    const d = msg.data;
                    const tabs = Array.isArray(d.tabs) ? (d.tabs as BrowserTabSummary[]) : [];
                    set({
                        browserActive: tabs.length > 0 || Boolean(d.url),
                        browserTabs: tabs,
                        browserActiveTabId: (d.active_tab_id as string | null) ?? null,
                        browserUrl: String(d.url || ''),
                        browserTitle: String(d.title || ''),
                        browserControlMode: (d.control_mode as BrowserControlMode) || 'agent',
                        browserAgentStep: String(d.agent_step || ''),
                    });
                } else if (msg.event === 'screencast_frame' && msg.data) {
                    const b64 = String(msg.data.data_base64 || '');
                    if (b64) {
                        set({ browserScreencastFrame: b64, browserActive: true });
                    }
                } else if (msg.event === 'network_log' && msg.data) {
                    const entries = Array.isArray(msg.data.entries)
                        ? (msg.data.entries as BrowserNetworkLogEntry[])
                        : [];
                    set({ browserNetworkLog: entries });
                }
            } catch {
                // Ignore malformed frame
            }
        };

        ws.onclose = () => {
            if (get().browserSocket === ws) {
                set({ browserSocket: null });
            }
        };
    },

    disconnectBrowserStream: () => {
        const ws = get().browserSocket;
        if (ws) {
            ws.close();
            set({ browserSocket: null });
        }
    },

    browserTakeControl: () => {
        set({ browserControlMode: 'user' });
        sendBrowserCmd(get, { action: 'take_control' });
    },

    browserReleaseControl: () => {
        set({ browserControlMode: 'agent' });
        sendBrowserCmd(get, { action: 'release_control' });
    },

    browserNavigate: (url: string) => {
        sendBrowserCmd(get, { action: 'navigate', url });
    },

    browserNewTab: (url?: string) => {
        sendBrowserCmd(get, { action: 'new_tab', url });
    },

    browserCloseTab: (tabId: string) => {
        sendBrowserCmd(get, { action: 'close_tab', tab_id: tabId });
    },

    browserSwitchTab: (tabId: string) => {
        sendBrowserCmd(get, { action: 'switch_tab', tab_id: tabId });
    },

    browserSendMouse: (type, x, y, button = 'left') => {
        if (get().browserControlMode !== 'user') return;
        sendBrowserCmd(get, {
            action: 'mouse_event',
            params: { type, x: Math.round(x), y: Math.round(y), button, clickCount: 1 },
        });
    },

    browserSendKey: (type, key) => {
        if (get().browserControlMode !== 'user') return;
        sendBrowserCmd(get, {
            action: 'key_event',
            params: { type, key },
        });
    },

    browserSendScroll: (x, y, deltaX, deltaY) => {
        if (get().browserControlMode !== 'user') return;
        sendBrowserCmd(get, {
            action: 'scroll_event',
            params: {
                type: 'mouseWheel',
                x: Math.round(x),
                y: Math.round(y),
                deltaX: Math.round(deltaX),
                deltaY: Math.round(deltaY),
            },
        });
    },
});
