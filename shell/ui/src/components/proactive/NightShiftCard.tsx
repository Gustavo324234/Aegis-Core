import React, { useCallback, useEffect, useState } from 'react';
import { BookOpen, ExternalLink, FolderGit2, Loader2, Moon, Play, RefreshCw } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';

interface NightShiftConfig {
    enabled: boolean;
    start_hour_local?: number;
    end_hour_local?: number;
    max_missions_per_night?: number;
    continuous_24_7?: boolean;
    verification_branch?: string;
}

interface BacklogQueuedTask {
    id?: string;
    title: string;
    category?: string;
    priority?: string;
    status?: string;
    queue_for_night?: boolean;
}

interface ScoutResponse {
    repo_name?: string;
    project_root?: string;
    github_repo?: string | null;
    report?: {
        repo_name?: string;
        github_repo?: string | null;
        project_root?: string;
    } | null;
    night_shift_config?: NightShiftConfig;
    backlog?: BacklogQueuedTask[];
    queued_tasks?: BacklogQueuedTask[];
    backlog_queued?: BacklogQueuedTask[];
    playbook_rules?: unknown[];
    playbook_rules_count?: number;
    playbook_count?: number;
}

function formatHour(hour: number | undefined, fallback: number): string {
    const h = typeof hour === 'number' && Number.isFinite(hour) ? Math.max(0, Math.min(23, hour)) : fallback;
    return `${String(h).padStart(2, '0')}:00`;
}

