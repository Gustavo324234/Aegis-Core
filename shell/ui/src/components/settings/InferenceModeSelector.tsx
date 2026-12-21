import React, { useEffect, useState } from 'react';

export type InferenceMode = 'LocalOnly' | 'Hybrid' | 'CloudOnly';

interface InferenceModeStatus {
    mode: InferenceMode;
    model_pref: string;
    local_runtime_healthy: boolean;
    local_models_count: number;
    local_tool_capable_count: number;
    cloud_models_count: number;
    suggested_action?: string | null;
}

interface InferenceModeSelectorProps {
    tenantId?: string;
    sessionKey?: string;
}

const STORAGE_KEY = 'aegis_inference_mode';

function isInferenceMode(value: string | null | undefined): value is InferenceMode {
    return value === 'LocalOnly' || value === 'Hybrid' || value === 'CloudOnly';
}

export const InferenceModeSelector: React.FC<InferenceModeSelectorProps> = ({
    tenantId,
    sessionKey,
}) => {
    const [mode, setMode] = useState<InferenceMode>('Hybrid');
    const [status, setStatus] = useState<InferenceModeStatus | null>(null);
    const [saving, setSaving] = useState(false);
    const [error, setError] = useState<string | null>(null);

    useEffect(() => {
        const stored = window.localStorage.getItem(STORAGE_KEY);
        if (isInferenceMode(stored)) {
            setMode(stored);
        }
    }, []);

    useEffect(() => {
        if (!tenantId || !sessionKey) return;
        let cancelled = false;

        const load = async () => {
            try {
                const res = await fetch('/api/router/inference-mode', {
                    headers: {
                        'x-citadel-tenant': tenantId,
                        'x-citadel-key': sessionKey,
                    },
                });
                if (!res.ok) return;
                const data = (await res.json()) as InferenceModeStatus;
                if (cancelled) return;
                setStatus(data);
                if (isInferenceMode(data.mode)) {
                    setMode(data.mode);
                    window.localStorage.setItem(STORAGE_KEY, data.mode);
                }
            } catch {
                // Keep local state when backend is temporarily unreachable.
            }
        };

        void load();
        return () => {
            cancelled = true;
        };
    }, [tenantId, sessionKey]);

    const choose = async (next: InferenceMode) => {
        const previous = mode;
        setMode(next);
        setError(null);
        window.localStorage.setItem(STORAGE_KEY, next);

        if (!tenantId || !sessionKey) return;

        setSaving(true);
        try {
            const res = await fetch('/api/router/inference-mode', {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ mode: next }),
            });
            if (!res.ok) {
                throw new Error(`HTTP ${res.status}`);
            }
            const data = (await res.json()) as InferenceModeStatus;
            setStatus(data);
            if (isInferenceMode(data.mode)) {
                setMode(data.mode);
                window.localStorage.setItem(STORAGE_KEY, data.mode);
            }
        } catch {
            setMode(previous);
            window.localStorage.setItem(STORAGE_KEY, previous);
            setError('No se pudo guardar el modo de inferencia en el servidor.');
        } finally {
            setSaving(false);
        }
    };

    const modes: InferenceMode[] = ['LocalOnly', 'Hybrid', 'CloudOnly'];

    return (
        <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
                <div className="text-[10px] font-mono text-white/40 uppercase tracking-widest">
                    Modo de inferencia
                </div>
                {status && (
                    <span
                        className={`text-[9px] font-mono uppercase tracking-wider px-2 py-0.5 rounded border ${
                            status.local_runtime_healthy
                                ? 'text-emerald-300 border-emerald-400/30 bg-emerald-500/10'
                                : 'text-amber-300 border-amber-400/30 bg-amber-500/10'
                        }`}
                    >
                        {status.local_runtime_healthy
                            ? `Local saludable (${status.local_models_count} modelos)`
                            : 'Local no disponible'}
                    </span>
                )}
            </div>
            <div className="flex gap-2">
                {modes.map((item) => (
                    <button
                        key={item}
                        type="button"
                        aria-pressed={mode === item}
                        disabled={saving}
                        onClick={() => void choose(item)}
                        className={`px-3 py-2 rounded-lg border text-xs font-mono uppercase tracking-wider transition-all ${
                            mode === item
                                ? 'bg-aegis-cyan/20 text-aegis-cyan border-aegis-cyan/30'
                                : 'text-white/40 hover:text-white hover:bg-white/5 border-white/10'
                        } ${saving ? 'opacity-60 cursor-wait' : ''}`}
                    >
                        {item}
                    </button>
                ))}
            </div>
            <p className="text-[9px] font-mono text-white/30 uppercase tracking-widest">
                Modo actual: {mode}. Si el runtime local no esta disponible, el sistema degrada con mensaje claro.
            </p>
            {status?.suggested_action && (
                <p
                    role="status"
                    className="text-[10px] font-mono text-amber-300 bg-amber-500/10 border border-amber-400/20 rounded-lg px-3 py-2"
                >
                    {status.suggested_action}
                </p>
            )}
            {error && (
                <p
                    role="alert"
                    className="text-[10px] font-mono text-red-300 bg-red-500/10 border border-red-400/20 rounded-lg px-3 py-2"
                >
                    {error}
                </p>
            )}
        </div>
    );
};
