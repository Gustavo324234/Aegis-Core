import React, { useCallback, useEffect, useState } from 'react';
import { Loader2, Plus, ShieldCheck, Trash2 } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import type { RadarStandingOrder } from './radarTypes';

interface StandingOrdersPanelProps {
    onChanged?: () => void;
}

interface OrderTemplate {
    nameKey: string;
    triggerKinds: string;
    trigger_kind: string;
    conditions: Record<string, unknown>;
}

const TEMPLATES: OrderTemplate[] = [
    {
        nameKey: 'radar_template_expenses_name',
        triggerKinds: 'log_expense',
        trigger_kind: 'log_expense',
        conditions: { max_amount: 5000 },
    },
    {
        nameKey: 'radar_template_briefing_name',
        triggerKinds: 'pre_meeting_prep',
        trigger_kind: 'pre_meeting_prep',
        conditions: { minutes_before: 30 },
    },
];

const TRIGGER_LABEL_KEYS: Record<string, string> = {
    log_expense: 'radar_trigger_log_expense',
    create_reminder: 'radar_trigger_create_reminder',
    reschedule_reminder: 'radar_trigger_reschedule_reminder',
    track_open_loop: 'radar_trigger_track_open_loop',
    pre_meeting_prep: 'radar_trigger_pre_meeting_prep',
    vip_quiet_hours_override: 'radar_trigger_vip_override',
};

