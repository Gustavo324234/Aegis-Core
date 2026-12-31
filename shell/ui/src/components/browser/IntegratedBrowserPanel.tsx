import React, { useEffect, useState } from 'react';
import {
    Activity,
    Bot,
    Globe,
    Hand,
    KeyRound,
    Plus,
    RefreshCw,
    Shield,
    X,
} from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { scalePointerToViewport } from './viewportUtils';

export const IntegratedBrowserPanel: React.FC = () => {
    const { t } = useTranslation();
    const {
        tenantId,
        sessionKey,
        browserTabs,
        browserActiveTabId,
        browserUrl,
        browserControlMode,
        browserAgentStep,
        browserError,
        browserScreencastFrame,
        browserNetworkLog,
        setBrowserPanelOpen,
        connectBrowserStream,
        browserTakeControl,
        browserReleaseControl,
        browserNavigate,
        browserNewTab,
        browserCloseTab,
        browserSwitchTab,
        browserSendMouse,
        browserSendKey,
        browserSendScroll,
        setBrowserError,
    } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            browserTabs: s.browserTabs,
            browserActiveTabId: s.browserActiveTabId,
            browserUrl: s.browserUrl,
            browserControlMode: s.browserControlMode,
            browserAgentStep: s.browserAgentStep,
            browserError: s.browserError,
            browserScreencastFrame: s.browserScreencastFrame,
            browserNetworkLog: s.browserNetworkLog,
            setBrowserPanelOpen: s.setBrowserPanelOpen,
            connectBrowserStream: s.connectBrowserStream,
            browserTakeControl: s.browserTakeControl,
            browserReleaseControl: s.browserReleaseControl,
            browserNavigate: s.browserNavigate,
            browserNewTab: s.browserNewTab,
            browserCloseTab: s.browserCloseTab,
            browserSwitchTab: s.browserSwitchTab,
            browserSendMouse: s.browserSendMouse,
            browserSendKey: s.browserSendKey,
            browserSendScroll: s.browserSendScroll,
            setBrowserError: s.setBrowserError,
        })),
    );

    const [addressInput, setAddressInput] = useState(browserUrl || 'https://');
    const [showInspector, setShowInspector] = useState(false);
    const [showVaultForm, setShowVaultForm] = useState(false);
    const [vaultUser, setVaultUser] = useState('');
    const [vaultSecret, setVaultSecret] = useState('');
    const [trustLevel, setTrustLevel] = useState<'ask_always' | 'standard' | 'trusted_non_financial'>('standard');
    const [statusNote, setStatusNote] = useState<string | null>(null);

    useEffect(() => {
        connectBrowserStream();
    }, [connectBrowserStream]);

    useEffect(() => {
        if (browserUrl) {
            setAddressInput(browserUrl);
        }
    }, [browserUrl]);

    const currentHost = (() => {
        try {
            return browserUrl && browserUrl !== 'about:blank' ? new URL(browserUrl).hostname : '';
        } catch {
            return '';
        }
    })();

    const isUserMode = browserControlMode === 'user';
    const needsTakeover = browserControlMode === 'waiting_user_takeover';

    const savePolicy = async (level: 'ask_always' | 'standard' | 'trusted_non_financial') => {
        setTrustLevel(level);
        if (!currentHost || !tenantId || !sessionKey) return;
        await fetch('/api/browser/policies', {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
            body: JSON.stringify({ domain: currentHost, trust_level: level }),
        }).catch(() => {});
    };

    const saveCredential = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!currentHost || !tenantId || !sessionKey || !vaultUser.trim() || !vaultSecret) return;
        const res = await fetch('/api/browser/credentials', {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
            body: JSON.stringify({
                domain: currentHost,
                username: vaultUser.trim(),
                secret: vaultSecret,
            }),
        });
        if (res.ok) {
            setVaultSecret('');
            setShowVaultForm(false);
            setStatusNote(t('browser_cred_saved'));
            setTimeout(() => setStatusNote(null), 2000);
        }
    };

    const handleNavigateSubmit = (e: React.FormEvent) => {
        e.preventDefault();
        const trimmed = addressInput.trim();
        if (!trimmed) return;
        const normalized =
            trimmed.startsWith('http://') || trimmed.startsWith('https://')
                ? trimmed
                : `https://${trimmed}`;
        browserNavigate(normalized);
    };

    return (
        <aside
            data-testid="integrated-browser-panel"
            className="flex flex-col h-full bg-[#090b10] border-l border-white/10 text-white"
        >
            {/* Header & Tabs */}
            <div className="shrink-0 border-b border-white/10 px-3 py-2 flex items-center justify-between gap-2 bg-black/40">
                <div className="flex items-center gap-1.5 overflow-x-auto scrollbar-hide">
                    <Globe className="w-4 h-4 text-aegis-cyan shrink-0 mr-1" />
                    {browserTabs.map((tab) => (
                        <div
                            key={tab.tab_id}
                            className={`flex items-center gap-1 px-2 py-1 rounded-md text-[11px] cursor-pointer border ${
                                tab.tab_id === browserActiveTabId
                                    ? 'bg-white/10 border-white/20 text-white'
                                    : 'bg-white/[0.03] border-transparent text-white/55 hover:text-white'
                            }`}
                            onClick={() => browserSwitchTab(tab.tab_id)}
                        >
                            <span className="max-w-[110px] truncate">
                                {tab.title || tab.url || tab.tab_id}
                            </span>
                            {browserTabs.length > 1 && (
                                <button
                                    type="button"
                                    onClick={(e) => {
                                        e.stopPropagation();
                                        browserCloseTab(tab.tab_id);
                                    }}
                                    className="text-white/40 hover:text-red-400"
                                >
                                    <X className="w-3 h-3" />
                                </button>
                            )}
                        </div>
                    ))}
                    <button
                        type="button"
                        onClick={() => browserNewTab()}
                        className="p-1 rounded hover:bg-white/10 text-white/60 hover:text-white"
                        title={t('browser_new_tab')}
                    >
                        <Plus className="w-3.5 h-3.5" />
                    </button>
                </div>

                <button
                    type="button"
                    onClick={() => setBrowserPanelOpen(false)}
                    className="p-1.5 rounded-lg hover:bg-white/10 text-white/60 hover:text-white shrink-0"
                    title={t('close')}
                >
                    <X className="w-4 h-4" />
                </button>
            </div>

            {/* Address bar + Co-control */}
            <div className="shrink-0 border-b border-white/10 px-3 py-2 flex flex-wrap items-center gap-2 bg-black/25">
                <button
                    type="button"
                    onClick={() => browserNavigate(browserUrl || 'about:blank')}
                    className="p-1.5 rounded bg-white/5 hover:bg-white/10 text-white/70"
                    title="Reload"
                >
                    <RefreshCw className="w-3.5 h-3.5" />
                </button>

                <form onSubmit={handleNavigateSubmit} className="flex-1 min-w-[180px]">
                    <input
                        type="text"
                        value={addressInput}
                        onChange={(e) => setAddressInput(e.target.value)}
                        placeholder="https://..."
                        className="w-full px-2.5 py-1 rounded-lg bg-black/60 border border-white/15 text-xs font-mono text-white focus:outline-none focus:border-aegis-cyan/60"
                    />
                </form>

                {isUserMode ? (
                    <button
                        type="button"
                        onClick={browserReleaseControl}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-aegis-cyan/20 hover:bg-aegis-cyan/30 border border-aegis-cyan/40 text-aegis-cyan text-xs font-medium"
                    >
                        <Bot className="w-3.5 h-3.5" />
                        {t('browser_release_control')}
                    </button>
                ) : (
                    <button
                        type="button"
                        onClick={browserTakeControl}
                        className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border ${
                            needsTakeover
                                ? 'bg-amber-500/25 hover:bg-amber-500/35 border-amber-500/50 text-amber-100'
                                : 'bg-white/10 hover:bg-white/15 border-white/20 text-white'
                        }`}
                    >
                        <Hand className="w-3.5 h-3.5" />
                        {t('browser_take_control')}
                    </button>
                )}

                <button
                    type="button"
                    onClick={() => setShowInspector((v) => !v)}
                    className={`p-1.5 rounded-lg border text-xs ${
                        showInspector
                            ? 'bg-aegis-cyan/15 border-aegis-cyan/40 text-aegis-cyan'
                            : 'bg-white/5 border-white/10 text-white/60 hover:text-white'
                    }`}
                    title={t('browser_inspector')}
                >
                    <Activity className="w-3.5 h-3.5" />
                </button>
            </div>

            {/* Domain policy + Vault quick bar */}
            {currentHost && (
                <div className="shrink-0 border-b border-white/5 px-3 py-1.5 flex flex-wrap items-center justify-between gap-2 text-[11px] bg-black/20">
                    <div className="flex items-center gap-2">
                        <Shield className="w-3.5 h-3.5 text-emerald-400" />
                        <span className="font-mono text-white/75">{currentHost}</span>
                        <select
                            value={trustLevel}
                            onChange={(e) =>
                                void savePolicy(
                                    e.target.value as 'ask_always' | 'standard' | 'trusted_non_financial',
                                )
                            }
                            className="bg-black/60 border border-white/15 rounded px-1.5 py-0.5 text-[11px] text-white/80"
                        >
                            <option value="ask_always">{t('browser_policy_ask_always')}</option>
                            <option value="standard">{t('browser_policy_standard')}</option>
                            <option value="trusted_non_financial">{t('browser_policy_trusted')}</option>
                        </select>
                    </div>
                    <div className="flex items-center gap-2">
                        {statusNote && <span className="text-emerald-400">{statusNote}</span>}
                        <button
                            type="button"
                            onClick={() => setShowVaultForm((v) => !v)}
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-white/5 hover:bg-white/10 border border-white/10 text-white/75"
                        >
                            <KeyRound className="w-3 h-3" />
                            {t('browser_save_login')}
                        </button>
                    </div>
                </div>
            )}

            {showVaultForm && currentHost && (
                <form
                    onSubmit={saveCredential}
                    className="shrink-0 border-b border-white/10 px-3 py-2 flex flex-wrap items-center gap-2 bg-black/50"
                >
                    <input
                        type="text"
                        value={vaultUser}
                        onChange={(e) => setVaultUser(e.target.value)}
                        placeholder="Usuario / Email"
                        className="flex-1 min-w-[120px] px-2 py-1 rounded bg-black/60 border border-white/15 text-xs text-white"
                    />
                    <input
                        type="password"
                        value={vaultSecret}
                        onChange={(e) => setVaultSecret(e.target.value)}
                        placeholder="Contraseña"
                        className="flex-1 min-w-[120px] px-2 py-1 rounded bg-black/60 border border-white/15 text-xs text-white"
                    />
                    <button
                        type="submit"
                        className="px-2.5 py-1 rounded bg-emerald-500/20 border border-emerald-500/40 text-emerald-200 text-xs"
                    >
                        {t('save')}
                    </button>
                </form>
            )}

            {/* Viewport */}
            {browserError && (
                <div role="alert" className="shrink-0 flex items-start justify-between gap-3 border-b border-red-500/30 bg-red-950/70 px-3 py-2 text-sm text-red-100">
                    <p className="min-w-0 break-words">{browserError}</p>
                    <button
                        type="button"
                        onClick={() => setBrowserError(null)}
                        className="shrink-0 rounded p-0.5 text-red-200/70 hover:bg-red-400/10 hover:text-white"
                        aria-label={t('close')}
                    >
                        <X className="h-4 w-4" />
                    </button>
                </div>
            )}
            <div
                className={`flex-1 min-h-0 relative bg-black flex items-center justify-center overflow-hidden ${
                    !isUserMode ? 'ring-1 ring-inset ring-cyan-500/30' : 'ring-1 ring-inset ring-emerald-500/40'
                }`}
                tabIndex={0}
                onKeyDown={(e) => {
                    if (isUserMode) browserSendKey('keyDown', e.key);
                }}
                onKeyUp={(e) => {
                    if (isUserMode) browserSendKey('keyUp', e.key);
                }}
            >
                {browserScreencastFrame ? (
                    <img
                        src={`data:image/jpeg;base64,${browserScreencastFrame}`}
                        alt="Aegis Browser Viewport"
                        className="max-w-full max-h-full object-contain select-none"
                        draggable={false}
                        onMouseDown={(e) => {
                            if (!isUserMode) return;
                            const pt = scalePointerToViewport(
                                e.clientX,
                                e.clientY,
                                e.currentTarget.getBoundingClientRect(),
                            );
                            browserSendMouse('mousePressed', pt.x, pt.y);
                        }}
                        onMouseUp={(e) => {
                            if (!isUserMode) return;
                            const pt = scalePointerToViewport(
                                e.clientX,
                                e.clientY,
                                e.currentTarget.getBoundingClientRect(),
                            );
                            browserSendMouse('mouseReleased', pt.x, pt.y);
                        }}
                        onWheel={(e) => {
                            if (!isUserMode) return;
                            const pt = scalePointerToViewport(
                                e.clientX,
                                e.clientY,
                                e.currentTarget.getBoundingClientRect(),
                            );
                            browserSendScroll(pt.x, pt.y, e.deltaX, e.deltaY);
                        }}
                    />
                ) : (
                    <div className="text-center px-6 space-y-2">
                        <Globe className="w-8 h-8 text-white/20 mx-auto" />
                        <p className="text-xs text-white/50">
                            {browserAgentStep || t('browser_idle_hint')}
                        </p>
                    </div>
                )}
            </div>

            {/* Collapsible Inspector */}
            {showInspector && (
                <div className="shrink-0 h-40 border-t border-white/10 bg-black/70 p-2.5 overflow-y-auto text-[11px] font-mono space-y-1">
                    <div className="text-white/50 mb-1">
                        {t('browser_inspector')} ({browserNetworkLog.length})
                    </div>
                    {browserNetworkLog.map((entry, idx) => (
                        <div key={`${entry.url}-${idx}`} className="flex items-center gap-2 text-white/75 truncate">
                            <span className="text-aegis-cyan shrink-0">{entry.method}</span>
                            <span className="text-emerald-300 shrink-0">{entry.status ?? '-'}</span>
                            <span className="truncate">{entry.url}</span>
                        </div>
                    ))}
                </div>
            )}
        </aside>
    );
};
