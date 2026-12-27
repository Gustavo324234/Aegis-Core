import React, { useState } from 'react';
import {
    CheckCircle2,
    ChevronDown,
    ChevronUp,
    Cpu,
    ExternalLink,
    GitPullRequest,
    Loader2,
    XCircle,
} from 'lucide-react';
import type { MissionProgressState } from '../../store/types';
import { cn } from './chatUtils';

const PIPELINE_STAGES = [
    { id: 'planning', label: 'Planificando' },
    { id: 'executing', label: 'Ejecutando' },
    { id: 'verifying', label: 'Verificando / Revisando' },
    { id: 'completed', label: 'PR / Completado' },
] as const;

function resolveStageIndex(stage: string): number {
    switch (stage.toLowerCase()) {
        case 'planning':
            return 0;
        case 'executing':
            return 1;
        case 'verifying':
        case 'reviewing':
            return 2;
        case 'publishing':
        case 'completed':
        case 'done':
            return 3;
        case 'failed':
            return -1;
        default:
            return 0;
    }
}

interface MissionControlCardProps {
    progress: MissionProgressState;
}

export const MissionControlCard: React.FC<MissionControlCardProps> = ({ progress }) => {
    const [collapsed, setCollapsed] = useState(false);

    const normalizedStage = progress.stage.toLowerCase();
    const isCompleted = normalizedStage === 'completed' || normalizedStage === 'done';
    const isFailed = normalizedStage === 'failed';
    const isActive = !isCompleted && !isFailed;
    const activeIndex = resolveStageIndex(normalizedStage);

    const safePrUrl =
        progress.prUrl && /^https?:\/\//i.test(progress.prUrl.trim())
            ? progress.prUrl.trim()
            : null;

    return (
        <div
            data-testid="mission-control-card"
            className={cn(
                'w-full rounded-xl border bg-black/50 backdrop-blur-md transition-colors overflow-hidden',
                isCompleted && 'border-emerald-500/35 shadow-[0_0_20px_rgba(16,185,129,0.08)]',
                isFailed && 'border-red-500/35 shadow-[0_0_20px_rgba(239,68,68,0.08)]',
                isActive && 'border-aegis-cyan/40 shadow-[0_0_24px_rgba(34,211,238,0.12)]',
            )}
        >
            <button
                type="button"
                onClick={() => setCollapsed((prev) => !prev)}
                className="w-full flex items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-white/[0.03] transition-colors"
            >
                <div className="flex items-center gap-2.5 min-w-0">
                    {isCompleted ? (
                        <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                    ) : isFailed ? (
                        <XCircle className="w-4 h-4 text-red-400 shrink-0" />
                    ) : (
                        <span className="relative flex h-3 w-3 shrink-0 items-center justify-center">
                            <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-aegis-cyan/60 opacity-75" />
                            <span className="relative inline-flex h-2 w-2 rounded-full bg-aegis-cyan" />
                        </span>
                    )}
                    <div className="min-w-0">
                        <div className="flex items-center gap-2 min-w-0">
                            <span className="text-xs font-semibold text-white truncate">
                                {progress.title || 'Misión de ingeniería'}
                            </span>
                            {progress.workerEngine && (
                                <span className="inline-flex items-center gap-1 rounded-full border border-white/10 bg-white/5 px-2 py-0.5 text-[10px] font-mono text-white/75 shrink-0">
                                    <Cpu className="w-2.5 h-2.5 text-aegis-cyan" />
                                    {progress.workerEngine}
                                </span>
                            )}
                        </div>
                        <p className="text-[10px] font-mono text-white/45 truncate">
                            {progress.projectId} · Intento {progress.attempt}/{Math.max(1, progress.maxAttempts)}
                        </p>
                    </div>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                    <span
                        className={cn(
                            'rounded-full px-2 py-0.5 text-[10px] font-mono uppercase tracking-wider',
                            isCompleted && 'bg-emerald-500/15 text-emerald-300 border border-emerald-500/30',
                            isFailed && 'bg-red-500/15 text-red-300 border border-red-500/30',
                            isActive && 'bg-aegis-cyan/15 text-aegis-cyan border border-aegis-cyan/30',
                        )}
                    >
                        {isCompleted ? 'Completado' : isFailed ? 'Falló' : 'En progreso'}
                    </span>
                    {collapsed ? (
                        <ChevronDown className="w-3.5 h-3.5 text-white/50" />
                    ) : (
                        <ChevronUp className="w-3.5 h-3.5 text-white/50" />
                    )}
                </div>
            </button>

            {!collapsed && (
                <div className="px-3.5 pb-3 pt-1 space-y-3 border-t border-white/5">
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5 pt-2">
                        {PIPELINE_STAGES.map((step, idx) => {
                            const done = isCompleted || (!isFailed && activeIndex > idx);
                            const current = !isCompleted && !isFailed && activeIndex === idx;
                            return (
                                <div
                                    key={step.id}
                                    className={cn(
                                        'rounded-lg border px-2 py-1.5 text-[10px] font-mono transition-all flex items-center gap-1.5',
                                        done && 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300',
                                        current && 'border-aegis-cyan/45 bg-aegis-cyan/10 text-aegis-cyan animate-pulse',
                                        isFailed && 'border-red-500/20 bg-red-500/5 text-red-200/70',
                                        !done && !current && !isFailed && 'border-white/10 bg-white/[0.02] text-white/40',
                                    )}
                                >
                                    {done ? (
                                        <CheckCircle2 className="w-3 h-3 shrink-0" />
                                    ) : current ? (
                                        <Loader2 className="w-3 h-3 animate-spin shrink-0" />
                                    ) : (
                                        <span className="h-1.5 w-1.5 rounded-full bg-current opacity-50 shrink-0" />
                                    )}
                                    <span className="truncate">{step.label}</span>
                                </div>
                            );
                        })}
                    </div>

                    {progress.detail && (
                        <p className="text-xs text-white/75 leading-relaxed bg-white/[0.03] rounded-lg px-2.5 py-2 border border-white/5">
                            {progress.detail}
                        </p>
                    )}

                    {safePrUrl && (
                        <div className="flex items-center justify-end">
                            <a
                                href={safePrUrl}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/35 bg-emerald-500/10 px-2.5 py-1 text-[11px] font-mono text-emerald-300 hover:bg-emerald-500/20 transition-colors"
                            >
                                <GitPullRequest className="w-3.5 h-3.5" />
                                Ver Pull Request
                                <ExternalLink className="w-3 h-3 opacity-75" />
                            </a>
                        </div>
                    )}
                </div>
            )}
        </div>
    );
};
