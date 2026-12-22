import React, { useEffect, useState } from 'react';
import { Activity, RefreshCw, Terminal } from 'lucide-react';

interface KeyInspectorEntry {
    key_id: string;
    provider: string;
    label?: string | null;
    is_active: boolean;
    is_free_tier: boolean;
    detected_tier: 'free_only' | 'paid_with_credit' | 'subscription_cli' | 'unknown';
    healthy: boolean;
    in_flight: number;
}

interface CliHarnessStatus {
    id: string;
    display_name: string;
    binary: string;
    installed: boolean;
    enabled: boolean;
    tasks: string[];
}

interface RouterInspectorSnapshot {
    keys: KeyInspectorEntry[];
    cli_harnesses: CliHarnessStatus[];
    stats: {
        open_provider_circuits: Record<string, number>;
        open_model_circuits: Record<string, number>;
    };
}

interface RouterInspectorProps {
    tenantId?: string;
    sessionKey?: string;
}

const tierBadge = (entry: KeyInspectorEntry): { label: string; className: string } => {
    if (entry.detected_tier === 'paid_with_credit') {
        return { label: 'Con Saldo', className: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30' };
    }
    if (entry.detected_tier === 'subscription_cli') {
        return { label: 'CLI', className: 'bg-purple-500/15 text-purple-300 border-purple-500/30' };
    }
    if (entry.detected_tier === 'free_only' || entry.is_free_tier) {
        return { label: 'Free', className: 'bg-sky-500/15 text-sky-300 border-sky-500/30' };
    }
    return { label: 'Auto', className: 'bg-white/10 text-white/60 border-white/20' };
};

export const RouterInspector: React.FC<RouterInspectorProps> = ({ tenantId, sessionKey }) => {
    const [data, setData] = useState<RouterInspectorSnapshot | null>(null);
    const [loading, setLoading] = useState(false);

    const load = async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        try {
            const res = await fetch('/api/router/v3/inspector', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) return;
            setData((await res.json()) as RouterInspectorSnapshot);
        } catch {
            // Keep last snapshot when backend is temporarily unreachable.
        } finally {
            setLoading(false);
        }
    };

    useEffect(() => {
        void load();
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [tenantId, sessionKey]);

    if (!tenantId || !sessionKey) return null;

    return (
        <div className="p-4 bg-white/[0.03] border border-white/10 rounded-xl space-y-4">
            <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                    <Activity className="w-4 h-4 text-aegis-cyan" />
                    <span className="text-[11px] font-mono uppercase tracking-widest text-white/80">
                        Router v3 Inspector
                    </span>
                </div>
                <button
                    type="button"
                    onClick={() => void load()}
                    disabled={loading}
                    className="p-1.5 rounded-lg border border-white/10 text-white/60 hover:text-white hover:border-white/30 transition disabled:opacity-40"
                    title="Actualizar estado del router"
                >
                    <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
                </button>
            </div>

            {data && (
                <>
                    <div className="space-y-1.5">
                        <p className="text-[10px] font-mono uppercase tracking-wider text-white/40">
                            Cuentas ({data.keys.length})
                        </p>
                        {data.keys.length === 0 ? (
                            <p className="text-[11px] text-white/40 font-mono">Sin API keys configuradas.</p>
                        ) : (
                            <div className="space-y-1 max-h-48 overflow-y-auto pr-1">
                                {data.keys.map((k) => {
                                    const badge = tierBadge(k);
                                    return (
                                        <div
                                            key={k.key_id}
                                            className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-black/30 border border-white/5 text-[11px] font-mono"
                                        >
                                            <div className="min-w-0 truncate">
                                                <span className="text-white/85">{k.label || k.provider}</span>
                                                <span className="ml-2 text-aegis-cyan/80">{k.provider}</span>
                                            </div>
                                            <div className="flex items-center gap-1.5 shrink-0">
                                                {k.in_flight > 0 && (
                                                    <span className="text-[10px] text-amber-300">{k.in_flight} req</span>
                                                )}
                                                <span className={`px-1.5 py-0.5 text-[10px] rounded border ${badge.className}`}>
                                                    {badge.label}
                                                </span>
                                                <span
                                                    className={`w-2 h-2 rounded-full ${
                                                        k.healthy ? 'bg-emerald-400' : 'bg-rose-400'
                                                    }`}
                                                    title={k.healthy ? 'Saludable' : 'Cooldown / Inactiva'}
                                                />
                                            </div>
                                        </div>
                                    );
                                })}
                            </div>
                        )}
                    </div>

                    <div className="space-y-1.5">
                        <p className="text-[10px] font-mono uppercase tracking-wider text-white/40 flex items-center gap-1.5">
                            <Terminal className="w-3 h-3" /> CLI Harnesses detectados (opt-in)
                        </p>
                        <div className="flex flex-wrap gap-1.5">
                            {data.cli_harnesses.map((h) => (
                                <span
                                    key={h.id}
                                    className={`px-2 py-0.5 rounded border text-[10px] font-mono ${
                                        h.installed
                                            ? 'bg-emerald-500/10 text-emerald-300 border-emerald-500/30'
                                            : 'bg-white/5 text-white/35 border-white/10'
                                    }`}
                                >
                                    {h.binary}: {h.installed ? 'instalado' : 'no detectado'}
                                </span>
                            ))}
                        </div>
                    </div>
                </>
            )}
        </div>
    );
};
