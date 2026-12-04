import React from 'react';
import { AlertTriangle, Globe, Maximize2 } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';

function extractHostname(rawUrl: string): string {
    if (!rawUrl || rawUrl === 'about:blank') return 'about:blank';
    try {
        return new URL(rawUrl).hostname;
    } catch {
        return rawUrl;
    }
}

export const BrowserLivePill: React.FC = () => {
    const { t } = useTranslation();
    const {
        browserActive,
        browserPanelOpen,
        browserUrl,
        browserControlMode,
        browserAgentStep,
        browserScreencastFrame,
        setBrowserPanelOpen,
    } = useAegisStore(
        useShallow((s) => ({
            browserActive: s.browserActive,
            browserPanelOpen: s.browserPanelOpen,
            browserUrl: s.browserUrl,
            browserControlMode: s.browserControlMode,
            browserAgentStep: s.browserAgentStep,
            browserScreencastFrame: s.browserScreencastFrame,
            setBrowserPanelOpen: s.setBrowserPanelOpen,
        })),
    );

    if (!browserActive || browserPanelOpen) return null;

    const needsTakeover = browserControlMode === 'waiting_user_takeover';
    const host = extractHostname(browserUrl);

    return (
        <div
            data-testid="browser-live-pill"
            className={`mx-4 mb-2 rounded-xl border px-3 py-2 flex items-center justify-between gap-3 transition-all ${
                needsTakeover
                    ? 'border-amber-500/50 bg-amber-500/10'
                    : 'border-cyan-500/30 bg-black/60 backdrop-blur-md'
            }`}
        >
            <div className="flex items-center gap-2.5 min-w-0">
                {browserScreencastFrame ? (
                    <img
                        src={`data:image/jpeg;base64,${browserScreencastFrame}`}
                        alt={host}
                        className="w-12 h-8 rounded object-cover border border-white/15 shrink-0"
                    />
                ) : (
                    <div className="w-8 h-8 rounded bg-white/5 border border-white/10 flex items-center justify-center shrink-0">
                        {needsTakeover ? (
                            <AlertTriangle className="w-4 h-4 text-amber-400" />
                        ) : (
                            <Globe className="w-4 h-4 text-aegis-cyan" />
                        )}
                    </div>
                )}
                <div className="min-w-0">
                    <div className="text-xs font-medium text-white truncate">
                        {needsTakeover ? t('browser_takeover_needed') : host}
                    </div>
                    <div className="text-[11px] text-white/60 truncate">
                        {browserAgentStep || host}
                    </div>
                </div>
            </div>

            <button
                type="button"
                onClick={() => setBrowserPanelOpen(true)}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium shrink-0 transition-colors ${
                    needsTakeover
                        ? 'bg-amber-500/25 hover:bg-amber-500/35 text-amber-100 border border-amber-500/40'
                        : 'bg-aegis-cyan/15 hover:bg-aegis-cyan/25 text-aegis-cyan border border-aegis-cyan/35'
                }`}
            >
                <Maximize2 className="w-3.5 h-3.5" />
                {t('browser_expand')}
            </button>
        </div>
    );
};