export const NightShiftCard: React.FC = () => {
    const { tenantId, sessionKey } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
        })),
    );

    const [data, setData] = useState<ScoutResponse | null>(null);
    const [loading, setLoading] = useState(false);
    const [toggling, setToggling] = useState(false);
    const [runningNow, setRunningNow] = useState(false);
    const [statusNote, setStatusNote] = useState<string | null>(null);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    const loadScout = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        setErrorMsg(null);
        try {
            const res = await fetch('/api/workspace/scout', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                throw new Error(`HTTP ${res.status}`);
            }
            const payload = (await res.json()) as ScoutResponse;
            setData(payload);
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'No se pudo cargar Night Shift.');
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        if (tenantId && sessionKey) {
            void loadScout();
        }
    }, [tenantId, sessionKey, loadScout]);

    if (!tenantId || !sessionKey) return null;

    const config = data?.night_shift_config ?? {
        enabled: true,
        start_hour_local: 1,
        end_hour_local: 7,
    };
    const enabled = Boolean(config.enabled);
    const continuous247 = Boolean(config.continuous_24_7);
    const verifBranch = config.verification_branch || 'aegis/autodev';
    const scheduleLabel = continuous247
        ? `24/7 · ${verifBranch}`
        : `${formatHour(config.start_hour_local, 1)}–${formatHour(config.end_hour_local, 7)}`;
    const repoSlug = data?.report?.github_repo || data?.github_repo || null;
    const isValidRepoSlug = Boolean(repoSlug && /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repoSlug));
    const compareUrl = isValidRepoSlug && repoSlug
        ? `https://github.com/${repoSlug}/compare/main...${encodeURIComponent(verifBranch)}?expand=1`
        : null;
    const queuedTasks = Array.isArray(data?.backlog)
        ? data.backlog.filter((t) => t.status === 'queued_for_night' || t.status === 'in_progress')
        : (data?.queued_tasks ?? data?.backlog_queued ?? []);
    const playbookCount = Array.isArray(data?.playbook_rules)
        ? data.playbook_rules.length
        : (data?.playbook_rules_count ?? data?.playbook_count ?? 0);
    const repoLabel =
        data?.report?.github_repo ||
        data?.github_repo ||
        data?.report?.repo_name ||
        data?.repo_name ||
        data?.report?.project_root ||
        data?.project_root ||
        'Sin repo activo';

    const handleToggleEnabled = async () => {
        if (toggling) return;
        setToggling(true);
        setErrorMsg(null);
        setStatusNote(null);
        try {
            const nextEnabled = !enabled;
            const res = await fetch('/api/workspace/night-shift', {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    ...config,
                    enabled: nextEnabled,
                }),
            });
            if (!res.ok) {
                const payload = await res.json().catch(() => ({}));
                throw new Error(payload?.error || payload?.message || `HTTP ${res.status}`);
            }
            setData((prev) => ({
                ...(prev ?? {}),
                night_shift_config: {
                    ...config,
                    enabled: nextEnabled,
                },
            }));
            setStatusNote(nextEnabled ? 'Turno nocturno activado.' : 'Turno nocturno pausado.');
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error actualizando Night Shift.');
        } finally {
            setToggling(false);
        }
    };

    const handleRunNow = async () => {
        if (runningNow) return;
        setRunningNow(true);
        setErrorMsg(null);
        setStatusNote(null);
        try {
            const res = await fetch('/api/workspace/night-shift/run-now', {
                method: 'POST',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                const payload = await res.json().catch(() => ({}));
                throw new Error(payload?.error || payload?.message || `HTTP ${res.status}`);
            }
            setStatusNote('Ciclo nocturno iniciado.');
            await loadScout();
        } catch (err) {
            setErrorMsg(err instanceof Error ? err.message : 'Error iniciando ciclo nocturno.');
        } finally {
            setRunningNow(false);
        }
    };

    return (
        <section
            data-testid="night-shift-card"
            className="rounded-xl border border-purple-500/25 bg-purple-500/[0.04] p-3 space-y-2.5"
        >
            <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                    <Moon className="w-3.5 h-3.5 text-purple-300 shrink-0" aria-hidden="true" />
                    <div className="min-w-0">
                        <h4 className="text-xs font-semibold text-white truncate">Night Shift</h4>
                        <p className="text-[10px] font-mono text-white/55 truncate flex items-center gap-1">
                            <FolderGit2 className="w-2.5 h-2.5 shrink-0" />
                            <span>{repoLabel}</span>
                            <span className="text-white/30">·</span>
                            <span>{scheduleLabel}</span>
                        </p>
                    </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                    <button
                        type="button"
                        role="switch"
                        aria-checked={enabled}
                        disabled={toggling}
                        onClick={() => void handleToggleEnabled()}
                        className={`relative inline-flex h-5 w-9 items-center rounded-full border transition-colors disabled:opacity-50 ${
                            enabled
                                ? 'border-purple-400/50 bg-purple-500/40'
                                : 'border-white/15 bg-white/10'
                        }`}
                        title={enabled ? 'Desactivar ciclo nocturno' : 'Activar ciclo nocturno'}
                    >
                        <span
                            className={`inline-block h-3.5 w-3.5 transform rounded-full bg-white transition-transform ${
                                enabled ? 'translate-x-4' : 'translate-x-0.5'
                            }`}
                        />
                    </button>
                    <button
                        type="button"
                        onClick={() => void loadScout()}
                        disabled={loading}
                        aria-label="Actualizar Night Shift"
                        className="p-1 rounded-md text-white/60 hover:text-white disabled:opacity-50"
                    >
                        <RefreshCw className={`w-3 h-3 ${loading ? 'animate-spin' : ''}`} />
                    </button>
                </div>
            </div>

            <div className="flex flex-wrap items-center gap-2 text-[10px] font-mono">
                <span className="rounded-md border border-white/10 bg-black/30 px-2 py-0.5 text-white/75">
                    En cola: <strong className="text-purple-200">{queuedTasks.length}</strong>
                </span>
                <span className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-black/30 px-2 py-0.5 text-white/75">
                    <BookOpen className="w-2.5 h-2.5 text-aegis-cyan" />
                    Reglas Playbook: <strong className="text-aegis-cyan">{playbookCount}</strong>
                </span>
            </div>

            {queuedTasks.length > 0 && (
                <ul className="space-y-1 max-h-28 overflow-y-auto pr-1">
                    {queuedTasks.slice(0, 5).map((task, idx) => (
                        <li
                            key={task.id ?? `${task.title}-${idx}`}
                            className="flex items-center justify-between gap-2 rounded-md border border-white/5 bg-black/25 px-2 py-1 text-[11px] text-white/80"
                        >
                            <span className="truncate">{task.title}</span>
                            {task.priority && (
                                <span className="text-[9px] font-mono uppercase text-white/45 shrink-0">
                                    {task.priority}
                                </span>
                            )}
                        </li>
                    ))}
                </ul>
            )}

            {errorMsg && (
                <p className="text-[11px] text-red-300 bg-red-500/10 border border-red-500/25 rounded-md px-2 py-1">
                    {errorMsg}
                </p>
            )}
            {statusNote && (
                <p className="text-[11px] text-emerald-300 bg-emerald-500/10 border border-emerald-500/25 rounded-md px-2 py-1">
                    {statusNote}
                </p>
            )}

            <button
                type="button"
                disabled={runningNow}
                onClick={() => void handleRunNow()}
                className="w-full inline-flex items-center justify-center gap-1.5 rounded-lg border border-purple-400/35 bg-purple-500/15 px-3 py-1.5 text-[11px] font-medium text-purple-100 hover:bg-purple-500/25 disabled:opacity-50 transition-colors"
            >
                {runningNow ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                    <Play className="w-3 h-3" />
                )}
                <span>{continuous247 ? 'Ejecutar ciclo AutoDev ahora' : '🌙 Ejecutar ciclo nocturno ahora'}</span>
            </button>
            {compareUrl && (
                <a
                    href={compareUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="w-full inline-flex items-center justify-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.04] px-3 py-1.5 text-[10px] font-mono text-purple-200 hover:text-white transition-colors"
                >
                    <span>Revisar rama {verifBranch}</span>
                    <ExternalLink className="w-3 h-3" />
                </a>
            )}
        </section>
    );
};
