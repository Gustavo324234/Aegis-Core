import React, { useCallback, useEffect, useId, useState } from 'react';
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
    const contentId = useId();
    const { tenantId, sessionKey, removeProactiveCard } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            removeProactiveCard: s.removeProactiveCard,
        })),
    );
    const [data, setData] = useState<RadarResponse | null>(null);
    const [loading, setLoading] = useState(true);
    const [scanning, setScanning] = useState(false);
    const [scanInfo, setScanInfo] = useState<string | null>(null);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);
    const [expanded, setExpanded] = useState(!compact);
    const [showAllActions, setShowAllActions] = useState(false);
    const [dismissingAll, setDismissingAll] = useState(false);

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
    const showInitialLoading = loading && !data;
    const showSections = !showInitialLoading && !(errorMsg && !data);

    const handleScanNow = async () => {
        if (!tenantId || !sessionKey || scanning) return;
        setScanning(true);
        setScanInfo(null);
        setErrorMsg(null);
        try {
            const res = await fetch('/api/personal/proactive/scan', {
                method: 'POST',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                throw new Error(`HTTP ${res.status}`);
            }
            const payload = (await res.json()) as {
                signals_scanned?: number;
                opportunities_created?: number;
            };
            const sig = payload.signals_scanned ?? 0;
            const opp = payload.opportunities_created ?? 0;
            setScanInfo(`Escaneado: ${sig} señales · ${opp} oportunidades`);
            await load();
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setScanning(false);
        }
    };

    const handleResolved = (proposalId?: number | null) => {
        if (typeof proposalId === 'number') removeProactiveCard(proposalId);
        void load();
    };

    const dismissibleProposalIds = actionRequired
        .map((i) => (typeof i.proposal_id === 'number' ? i.proposal_id : null))
        .filter((id): id is number => id !== null);
    const visibleActions = showAllActions ? actionRequired : actionRequired.slice(0, 3);
    const hiddenActionsCount = Math.max(0, actionRequired.length - visibleActions.length);
    const hasAnyRadarContent = actionRequired.length > 0 || resolved.length > 0 || ambientCount > 0;

    const handleDismissAll = async () => {
        if (!tenantId || !sessionKey || dismissingAll || dismissibleProposalIds.length === 0) return;
        setDismissingAll(true);
        setErrorMsg(null);
        try {
            await Promise.allSettled(
                dismissibleProposalIds.map((pid) =>
                    fetch(`/api/personal/proactive/${pid}/dismiss`, {
                        method: 'POST',
                        headers: {
                            'x-citadel-tenant': tenantId,
                            'x-citadel-key': sessionKey,
                        },
                    }),
                ),
            );
            dismissibleProposalIds.forEach((pid) => removeProactiveCard(pid));
            await load();
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setDismissingAll(false);
        }
    };

    return (
        <div
            data-testid="radar-panel"
            aria-busy={loading}
            className="rounded-xl border border-white/10 bg-black/40 backdrop-blur-md px-3 py-2 mb-2"
        >
            <div className="flex items-center justify-between gap-2">
                <button
                    type="button"
                    onClick={() => setExpanded((prev) => !prev)}
                    aria-expanded={expanded}
                    aria-controls={contentId}
                    className="flex-1 min-w-0 flex items-center gap-2 text-left rounded-md"
                >
                    <Radar className="w-3.5 h-3.5 text-aegis-cyan shrink-0" aria-hidden="true" />
                    <span
                        className="text-xs font-medium text-white/90 truncate"
                        title={t('radar_title')}
                    >
                        {t('radar_title')}
                    </span>
                    {summary && (
                        <span
                            className="text-[10px] font-mono text-white/65 truncate"
                            title={t('radar_standing_orders_active', {
                                count: String(summary.active_count),
                            })}
                        >
                            {t('radar_standing_orders_active', { count: String(summary.active_count) })}
                        </span>
                    )}
                    {totalBadges > 0 && (
                        <span
                            className="px-1.5 py-0.5 rounded-full bg-aegis-cyan/20 text-aegis-cyan text-[10px] font-mono"
                            title={`${totalBadges}`}
                        >
                            {totalBadges}
                        </span>
                    )}
                </button>
                <div className="flex items-center gap-1.5 shrink-0">
                    {scanInfo && (
                        <span className="text-[10px] font-mono text-aegis-cyan/80 hidden sm:inline">
                            {scanInfo}
                        </span>
                    )}
                    <button
                        type="button"
                        onClick={() => void handleScanNow()}
                        disabled={scanning || loading}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border border-aegis-cyan/30 bg-aegis-cyan/10 text-[10px] font-mono text-aegis-cyan hover:bg-aegis-cyan/20 disabled:opacity-50"
                        title="Escanear señales locales ahora"
                    >
                        {scanning ? (
                            <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                        ) : (
                            <Radar className="w-3 h-3" aria-hidden="true" />
                        )}
                        Escanear ahora
                    </button>
                    <button
                        type="button"
                        onClick={() => void load()}
                        disabled={loading}
                        aria-label={t('radar_refresh')}
                        title={t('radar_refresh')}
                        className="p-1 rounded-md text-white/65 hover:text-white disabled:opacity-50"
                    >
                        <RefreshCw
                            className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`}
                            aria-hidden="true"
                        />
                    </button>
                </div>
            </div>

            {expanded && (
                <div id={contentId} className="mt-3 space-y-4">
                    {errorMsg && (
                        <div
                            role="alert"
                            className="flex items-center justify-between gap-2 rounded-lg border border-red-500/30 bg-red-500/10 px-2.5 py-2 text-[11px] text-red-200"
                        >
                            <span>
                                <strong className="font-medium">
                                    {t('radar_error_title')}:
                                </strong>{' '}
                                {errorMsg}
                            </span>
                            <button
                                type="button"
                                onClick={() => void load()}
                                disabled={loading}
                                className="shrink-0 rounded-md border border-red-400/40 px-2 py-0.5 text-[10px] font-medium text-red-100 hover:bg-red-500/20 disabled:opacity-50"
                            >
                                {t('radar_retry')}
                            </button>
                        </div>
                    )}
                    {showInitialLoading && (
                        <p
                            role="status"
                            className="flex items-center gap-1.5 text-[11px] text-white/70"
                        >
                            <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                            {t('radar_loading')}
                        </p>
                    )}
                    {summary?.paused_by_undo && (
                        <div className="rounded-lg border border-amber-500/30 bg-amber-500/10 px-2.5 py-2 text-[11px] text-amber-200">
                            {t('radar_paused_by_undo_notice', {
                                count: String(summary.paused_count),
                            })}
                        </div>
                    )}

                    {showSections && (
                        <>
                            {!hasAnyRadarContent ? (
                                <p className="text-[11px] text-white/50 py-1">
                                    Todo al día · sin alertas ni decisiones pendientes.
                                </p>
                            ) : (
                                <>
                                    {actionRequired.length > 0 && (
                                        <section className="space-y-2">
                                            <div className="flex items-center justify-between gap-2">
                                                <h4 className="text-[11px] font-mono uppercase tracking-wider text-white/70">
                                                    {t('radar_section_action_required')}
                                                </h4>
                                                {dismissibleProposalIds.length > 1 && (
                                                    <button
                                                        type="button"
                                                        disabled={dismissingAll}
                                                        onClick={() => void handleDismissAll()}
                                                        className="text-[10px] font-mono text-white/55 hover:text-red-300 transition-colors disabled:opacity-50"
                                                    >
                                                        {dismissingAll ? 'Descartando...' : 'Descartar todo'}
                                                    </button>
                                                )}
                                            </div>
                                            {visibleActions.map((item) =>
                                                item.composite_plan &&
                                                item.composite_plan.steps.length > 0 ? (
                                                    <CompositeActionCard
                                                        key={item.id}
                                                        item={item}
                                                        tenantId={tenantId}
                                                        sessionKey={sessionKey}
                                                        onResolved={handleResolved}
                                                        compactByDefault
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
                                            )}
                                            {actionRequired.length > 3 && (
                                                <button
                                                    type="button"
                                                    onClick={() => setShowAllActions((prev) => !prev)}
                                                    className="text-[11px] font-mono text-aegis-cyan/80 hover:text-aegis-cyan transition-colors"
                                                >
                                                    {showAllActions ? 'Mostrar menos' : `Ver ${hiddenActionsCount} más`}
                                                </button>
                                            )}
                                        </section>
                                    )}

                                    {resolved.length > 0 && (
                                        <section className="space-y-2">
                                            <h4 className="text-[11px] font-mono uppercase tracking-wider text-white/70 flex items-center gap-1.5">
                                                <Activity
                                                    className="w-3 h-3 text-emerald-400"
                                                    aria-hidden="true"
                                                />
                                                {t('radar_section_resolved')}
                                            </h4>
                                            <ResolvedByAegisList
                                                items={resolved}
                                                tenantId={tenantId}
                                                sessionKey={sessionKey}
                                                onUndone={() => void load()}
                                            />
                                        </section>
                                    )}

                                    {ambientCount > 0 && (
                                        <section className="space-y-2">
                                            <h4 className="text-[11px] font-mono uppercase tracking-wider text-white/70">
                                                {t('radar_section_ambient')}
                                            </h4>
                                            {data && <AmbientRadarList data={data.ambient_briefings} />}
                                        </section>
                                    )}
                                </>
                            )}
                        </>
                    )}
                </div>
            )}
        </div>
    );
};