export const StandingOrdersPanel: React.FC<StandingOrdersPanelProps> = ({ onChanged }) => {
    const { t } = useTranslation();
    const { tenantId, sessionKey } = useAegisStore(
        useShallow((s) => ({ tenantId: s.tenantId, sessionKey: s.sessionKey })),
    );
    const [orders, setOrders] = useState<RadarStandingOrder[]>([]);
    const [loading, setLoading] = useState(false);
    const [busyId, setBusyId] = useState<number | string | null>(null);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    const headers = useCallback(
        () => ({
            'Content-Type': 'application/json',
            'x-citadel-tenant': tenantId || '',
            'x-citadel-key': sessionKey || '',
        }),
        [tenantId, sessionKey],
    );

    const load = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        try {
            const res = await fetch('/api/personal/proactive/standing-orders', {
                headers: headers(),
            });
            if (!res.ok) {
                throw new Error(`HTTP ${res.status}`);
            }
            const data = await res.json();
            setOrders(Array.isArray(data.standing_orders) ? data.standing_orders : []);
            setErrorMsg(null);
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey, headers]);

    useEffect(() => {
        void load();
    }, [load]);

    const createFromTemplate = async (template: OrderTemplate) => {
        if (!tenantId || !sessionKey || busyId !== null) return;
        setBusyId(template.trigger_kind);
        setErrorMsg(null);
        try {
            const res = await fetch('/api/personal/proactive/standing-orders', {
                method: 'POST',
                headers: headers(),
                body: JSON.stringify({
                    name: t(template.nameKey),
                    trigger_kind: template.trigger_kind,
                    conditions: template.conditions,
                    mode: 'auto_execute_with_undo',
                    enabled: true,
                }),
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || err?.message || `HTTP ${res.status}`);
            }
            await load();
            onChanged?.();
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setBusyId(null);
        }
    };

    const toggleOrder = async (order: RadarStandingOrder) => {
        if (busyId !== null) return;
        setBusyId(order.id);
        setErrorMsg(null);
        try {
            const res = await fetch(`/api/personal/proactive/standing-orders/${order.id}`, {
                method: 'PUT',
                headers: headers(),
                body: JSON.stringify({ enabled: !order.enabled }),
            });
            if (!res.ok) throw new Error(`HTTP ${res.status}`);
            await load();
            onChanged?.();
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setBusyId(null);
        }
    };

    const deleteOrder = async (order: RadarStandingOrder) => {
        if (busyId !== null) return;
        setBusyId(order.id);
        setErrorMsg(null);
        try {
            const res = await fetch(`/api/personal/proactive/standing-orders/${order.id}`, {
                method: 'DELETE',
                headers: headers(),
            });
            if (!res.ok) throw new Error(`HTTP ${res.status}`);
            setOrders((prev) => prev.filter((o) => o.id !== order.id));
            onChanged?.();
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setBusyId(null);
        }
    };

    return (
        <div className="space-y-3" aria-busy={loading || busyId !== null}>
            <div className="flex items-center gap-1.5 text-xs font-medium text-white/80">
                <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" aria-hidden="true" />
                {t('radar_standing_orders_title')}
            </div>

            <div className="flex flex-wrap gap-2">
                {TEMPLATES.map((template) => (
                    <button
                        key={template.trigger_kind}
                        type="button"
                        disabled={busyId !== null}
                        aria-busy={busyId === template.trigger_kind}
                        onClick={() => void createFromTemplate(template)}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-emerald-500/10 hover:bg-emerald-500/20 border border-emerald-500/30 text-[11px] text-emerald-200 disabled:opacity-60"
                    >
                        {busyId === template.trigger_kind ? (
                            <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                        ) : (
                            <Plus className="w-3 h-3" aria-hidden="true" />
                        )}
                        {t(template.nameKey)}
                    </button>
                ))}
            </div>

            {loading && orders.length === 0 ? (
                <p role="status" className="flex items-center gap-1.5 text-[11px] text-white/70">
                    <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                    {t('radar_standing_orders_loading')}
                </p>
            ) : orders.length === 0 ? (
                !errorMsg && (
                    <p className="text-[11px] text-white/65">
                        {t('radar_standing_orders_empty')}
                    </p>
                )
            ) : (
                <div className="space-y-2">
                    {orders.map((order) => (
                        <div
                            key={order.id}
                            data-testid={`standing-order-${order.id}`}
                            className="rounded-lg border border-white/10 bg-black/30 px-2.5 py-2 flex items-center justify-between gap-2"
                        >
                            <div className="min-w-0">
                                <div
                                    className="text-[11px] text-white/85 truncate"
                                    title={order.name}
                                >
                                    {order.name}
                                </div>
                                <div className="text-[10px] font-mono text-white/65 mt-0.5">
                                    {t(TRIGGER_LABEL_KEYS[order.trigger_kind] || order.trigger_kind)}
                                    {order.paused_reason ? ` · ${t('radar_order_paused')}` : ''}
                                </div>
                            </div>
                            <div className="flex items-center gap-1.5 shrink-0">
                                <button
                                    type="button"
                                    role="switch"
                                    aria-checked={order.enabled}
                                    aria-label={`${t('radar_order_toggle')} ${order.name}`}
                                    aria-busy={busyId === order.id}
                                    disabled={busyId !== null}
                                    onClick={() => void toggleOrder(order)}
                                    className={`px-2 py-1 rounded-lg text-[10px] font-medium border transition-colors disabled:opacity-60 ${
                                        order.enabled
                                            ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-200'
                                            : 'bg-white/5 border-white/15 text-white/70'
                                    }`}
                                >
                                    {order.enabled ? t('proactive_enabled') : t('proactive_disabled')}
                                </button>
                                <button
                                    type="button"
                                    aria-label={`${t('radar_order_delete')} ${order.name}`}
                                    title={`${t('radar_order_delete')} ${order.name}`}
                                    disabled={busyId !== null}
                                    onClick={() => void deleteOrder(order)}
                                    className="p-1 rounded-lg text-white/65 hover:text-red-300 hover:bg-red-500/10 transition-colors disabled:opacity-60"
                                >
                                    <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
                                </button>
                            </div>
                        </div>
                    ))}
                </div>
            )}
            {errorMsg && (
                <p role="alert" className="text-[11px] text-red-300">
                    {errorMsg}
                </p>
            )}
        </div>
    );
};
