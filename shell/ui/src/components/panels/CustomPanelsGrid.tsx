import React, { useCallback, useEffect, useState } from 'react';
import {
    CheckSquare,
    Clock,
    Globe,
    RefreshCw,
    Sparkles,
    Square,
    Trash2,
    TrendingUp,
} from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';

export type DeclarativeBlock =
    | {
          type: 'kpi_stat';
          label?: string;
          source: string;
          value?: number;
          unit?: string;
      }
    | {
          type: 'budget_progress';
          label?: string;
          category?: string;
          limit_amount: number;
          spent_amount?: number;
      }
    | {
          type: 'watcher_status_list';
          label?: string;
          watchers?: Array<{
              id: number;
              name: string;
              url: string;
              status: string;
              last_summary?: string | null;
          }>;
      }
    | {
          type: 'upcoming_agenda';
          label?: string;
          items?: Array<{
              id: number;
              description: string;
              remind_at: string;
          }>;
      }
    | {
          type: 'checklist';
          label?: string;
          items: Array<{ id: string; label: string; done: boolean }>;
      };

export interface CustomDashboardPanel {
    id: number;
    title: string;
    icon: string;
    spec: {
        blocks: DeclarativeBlock[];
    };
}

export const CustomPanelsGrid: React.FC = () => {
    const { t } = useTranslation();
    const { tenantId, sessionKey } = useAegisStore(
        useShallow((s) => ({ tenantId: s.tenantId, sessionKey: s.sessionKey })),
    );
    const [panels, setPanels] = useState<CustomDashboardPanel[]>([]);
    const [loading, setLoading] = useState(false);

    const fetchPanels = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        try {
            const res = await fetch('/api/personal/panels', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (res.ok) {
                const data = await res.json();
                setPanels(Array.isArray(data.panels) ? (data.panels as CustomDashboardPanel[]) : []);
            }
        } catch {
            // Silent
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        void fetchPanels();
    }, [fetchPanels]);

    const deletePanel = async (id: number) => {
        if (!tenantId || !sessionKey) return;
        const res = await fetch(`/api/personal/panels/${id}`, {
            method: 'DELETE',
            headers: {
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
        });
        if (res.ok) {
            setPanels((prev) => prev.filter((p) => p.id !== id));
        }
    };

    const toggleChecklist = async (panelId: number, itemId: string, nextDone: boolean) => {
        if (!tenantId || !sessionKey) return;
        await fetch(`/api/personal/panels/${panelId}/checklist`, {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
            body: JSON.stringify({ item_id: itemId, done: nextDone }),
        }).catch(() => {});
        void fetchPanels();
    };

    if (panels.length === 0) return null;

    return (
        <section data-testid="custom-panels-grid" className="space-y-3">
            <div className="flex items-center justify-between">
                <h2 className="text-xs font-mono uppercase tracking-wider text-white/60 flex items-center gap-2">
                    <Sparkles className="w-3.5 h-3.5 text-aegis-cyan" />
                    {t('custom_panels_title')}
                </h2>
                <button
                    type="button"
                    onClick={() => void fetchPanels()}
                    disabled={loading}
                    className="inline-flex items-center gap-1 text-[11px] font-mono text-white/55 hover:text-aegis-cyan"
                >
                    <RefreshCw className={`w-3 h-3 ${loading ? 'animate-spin' : ''}`} />
                    {t('custom_panels_refresh')}
                </button>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                {panels.map((panel) => (
                    <div
                        key={panel.id}
                        className="glass rounded-2xl border border-white/10 p-4 space-y-3 bg-black/40"
                    >
                        <div className="flex items-center justify-between gap-2">
                            <div className="flex items-center gap-2 min-w-0">
                                <Sparkles className="w-4 h-4 text-aegis-cyan shrink-0" />
                                <h3 className="text-sm font-semibold text-white truncate">
                                    {panel.title}
                                </h3>
                            </div>
                            <button
                                type="button"
                                onClick={() => void deletePanel(panel.id)}
                                className="p-1 rounded text-white/35 hover:text-red-400"
                                title={t('custom_panels_delete')}
                            >
                                <Trash2 className="w-3.5 h-3.5" />
                            </button>
                        </div>

                        <div className="space-y-2.5">
                            {(panel.spec?.blocks || []).map((block, idx) => {
                                if (block.type === 'kpi_stat') {
                                    return (
                                        <div
                                            key={idx}
                                            className="rounded-xl bg-white/[0.04] border border-white/10 px-3 py-2 flex items-center justify-between"
                                        >
                                            <span className="text-xs text-white/70 flex items-center gap-1.5">
                                                <TrendingUp className="w-3.5 h-3.5 text-aegis-cyan" />
                                                {block.label || block.source}
                                            </span>
                                            <span className="text-sm font-mono font-bold text-white">
                                                {block.unit ? `${block.unit} ` : ''}
                                                {Number(block.value ?? 0).toLocaleString('es-AR')}
                                            </span>
                                        </div>
                                    );
                                }

                                if (block.type === 'budget_progress') {
                                    const spent = Number(block.spent_amount ?? 0);
                                    const limit = Math.max(1, Number(block.limit_amount ?? 1));
                                    const pct = Math.min(100, Math.round((spent / limit) * 100));
                                    const barColor =
                                        pct >= 100
                                            ? 'bg-red-500'
                                            : pct >= 80
                                              ? 'bg-amber-400'
                                              : 'bg-emerald-400';
                                    return (
                                        <div key={idx} className="space-y-1">
                                            <div className="flex items-center justify-between text-xs">
                                                <span className="text-white/75">
                                                    {block.label || block.category || 'Presupuesto'}
                                                </span>
                                                <span className="font-mono text-white/85">
                                                    ${spent.toLocaleString('es-AR')} / $
                                                    {limit.toLocaleString('es-AR')} ({pct}%{' '}
                                                    {t('custom_panels_budget_used')})
                                                </span>
                                            </div>
                                            <div className="h-2 rounded-full bg-white/10 overflow-hidden">
                                                <div
                                                    className={`h-full transition-all ${barColor}`}
                                                    style={{ width: `${pct}%` }}
                                                />
                                            </div>
                                        </div>
                                    );
                                }

                                if (block.type === 'watcher_status_list') {
                                    const watchers = block.watchers || [];
                                    return (
                                        <div key={idx} className="space-y-1.5">
                                            {block.label && (
                                                <div className="text-[11px] text-white/55">
                                                    {block.label}
                                                </div>
                                            )}
                                            {watchers.map((w) => (
                                                <div
                                                    key={w.id}
                                                    className="flex items-center justify-between gap-2 text-xs bg-white/[0.03] rounded-lg px-2.5 py-1.5"
                                                >
                                                    <span className="flex items-center gap-1.5 text-white/80 truncate">
                                                        <Globe className="w-3 h-3 text-cyan-400 shrink-0" />
                                                        <span className="truncate">{w.name}</span>
                                                    </span>
                                                    <span className="text-[10px] font-mono text-emerald-300 shrink-0">
                                                        {w.status}
                                                    </span>
                                                </div>
                                            ))}
                                        </div>
                                    );
                                }

                                if (block.type === 'upcoming_agenda') {
                                    const items = block.items || [];
                                    return (
                                        <div key={idx} className="space-y-1">
                                            {block.label && (
                                                <div className="text-[11px] text-white/55">
                                                    {block.label}
                                                </div>
                                            )}
                                            {items.map((it) => (
                                                <div
                                                    key={it.id}
                                                    className="flex items-center gap-2 text-xs text-white/75"
                                                >
                                                    <Clock className="w-3 h-3 text-purple-400 shrink-0" />
                                                    <span className="font-mono text-white/50 shrink-0">
                                                        {it.remind_at}
                                                    </span>
                                                    <span className="truncate">{it.description}</span>
                                                </div>
                                            ))}
                                        </div>
                                    );
                                }

                                if (block.type === 'checklist') {
                                    return (
                                        <div key={idx} className="space-y-1.5">
                                            {block.label && (
                                                <div className="text-[11px] text-white/55">
                                                    {block.label}
                                                </div>
                                            )}
                                            {(block.items || []).map((item) => (
                                                <button
                                                    key={item.id}
                                                    type="button"
                                                    onClick={() =>
                                                        void toggleChecklist(
                                                            panel.id,
                                                            item.id,
                                                            !item.done,
                                                        )
                                                    }
                                                    className="w-full flex items-center gap-2 text-left text-xs text-white/80 hover:text-white"
                                                >
                                                    {item.done ? (
                                                        <CheckSquare className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                                                    ) : (
                                                        <Square className="w-3.5 h-3.5 text-white/40 shrink-0" />
                                                    )}
                                                    <span
                                                        className={
                                                            item.done
                                                                ? 'line-through text-white/45'
                                                                : ''
                                                        }
                                                    >
                                                        {item.label}
                                                    </span>
                                                </button>
                                            ))}
                                        </div>
                                    );
                                }

                                return null;
                            })}
                        </div>
                    </div>
                ))}
            </div>
        </section>
    );
};
