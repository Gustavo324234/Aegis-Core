import React, { useState } from 'react';
import { CheckCircle2, Loader2, RotateCcw } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { RadarResolvedItem } from './radarTypes';

interface ResolvedByAegisListProps {
    items: RadarResolvedItem[];
    tenantId: string;
    sessionKey: string;
    onUndone: (id: number) => void;
}

export const ResolvedByAegisList: React.FC<ResolvedByAegisListProps> = ({
    items,
    tenantId,
    sessionKey,
    onUndone,
}) => {
    const { t } = useTranslation();
    const [busyId, setBusyId] = useState<number | null>(null);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    const undo = async (item: RadarResolvedItem) => {
        if (typeof item.undo_id !== 'number' || busyId !== null) return;
        setBusyId(item.id);
        setErrorMsg(null);
        try {
            const res = await fetch(`/api/personal/proactive/undo/${item.undo_id}`, {
                method: 'POST',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || err?.message || `HTTP ${res.status}`);
            }
            onUndone(item.id);
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setBusyId(null);
        }
    };

    if (items.length === 0) {
        return (
            <p className="text-[11px] text-white/65 text-center py-3">
                {t('radar_resolved_empty')}
            </p>
        );
    }

    return (
        <div className="space-y-2" aria-busy={busyId !== null}>
            {items.map((item) => {
                const canUndo = typeof item.undo_id === 'number' && item.undo_status === 'available';
                return (
                    <div
                        key={item.id}
                        data-testid={`resolved-item-${item.id}`}
                        className="rounded-lg border border-white/10 bg-white/5 px-2.5 py-2 flex items-center justify-between gap-2"
                    >
                        <div className="min-w-0">
                            <div
                                className="text-[11px] text-white/85 truncate"
                                title={item.title}
                            >
                                {item.title}
                            </div>
                            <div className="text-[10px] font-mono text-white/65 uppercase mt-0.5">
                                {item.kind}
                                {item.updated_at ? ` · ${item.updated_at}` : ''}
                            </div>
                        </div>
                        {canUndo ? (
                            <button
                                type="button"
                                data-testid={`undo-btn-${item.id}`}
                                aria-label={`${t('radar_undo')} ${item.title}`}
                                aria-busy={busyId === item.id}
                                disabled={busyId !== null}
                                onClick={() => void undo(item)}
                                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/30 text-amber-200 text-[11px] font-medium shrink-0 disabled:opacity-60"
                            >
                                {busyId === item.id ? (
                                    <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                                ) : (
                                    <RotateCcw className="w-3 h-3" aria-hidden="true" />
                                )}
                                {t('radar_undo')}
                            </button>
                        ) : (
                            <span className="inline-flex items-center gap-1 text-[10px] font-mono text-white/65 shrink-0">
                                <CheckCircle2 className="w-3 h-3" aria-hidden="true" />
                                {item.undo_status === 'undone'
                                    ? t('radar_undone')
                                    : item.undo_status === 'expired'
                                      ? t('radar_undo_expired')
                                      : t('radar_done')}
                            </span>
                        )}
                    </div>
                );
            })}
            {errorMsg && (
                <p role="alert" className="text-[11px] text-red-300">
                    {errorMsg}
                </p>
            )}
        </div>
    );
};
