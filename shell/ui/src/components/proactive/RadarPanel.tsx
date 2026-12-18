import React, { useCallback, useEffect, useState } from 'react';
import { Activity, Loader2, Radar, RefreshCw } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import type { ProactiveProposal } from '../../store/types';
import { CompositeActionCard } from './CompositeActionCard';
import { ResolvedByAegisList } from './ResolvedByAegisList';
import { AmbientRadarList } from './AmbientRadarList';
import type { RadarActionItem, RadarResponse } from './radarTypes';
import { ProactiveActionCard } from './ProactiveActionCard';

interface RadarPanelProps {
    compact?: boolean;
}

function toProposal(item: RadarActionItem): ProactiveProposal {
    return {
        id: typeof item.proposal_id === 'number' ? item.proposal_id : item.id,
        kind: item.kind,
        title: item.title,
        rationale: item.rationale,
        payload: item.payload ?? {},
        confidence: item.score,
        status: item.status,
        priority: item.delivery_tier,
    };
}

export const RadarPanel: React.FC<RadarPanelProps> = ({ compact = false }) => {
    const { t } = useTranslation();
    const { tenantId, sessionKey, removeProactiveCard } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            removeProactiveCard: s.removeProactiveCard,
        })),
    );
    const [data, setData] = useState<RadarResponse | null>(null);
    const [loading, setLoading] = useState(false);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);
    const [expanded, setExpanded] = useState(!compact);

    const load = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        setErrorMsg(null);
        try {
            const res = await fetch('/api/personal/proactive/radar', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || err?.message || `HTTP ${res.status}`);
            }
            const payload = (await res.json()) as RadarResponse;
            setData({
                action_required: Array.isArray(payload.action_required) ? payload.action_required : [],
                resolved_by_aegis: Array.isArray(payload.resolved_by_aegis) ? payload.resolved_by_aegis : [],
                ambient_briefings: {
                    briefings: payload.ambient_briefings?.briefings ?? [],
                    open_loops: payload.ambient_briefings?.open_loops ?? [],
                    watching: payload.ambient_briefings?.watching ?? [],
                },
                standing_orders_summary: payload.standing_orders_summary ?? {
                    active_count: 0,
                    total_count: 0,
                    paused_count: 0,
                    paused_by_undo: false,
                    paused_orders: [],
                },
                settings: payload.settings,
                standing_orders: payload.standing_orders,
            });
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        if (tenantId && sessionKey) {
            void load();
        }
    }, [tenantId, sessionKey, load]);

    if (!tenantId || !sessionKey) return null;

    const actionRequired = data?.action_required ?? [];
    const resolved = data?.resolved_by_aegis ?? [];
    const summary = data?.standing_orders_summary;
    const ambientCount = data
        ? data.ambient_briefings.briefings.length +
          data.ambient_briefings.open_loops.length +
          data.ambient_briefings.watching.length
        : 0;
    const totalBadges = actionRequired.length + resolved.length + ambientCount;

    const handleResolved = (proposalId?: number | null) => {
        if (typeof proposalId === 'number') removeProactiveCard(proposalId);
        void load();
    };

    return (
        <div
            data-testid="radar-panel"
            className="rounded-xl border border-white/10 bg-black/40 backdrop-blur-md px-3 py-2 mb-2"
        >
            <button
                type="button"
                onClick={() => setExpanded((prev) => !prev)}
                className="w-full flex items-center justify-between gap-2 text-left"
            >
                <div className="flex items-center gap-2 min-w-0">
                    <Radar className="w-3.5 h-3.5 text-aegis-cyan shrink-0" />
                    <span className="text-xs font-medium text-white/90 truncate">
                        {t('radar_title')}
                    </span>
                    {summary && (
                        <span className="text-[10px] font-mono text-white/45 truncate">
                            {t('radar_standing_orders_active', { count: String(summary.active_count) })}
                        </span>
                    )}
                    {totalBadges > 0 && (
                        <span className="px-1.5 py-0.5 rounded-full bg-aegis-cyan/20 text-aegis-cyan text-[10px] font-mono">
                            {totalBadges}
                        </span>
                    )}
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                    {loading && <Loader2 className="w-3.5 h-3.5 animate-spin text-white/50" />}
                    <RefreshCw
                        className="w-3.5 h-3.5 text-white/50 hover:text-white"
                        onClick={(e) => {
                            e.stopPropagation();
                            void load();
                        }}
                    />
                </div>
            </button>

            {expanded && (
                <div className="mt-3 space-y-4">
                    {errorMsg && <p className="text-[11px] text-red-400">{errorMsg}</p>}
                    {summary?.paused_by_undo && (
                        <div className="rounded-lg border border-amber-500/30 bg-amber-500/10 px-2.5 py-2 text-[11px] text-amber-200">
                            {t('radar_paused_by_undo_notice', {
                                count: String(summary.paused_count),
                            })}
                        </div>
                    )}

                    <section className="space-y-2">
                        <h4 className="text-[11px] font-mono uppercase tracking-wider text-white/60">
                            {t('radar_section_action_required')}
                        </h4>
                        {actionRequired.length === 0 ? (
                            <p className="text-[11px] text-white/40">{t('radar_action_empty')}</p>
                        ) : (
                            actionRequired.map((item) =>
                                item.composite_plan && item.composite_plan.steps.length > 0 ? (
                                    <CompositeActionCard
                                        key={item.id}
                                        item={item}
                                        tenantId={tenantId}
                                        sessionKey={sessionKey}
                                        onResolved={handleResolved}
                                    />
                                ) : typeof item.proposal_id === 'number' ? (
                                    <ProactiveActionCard
                                        key={item.id}
                                        card={toProposal(item)}
                                        tenantId={tenantId}
                                        sessionKey={sessionKey}
                                        onResolved={(id) => handleResolved(id)}
                                    />
                                ) : (
                                    <div
                                        key={item.id}
                                        className="rounded-lg border border-white/10 bg-white/5 p-2.5 text-[11px] text-white/80"
                                    >
                                        {item.title}
                                    </div>
                                ),
                            )
                        )}
                    </section>

                    <section className="space-y-2">
                        <h4 className="text-[11px] font-mono uppercase tracking-wider text-white/60 flex items-center gap-1.5">
                            <Activity className="w-3 h-3 text-emerald-400" />
                            {t('radar_section_resolved')}
                        </h4>
                        <ResolvedByAegisList
                            items={resolved}
                            tenantId={tenantId}
                            sessionKey={sessionKey}
                            onUndone={() => void load()}
                        />
                    </section>

                    <section className="space-y-2">
                        <h4 className="text-[11px] font-mono uppercase tracking-wider text-white/60">
                            {t('radar_section_ambient')}
                        </h4>
                        {data && <AmbientRadarList data={data.ambient_briefings} />}
                    </section>
                </div>
            )}
        </div>
    );
};
