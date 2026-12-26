import React, { useState } from 'react';
import { Check, Loader2, MessageSquare, Moon, Play } from 'lucide-react';
import type { ProjectOptionItem, ProjectOptionsData } from '../../utils/chatCards';
import { cn } from './chatUtils';

interface ProjectOptionsCardProps {
    data: ProjectOptionsData;
    tenantId?: string | null;
    sessionKey?: string | null;
    onSelectSuggestion: (prompt: string) => void;
}

type ActionKey = 'now' | 'night';

export const ProjectOptionsCard: React.FC<ProjectOptionsCardProps> = ({
    data,
    tenantId,
    sessionKey,
    onSelectSuggestion,
}) => {
    const [pendingKey, setPendingKey] = useState<string | null>(null);
    const [doneMap, setDoneMap] = useState<Record<string, ActionKey>>({});
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    const submitOption = async (opt: ProjectOptionItem, action: ActionKey) => {
        if (!tenantId || !sessionKey) {
            setErrorMsg('Sesión no disponible para encolar esta tarea.');
            return;
        }
        const key = `${opt.id}:${action}`;
        setPendingKey(key);
        setErrorMsg(null);

        try {
            const res = await fetch('/api/workspace/backlog', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    title: opt.title,
                    scope: opt.execution_prompt,
                    category: opt.category,
                    priority: opt.impact.toLowerCase() === 'high' ? 'high' : 'medium',
                    done_check: opt.done_check ?? undefined,
                    ...(action === 'now' ? { run_now: true } : { queue_for_night: true }),
                }),
            });
            if (!res.ok) {
                const payload = await res.json().catch(() => ({}));
                throw new Error(payload?.error || payload?.message || `HTTP ${res.status}`);
            }
            setDoneMap((prev) => ({ ...prev, [opt.id]: action }));
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'No se pudo enviar la tarea.');
        } finally {
            setPendingKey(null);
        }
    };

    const impactClass = (impact: string) => {
        switch (impact.toLowerCase()) {
            case 'high':
                return 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30';
            case 'medium':
                return 'bg-amber-500/15 text-amber-300 border-amber-500/30';
            default:
                return 'bg-white/10 text-white/70 border-white/15';
        }
    };

    return (
        <div className="mt-3 space-y-2.5">
            {data.repo_name && (
                <div className="text-[10px] font-mono uppercase tracking-wider text-aegis-cyan/80">
                    Propuestas para {data.repo_name}
                </div>
            )}
            {errorMsg && (
                <div className="rounded-lg border border-red-500/30 bg-red-500/10 px-2.5 py-1.5 text-[11px] text-red-200">
                    {errorMsg}
                </div>
            )}
            <div className="grid grid-cols-1 gap-2.5">
                {data.options.map((opt) => {
                    const completedAction = doneMap[opt.id];
                    const busyNow = pendingKey === `${opt.id}:now`;
                    const busyNight = pendingKey === `${opt.id}:night`;

                    return (
                        <div
                            key={opt.id || opt.title}
                            className="rounded-xl border border-white/10 bg-black/40 p-3 space-y-2 hover:border-aegis-cyan/25 transition-colors"
                        >
                            <div className="flex flex-wrap items-center justify-between gap-2">
                                <h4 className="text-xs font-semibold text-white">{opt.title}</h4>
                                <div className="flex items-center gap-1.5">
                                    <span
                                        className={cn(
                                            'rounded-full border px-1.5 py-0.5 text-[9px] font-mono uppercase',
                                            impactClass(opt.impact),
                                        )}
                                    >
                                        impacto: {opt.impact}
                                    </span>
                                    <span className="rounded-full border border-white/15 bg-white/5 px-1.5 py-0.5 text-[9px] font-mono uppercase text-white/65">
                                        esfuerzo: {opt.effort}
                                    </span>
                                </div>
                            </div>
                            {opt.rationale && (
                                <p className="text-[11px] text-white/70 leading-relaxed">{opt.rationale}</p>
                            )}
                            <div className="flex flex-wrap items-center gap-1.5 pt-1">
                                <button
                                    type="button"
                                    disabled={busyNow || busyNight || Boolean(completedAction)}
                                    onClick={() => void submitOption(opt, 'now')}
                                    className={cn(
                                        'inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[11px] font-medium transition-colors disabled:opacity-50',
                                        completedAction === 'now'
                                            ? 'border-emerald-500/40 bg-emerald-500/15 text-emerald-300'
                                            : 'border-aegis-cyan/35 bg-aegis-cyan/10 text-aegis-cyan hover:bg-aegis-cyan/20',
                                    )}
                                >
                                    {busyNow ? (
                                        <Loader2 className="w-3 h-3 animate-spin" />
                                    ) : completedAction === 'now' ? (
                                        <Check className="w-3 h-3" />
                                    ) : (
                                        <Play className="w-3 h-3" />
                                    )}
                                    <span>{completedAction === 'now' ? 'En ejecución' : '▶ Hacer ahora'}</span>
                                </button>
                                <button
                                    type="button"
                                    disabled={busyNow || busyNight || Boolean(completedAction)}
                                    onClick={() => void submitOption(opt, 'night')}
                                    className={cn(
                                        'inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[11px] font-medium transition-colors disabled:opacity-50',
                                        completedAction === 'night'
                                            ? 'border-emerald-500/40 bg-emerald-500/15 text-emerald-300'
                                            : 'border-purple-500/35 bg-purple-500/10 text-purple-200 hover:bg-purple-500/20',
                                    )}
                                >
                                    {busyNight ? (
                                        <Loader2 className="w-3 h-3 animate-spin" />
                                    ) : completedAction === 'night' ? (
                                        <Check className="w-3 h-3" />
                                    ) : (
                                        <Moon className="w-3 h-3" />
                                    )}
                                    <span>{completedAction === 'night' ? 'Agendada' : '🌙 Para esta noche'}</span>
                                </button>
                                <button
                                    type="button"
                                    onClick={() => onSelectSuggestion(`Detallame el plan técnico para: ${opt.title}`)}
                                    className="inline-flex items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.04] px-2.5 py-1 text-[11px] text-white/75 hover:bg-white/[0.09] hover:text-white transition-colors"
                                >
                                    <MessageSquare className="w-3 h-3" />
                                    <span>💬 Detallar plan</span>
                                </button>
                            </div>
                        </div>
                    );
                })}
            </div>
        </div>
    );
};
