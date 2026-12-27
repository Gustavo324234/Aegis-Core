import React, { useEffect, useMemo, useState } from 'react';
import { Check, Clock, Loader2, Sparkles, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import {
    flattenStepPayload,
    isRadarItemExpired,
    stepTextKey,
    stepTimeKey,
    type CompositeStep,
    type RadarActionItem,
} from './radarTypes';

interface CompositeActionCardProps {
    item: RadarActionItem;
    tenantId: string;
    sessionKey: string;
    onResolved: (proposalId?: number | null) => void;
    compactByDefault?: boolean;
}

function humanizeStepKind(raw: string): string {
    switch (raw) {
        case 'reschedule_calendar_event':
            return 'Reprogramar evento en agenda';
        case 'send_whatsapp':
            return 'Enviar mensaje por WhatsApp';
        case 'log_expense':
            return 'Registrar gasto';
        case 'create_reminder':
            return 'Crear recordatorio';
        case 'reschedule_reminder':
        case 'reminder_reschedule':
            return 'Reprogramar recordatorio';
        case 'track_open_loop':
            return 'Registrar seguimiento';
        case 'prepare_briefing':
            return 'Preparar resumen';
        default:
            return raw;
    }
}

function cleanPreviewText(text?: string): string {
    if (!text) return '';
    if (text.trim().toLowerCase().startsWith('seguimiento anticipatorio:')) {
        return 'Reprogramación sugerida';
    }
    return text.trim();
}

interface StepEdit {
    text?: string;
    time?: string;
}

function formatExpiry(expiresAt?: string | null): string {
    if (!expiresAt) return '';
    const normalized = expiresAt.includes('T') ? expiresAt : `${expiresAt.replace(' ', 'T')}Z`;
    const parsed = Date.parse(normalized);
    if (!Number.isFinite(parsed)) return expiresAt;
    return new Date(parsed).toLocaleString();
}

export const CompositeActionCard: React.FC<CompositeActionCardProps> = ({
    item,
    tenantId,
    sessionKey,
    onResolved,
    compactByDefault = false,
}) => {
    const { t } = useTranslation();
    const steps: CompositeStep[] = useMemo(
        () => item.composite_plan?.steps ?? [],
        [item.composite_plan],
    );
    const [now, setNow] = useState(() => Date.now());
    const [isEditing, setIsEditing] = useState(!compactByDefault);
    const [edits, setEdits] = useState<Record<number, StepEdit>>(() => {
        const initial: Record<number, StepEdit> = {};
        steps.forEach((step, index) => {
            const payload = flattenStepPayload(step);
            const textKey = stepTextKey(step);
            const timeKey = stepTimeKey(step);
            initial[index] = {
                text: textKey && typeof payload[textKey] === 'string' ? String(payload[textKey]) : undefined,
                time: timeKey && typeof payload[timeKey] === 'string' ? String(payload[timeKey]) : undefined,
            };
        });
        return initial;
    });
    const [busyAction, setBusyAction] = useState<'approve' | 'dismiss' | null>(null);
    const [doneFeedback, setDoneFeedback] = useState<string | null>(null);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    useEffect(() => {
        const timer = window.setInterval(() => setNow(Date.now()), 30_000);
        return () => window.clearInterval(timer);
    }, []);

    const expired = isRadarItemExpired(item, now);
    const proposalId = typeof item.proposal_id === 'number' ? item.proposal_id : null;
    const canExecute = !expired && proposalId !== null && busyAction === null && !doneFeedback;

    const updateEdit = (index: number, field: 'text' | 'time', value: string) => {
        setEdits((prev) => ({ ...prev, [index]: { ...prev[index], [field]: value } }));
    };

    const buildOverridePayload = () => {
        const overrides = steps.map((step, index) => {
            const patch: Record<string, unknown> = {};
            const textKey = stepTextKey(step);
            const timeKey = stepTimeKey(step);
            const edit = edits[index] ?? {};
            if (textKey && typeof edit.text === 'string') patch[textKey] = edit.text;
            if (timeKey && typeof edit.time === 'string') patch[timeKey] = edit.time;
            return { index, payload: patch };
        });
        return { steps: overrides };
    };

    const callAction = async (action: 'approve' | 'dismiss') => {
        if (!canExecute || proposalId === null) return;
        setBusyAction(action);
        setErrorMsg(null);
        try {
            const url =
                action === 'approve'
                    ? `/api/personal/proactive/${proposalId}/approve`
                    : `/api/personal/proactive/${proposalId}/dismiss`;
            const res = await fetch(url, {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body:
                    action === 'approve'
                        ? JSON.stringify({ override_payload: buildOverridePayload() })
                        : undefined,
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || err?.message || `HTTP ${res.status}`);
            }
            setDoneFeedback(action === 'approve' ? `✅ ${t('radar_plan_executed')}` : `❌ ${t('proactive_dismissed')}`);
            window.setTimeout(() => onResolved(proposalId), 350);
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setBusyAction(null);
        }
    };

    return (
        <div
            data-testid={`composite-card-${item.id}`}
            aria-busy={busyAction !== null}
            className="rounded-xl border border-indigo-500/25 bg-indigo-500/5 p-3 space-y-2"
        >
            <div className="flex items-start gap-2.5">
                <Sparkles
                    className="w-4 h-4 text-indigo-300 shrink-0 mt-0.5"
                    aria-hidden="true"
                />
                <div className="min-w-0 flex-1">
                    <div className="text-xs font-medium text-white" title={item.title}>
                        {item.title}
                    </div>
                    {item.rationale && (
                        <p className="text-[11px] text-white/70 mt-0.5">{item.rationale}</p>
                    )}
                </div>
            </div>

            {steps.length > 0 && (
                <ol className="space-y-1.5" data-testid={`composite-steps-${item.id}`}>
                    {steps.map((step, index) => {
                        const payload = flattenStepPayload(step);
                        const textKey = stepTextKey(step);
                        const timeKey = stepTimeKey(step);
                        const edit = edits[index] ?? {};
                        const label = step.label || step.kind;
                        const displayLabel = compactByDefault ? humanizeStepKind(label) : label;
                        const previewText = cleanPreviewText(edit.text);
                        return (
                            <li
                                key={`${step.kind}-${index}`}
                                className="rounded-lg bg-black/30 border border-white/10 px-2.5 py-2 space-y-1.5"
                            >
                                <div className="flex items-center justify-between gap-2 text-[11px] font-mono text-indigo-200">
                                    <span className="truncate">
                                        {index + 1}. {displayLabel}
                                        {typeof payload.amount === 'number' || typeof payload.amount === 'string' ? (
                                            <span className="text-white/70"> · ${String(payload.amount)}</span>
                                        ) : null}
                                    </span>
                                    {!isEditing && timeKey && edit.time && (
                                        <span className="text-[10px] font-mono text-white/55 shrink-0">
                                            {edit.time}
                                        </span>
                                    )}
                                </div>
                                {!isEditing && textKey && previewText && (
                                    <p className="text-[11px] text-white/65 truncate">{previewText}</p>
                                )}
                                {isEditing && textKey && (
                                    <textarea
                                        aria-label={`${label}: ${t('radar_step_text_label')}`}
                                        data-testid={`composite-step-text-${item.id}-${index}`}
                                        value={edit.text ?? ''}
                                        disabled={expired || busyAction !== null || doneFeedback !== null}
                                        onChange={(e) => updateEdit(index, 'text', e.target.value)}
                                        rows={2}
                                        className="w-full rounded-md bg-black/50 border border-white/10 px-2 py-1 text-[11px] text-white/85 focus:border-indigo-400/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400/70 disabled:opacity-60"
                                    />
                                )}
                                {isEditing && timeKey && (
                                    <input
                                        aria-label={`${label}: ${t('radar_step_time_label')}`}
                                        data-testid={`composite-step-time-${item.id}-${index}`}
                                        type="text"
                                        value={edit.time ?? ''}
                                        disabled={expired || busyAction !== null || doneFeedback !== null}
                                        onChange={(e) => updateEdit(index, 'time', e.target.value)}
                                        className="w-full rounded-md bg-black/50 border border-white/10 px-2 py-1 text-[11px] font-mono text-white/85 focus:border-indigo-400/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400/70 disabled:opacity-60"
                                    />
                                )}
                            </li>
                        );
                    })}
                </ol>
            )}

            {item.expires_at && (
                <div
                    className={`flex items-center gap-1 text-[10px] font-mono ${
                        expired ? 'text-amber-300' : 'text-white/65'
                    }`}
                >
                    <Clock className="w-3 h-3" aria-hidden="true" />
                    {expired
                        ? t('radar_expired')
                        : `${t('radar_expires_at')} ${formatExpiry(item.expires_at)}`}
                </div>
            )}

            {errorMsg && (
                <p role="alert" className="text-[11px] text-red-300">
                    {errorMsg}
                </p>
            )}

            <div className="flex flex-wrap items-center gap-1.5">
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
                            disabled={!canExecute}
                            aria-busy={busyAction === 'approve'}
                            onClick={() => callAction('approve')}
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-500/30 text-emerald-200 text-[11px] font-medium transition-colors disabled:opacity-60"
                        >
                            {busyAction === 'approve' ? (
                                <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                            ) : (
                                <Check className="w-3 h-3" aria-hidden="true" />
                            )}
                            {t('radar_execute_plan')}
                        </button>
                        {compactByDefault && steps.some((s) => stepTextKey(s) || stepTimeKey(s)) && (
                            <button
                                type="button"
                                onClick={() => setIsEditing((prev) => !prev)}
                                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-white/70 hover:text-white text-[11px] transition-colors"
                            >
                                {isEditing ? 'Ocultar edición' : 'Editar'}
                            </button>
                        )}
                        <button
                            type="button"
                            disabled={!canExecute}
                            aria-busy={busyAction === 'dismiss'}
                            onClick={() => callAction('dismiss')}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-white/5 hover:bg-red-500/15 border border-white/10 text-white/70 hover:text-red-300 text-[11px] transition-colors disabled:opacity-60"
                        >
                            <X className="w-3 h-3" aria-hidden="true" />
                            {t('proactive_dismiss')}
                        </button>
                    </>
                )}
            </div>
        </div>
    );
};
