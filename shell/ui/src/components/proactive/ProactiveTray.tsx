import React, { useEffect, useState } from 'react';
import { Bell, ChevronDown, ChevronUp } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { ProactiveActionCard } from './ProactiveActionCard';

interface ProactiveTrayProps {
    compact?: boolean;
}

export const ProactiveTray: React.FC<ProactiveTrayProps> = ({ compact = false }) => {
    const { t } = useTranslation();
    const {
        tenantId,
        sessionKey,
        proactiveProposals,
        queuedOutbox,
        fetchProactiveCards,
        removeProactiveCard,
    } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            proactiveProposals: s.proactiveProposals,
            queuedOutbox: s.queuedOutbox,
            fetchProactiveCards: s.fetchProactiveCards,
            removeProactiveCard: s.removeProactiveCard,
        })),
    );
    const [expanded, setExpanded] = useState(!compact);

    useEffect(() => {
        if (tenantId && sessionKey) {
            void fetchProactiveCards();
        }
    }, [tenantId, sessionKey, fetchProactiveCards]);

    if (!tenantId || !sessionKey) return null;
    const total = proactiveProposals.length + queuedOutbox.length;
    if (total === 0) return null;

    return (
        <div className="rounded-xl border border-white/10 bg-black/40 backdrop-blur-md px-3 py-2 mb-2">
            <button
                type="button"
                onClick={() => setExpanded((prev) => !prev)}
                className="w-full flex items-center justify-between gap-2 text-left"
            >
                <div className="flex items-center gap-2 min-w-0">
                    <Bell className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                    <span className="text-xs font-medium text-white/90 truncate">
                        {t('proactive_tray_title')}
                    </span>
                    <span className="px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-300 text-[10px] font-mono">
                        {total}
                    </span>
                </div>
                {expanded ? (
                    <ChevronUp className="w-4 h-4 text-white/50 shrink-0" />
                ) : (
                    <ChevronDown className="w-4 h-4 text-white/50 shrink-0" />
                )}
            </button>

            {expanded && (
                <div className="mt-2.5 space-y-2 max-h-64 overflow-y-auto pr-1">
                    {proactiveProposals.map((card) => (
                        <ProactiveActionCard
                            key={card.id}
                            card={card}
                            tenantId={tenantId}
                            sessionKey={sessionKey}
                            onResolved={removeProactiveCard}
                        />
                    ))}
                    {queuedOutbox.map((item) => (
                        <div
                            key={`outbox-${item.id}`}
                            className="rounded-lg border border-white/10 bg-white/5 px-2.5 py-2 text-[11px] text-white/75"
                        >
                            {item.message_text}
                        </div>
                    ))}
                </div>
            )}
        </div>
    );
};
