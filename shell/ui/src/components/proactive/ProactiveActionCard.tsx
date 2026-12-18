import React, { useState } from 'react';
import {
    MessageCircle,
    Send,
    Calendar,
    Wallet,
    Clock,
    Globe,
    Check,
    X,
    Loader2,
    Sparkles,
} from 'lucide-react';
import type { ProactiveProposal } from '../../store/types';
import { useTranslation } from '../../i18n';

interface ProactiveActionCardProps {
    card: ProactiveProposal;
    tenantId: string;
    sessionKey: string;
    onResolved: (id: number) => void;
}

function getKindMeta(kind: string, t: (key: string) => string) {
    switch (kind) {
        case 'send_whatsapp':
            return {
                icon: <MessageCircle className="w-4 h-4 text-emerald-400 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_send_now'),
                accent: 'border-emerald-500/25 bg-emerald-500/5',
            };
        case 'send_telegram':
            return {
                icon: <Send className="w-4 h-4 text-sky-400 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_send_now'),
                accent: 'border-sky-500/25 bg-sky-500/5',
            };
        case 'create_calendar_event':
        case 'calendar_conflict':
            return {
                icon: <Calendar className="w-4 h-4 text-indigo-400 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_schedule'),
                accent: 'border-indigo-500/25 bg-indigo-500/5',
            };
        case 'log_expense':
            return {
                icon: <Wallet className="w-4 h-4 text-amber-400 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_approve'),
                accent: 'border-amber-500/25 bg-amber-500/5',
            };
        case 'create_reminder':
        case 'reschedule_reminder':
            return {
                icon: <Clock className="w-4 h-4 text-purple-400 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_approve'),
                accent: 'border-purple-500/25 bg-purple-500/5',
            };
        case 'web_action':
        case 'web_watcher_change':
            return {
                icon: <Globe className="w-4 h-4 text-cyan-400 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_approve'),
                accent: 'border-cyan-500/25 bg-cyan-500/5',
            };
        default:
            return {
                icon: <Sparkles className="w-4 h-4 text-white/70 shrink-0" aria-hidden="true" />,
                primaryLabel: t('proactive_approve'),
                accent: 'border-white/15 bg-white/5',
            };
    }
}

function renderPayloadPreview(card: ProactiveProposal): string | null {
    const p = card.payload || {};
    if (card.kind === 'send_whatsapp' || card.kind === 'send_telegram') {
        const to = String(p.to_jid || p.to || p.recipient || '').trim();
        const text = String(p.text || p.message || p.body || '').trim();
        if (to || text) return [to ? `→ ${to}` : '', text].filter(Boolean).join(': ');
    }
    if (card.kind === 'log_expense') {
        const amount = p.amount != null ? `$${p.amount}` : '';
        const desc = String(p.description || '').trim();
        const cat = String(p.category || '').trim();
        return [amount, desc, cat ? `(${cat})` : ''].filter(Boolean).join(' ');
    }
    if (card.kind === 'create_calendar_event' || card.kind === 'create_reminder' || card.kind === 'reschedule_reminder') {
        const when = String(p.start || p.start_at || p.remind_at || p.when || '').trim();
        const desc = String(p.summary || p.description || '').trim();
        if (when || desc) return [when, desc].filter(Boolean).join(' · ');
    }
    return null;
}

export const ProactiveActionCard: React.FC<ProactiveActionCardProps> = ({
    card,
    tenantId,
    sessionKey,
    onResolved,
}) => {
    const { t } = useTranslation();
    const [busyAction, setBusyAction] = useState<'approve' | 'snooze' | 'dismiss' | null>(null);
    const [doneFeedback, setDoneFeedback] = useState<string | null>(null);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    const meta = getKindMeta(card.kind, t);
    const preview = renderPayloadPreview(card);

    const callAction = async (action: 'approve' | 'snooze' | 'dismiss') => {
        if (busyAction || doneFeedback) return;
        setBusyAction(action);
        setErrorMsg(null);
        try {
            const url = `/api/personal/proactive/${card.id}/${action}`;
            const res = await fetch(url, {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: action === 'snooze' ? JSON.stringify({ minutes: 60 }) : undefined,
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || err?.message || `HTTP ${res.status}`);
            }
            setDoneFeedback(
                action === 'approve'
                    ? `✅ ${t('proactive_done')}`
                    : action === 'snooze'
                      ? `⏰ ${t('proactive_snoozed')}`
                      : `❌ ${t('proactive_dismissed')}`,
            );
            setTimeout(() => onResolved(card.id), 350);
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setBusyAction(null);
        }
    };

    return (
        <div
            data-testid={`proactive-card-${card.id}`}
            aria-busy={busyAction !== null}
            className={`rounded-xl border p-3 transition-all ${meta.accent}`}
        >
            <div className="flex items-start justify-between gap-2">
                <div className="flex items-start gap-2.5 min-w-0">
                    <div className="mt-0.5">{meta.icon}</div>
                    <div className="min-w-0">
                        <div className="text-xs font-medium text-white truncate" title={card.title}>
                            {card.title}
                        </div>
                        {card.rationale && (
                            <p
                                className="text-[11px] text-white/70 mt-0.5 line-clamp-2"
                                title={card.rationale}
                            >
                                {card.rationale}
                            </p>
                        )}
                        {preview && (
                            <p className="text-[11px] font-mono text-white/75 mt-1 bg-black/30 rounded px-2 py-1 break-words">
                                {preview}
                            </p>
                        )}
                        {errorMsg && (
                            <p role="alert" className="text-[11px] text-red-300 mt-1">
                                {errorMsg}
                            </p>
                        )}
                    </div>
                </div>
            </div>

            <div className="flex flex-wrap items-center gap-1.5 mt-2.5">
                {doneFeedback ? (
                    <span
                        role="status"
                        aria-live="polite"
                        className="text-[11px] font-medium text-emerald-300"
                    >
                        {doneFeedback}
                    </span>
                ) : (
                    <>
                        <button
                            type="button"
                            disabled={busyAction !== null}
                            aria-busy={busyAction === 'approve'}
                            onClick={() => callAction('approve')}
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-500/30 text-emerald-200 text-[11px] font-medium transition-colors disabled:opacity-60"
                        >
                            {busyAction === 'approve' ? (
                                <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                            ) : (
                                <Check className="w-3 h-3" aria-hidden="true" />
                            )}
                            {meta.primaryLabel}
                        </button>
                        <button
                            type="button"
                            disabled={busyAction !== null}
                            aria-busy={busyAction === 'snooze'}
                            onClick={() => callAction('snooze')}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-white/75 text-[11px] transition-colors disabled:opacity-60"
                        >
                            {busyAction === 'snooze' ? (
                                <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                            ) : (
                                <Clock className="w-3 h-3" aria-hidden="true" />
                            )}
                            {t('proactive_snooze_1h')}
                        </button>
                        <button
                            type="button"
                            disabled={busyAction !== null}
                            aria-busy={busyAction === 'dismiss'}
                            onClick={() => callAction('dismiss')}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-white/5 hover:bg-red-500/15 border border-white/10 hover:border-red-500/30 text-white/70 hover:text-red-300 text-[11px] transition-colors disabled:opacity-60"
                        >
                            {busyAction === 'dismiss' ? (
                                <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                            ) : (
                                <X className="w-3 h-3" aria-hidden="true" />
                            )}
                            {t('proactive_dismiss')}
                        </button>
                    </>
                )}
            </div>
        </div>
    );
};
